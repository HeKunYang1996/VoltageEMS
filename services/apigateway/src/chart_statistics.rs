use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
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
    EnergyData, EnergySource, History, Indicator, METRICS, Measurement, Metric, POWER_CHANNELS,
    complete_sum, counter_value, energy_sources, indicators, power_channel, power_point,
    source_notes, ticks,
};
pub(crate) use crate::statistics_range::StatisticsQuery;
use crate::statistics_range::{Granularity, Range, StorageView};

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
            Self::PowerFlow => (
                Some("kW"),
                "Last power sample in each bucket by metering boundary",
            ),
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
                "Running device-hours by hourly energy divided by rated power",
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
    let (range, previous) = query.ranges(&key, now).map_err(invalid_query)?;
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
                storage::storage_panel(client, chart, range, &query, &inventory).await?
            },
            StatisticsChart::PowerFlow => {
                power_panel(client, range, query.granularity, &inventory).await?
            },
            _ => {
                energy_panel(
                    client,
                    chart,
                    range,
                    previous,
                    query.granularity,
                    &inventory,
                )
                .await?
            },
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

async fn fetch_daily_history(
    client: &reqwest::Client,
    keys: &[SeriesKey],
    range: Range,
    aggregation: Option<&'static str>,
) -> Result<History, AppError> {
    let mut parts: Vec<(Range, Option<i64>)> = Vec::new();
    for day in range.days() {
        let millis = (day.end - day.start).num_milliseconds();
        let seconds = (millis + 999) / 1000;
        if let Some((part, Some(step))) = parts.last_mut()
            && *step == seconds
            && (part.end - part.start).num_milliseconds() % (*step * 1_000) == 0
        {
            part.end = day.end;
        } else {
            parts.push((day, Some(seconds)));
        }
    }
    fetch_history_sections(client, keys, parts, aggregation).await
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

fn display_interval(granularity: Option<Granularity>, range: Range) -> (Option<i64>, bool, bool) {
    let (seconds, daily) = match granularity {
        Some(Granularity::Raw) => return (None, false, false),
        Some(Granularity::Minute5) => (300, false),
        Some(Granularity::Hour) => (HOUR, false),
        Some(Granularity::Day) => (HOUR, true),
        None => (HOUR, range.seconds() > 48 * HOUR),
    };
    let millis = (range.end - range.start).num_milliseconds().max(1);
    let divisor = seconds * 1_000 * MAX_POINTS;
    let mut scale = (millis - 1) / divisor + 1;
    while ticks(range, seconds * scale)
        .take(MAX_POINTS as usize + 1)
        .count()
        > MAX_POINTS as usize
    {
        scale += 1;
    }
    (Some(seconds * scale), daily, scale > 1)
}

fn note_coarsening(panel: &mut Panel, coarsened: bool) {
    if coarsened {
        panel.notes.push(
            "Interval increased to keep the full date range within the series limit".to_owned(),
        );
    }
}

async fn energy_panel(
    client: &reqwest::Client,
    chart: StatisticsChart,
    range: Range,
    previous: Option<Range>,
    granularity: Option<Granularity>,
    inventory: &Inventory,
) -> Result<Panel, AppError> {
    let mut sources = energy_sources(inventory);
    sources.retain(|source| match chart {
        StatisticsChart::DieselLoadBand => source.metric == Metric::Diesel,
        StatisticsChart::SourceShare => matches!(source.metric, Metric::Pv | Metric::Diesel),
        _ => true,
    });
    if let Some(source) = sources.iter().find(|source| !source.definitions_available) {
        return Err(unavailable(format!(
            "Point definitions unavailable for instance {}",
            source.id
        )));
    }
    let (interval, daily, coarsened) = if chart == StatisticsChart::DieselLoadBand {
        (Some(HOUR), false, false)
    } else {
        display_interval(granularity, range)
    };
    let mode = interval.map(|_| "counter");
    let keys = history_keys(sources.iter().filter_map(|source| source.point.as_ref()));
    let current = fetch_history(client, &keys, range, interval, mode);
    let previous_history = async {
        match previous.filter(|_| chart == StatisticsChart::Indicators) {
            Some(prev) => fetch_history(client, &keys, prev, interval, mode)
                .await
                .map(|history| Some(EnergyData::new(&sources, &history, prev, interval))),
            None => Ok(None),
        }
    };
    let (history, previous) = tokio::join!(current, previous_history);
    let history = history?;
    let mut panel = Panel {
        notes: source_notes(&sources),
        sources: sources
            .iter()
            .map(|s| {
                source_meta(
                    s.metric.key(),
                    s.id,
                    s.boundary,
                    s.point.as_ref(),
                    &history,
                    interval.map_or(0, |step| ticks(range, step).count()),
                    |sample| {
                        s.point.as_ref().is_some_and(|point| {
                            interval.map_or(sample.value.is_some(), |step| {
                                counter_value(point, sample, range, step).is_some()
                            })
                        })
                    },
                )
            })
            .collect(),
        interval: if daily && chart == StatisticsChart::EnergyFlow {
            None
        } else {
            interval
        },
        aggregation: Some(if interval.is_some() { "counter" } else { "raw" }),
        truncated: coarsened || history.values().any(|series| series.truncated),
        ..Panel::default()
    };
    note_coarsening(&mut panel, coarsened);
    if chart == StatisticsChart::DieselLoadBand {
        diesel_panel(&mut panel, &sources, &history, range);
        return Ok(panel);
    }
    let data = EnergyData::new(&sources, &history, range, interval);
    match chart {
        StatisticsChart::EnergyFlow => {
            energy_flow(&mut panel, data, &sources, range, daily, interval.is_none())
        },
        StatisticsChart::SourceShare => source_share(&mut panel, &sources, &data),
        StatisticsChart::Indicators => {
            let previous = previous.unwrap_or_else(|_| {
                panel
                    .notes
                    .push("Previous period history unavailable".to_owned());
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
    }
}

async fn power_panel(
    client: &reqwest::Client,
    range: Range,
    granularity: Option<Granularity>,
    inventory: &Inventory,
) -> Result<Panel, AppError> {
    let (interval, daily, coarsened) = display_interval(granularity, range);
    let step = if daily {
        86_400
    } else {
        interval.unwrap_or(300)
    };
    let selected: Vec<_> = inventory
        .devices
        .iter()
        .filter_map(|device| {
            let channel = power_channel(device, inventory)?;
            Some((channel, device.id, power_point(device, channel)))
        })
        .collect();
    let keys = history_keys(selected.iter().filter_map(|(_, _, point)| point.as_ref()));
    let (history, times): (_, Vec<_>) = if daily {
        (
            fetch_daily_history(client, &keys, range, None).await?,
            range.days().map(|day| day.start).collect(),
        )
    } else {
        (
            fetch_history(client, &keys, range, Some(step), None).await?,
            ticks(range, step).collect(),
        )
    };
    let mut panel = Panel {
        interval: (!daily).then_some(step),
        aggregation: Some("last"),
        truncated: coarsened,
        ..Panel::default()
    };
    note_coarsening(&mut panel, coarsened);
    let series = POWER_CHANNELS
        .into_iter()
        .enumerate()
        .map(|(channel, (name, color, boundary))| {
            let points: Vec<_> = selected
                .iter()
                .filter(|(source, ..)| *source == channel)
                .collect();
            let lookups: Vec<_> = points
                .iter()
                .map(|(_, instance, point)| {
                    panel.sources.push(source_meta(
                        name,
                        *instance,
                        boundary,
                        point.as_ref(),
                        &history,
                        times.len(),
                        |sample| sample.value.is_some(),
                    ));
                    if point.is_none() {
                        panel
                            .notes
                            .push(format!("No {name} measurement for instance {instance}"));
                    }
                    point.as_ref().and_then(|point| {
                        history.get(&point.key).map(|series| {
                            series
                                .data
                                .iter()
                                .map(|s| (s.time, s.value.and_then(|v| point.value(v))))
                                .collect::<BTreeMap<_, _>>()
                        })
                    })
                })
                .collect();
            let values: Vec<_> = times
                .iter()
                .map(|time| {
                    complete_sum(
                        lookups
                            .iter()
                            .map(|values| values.as_ref()?.get(time).copied().flatten()),
                    )
                })
                .collect();
            panel.empty &= values.iter().all(Option::is_none);
            json!({"name": name, "type": "line", "showSymbol": false, "colorToken": color,
               "connectNulls": false, "data": values})
        })
        .collect();
    let labels = if daily {
        times
            .iter()
            .map(|t| t.with_timezone(&range.zone).date_naive().to_string())
            .collect()
    } else {
        time_labels(&times, range)
    };
    panel.option = cartesian(
        json!({"type": "category", "data": labels}),
        json!([{"type": "value", "name": "kW"}]),
        series,
    );
    Ok(panel)
}

fn date_groups(times: &[DateTime<Utc>], range: Range) -> BTreeMap<chrono::NaiveDate, Vec<usize>> {
    let mut days = BTreeMap::<_, Vec<_>>::new();
    for (index, time) in times.iter().enumerate() {
        days.entry(time.with_timezone(&range.zone).date_naive())
            .or_default()
            .push(index);
    }
    days
}

fn time_labels(times: &[DateTime<Utc>], range: Range) -> Vec<String> {
    times
        .iter()
        .map(|ts| {
            ts.with_timezone(&range.zone)
                .format("%Y-%m-%d %H:%M %:z")
                .to_string()
        })
        .collect()
}

fn cartesian(x: Value, y: Value, series: Vec<Value>) -> Value {
    json!({
        "grid": {"left": 60, "right": 50, "top": 56, "bottom": 34},
        "tooltip": {"trigger": "axis"}, "legend": {"show": true},
        "xAxis": x, "yAxis": y, "series": series
    })
}

fn energy_flow(
    panel: &mut Panel,
    data: EnergyData,
    sources: &[EnergySource],
    range: Range,
    daily: bool,
    raw: bool,
) {
    let groups = daily.then(|| date_groups(&data.times, range));
    let x = match &groups {
        Some(days) => {
            json!({"type": "category", "data": days.keys().map(ToString::to_string).collect::<Vec<_>>()})
        },
        None if raw => json!({"type": "time"}),
        None => json!({"type": "category", "data": time_labels(&data.times, range)}),
    };
    let series = METRICS
        .into_iter()
        .zip(data.values)
        .map(|(metric, values)| {
            let values = match &groups {
                Some(days) => {
                    let totals: Vec<_> = days
                        .values()
                        .map(|indices| complete_sum(indices.iter().map(|&i| values[i])))
                        .collect();
                    panel.empty &= totals.iter().all(Option::is_none);
                    json!(totals)
                },
                None => {
                    panel.empty &= values.iter().all(Option::is_none);
                    if raw {
                        time_data(&data.times, &values)
                    } else {
                        json!(values)
                    }
                },
            };
            let pv_boundary = sources
                .iter()
                .find(|source| source.metric == Metric::Pv)
                .map(|source| source.boundary);
            let name = if metric == Metric::Pv
                && crate::statistics_energy::combine_sources(sources, metric)
            {
                if pv_boundary == Some("PV DC input") {
                    "PV DC"
                } else {
                    "PV AC"
                }
            } else {
                metric.name()
            };
            json!({
                "name": name, "series_id": metric.key(), "type": "line", "showSymbol": false,
                "colorToken": metric.color(), "data": values,
            })
        })
        .collect();
    panel.option = cartesian(x, json!([{"type": "value", "name": "kWh"}]), series);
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

fn source_share(panel: &mut Panel, sources: &[EnergySource], data: &EnergyData) {
    let [pv, diesel, ..] = data.totals();
    let dg_configured = sources.iter().any(|source| source.metric == Metric::Diesel);
    let diesel = if dg_configured { diesel } else { Some(0.0) };
    let share = pv.zip(diesel).and_then(|(pv, diesel)| {
        let total = pv + diesel;
        (total.is_finite() && total > 0.0).then_some(100.0 * (pv / total))
    });
    let comparable = sources
        .iter()
        .filter(|s| s.metric == Metric::Pv)
        .all(|s| s.boundary == "PV AC output");
    let pv_generation_share = comparable.then_some(share).flatten();
    if !comparable {
        panel.notes.push(
            "PV and diesel are not on a common AC boundary; PV generation share is unavailable"
                .to_owned(),
        );
    }
    panel.details = Some(StatisticsDetails::GenerationMix {
        self_sufficiency: share,
        pv_generation_share,
        solar_self_sufficiency: None,
    });
    panel.empty = pv.is_none() && (!dg_configured || diesel.is_none());
    panel.option = pie(
        vec![
            json!({"name": "PV", "value": pv, "colorToken": "chart.pv"}),
            json!({"name": "DG", "value": diesel, "colorToken": "chart.dg"}),
        ],
        pv_generation_share.map(|share| format!("{share:.1}%")),
    );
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
}

fn diesel_panel(panel: &mut Panel, sources: &[EnergySource], history: &History, range: Range) {
    let mut bands = [0.0; 5];
    let mut observed = 0.0;
    let mut runtime = 0.0;
    let mut rated_runtime = 0.0;
    let mut weighted_rate = 0.0;
    let expected =
        (range.end - range.start).num_milliseconds() as f64 / 3_600_000.0 * sources.len() as f64;
    let mut fuel = (!sources.is_empty()).then_some(0.0);
    let mut ratings_complete = true;
    for source in sources {
        if source.max_power.is_none() {
            panel
                .notes
                .push(format!("Max Power missing for generator {}", source.id));
            ratings_complete = false;
        }
        if source.fuel_rate.is_none() {
            panel.notes.push(format!(
                "Fuel Consumption Rate missing for generator {}",
                source.id
            ));
        }
        let total = source.point.as_ref().and_then(|point| {
            let samples = history.get(&point.key)?;
            complete_sum(
                samples
                    .data
                    .iter()
                    .map(|sample| {
                        let energy = counter_value(point, sample, range, HOUR);
                        if let Some(energy) = energy {
                            let hours = bucket_hours(range, sample.time, HOUR);
                            observed += hours;
                            if energy > 0.0 && hours > 0.0 {
                                runtime += hours;
                                if let Some(power) = source.max_power {
                                    let rate = energy / hours / power * 100.0;
                                    let index = [30.0, 50.0, 70.0, 90.0]
                                        .partition_point(|limit| rate >= *limit);
                                    rated_runtime += hours;
                                    weighted_rate += rate * hours;
                                    bands[index] += hours;
                                }
                            }
                        }
                        energy
                    })
                    .collect::<Vec<_>>(),
            )
        });
        fuel = fuel
            .zip(total)
            .zip(source.fuel_rate)
            .map(|((sum, kwh), rate)| sum + kwh * rate);
    }
    let coverage_complete = expected > 0.0 && (observed - expected).abs() < 1e-6;
    if observed < expected - 1e-6 {
        panel
            .notes
            .push("Some generator hours have no valid counter difference".to_owned());
    }
    panel.details = Some(StatisticsDetails::Diesel {
        metrics: DieselMetrics {
            runtime_hours: (observed > 0.0).then_some(runtime),
            runtime_share: coverage_complete.then(|| runtime * 100.0 / expected),
            average_load_rate: (ratings_complete && rated_runtime > 0.0)
                .then(|| weighted_rate / rated_runtime),
            low_load_share: (ratings_complete && rated_runtime > 0.0)
                .then(|| bands[0] * 100.0 / rated_runtime),
            estimated_fuel_liters: fuel.filter(|value| value.is_finite()),
            observed_device_hours: observed,
            expected_device_hours: expected,
        },
    });
    panel.empty = observed == 0.0 || !ratings_complete;
    panel.option = cartesian(
        json!({"type": "category", "data": ["<30%", "30–50%", "50–70%", "70–90%", "≥90%"]}),
        json!([{"type": "value", "name": "h"}]),
        vec![
            json!({"name": "Running hours", "type": "bar", "colorToken": "chart.dg", "data": bands}),
        ],
    );
}
fn bucket_hours(range: Range, start: DateTime<Utc>, step: i64) -> f64 {
    (range.bucket_end(start, step) - start).num_milliseconds() as f64 / 3_600_000.0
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
