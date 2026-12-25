use std::collections::HashSet;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use common::statistics_history::{HistoryBucket, HistoryProfile, ProfileGroup, ProfileKind};
use common::{AppError, SuccessResponse};
use futures::{StreamExt, TryStreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::homepage_devices::{DeviceKind, Inventory, product_kind};
use crate::routes_charts::{
    BatchRequest, ChartDiagnostics, ChartMeta, ChartResult, ChartSourceMeta, SeriesKey,
    SourceRange, invalid_query, load_history, unavailable,
};
use crate::state::AppState;
use crate::statistics_energy::{
    EnergyData, History, Indicator, METRICS, Measurement, Metric, POWER_CHANNELS, complete_sum,
    indicators, power_channel, power_point,
};
pub(crate) use crate::statistics_range::StatisticsQuery;
use crate::statistics_range::{Range, StorageView};

#[path = "statistics_overview_energy.rs"]
pub(crate) mod overview_energy;
#[path = "statistics_profiles.rs"]
pub(crate) mod profile_history;

use overview_energy::{LoadMeters, OverviewSource};
use profile_history::{Buckets, fully_covered, profiles, seconds};

#[path = "statistics_storage.rs"]
mod storage;

pub(crate) const HOUR: i64 = 3_600;
const MAX_POINTS: i64 = 5_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatisticsChart {
    EnergyFlow,
    PowerFlow,
    SourceShare,
    StorageOperation,
    SocProfile,
    DieselLoadBand,
    AlarmSeverity,
    DeviceAlarmRank,
    Indicators,
}

impl StatisticsChart {
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "statistics.energy_flow" => Self::EnergyFlow,
            "statistics.power_flow" => Self::PowerFlow,
            "statistics.source_share" => Self::SourceShare,
            "statistics.storage_operation" => Self::StorageOperation,
            "statistics.soc_profile" => Self::SocProfile,
            "statistics.diesel_load_band" => Self::DieselLoadBand,
            "statistics.alarm_severity" => Self::AlarmSeverity,
            "statistics.device_alarm_rank" => Self::DeviceAlarmRank,
            "statistics.indicators" => Self::Indicators,
            _ => return None,
        })
    }

    fn metadata(self) -> (Option<&'static str>, &'static str) {
        match self {
            Self::EnergyFlow => (
                Some("kWh"),
                "Energy from cumulative counters at each measurement boundary",
            ),
            Self::PowerFlow => (Some("kW"), "Time-weighted power by metering boundary"),
            Self::SourceShare => (
                Some("kWh"),
                "PV and diesel energy, with PV share of total generation",
            ),
            Self::StorageOperation => (
                None,
                "Storage charge and discharge power with state of charge",
            ),
            Self::SocProfile => (Some("h"), "Device-hours by state of charge band"),
            Self::DieselLoadBand => (
                Some("h"),
                "Running device-hours from engine state and measured load",
            ),
            Self::AlarmSeverity => (
                Some("count"),
                "Alarm episodes by severity, counted at their original trigger time",
            ),
            Self::DeviceAlarmRank => (Some("count"), "Top five devices by alarm episodes"),
            Self::Indicators => (
                Some("kWh"),
                "Complete energy totals and optional previous-period percentage changes",
            ),
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum StatisticsDetails {
    Indicators {
        items: Vec<Indicator>,
    },
    DeviceRank {
        rows: Vec<AlarmDevice>,
        total: i64,
        unassigned: i64,
    },
    AlarmSeverity {
        total: i64,
        unassigned: i64,
        other: i64,
    },
    GenerationMix {
        self_sufficiency: Option<f64>,
        pv_generation_share: Option<f64>,
        diesel_generation_share: Option<f64>,
        pv_boundary: Option<&'static str>,
        diesel_boundary: Option<&'static str>,
        pv_kwh: Option<f64>,
        diesel_kwh: Option<f64>,
        pv_recorded_kwh: Option<f64>,
        diesel_recorded_kwh: Option<f64>,
        solar_self_sufficiency: Option<f64>,
    },
    Storage {
        batteries: Vec<storage::BatterySummary>,
        #[serde(skip_serializing_if = "Option::is_none")]
        site_soc: Option<storage::SiteSoc>,
    },
    Diesel {
        metrics: DieselMetrics,
    },
}

struct Panel {
    option: Value,
    details: Option<StatisticsDetails>,
    empty: bool,
    truncated: bool,
    notes: Vec<String>,
    interval: Option<i64>,
    aggregation: Option<&'static str>,
    sources: Vec<ChartSourceMeta>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            option: json!({"series": []}),
            details: None,
            empty: true,
            truncated: false,
            notes: Vec::new(),
            interval: None,
            aggregation: None,
            sources: Vec::new(),
        }
    }
}

pub(crate) async fn statistics_chart(
    state: &AppState,
    chart: StatisticsChart,
    key: String,
    query: StatisticsQuery,
) -> Result<ChartResult, AppError> {
    let now = Utc::now();
    let (range, planned, previous) = query.ranges(&key, now).map_err(invalid_query)?;
    let is_storage = matches!(
        chart,
        StatisticsChart::StorageOperation | StatisticsChart::SocProfile
    );
    if (!is_storage && query.instance_id.is_some())
        || (chart != StatisticsChart::StorageOperation && query.view.is_some())
        || query.instance_id == Some(0)
    {
        return Err(invalid_query(
            "Invalid battery selection or storage view for this chart",
        ));
    }
    let client = &state.homepage_devices.http;
    let mut panel = if matches!(
        chart,
        StatisticsChart::AlarmSeverity | StatisticsChart::DeviceAlarmRank
    ) {
        alarm_panel(client, chart, range).await?
    } else if range.start >= range.end {
        let mut panel = Panel::default();
        if chart == StatisticsChart::Indicators {
            let empty = EnergyData::new(&[], &History::new(), range, None);
            panel.details = Some(StatisticsDetails::Indicators {
                items: indicators(&empty, None),
            });
        }
        panel
    } else {
        let inventory = state.homepage_devices.inventory().await.map_err(|error| {
            tracing::warn!(%error, "Unable to load statistics chart sources");
            unavailable("Station topology unavailable")
        })?;
        match chart {
            StatisticsChart::StorageOperation | StatisticsChart::SocProfile => {
                storage::storage_panel(client, chart, range, planned, &query, &inventory).await?
            },
            StatisticsChart::PowerFlow => {
                power_panel(client, range, planned, &query, &inventory).await?
            },
            _ => energy_panel(client, chart, range, planned, previous, &query, &inventory).await?,
        }
    };

    if panel.empty {
        panel.option["series"] = json!([]);
    }
    let (unit, description) = chart.metadata();
    Ok(ChartResult {
        chart_key: key,
        option: panel.option,
        statistics: panel.details,
        meta: ChartMeta {
            unit: unit.map(str::to_owned),
            description: Some(description),
            empty: panel.empty,
            truncated: panel.truncated,
            notes: panel.notes,
            generated_at: now,
            source_range: range.source(),
            diagnostics: chart_diagnostics(
                panel.sources,
                previous
                    .filter(|_| chart == StatisticsChart::Indicators)
                    .map(Range::source),
            ),
            interval_seconds: panel.interval,
            aggregation: panel.aggregation,
            series: Vec::new(),
            time_zone: Some(range.zone.name().to_owned()),
        },
    })
}

pub(crate) async fn fetch_history(
    client: &reqwest::Client,
    keys: &[SeriesKey],
    range: Range,
    interval: Option<i64>,
    aggregation: Option<&'static str>,
) -> Result<History, AppError> {
    let parts = interval.map_or_else(|| vec![range], |seconds| range.parts(seconds));
    fetch_history_sections(
        client,
        keys,
        parts.into_iter().map(|part| (part, interval)),
        aggregation,
    )
    .await
}

async fn fetch_history_sections(
    client: &reqwest::Client,
    keys: &[SeriesKey],
    parts: impl IntoIterator<Item = (Range, Option<i64>)>,
    aggregation: Option<&'static str>,
) -> Result<History, AppError> {
    let requests: Vec<_> = parts
        .into_iter()
        .filter(|(part, _)| part.start < part.end)
        .flat_map(|(part, interval)| {
            // Include the finishing boundary for counters. Instantaneous buckets are half-open.
            let end_time = if aggregation.is_some() {
                part.end
            } else {
                part.end - TimeDelta::microseconds(1)
            };
            keys.chunks(20).map(move |batch| BatchRequest {
                start_time: part.start,
                end_time,
                series: batch.to_vec(),
                interval_seconds: interval,
                limit_per_series: interval.is_none().then_some(MAX_POINTS),
                aggregation,
            })
        })
        .collect();
    let history = tokio::time::timeout(
        Duration::from_secs(25),
        stream::iter(requests)
            .map(|request| async move {
                let batch = request.series.clone();
                let result = load_history(client, request, Duration::from_secs(22)).await?;
                if result.len() != batch.len()
                    || result
                        .iter()
                        .zip(batch)
                        .any(|(series, key)| series.key != key)
                {
                    return Err(unavailable("Unexpected historical data response"));
                }
                Ok(result)
            })
            .buffered(2)
            .try_fold(History::new(), |mut history, result| async {
                for mut series in result {
                    use std::collections::hash_map::Entry;
                    match history.entry(series.key.clone()) {
                        Entry::Occupied(mut entry) => {
                            let combined = entry.get_mut();
                            combined.data.append(&mut series.data);
                            combined.truncated |= series.truncated;
                        },
                        Entry::Vacant(entry) => {
                            entry.insert(series);
                        },
                    }
                }
                Ok(history)
            }),
    )
    .await
    .map_err(|_| unavailable("Historical data query timed out"))??;
    Ok(history)
}

pub(crate) fn history_keys<'a>(
    points: impl IntoIterator<Item = &'a Measurement>,
) -> Vec<SeriesKey> {
    let mut seen = HashSet::new();
    points
        .into_iter()
        .filter_map(|p| seen.insert(&p.key).then_some(p.key.clone()))
        .collect()
}

fn bucket_panel(buckets: &Buckets, aggregation: &'static str) -> Panel {
    let mut panel = Panel {
        interval: buckets.interval,
        aggregation: Some(aggregation),
        truncated: buckets.coarsened,
        ..Panel::default()
    };
    if buckets.coarsened {
        panel
            .notes
            .push("Display buckets widened to cover the full range within 5000 points".into());
    }
    panel
}

async fn energy_panel(
    client: &reqwest::Client,
    chart: StatisticsChart,
    range: Range,
    planned: Range,
    previous: Option<Range>,
    query: &StatisticsQuery,
    inventory: &Inventory,
) -> Result<Panel, AppError> {
    let meters = LoadMeters::new(inventory);
    let mut sources = overview_energy::sources(inventory, &meters);
    if chart == StatisticsChart::DieselLoadBand {
        sources.retain(|s| s.metric == Metric::Diesel);
    } else if chart == StatisticsChart::SourceShare {
        sources.retain(|s| matches!(s.metric, Metric::Pv | Metric::Diesel));
    }
    let buckets = Buckets::new(range, planned, query.granularity);
    let prior = previous.map(|prev| (prev, Buckets::new(prev, prev, query.granularity)));
    let history = overview_energy::fetch(client, &sources, &buckets.items, range);
    let previous_history = async {
        match &prior {
            Some((prev, buckets)) => {
                overview_energy::fetch(client, &sources, &buckets.items, *prev)
                    .await
                    .map(|history| {
                        Some(overview_energy::totals(
                            &sources,
                            &history,
                            &buckets.items,
                            meters.incomplete,
                        ))
                    })
            },
            None => Ok(None),
        }
    };
    let (history, previous) = tokio::join!(history, previous_history);
    let history = history?;
    let (meta, notes) = overview_energy::diagnostics(&sources, &history);
    let mut panel = bucket_panel(&buckets, "counter");
    panel.sources = meta;
    panel.notes.extend(notes);
    if matches!(
        chart,
        StatisticsChart::EnergyFlow | StatisticsChart::Indicators
    ) {
        panel.notes.extend(meters.notes);
    }
    let data = overview_energy::totals(&sources, &history, &buckets.items, meters.incomplete);
    match chart {
        StatisticsChart::EnergyFlow => energy_flow(&mut panel, data, &sources),
        StatisticsChart::SourceShare => source_share(&mut panel, &sources, &data),
        StatisticsChart::DieselLoadBand => {
            diesel_panel(
                client,
                &mut panel,
                inventory,
                &sources,
                &history,
                &buckets.items,
                query.sample_age(),
            )
            .await?;
        },
        StatisticsChart::Indicators => {
            let previous = previous.unwrap_or_else(|_| {
                panel
                    .notes
                    .push("Previous period history unavailable".into());
                None
            });
            let items = indicators(&data, previous);
            panel.empty = items.iter().all(|item| item.recorded_value.is_none());
            panel.details = Some(StatisticsDetails::Indicators { items });
        },
        _ => unreachable!("Not an energy chart"),
    }
    Ok(panel)
}

pub(crate) fn chart_diagnostics(
    sources: Vec<ChartSourceMeta>,
    comparison_range: Option<SourceRange>,
) -> ChartDiagnostics {
    let sample_range = sources
        .iter()
        .filter_map(|source| source.sample_range.clone())
        .reduce(|a, b| SourceRange {
            start: a.start.min(b.start),
            end: a.end.max(b.end),
        });
    ChartDiagnostics {
        comparison_range,
        sample_range,
        sources,
    }
}

pub(crate) fn source_meta(
    series: &'static str,
    instance_id: u32,
    boundary: &'static str,
    point: Option<&Measurement>,
    history: &History,
    expected_buckets: usize,
    valid: impl Fn(&crate::routes_charts::HistoryPoint) -> bool,
) -> ChartSourceMeta {
    let mut covered_buckets = 0;
    let sample_range = point.and_then(|p| history.get(&p.key)).and_then(|samples| {
        let mut first = None::<DateTime<Utc>>;
        let mut last = None::<DateTime<Utc>>;
        for sample in &samples.data {
            covered_buckets += usize::from(valid(sample));
            if let Some(time) = sample.first_sample_at.or(sample.observed_at) {
                first = Some(first.map_or(time, |value| value.min(time)));
            }
            if let Some(time) = sample.observed_at {
                last = Some(last.map_or(time, |value| value.max(time)));
            }
        }
        first
            .zip(last)
            .map(|(start, end)| SourceRange { start, end })
    });
    ChartSourceMeta {
        series,
        instance_id,
        boundary,
        point_id: point.map(|p| p.key.point_id.clone()),
        point_name: point.map(|p| p.name.clone()),
        sample_range,
        covered_buckets,
        expected_buckets,
        covered_hours: None,
    }
}

fn profile_meta(
    series: &'static str,
    instance_id: u32,
    boundary: &'static str,
    point: Option<&Measurement>,
    values: &[HistoryProfile],
    buckets: &[HistoryBucket],
) -> ChartSourceMeta {
    ChartSourceMeta {
        series,
        instance_id,
        boundary,
        point_id: point.map(|p| p.key.point_id.clone()),
        point_name: point.map(|p| p.name.clone()),
        sample_range: values
            .iter()
            .filter_map(|p| p.first_seen)
            .min()
            .zip(values.iter().filter_map(|p| p.last_seen).max())
            .map(|(start, end)| SourceRange { start, end }),
        covered_buckets: values
            .iter()
            .zip(buckets)
            .filter(|(p, b)| fully_covered(p, b))
            .count(),
        expected_buckets: buckets.len(),
        covered_hours: point
            .map(|_| values.iter().map(|p| p.covered_seconds).sum::<f64>() / 3600.0),
    }
}

async fn power_panel(
    client: &reqwest::Client,
    range: Range,
    planned: Range,
    query: &StatisticsQuery,
    inventory: &Inventory,
) -> Result<Panel, AppError> {
    let meters = LoadMeters::new(inventory);
    let buckets = Buckets::new(range, planned, query.granularity);
    let mut panel = bucket_panel(&buckets, "time_weighted_mean");
    panel.notes.extend(meters.notes.clone());
    let selected: Vec<_> = inventory
        .devices
        .iter()
        .filter_map(|device| {
            let channel = power_channel(device, inventory)?;
            if channel == 2 && !meters.selects(inventory, device.id) {
                return None;
            }
            let point = if channel == 2 {
                Measurement::find(device, &["AC Power"], "kW")
            } else {
                power_point(device, channel)
            };
            Some((channel, device.id, point))
        })
        .collect();

    let mut groups = Vec::new();
    let group_indices = std::array::from_fn::<_, 4, _>(|channel| {
        if channel == 2 && meters.incomplete {
            return None;
        }
        let points: Option<Vec<_>> = selected
            .iter()
            .filter(|(ch, ..)| *ch == channel)
            .map(|(_, _, point)| Some(point.as_ref()?.profile_point(1.0, false)))
            .collect();
        let points = points.filter(|p| !p.is_empty())?;
        let index = groups.len();
        groups.push(ProfileGroup {
            kind: ProfileKind::Power,
            points,
        });
        Some(index)
    });
    let source_indices: Vec<_> = selected
        .iter()
        .map(|(_, _, point)| {
            let point = point.as_ref()?;
            let index = groups.len();
            groups.push(ProfileGroup {
                kind: ProfileKind::Power,
                points: vec![point.profile_point(1.0, false)],
            });
            Some(index)
        })
        .collect();
    let history = profiles(client, &groups, &buckets.items, query.sample_age()).await?;
    for ((channel, id, point), index) in selected.iter().zip(source_indices) {
        let (name, _, boundary) = POWER_CHANNELS[*channel];
        if point.is_none() {
            panel
                .notes
                .push(format!("No {name} power measurement for instance {id}"));
        }
        panel.sources.push(profile_meta(
            name,
            *id,
            boundary,
            point.as_ref(),
            index.map_or(&[], |index| history[index].as_slice()),
            &buckets.items,
        ));
    }
    let times = buckets.times();
    let series = POWER_CHANNELS
        .into_iter()
        .zip(group_indices)
        .map(|((name, color, _), group)| {
            let values: Vec<_> = buckets
                .items
                .iter()
                .enumerate()
                .map(|(i, bucket)| {
                    let profile = &history[group?][i];
                    fully_covered(profile, bucket).then(|| {
                        (profile.positive_hours - profile.negative_hours) * 3600.0
                            / profile.covered_seconds
                    })
                })
                .collect();
            panel.empty &= values.iter().all(Option::is_none);
            json!({"name": name, "type": "line", "showSymbol": false, "colorToken": color,
               "connectNulls": false, "data": time_data(&times, &values)})
        })
        .collect();
    panel.option = cartesian(
        json!({"type": "time"}),
        json!([{"type": "value", "name": "kW"}]),
        series,
    );
    Ok(panel)
}

fn cartesian(x: Value, y: Value, series: Vec<Value>) -> Value {
    json!({
        "grid": {"left": 60, "right": 50, "top": 56, "bottom": 34},
        "tooltip": {"trigger": "axis"}, "legend": {"show": true},
        "xAxis": x, "yAxis": y, "series": series
    })
}

fn energy_flow(panel: &mut Panel, data: EnergyData, sources: &[OverviewSource]) {
    let series = METRICS.into_iter().zip(data.values).map(|(metric, values)| {
        panel.empty &= values.iter().all(Option::is_none);
        let name = if metric == Metric::Pv && overview_energy::comparable(sources, metric) {
            match sources.iter().find(|s| s.metric == Metric::Pv).map(|s| s.boundary) {
                Some("PV DC input") => "PV DC",
                Some(_) => "PV AC",
                None => metric.name(),
            }
        } else {
            metric.name()
        };
        json!({"name": name, "series_id": metric.key(), "type": "line", "showSymbol": false,
               "colorToken": metric.color(), "connectNulls": false, "data": time_data(&data.times, &values)})
    }).collect();
    panel.option = cartesian(
        json!({"type": "time"}),
        json!([{"type": "value", "name": "kWh"}]),
        series,
    );
}

fn time_data(times: &[DateTime<Utc>], values: &[Option<f64>]) -> Value {
    json!(
        times
            .iter()
            .map(|time| time.timestamp_millis())
            .zip(values)
            .collect::<Vec<_>>()
    )
}

fn pie(data: Vec<Value>, center: Option<String>) -> Value {
    let mut option = json!({
        "tooltip": {"trigger": "item"},
        "legend": {"show": true, "bottom": 0},
        "series": [{"type": "pie", "radius": ["48%", "70%"], "data": data}]
    });
    if let Some(text) = center {
        option["title"] = json!({"text": text, "left": "center", "top": "middle"});
    }
    option
}

fn source_share(panel: &mut Panel, sources: &[OverviewSource], data: &EnergyData) {
    let [pv, diesel, ..] = data.totals();
    let pv_configured = sources.iter().any(|s| s.metric == Metric::Pv);
    let dg_configured = sources.iter().any(|s| s.metric == Metric::Diesel);
    let pv_input = if pv_configured { pv } else { Some(0.0) };
    let diesel = if dg_configured { diesel } else { Some(0.0) };
    let share = |pv: Option<f64>| {
        pv.zip(diesel).and_then(|(pv, diesel)| {
            let total = pv + diesel;
            (total.is_finite() && total > 0.0).then_some(100.0 * (pv / total))
        })
    };
    let pv_generation_share = share(pv_input);
    let pv_boundary = sources
        .iter()
        .find(|s| s.metric == Metric::Pv)
        .map(|s| s.boundary)
        .filter(|_| overview_energy::comparable(sources, Metric::Pv));
    let diesel_boundary = dg_configured.then_some("Generator AC output");
    panel.details = Some(StatisticsDetails::GenerationMix {
        self_sufficiency: share(pv),
        pv_generation_share,
        diesel_generation_share: pv_generation_share.map(|pv| 100.0 - pv),
        pv_boundary,
        diesel_boundary,
        pv_kwh: pv,
        diesel_kwh: if dg_configured { diesel } else { None },
        pv_recorded_kwh: data.recorded_total(Metric::Pv),
        diesel_recorded_kwh: data.recorded_total(Metric::Diesel),
        solar_self_sufficiency: None,
    });
    panel.empty = pv.is_none() && (!dg_configured || diesel.is_none());
    if pv_boundary == Some("PV DC input") {
        panel.notes.push("Generation mix compares PV DC input and generator AC output at their measured boundaries".into());
    }
    if pv_generation_share.is_none() {
        // Known kWh remain in the response. A standalone known slice must
        // not render as 100% while another installed source is missing.
        panel.option = pie(Vec::new(), None);
        panel.option["known_energy"] =
            json!({"pv": pv, "diesel": if dg_configured { diesel } else { None }});
    } else {
        panel.option = pie(
            vec![
                json!({"name": "PV", "value": pv_input, "colorToken": "chart.pv"}),
                json!({"name": "DG", "value": diesel, "colorToken": "chart.dg"}),
            ],
            pv_generation_share.map(|share| format!("{share:.1}%")),
        );
    }
}

#[derive(Serialize)]
pub(crate) struct DieselMetrics {
    runtime_hours: Option<f64>,
    runtime_share: Option<f64>,
    average_load_rate: Option<f64>,
    low_load_share: Option<f64>,
    estimated_fuel_liters: Option<f64>,
    observed_device_hours: f64,
    expected_device_hours: f64,
    rated_runtime_hours: f64,
}

async fn diesel_panel(
    client: &reqwest::Client,
    panel: &mut Panel,
    inventory: &Inventory,
    sources: &[OverviewSource],
    energy: &[Vec<common::statistics_history::HistoryEnergy>],
    buckets: &[HistoryBucket],
    sample_age: u32,
) -> Result<(), AppError> {
    let mut groups = Vec::new();
    let mut state_points = Vec::new();
    for source in sources {
        let device = inventory
            .devices
            .iter()
            .find(|d| d.id == source.id)
            .ok_or_else(|| {
                AppError::internal_error(format!("Generator {} missing from inventory", source.id))
            })?;
        let state = Measurement::state(device, "Start Stop Status");
        let power = power_point(device, 1);
        if state.is_none() {
            panel.notes.push(format!(
                "Start Stop Status missing for generator {}",
                source.id
            ));
        }
        if power.is_none() {
            panel
                .notes
                .push(format!("AC Power missing for generator {}", source.id));
        }
        if source.rated_power.is_none() {
            panel
                .notes
                .push(format!("Max Power missing for generator {}", source.id));
        }
        if source.fuel_rate.is_none() {
            panel.notes.push(format!(
                "Fuel Consumption Rate missing for generator {}",
                source.id
            ));
        }
        if let Some(state) = state {
            let points = std::iter::once(state.profile_point(1.0, true))
                .chain(
                    power
                        .zip(source.rated_power)
                        .map(|(power, rating)| power.profile_point(100.0 / rating, false)),
                )
                .collect();
            groups.push(ProfileGroup {
                kind: ProfileKind::DieselState,
                points,
            });
            state_points.push((source.id, state));
        }
    }
    let history = profiles(client, &groups, buckets, sample_age).await?;
    let mut bands = [0.0; 5];
    let mut observed = 0.0;
    let mut running = 0.0;
    let mut rated = 0.0;
    let mut weighted = 0.0;
    for ((id, state), records) in state_points.iter().zip(&history) {
        let mut meta = profile_meta(
            "diesel_state",
            *id,
            "Generator state",
            Some(state),
            records,
            buckets,
        );
        meta.covered_buckets = records
            .iter()
            .zip(buckets)
            .filter(|(r, b)| r.state_seconds + 1e-6 >= seconds(b))
            .count();
        meta.covered_hours = Some(records.iter().map(|r| r.state_seconds).sum::<f64>() / 3600.0);
        panel.sources.push(meta);
        if records.iter().any(|r| r.conflicting_seconds > 0.0) {
            panel.notes.push(format!(
                "Generator {id} has negative power or nonzero output while stopped"
            ));
        }
        for r in records {
            observed += r.state_seconds / 3600.0;
            running += r.running_seconds / 3600.0;
            rated += r.covered_seconds / 3600.0;
            weighted += r.positive_hours;
            for (band, seconds) in bands.iter_mut().zip(&r.bands_seconds) {
                *band += seconds / 3600.0;
            }
        }
    }
    let expected = buckets.iter().map(seconds).sum::<f64>() / 3600.0 * sources.len() as f64;
    if observed + 1e-7 < expected {
        panel
            .notes
            .push("Some generator hours have no valid engine-state sample".into());
    }
    if rated + 1e-7 < running {
        panel
            .notes
            .push("Some running hours have no valid AC Power or Max Power".into());
    }
    let fuel = complete_sum(sources.iter().zip(energy).map(|(source, blocks)| {
        Some(source.fuel_rate? * complete_sum(blocks.iter().map(|b| b.value))?)
    }));
    panel.details = Some(StatisticsDetails::Diesel {
        metrics: DieselMetrics {
            runtime_hours: (observed > 0.0 && (running > 0.0 || observed + 1e-7 >= expected))
                .then_some(running),
            runtime_share: (expected > 0.0 && observed + 1e-7 >= expected)
                .then(|| running / expected * 100.0),
            average_load_rate: (rated > 0.0).then(|| weighted / rated),
            low_load_share: (rated > 0.0).then(|| bands[0] / rated * 100.0),
            estimated_fuel_liters: fuel,
            observed_device_hours: observed,
            expected_device_hours: expected,
            rated_runtime_hours: rated,
        },
    });
    panel.aggregation = Some("state_duration");
    panel.interval = None;
    panel.empty =
        rated == 0.0 && !(expected > 0.0 && observed + 1e-7 >= expected && running == 0.0);
    panel.option = cartesian(
        json!({"type": "category", "data": ["<30%", "30–50%", "50–70%", "70–90%", "≥90%"]}),
        json!([{"type": "value", "name": "h"}]),
        vec![
            json!({"name": "Running hours", "type": "bar", "colorToken": "chart.dg", "data": bands}),
        ],
    );
    Ok(())
}

#[derive(Deserialize)]
struct AlarmOverview {
    levels: [i64; 3],
    other: i64,
    unassigned: i64,
    devices: Vec<AlarmDevice>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct AlarmDevice {
    instance_id: i64,
    name: String,
    total: i64,
    critical: i64,
    is_deleted: Option<bool>,
    device_version: Option<String>,
}

async fn alarm_panel(
    client: &reqwest::Client,
    chart: StatisticsChart,
    range: Range,
) -> Result<Panel, AppError> {
    let mut panel = Panel::default();
    let start = range.start.timestamp() + i64::from(range.start.timestamp_subsec_nanos() > 0);
    let end = range.end.timestamp() + i64::from(range.end.timestamp_subsec_nanos() > 0);
    let result = if end > start {
        let base = std::env::var("ALARMSRV_URL").unwrap_or_else(|_| "http://localhost:6007".into());
        let response = async {
            client
                .get(format!(
                    "{}/alarmApi/alert-statistics/overview",
                    base.trim_end_matches('/')
                ))
                .query(&[("start_time", start), ("end_time", end)])
                .send()
                .await?
                .error_for_status()?
                .json::<SuccessResponse<AlarmOverview>>()
                .await
        }
        .await
        .map_err(|error| {
            tracing::warn!(%error, "Unable to load statistics alarms");
            unavailable("Alarm statistics unavailable")
        })?;
        if !response.success {
            return Err(unavailable("Alarm statistics unavailable"));
        }
        response.data
    } else {
        AlarmOverview {
            levels: [0; 3],
            other: 0,
            unassigned: 0,
            devices: Vec::new(),
        }
    };
    let total: i64 = result.levels.iter().sum::<i64>() + result.other;
    if chart == StatisticsChart::DeviceAlarmRank {
        if result.unassigned > 0 {
            panel.notes.push(format!(
                "{} alarm episodes are not linked to a device",
                result.unassigned
            ));
        }
        panel.empty = result.devices.is_empty();
        panel.details = Some(StatisticsDetails::DeviceRank {
            rows: result.devices,
            total,
            unassigned: result.unassigned,
        });
    } else {
        if result.other > 0 {
            panel.notes.push(format!(
                "{} alarm episodes have an unknown severity",
                result.other
            ));
        }
        panel.details = Some(StatisticsDetails::AlarmSeverity {
            total,
            unassigned: result.unassigned,
            other: result.other,
        });
        panel.empty = total == 0;
        let entries = [
            ("Critical", "color.critical"),
            ("Warning", "status.warning"),
            ("Info", "color.primary"),
        ];
        let mut slices: Vec<_> = entries
            .into_iter()
            .zip(result.levels)
            .map(
                |((name, token), value)| json!({"name": name, "value": value, "colorToken": token}),
            )
            .collect();
        if result.other > 0 {
            slices.push(
                json!({"name": "Unknown", "value": result.other, "colorToken": "color.neutral"}),
            );
        }
        panel.option = pie(slices, Some(total.to_string()));
    }
    Ok(panel)
}
