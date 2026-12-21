use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use axum::http::StatusCode;
use chrono::{DateTime, TimeDelta, Utc};
use common::AppError;
use futures::{StreamExt, TryStreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use voltage_rtdb::KeySpaceConfig;

use crate::routes_charts::{
    BatchRequest, ChartMeta, ChartResult, HistoryPoint, HistorySeries, HistorySummary, SeriesKey,
    SourceRange, invalid_query, load_history, unavailable,
};
use crate::state::AppState;

const MAX_SERIES: usize = 100;
const BATCH_SERIES: usize = 20;
const MAX_POINTS: i64 = 5_000;
const COLORS: [&str; 4] = ["chart.pv", "chart.dg", "chart.ess", "chart.load"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HistoryChart {
    Comparison,
    Metric,
    Device,
}

impl HistoryChart {
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        match key {
            "history.comparison" => Some(Self::Comparison),
            "device.metric_history" => Some(Self::Metric),
            "device.device_history" => Some(Self::Device),
            _ => None,
        }
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct HistoryChartQuery {
    chart_key: Option<String>,
    period: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    start_time: DateTime<Utc>,
    #[schema(value_type = String, format = DateTime)]
    end_time: DateTime<Utc>,
    time_zone: Option<String>,
    granularity: Option<Granularity>,
    points: Option<Vec<ComparisonPoint>>,
    instance_id: Option<u32>,
    point_ids: Option<Vec<PointId>>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
enum Granularity {
    Raw,
    Minute5,
    Hour,
    Day,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct ComparisonPoint {
    instance_id: Option<u32>,
    key: Option<String>,
    point_id: PointId,
    label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(untagged)]
enum PointId {
    Number(u32),
    Text(String),
}

impl PointId {
    fn numeric(self) -> Result<u32, &'static str> {
        match self {
            Self::Number(id) => Ok(id),
            Self::Text(value) => value
                .parse()
                .map_err(|_| "point_id must be a numeric measurement ID"),
        }
    }
}

struct SelectedPoint {
    instance_id: u32,
    point_id: u32,
    label: Option<String>,
}

impl TryFrom<ComparisonPoint> for SelectedPoint {
    type Error = &'static str;

    fn try_from(point: ComparisonPoint) -> Result<Self, Self::Error> {
        let instance_id = match (point.instance_id, point.key) {
            (Some(id), None) if id > 0 => id,
            (None, Some(key)) => {
                let id = key.rsplit(':').nth(1).and_then(|id| id.parse::<u32>().ok());
                id.filter(|id| {
                    *id > 0
                        && KeySpaceConfig::production_cached().instance_measurement_key(*id) == key
                })
                .ok_or("key must identify an instance's measurement series")?
            },
            _ => {
                return Err("Provide one positive instance_id or a measurement key for each point");
            },
        };
        let label = point
            .label
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        if label
            .as_ref()
            .is_some_and(|value| value.chars().count() > 200)
        {
            return Err("Point labels must be at most 200 characters");
        }
        Ok(Self {
            instance_id,
            point_id: point.point_id.numeric()?,
            label,
        })
    }
}

struct ResolvedPoint {
    key: SeriesKey,
    instance_id: u32,
    point_id: u32,
    label: String,
    unit: String,
    factor: f64,
}

#[derive(Serialize)]
pub(crate) struct HistorySeriesMeta {
    instance_id: u32,
    point_id: u32,
    name: String,
    unit: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    peak_times: Vec<Option<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<HistorySummary>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

pub(crate) async fn history_chart(
    state: &AppState,
    chart: HistoryChart,
    key: String,
    query: HistoryChartQuery,
) -> Result<ChartResult, AppError> {
    if query
        .chart_key
        .as_ref()
        .is_some_and(|body_key| body_key != &key)
    {
        return Err(invalid_query("chart_key must match the URL"));
    }
    if query
        .period
        .as_deref()
        .is_some_and(|period| period != "custom")
    {
        return Err(invalid_query(
            "Use period=custom or omit period and send start_time/end_time",
        ));
    }
    let start = millis(query.start_time);
    let end = millis(query.end_time);
    let span = end - start;
    if span <= TimeDelta::zero() || span > TimeDelta::days(94) {
        return Err(invalid_query(
            "History requires a positive time range of at most 94 days",
        ));
    }

    let points = match (chart, query.points, query.instance_id, query.point_ids) {
        (HistoryChart::Comparison, Some(points), None, None) => points
            .into_iter()
            .map(SelectedPoint::try_from)
            .collect::<Result<Vec<_>, _>>()
            .map_err(invalid_query)?,
        (HistoryChart::Metric | HistoryChart::Device, None, Some(instance_id), Some(ids))
            if instance_id > 0 && !ids.is_empty() =>
        {
            ids.into_iter()
                .map(|id| {
                    Ok(SelectedPoint {
                        instance_id,
                        point_id: id.numeric()?,
                        label: None,
                    })
                })
                .collect::<Result<Vec<_>, &'static str>>()
                .map_err(invalid_query)?
        },
        (HistoryChart::Comparison, ..) => {
            return Err(invalid_query("Provide points for history.comparison"));
        },
        _ => {
            return Err(invalid_query(
                "Provide instance_id and nonempty point_ids for a device chart",
            ));
        },
    };
    if points.len() > MAX_SERIES {
        return Err(invalid_query(format!("Select at most {MAX_SERIES} points")));
    }

    let requested = interval_seconds(chart, query.granularity, span.num_milliseconds());
    let interval = requested.map(|seconds| {
        // Keep the range intact when a fine granularity would exceed the backend's bucket cap.
        let buckets = ceil_div(span.num_milliseconds(), seconds * 1_000);
        seconds * ceil_div(buckets, MAX_POINTS)
    });
    let aggregation = match (interval, chart) {
        (None, _) => "raw",
        (Some(_), HistoryChart::Comparison) => "max",
        (Some(_), _) => "last",
    };
    let points = resolve_points(state, chart, points).await?;
    let mut seen = HashSet::new();
    let keys: Vec<_> = points
        .iter()
        .filter_map(|point| seen.insert(&point.key).then_some(point.key.clone()))
        .collect();
    let batches: Vec<_> = keys
        .chunks(BATCH_SERIES)
        .map(|batch| BatchRequest {
            start_time: start,
            end_time: end,
            interval_seconds: interval,
            aggregation: (aggregation == "max").then_some("max"),
            limit_per_series: interval.is_none().then_some(MAX_POINTS),
            series: batch.to_vec(),
        })
        .collect();
    let results: Vec<Vec<HistorySeries>> = tokio::time::timeout(
        Duration::from_secs(22),
        stream::iter(batches)
            .map(|request| {
                load_history(
                    &state.homepage_devices.http,
                    request,
                    Duration::from_secs(20),
                )
            })
            .buffer_unordered(2)
            .try_collect(),
    )
    .await
    .map_err(|_| unavailable("Historical data query timed out"))??;
    let history: HashMap<_, _> = results
        .into_iter()
        .flatten()
        .map(|series| (series.key.clone(), series))
        .collect();
    if keys.iter().any(|key| !history.contains_key(key)) {
        return Err(unavailable("Unexpected historical data response"));
    }
    let display = build_option(chart, start, end, &points, &history, aggregation);
    let coarsened = interval != requested;
    let notes = if coarsened {
        vec![format!(
            "Interval increased to {} seconds to cover the entire time range",
            interval.unwrap_or_default()
        )]
    } else {
        Vec::new()
    };
    Ok(ChartResult {
        chart_key: key,
        option: display.option,
        statistics: None,
        meta: ChartMeta {
            unit: display.unit,
            description: None,
            empty: display.empty,
            truncated: coarsened || display.series.iter().any(|series| series.truncated),
            notes,
            generated_at: Utc::now(),
            diagnostics: Default::default(),
            source_range: SourceRange { start, end },
            interval_seconds: interval,
            aggregation: Some(aggregation),
            series: display.series,
            time_zone: query.time_zone,
        },
    })
}

fn millis(time: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(time.timestamp_millis()).unwrap_or(time)
}

fn ceil_div(value: i64, divisor: i64) -> i64 {
    (value + divisor - 1) / divisor
}

fn interval_seconds(
    chart: HistoryChart,
    granularity: Option<Granularity>,
    span_ms: i64,
) -> Option<i64> {
    match granularity {
        Some(Granularity::Raw) => None,
        Some(Granularity::Minute5) => Some(300),
        Some(Granularity::Hour) => Some(3_600),
        Some(Granularity::Day) => Some(86_400),
        None => Some(match chart {
            HistoryChart::Comparison => 3_600,
            HistoryChart::Metric => ceil_div(span_ms, 120_000),
            HistoryChart::Device => ceil_div(span_ms, 240_000),
        }),
    }
}

async fn resolve_points(
    state: &AppState,
    chart: HistoryChart,
    points: Vec<SelectedPoint>,
) -> Result<Vec<ResolvedPoint>, AppError> {
    let base = common::modsrv_url();
    let base = base.trim_end_matches('/');
    let ids: BTreeSet<_> = points.iter().map(|point| point.instance_id).collect();
    let devices: HashMap<_, _> = stream::iter(ids).map(|id| async move {
        let device = state.homepage_devices.fetch_points(base, id).await.map_err(|error| {
            if error.downcast_ref::<reqwest::Error>().and_then(reqwest::Error::status) == Some(StatusCode::NOT_FOUND) {
                return invalid_query(format!("Instance {id} was not found"));
            }
            tracing::warn!(instance_id = id, %error, "Chart instance point definitions unavailable");
            unavailable("Instance point definitions unavailable")
        })?;
        Ok::<_, AppError>((id, device))
    }).buffer_unordered(6).try_collect().await?;

    points
        .into_iter()
        .map(|selected| {
            let device = devices
                .get(&selected.instance_id)
                .ok_or_else(|| unavailable("Instance point definitions unavailable"))?;
            let definition = device
                .measurements
                .iter()
                .find(|point| point.id == selected.point_id && point.is_numeric())
                .ok_or_else(|| {
                    invalid_query(format!(
                        "Instance {} has no numeric measurement {}",
                        selected.instance_id, selected.point_id
                    ))
                })?;
            let unit = definition.unit.as_deref().unwrap_or_default().trim();
            let (unit, factor) = if chart == HistoryChart::Comparison {
                comparison_unit(unit)
            } else {
                (unit, 1.0)
            };
            let label = selected.label.unwrap_or_else(|| {
                if chart == HistoryChart::Comparison {
                    format!("{} · {}", device.instance_name, definition.name)
                } else {
                    definition.name.clone()
                }
            });
            Ok(ResolvedPoint {
                key: SeriesKey {
                    redis_key: KeySpaceConfig::production_cached()
                        .instance_measurement_key(selected.instance_id),
                    point_id: selected.point_id.to_string(),
                },
                instance_id: selected.instance_id,
                point_id: selected.point_id,
                label,
                unit: unit.to_owned(),
                factor,
            })
        })
        .collect()
}

fn comparison_unit(unit: &str) -> (&str, f64) {
    match unit.to_ascii_lowercase().as_str() {
        "w" => ("kW", 0.001),
        "kw" => ("kW", 1.0),
        "mw" => ("kW", 1_000.0),
        "wh" => ("kWh", 0.001),
        "kwh" => ("kWh", 1.0),
        "mwh" => ("kWh", 1_000.0),
        "v" => ("V", 1.0),
        "kv" => ("V", 1_000.0),
        "a" => ("A", 1.0),
        "ma" => ("A", 0.001),
        "°c" | "℃" => ("°C", 1.0),
        "hz" => ("Hz", 1.0),
        "var" => ("kvar", 0.001),
        "kvar" => ("kvar", 1.0),
        "va" => ("kVA", 0.001),
        "kva" => ("kVA", 1.0),
        "1" => ("", 1.0),
        _ => (unit, 1.0),
    }
}

struct ChartDisplay {
    option: Value,
    series: Vec<HistorySeriesMeta>,
    unit: Option<String>,
    empty: bool,
}

fn build_option(
    chart: HistoryChart,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    points: &[ResolvedPoint],
    history: &HashMap<SeriesKey, HistorySeries>,
    aggregation: &str,
) -> ChartDisplay {
    let mut units = Vec::new();
    let mut series_meta = Vec::new();
    let mut option_series = Vec::new();
    let mut empty = true;
    for (index, point) in points.iter().enumerate() {
        let axis = units
            .iter()
            .position(|unit| *unit == point.unit)
            .unwrap_or_else(|| {
                units.push(point.unit.as_str());
                units.len() - 1
            });
        let series = history.get(&point.key);
        let mut data = Vec::new();
        let mut peak_times = Vec::new();
        if let Some(series) = series {
            for sample in &series.data {
                let value = sample
                    .value
                    .map(|value| value * point.factor)
                    .filter(|value| value.is_finite());
                empty &= value.is_none();
                data.push((sample.time.timestamp_millis(), value));
                if aggregation == "max" {
                    peak_times.push(sample.observed_at.map(|time| time.timestamp_millis()));
                }
            }
        }
        let truncated = series.is_some_and(|series| series.truncated);
        let summary = series.and_then(|series| {
            if let Some(summary) = &series.summary {
                scale_summary(summary, point.factor)
            } else if aggregation == "raw" && !truncated && chart == HistoryChart::Comparison {
                raw_summary(&series.data, start, end)
                    .and_then(|summary| scale_summary(&summary, point.factor))
            } else {
                None
            }
        });
        series_meta.push(HistorySeriesMeta {
            instance_id: point.instance_id,
            point_id: point.point_id,
            name: point.label.clone(),
            unit: point.unit.clone(),
            peak_times,
            summary,
            truncated,
        });
        option_series.push(json!({
            "name": point.label, "type": "line", "showSymbol": false,
            "colorToken": COLORS[index % COLORS.len()], "yAxisIndex": axis, "data": data,
        }));
    }
    if empty {
        option_series.clear();
    }
    let y_axes: Vec<_> = units
        .iter()
        .enumerate()
        .map(|(index, unit)| {
            json!({
                "type": "value", "name": unit,
                "position": if index == 0 { "left" } else { "right" },
                "offset": index.saturating_sub(1) * 55,
            })
        })
        .collect();
    let right = 40 + units.len().saturating_sub(1) * 55;
    ChartDisplay {
        option: json!({
            "grid": {"left": 55, "right": right, "top": 45, "bottom": 30},
            "tooltip": {"trigger": "axis"}, "legend": {"show": points.len() > 1},
            "xAxis": {"type": "time", "min": start.timestamp_millis(), "max": end.timestamp_millis()},
            "yAxis": y_axes, "series": option_series,
        }),
        unit: (units.len() == 1).then(|| units[0].to_owned()),
        empty,
        series: series_meta,
    }
}

fn scale_summary(summary: &HistorySummary, factor: f64) -> Option<HistorySummary> {
    let minimum = summary.minimum * factor;
    let maximum = summary.maximum * factor;
    let average = summary.average * factor;
    (minimum.is_finite() && maximum.is_finite() && average.is_finite()).then_some(HistorySummary {
        minimum,
        minimum_time: summary.minimum_time,
        maximum,
        maximum_time: summary.maximum_time,
        average,
    })
}

fn raw_summary(
    samples: &[HistoryPoint],
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Option<HistorySummary> {
    let values: Vec<_> = samples
        .iter()
        .filter_map(|sample| {
            let value = sample.value.filter(|value| value.is_finite())?;
            (start <= sample.time && sample.time < end).then_some((sample.time, value))
        })
        .collect();
    let &(first_time, first) = values.first()?;
    let (mut minimum, mut maximum) = ((first_time, first), (first_time, first));
    let (mut weighted, mut weight) = (0.0, 0.0);
    for &(time, value) in &values {
        if value < minimum.1 {
            minimum = (time, value);
        }
        if value > maximum.1 {
            maximum = (time, value);
        }
    }
    for pair in values.windows(2) {
        let duration = (pair[1].0 - pair[0].0)
            .num_milliseconds()
            .clamp(0, 3_600_000) as f64;
        weighted += pair[0].1 * duration;
        weight += duration;
    }
    Some(HistorySummary {
        minimum: minimum.1,
        minimum_time: minimum.0,
        maximum: maximum.1,
        maximum_time: maximum.0,
        average: if weight > 0.0 {
            weighted / weight
        } else {
            first
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_accepts_existing_measurement_keys_and_rejects_other_namespaces() {
        let keys = KeySpaceConfig::production_cached();
        let valid = serde_json::from_value::<ComparisonPoint>(json!({
            "key": keys.instance_measurement_key(13), "point_id": "102", "label": "PV"
        }))
        .unwrap();
        let selected = SelectedPoint::try_from(valid).unwrap();
        assert_eq!((selected.instance_id, selected.point_id), (13, 102));

        let invalid = serde_json::from_value::<ComparisonPoint>(json!({
            "key": keys.instance_action_key(13), "point_id": 102
        }))
        .unwrap();
        assert!(SelectedPoint::try_from(invalid).is_err());
    }

    #[test]
    fn comparison_keeps_request_order_peak_times_units_and_gaps() {
        let start = "2026-12-10T02:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let end = start + TimeDelta::hours(2);
        let peak_time = start + TimeDelta::minutes(4);
        let keys = KeySpaceConfig::production_cached();
        let power = SeriesKey {
            redis_key: keys.instance_measurement_key(13),
            point_id: "102".into(),
        };
        let diesel = SeriesKey {
            redis_key: keys.instance_measurement_key(5),
            point_id: "101".into(),
        };
        let (unit, factor) = comparison_unit("W");
        let points = [
            ResolvedPoint {
                key: power.clone(),
                instance_id: 13,
                point_id: 102,
                label: "PV".into(),
                unit: unit.into(),
                factor,
            },
            ResolvedPoint {
                key: diesel.clone(),
                instance_id: 5,
                point_id: 101,
                label: "Diesel".into(),
                unit: "kW".into(),
                factor: 1.0,
            },
        ];
        let data = HashMap::from([
            (
                diesel.clone(),
                HistorySeries {
                    key: diesel,
                    data: vec![],
                    summary: None,
                    truncated: false,
                },
            ),
            (
                power.clone(),
                HistorySeries {
                    key: power,
                    truncated: false,
                    data: vec![
                        HistoryPoint {
                            time: start,
                            value: Some(2500.0),
                            observed_at: Some(peak_time),
                            counter_reset: None,
                            first_sample_at: None,
                            profile: None,
                        },
                        HistoryPoint {
                            time: start + TimeDelta::hours(1),
                            value: None,
                            observed_at: None,
                            counter_reset: None,
                            first_sample_at: None,
                            profile: None,
                        },
                    ],
                    summary: Some(HistorySummary {
                        minimum: 0.0,
                        minimum_time: start,
                        maximum: 2500.0,
                        maximum_time: peak_time,
                        average: 2000.0,
                    }),
                },
            ),
        ]);
        let result = build_option(HistoryChart::Comparison, start, end, &points, &data, "max");
        assert!(!result.empty);
        assert_eq!(result.unit.as_deref(), Some("kW"));
        assert_eq!(result.option["series"][0]["name"], "PV");
        assert_eq!(result.option["series"][0]["colorToken"], "chart.pv");
        assert_eq!(result.option["series"][1]["name"], "Diesel");
        assert_eq!(result.option["series"][0]["data"][0][1], 2.5);
        assert!(result.option["series"][0]["data"][1][1].is_null());
        assert_eq!(
            result.series[0].peak_times,
            [Some(peak_time.timestamp_millis()), None]
        );
        assert_eq!(
            result.series[0].summary.as_ref().map(|s| s.average),
            Some(2.0)
        );
    }
}
