use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use common::{AppError, SuccessResponse};
use futures::{StreamExt, TryStreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::homepage_devices::{DeviceKind, Inventory, product_kind};
use crate::routes_charts::{
    BatchRequest, ChartMeta, ChartResult, SeriesKey, invalid_query, load_history, unavailable,
};
use crate::state::AppState;
use crate::statistics_energy::{
    EnergyData, EnergySource, History, Indicator, METRICS, Measurement, Metric, complete_sum,
    counter_value, energy_sources, indicators, source_notes, ticks,
};
pub(crate) use crate::statistics_range::StatisticsQuery;
use crate::statistics_range::{Granularity, Range};

const HOUR: i64 = 3_600;
const MAX_POINTS: i64 = 5_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatisticsChart {
    EnergyFlow,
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
    Indicators { items: Vec<Indicator> },
    DeviceRank { rows: Vec<AlarmDevice> },
    GenerationMix { self_sufficiency: Option<f64> },
}

struct Panel {
    option: Value,
    details: Option<StatisticsDetails>,
    empty: bool,
    truncated: bool,
    notes: Vec<String>,
    interval: Option<i64>,
    aggregation: Option<&'static str>,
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
                storage_panel(client, chart, range, query.granularity, &inventory).await?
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
            interval_seconds: panel.interval,
            aggregation: panel.aggregation,
            series: Vec::new(),
            time_zone: Some(range.zone.name().to_owned()),
        },
    })
}

async fn fetch_history(
    client: &reqwest::Client,
    keys: &[SeriesKey],
    range: Range,
    interval: Option<i64>,
    counter: bool,
) -> Result<History, AppError> {
    if keys.is_empty() || range.start >= range.end {
        return Ok(History::new());
    }
    let parts = interval.map_or_else(|| vec![range], |seconds| range.parts(seconds));
    let requests: Vec<_> = parts
        .into_iter()
        .flat_map(|part| {
            // Include the finishing boundary for counters. Instantaneous buckets are half-open.
            let end_time = if counter && interval.is_some() {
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
                aggregation: (counter && interval.is_some()).then_some("counter"),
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

fn history_keys<'a>(points: impl IntoIterator<Item = &'a Measurement>) -> Vec<SeriesKey> {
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
    let (interval, daily, coarsened) = if chart == StatisticsChart::EnergyFlow {
        display_interval(granularity, range)
    } else {
        (Some(HOUR), false, false)
    };
    let keys = history_keys(sources.iter().filter_map(|source| source.point.as_ref()));
    let current = fetch_history(client, &keys, range, interval, true);
    let previous_history = async {
        match previous.filter(|_| chart == StatisticsChart::Indicators) {
            Some(prev) => fetch_history(client, &keys, prev, Some(HOUR), true)
                .await
                .map(|history| Some(EnergyData::new(&sources, &history, prev, Some(HOUR)))),
            None => Ok(None),
        }
    };
    let (history, previous) = tokio::join!(current, previous_history);
    let history = history?;
    let mut panel = Panel {
        notes: source_notes(&sources),
        interval: if daily { None } else { interval },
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
            energy_flow(&mut panel, data, range, daily, interval.is_none())
        },
        StatisticsChart::SourceShare => source_share(&mut panel, &sources, &data),
        StatisticsChart::Indicators => {
            let previous = previous.unwrap_or_else(|_| {
                panel
                    .notes
                    .push("Previous period history unavailable".to_owned());
                None
            });
            panel.empty = data.totals().iter().all(Option::is_none);
            panel.details = Some(StatisticsDetails::Indicators {
                items: indicators(&data, previous),
            });
        },
        _ => unreachable!("Not an energy chart"),
    }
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

fn energy_flow(panel: &mut Panel, data: EnergyData, range: Range, daily: bool, raw: bool) {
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
            json!({
                "name": metric.name(), "type": "line", "showSymbol": false,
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
    panel.details = Some(StatisticsDetails::GenerationMix {
        self_sufficiency: share,
    });
    panel.empty = pv.is_none() && (!dg_configured || diesel.is_none());
    panel.option = pie(
        vec![
            json!({"name": "PV", "value": pv, "colorToken": "chart.pv"}),
            json!({"name": "DG", "value": diesel, "colorToken": "chart.dg"}),
        ],
        share.map(|share| format!("{share:.1}%")),
    );
}

fn diesel_panel(panel: &mut Panel, sources: &[EnergySource], history: &History, range: Range) {
    let mut values = [0.0; 5];
    let mut has_data = false;
    for source in sources {
        let Some(power) = source.max_power else {
            panel
                .notes
                .push(format!("Max Power missing for generator {}", source.id));
            return;
        };
        let Some(point) = &source.point else { continue };
        let Some(series) = history.get(&point.key) else {
            continue;
        };
        for sample in &series.data {
            let Some(energy) = counter_value(point, sample, range, HOUR) else {
                continue;
            };
            has_data = true;
            if energy > 0.0 {
                let hours = bucket_hours(range, sample.time, HOUR);
                if hours > 0.0 {
                    let rate = energy / hours / power * 100.0;
                    let index = [30.0, 50.0, 70.0, 90.0]
                        .iter()
                        .position(|limit| rate < *limit)
                        .unwrap_or(4);
                    values[index] += hours;
                }
            }
        }
    }
    panel.empty = !has_data;
    panel.option = cartesian(
        json!({"type": "category", "data": ["<30%", "30–50%", "50–70%", "70–90%", "≥90%"]}),
        json!([{"type": "value", "name": "h"}]),
        vec![
            json!({"name": "Running hours", "type": "bar", "colorToken": "chart.dg", "data": values}),
        ],
    );
}

fn bucket_hours(range: Range, start: DateTime<Utc>, step: i64) -> f64 {
    (range.bucket_end(start, step) - start).num_milliseconds() as f64 / 3_600_000.0
}

struct Storage {
    name: String,
    charge: Option<Measurement>,
    discharge: Option<Measurement>,
    signed_power: Option<Measurement>,
    soc: Option<Measurement>,
}

fn storage_sources(inventory: &Inventory) -> Result<Vec<Storage>, u32> {
    let has_battery = inventory
        .devices
        .iter()
        .any(|device| product_kind(&device.product_name) == DeviceKind::Battery);
    inventory
        .devices
        .iter()
        .filter(|device| {
            let kind = product_kind(&device.product_name);
            kind == DeviceKind::Battery || kind == DeviceKind::Hybrid && !has_battery
        })
        .map(|device| {
            let points = device.points.as_ref().ok_or(device.id)?;
            let charge = Measurement::find(device, &["Charge Power"], "kW");
            let discharge = Measurement::find(device, &["Discharge Power"], "kW");
            let signed_power = if charge.is_none() || discharge.is_none() {
                Measurement::find(device, &["Battery Power"], "kW")
            } else {
                None
            };
            let soc = Measurement::find(device, &["SOC", "Battery SOC"], "%");
            Ok(Storage {
                name: points.instance_name.clone(),
                charge,
                discharge,
                signed_power,
                soc,
            })
        })
        .collect()
}

async fn storage_panel(
    client: &reqwest::Client,
    chart: StatisticsChart,
    range: Range,
    granularity: Option<Granularity>,
    inventory: &Inventory,
) -> Result<Panel, AppError> {
    let storage = storage_sources(inventory)
        .map_err(|id| unavailable(format!("Point definitions unavailable for instance {id}")))?;
    let profile = chart == StatisticsChart::SocProfile;
    let (interval, daily, coarsened) = if profile {
        (Some(HOUR), false, false)
    } else {
        display_interval(granularity, range)
    };
    let keys = history_keys(storage.iter().flat_map(|s| {
        [
            s.soc.as_ref(),
            (!profile).then_some(s.charge.as_ref()).flatten(),
            (!profile).then_some(s.discharge.as_ref()).flatten(),
            (!profile).then_some(s.signed_power.as_ref()).flatten(),
        ]
        .into_iter()
        .flatten()
    }));
    let history = fetch_history(client, &keys, range, interval, false).await?;
    let mut panel = Panel {
        truncated: coarsened || history.values().any(|series| series.truncated),
        interval: if daily { None } else { interval },
        aggregation: Some(if interval.is_some() { "last" } else { "raw" }),
        ..Panel::default()
    };
    note_coarsening(&mut panel, coarsened);
    if profile {
        let series = storage.iter().filter_map(|s| {
            let point = s.soc.as_ref()?;
            let history = history.get(&point.key)?;
            let mut bands = [0.0; 3];
            for sample in &history.data {
                let Some(soc) = sample.value.filter(|soc| (0.0..=100.0).contains(soc)) else { continue };
                let index = if soc < 20.0 { 0 } else if soc > 80.0 { 2 } else { 1 };
                bands[index] += bucket_hours(range, sample.time, HOUR);
                panel.empty = false;
            }
            Some(json!({"name": s.name, "type": "bar", "colorToken": "chart.ess", "data": bands}))
        }).collect();
        panel.option = cartesian(
            json!({"type": "category", "data": ["<20%", "20–80%", ">80%"]}),
            json!([{"type": "value", "name": "h"}]),
            series,
        );
        return Ok(panel);
    }
    let times: Vec<_> = interval
        .map(|step| ticks(range, step).collect())
        .unwrap_or_default();
    let groups = daily.then(|| date_groups(&times, range));
    let x = match &groups {
        Some(days) => {
            json!({"type": "category", "data": days.keys().map(ToString::to_string).collect::<Vec<_>>()})
        },
        None if interval.is_some() => {
            json!({"type": "category", "data": time_labels(&times, range)})
        },
        None => json!({"type": "time"}),
    };
    let mut series = Vec::new();
    for device in &storage {
        let specs = [
            (
                "Charge",
                "bar",
                0,
                "color.primary",
                device.charge.as_ref(),
                1.0,
            ),
            (
                "Discharge",
                "bar",
                0,
                "chart.ess",
                device.discharge.as_ref(),
                -1.0,
            ),
            ("SOC", "line", 1, "chart.pv", device.soc.as_ref(), 0.0),
        ];
        for (name, kind, y_axis, color, point, sign) in specs {
            let fallback = sign != 0.0 && point.is_none();
            let point = if fallback {
                device.signed_power.as_ref()
            } else {
                point
            };
            let Some(point) = point else { continue };
            let Some(samples) = history.get(&point.key) else {
                continue;
            };
            let values: Vec<_> = samples
                .data
                .iter()
                .map(|s| {
                    let value = point.value(s.value?)?;
                    if fallback {
                        Some((sign * value).max(0.0))
                    } else if y_axis == 1 {
                        (0.0..=100.0).contains(&value).then_some(value)
                    } else {
                        Some(value.abs())
                    }
                })
                .collect();
            let data = match &groups {
                Some(days) => {
                    let values: Vec<_> = days
                        .values()
                        .map(|indices| {
                            indices
                                .iter()
                                .rev()
                                .find_map(|&i| values.get(i).copied().flatten())
                        })
                        .collect();
                    panel.empty &= values.iter().all(Option::is_none);
                    json!(values)
                },
                None => {
                    panel.empty &= values.iter().all(Option::is_none);
                    if interval.is_some() {
                        json!(values)
                    } else {
                        time_data(
                            &samples.data.iter().map(|s| s.time).collect::<Vec<_>>(),
                            &values,
                        )
                    }
                },
            };
            let name = if storage.len() == 1 {
                name.to_owned()
            } else {
                format!("{name} · {}", device.name)
            };
            series.push(json!({
                "name": name, "type": kind, "showSymbol": false, "colorToken": color, "yAxisIndex": y_axis,
                "data": data
            }));
        }
    }
    panel.option = cartesian(
        x,
        json!([
            {"type": "value", "name": "kW"}, {"type": "value", "name": "%", "min": 0, "max": 100}
        ]),
        series,
    );
    Ok(panel)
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
        });
    } else {
        if result.other > 0 {
            panel.notes.push(format!(
                "{} alarm episodes have an unknown severity",
                result.other
            ));
        }
        let total = result.levels.iter().sum::<i64>();
        panel.empty = total == 0;
        let entries = [
            ("Critical", "color.critical"),
            ("Warning", "status.warning"),
            ("Info", "color.primary"),
        ];
        panel.option = pie(entries.into_iter().zip(result.levels).map(|((name, token), value)| {
            json!({"name": name, "value": value, "colorToken": token})
        }).collect(), Some(total.to_string()));
    }
    Ok(panel)
}
