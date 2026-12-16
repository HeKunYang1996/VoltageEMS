use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
};
use chrono::{DateTime, TimeDelta, Utc};
use common::{AppError, ErrorInfo, SuccessResponse};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use voltage_rtdb::KeySpaceConfig;

use crate::chart_history::{self, HistoryChart, HistoryChartQuery, HistorySeriesMeta};
use crate::chart_statistics::{self, StatisticsChart, StatisticsDetails, StatisticsQuery};
use crate::homepage_devices::{Device, DevicePoints};
use crate::state::AppState;

const WINDOW: TimeDelta = TimeDelta::hours(6);
// Match the previous homepage's ceil(6 hours / 5000) sampling interval.
const INTERVAL_SECONDS: i64 = 5;

#[derive(Clone, Copy)]
enum Chart {
    Power,
    Energy,
}

impl Chart {
    fn from_key(key: &str) -> Option<Self> {
        match key {
            "home.power_curve" => Some(Self::Power),
            "home.energy_chart" => Some(Self::Energy),
            _ => None,
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Self::Power => "kW",
            Self::Energy => "kWh",
        }
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(untagged)]
pub(crate) enum ChartRequest {
    // Custom statistics without `compare` also match history's optional fields.
    // History requests with a point selection are rejected by StatisticsQuery.
    Statistics(StatisticsQuery),
    History(HistoryChartQuery),
    Home(ChartQuery),
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChartQuery {
    /// Mirrors the URL if supplied.
    chart_key: Option<String>,
    /// RFC3339 snapshot time. The default is the current time.
    #[schema(value_type = Option<String>, format = DateTime)]
    end_time: Option<DateTime<Utc>>,
    /// Display time zone echoed for the client. The rolling window uses UTC instants.
    time_zone: Option<String>,
    instance_ids: Option<SourceInstances>,
}

#[derive(Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct SourceInstances {
    pv: Option<u32>,
    dg: Option<u32>,
    ess: Option<u32>,
}

#[derive(Serialize)]
pub(crate) struct ChartResult {
    pub(crate) chart_key: String,
    pub(crate) option: Value,
    pub(crate) meta: ChartMeta,
    #[serde(flatten)]
    pub(crate) statistics: Option<StatisticsDetails>,
}

#[derive(Serialize)]
pub(crate) struct ChartMeta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<&'static str>,
    pub(crate) empty: bool,
    pub(crate) truncated: bool,
    pub(crate) notes: Vec<String>,
    pub(crate) generated_at: DateTime<Utc>,
    pub(crate) source_range: SourceRange,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) interval_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) aggregation: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) series: Vec<HistorySeriesMeta>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) time_zone: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct SourceRange {
    pub(crate) start: DateTime<Utc>,
    pub(crate) end: DateTime<Utc>,
}

#[derive(Clone, Deserialize, Serialize, Eq, Hash, PartialEq)]
pub(crate) struct SeriesKey {
    pub(crate) redis_key: String,
    pub(crate) point_id: String,
}

#[derive(Serialize)]
pub(crate) struct BatchRequest {
    pub(crate) start_time: DateTime<Utc>,
    pub(crate) end_time: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) interval_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) aggregation: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) limit_per_series: Option<i64>,
    pub(crate) series: Vec<SeriesKey>,
}

#[derive(Deserialize)]
struct BatchResponse {
    series: Vec<HistorySeries>,
    interval_seconds: Option<i64>,
    aggregation: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct HistorySeries {
    #[serde(flatten)]
    pub(crate) key: SeriesKey,
    pub(crate) data: Vec<HistoryPoint>,
    #[serde(default)]
    pub(crate) truncated: bool,
    pub(crate) summary: Option<HistorySummary>,
}

#[derive(Deserialize)]
pub(crate) struct HistoryPoint {
    pub(crate) time: DateTime<Utc>,
    pub(crate) value: Option<f64>,
    pub(crate) observed_at: Option<DateTime<Utc>>,
    pub(crate) counter_reset: Option<CounterReset>,
}

#[derive(Deserialize)]
pub(crate) struct CounterReset {
    pub(crate) time: DateTime<Utc>,
    pub(crate) value: f64,
    pub(crate) increase_before: Option<f64>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct HistorySummary {
    pub(crate) minimum: f64,
    pub(crate) minimum_time: DateTime<Utc>,
    pub(crate) maximum: f64,
    pub(crate) maximum_time: DateTime<Utc>,
    pub(crate) average: f64,
}

struct ChartSeries {
    name: &'static str,
    color_token: &'static str,
    terms: Vec<(SeriesKey, f64)>,
}

#[derive(Clone, Copy)]
enum Source {
    Pv,
    Diesel,
    Storage,
}

impl Source {
    fn matches(self, device: &Device) -> bool {
        let product = device.product_name.as_str();
        let kind = product
            .strip_prefix("Single_Phase_")
            .or_else(|| product.strip_prefix("Three_Phase_"))
            .unwrap_or(product);
        let accepts = |kind: &str| match self {
            Self::Pv => matches!(kind, "AC_Inverter" | "Hybrid_Inverter"),
            Self::Diesel => kind == "Diesel",
            Self::Storage => matches!(kind, "Battery" | "PCS" | "Hybrid_Inverter"),
        };
        accepts(kind) || device.product_type.as_deref().is_some_and(accepts)
    }

    fn select(self, devices: &[Device], id: Option<u32>) -> Option<&Device> {
        if let Some(id) = id {
            return devices
                .iter()
                .find(|device| device.id == id && self.matches(device));
        }
        // The old homepage took the primary Battery in topology order.
        if matches!(self, Self::Storage)
            && let Some(battery) = devices
                .iter()
                .find(|device| device.product_name == "Battery")
        {
            return Some(battery);
        }
        devices.iter().find(|device| self.matches(device))
    }

    fn series(self, chart: Chart, device: Option<(u32, &DevicePoints)>) -> ChartSeries {
        let (name, color_token) = match (self, chart) {
            (Self::Pv, _) => ("PV", "chart.pv"),
            (Self::Diesel, _) => ("DG", "chart.dg"),
            (Self::Storage, Chart::Power) => ("ESS", "chart.ess"),
            (Self::Storage, Chart::Energy) => ("ESS Discharge", "chart.ess"),
        };
        let mut terms = Vec::new();
        if let Some((id, points)) = device {
            let point = |names, sign| resolve_term(id, points, names, chart, sign);
            match (self, chart) {
                (Self::Pv, Chart::Power) => terms.extend(point(
                    &["DC Input Power", "PV Input Power", "Total Power"],
                    1.0,
                )),
                (Self::Pv, Chart::Energy) => terms.extend(point(
                    &[
                        "PV Energy Total",
                        "Energy Total",
                        "Total Energy",
                        "PV Energy Today",
                        "Energy Today",
                    ],
                    1.0,
                )),
                (Self::Diesel, Chart::Power) => {
                    terms.extend(point(&["AC Power", "Diesel Power"], 1.0))
                },
                (Self::Diesel, Chart::Energy) => {
                    terms.extend(point(&["AC Energy Total", "Diesel Energy"], 1.0))
                },
                (Self::Storage, Chart::Energy) => terms.extend(point(&["Discharge Energy"], 1.0)),
                (Self::Storage, Chart::Power) => {
                    if let (Some(discharge), Some(charge)) = (
                        point(&["Discharge Power"], 1.0),
                        point(&["Charge Power"], -1.0),
                    ) {
                        terms.extend([discharge, charge]);
                    } else {
                        // Current product templates are charge-positive; the chart is discharge-positive.
                        terms.extend(point(&["Battery Power"], -1.0));
                    }
                },
            }
        }
        ChartSeries {
            name,
            color_token,
            terms,
        }
    }
}

fn resolve_term(
    instance_id: u32,
    points: &DevicePoints,
    names: &[&str],
    chart: Chart,
    sign: f64,
) -> Option<(SeriesKey, f64)> {
    names.iter().find_map(|name| {
        let point = points
            .measurements
            .iter()
            .find(|point| point.name == *name && !point.is_enum())?;
        let factor = unit_factor(point.unit.as_deref()?, chart.unit())?;
        Some((
            SeriesKey {
                redis_key: KeySpaceConfig::production_cached()
                    .instance_measurement_key(instance_id),
                point_id: point.id.to_string(),
            },
            factor * sign,
        ))
    })
}

pub(crate) fn unit_factor(unit: &str, target: &str) -> Option<f64> {
    match (unit.trim().to_ascii_lowercase().as_str(), target) {
        ("w", "kW") | ("wh", "kWh") => Some(0.001),
        ("kw", "kW") | ("kwh", "kWh") | ("%", "%") => Some(1.0),
        ("mw", "kW") | ("mwh", "kWh") => Some(1000.0),
        _ => None,
    }
}

#[utoipa::path(post, path = "/api/v1/charts/{chart_key}", tag = "Charts",
    security(("bearer_auth" = [])),
    params(("chart_key" = String, Path, description = "Chart key for homepage, statistics, history comparison or device history")),
    request_body = ChartRequest,
    responses(
        (status = 200, description = "ECharts option, time range and series metadata"),
        (status = 404, description = "Unknown chart"),
        (status = 422, description = "Invalid request"),
        (status = 503, description = "Topology or history unavailable")
    ))]
pub(crate) async fn get_chart(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
    body: Result<Json<ChartRequest>, JsonRejection>,
) -> Result<Json<SuccessResponse<ChartResult>>, AppError> {
    let home = Chart::from_key(&key);
    let history = HistoryChart::from_key(&key);
    let statistics = StatisticsChart::from_key(&key);
    if home.is_none() && history.is_none() && statistics.is_none() {
        return Err(AppError::not_found("Unknown chart").with_details("CHART_UNKNOWN"));
    }
    let Json(body) = body.map_err(|error| invalid_query(error.body_text()))?;
    let (chart, query) = match (home, history, statistics, body) {
        (_, Some(chart), _, ChartRequest::History(query)) => {
            return chart_history::history_chart(&state, chart, key, query)
                .await
                .map(|result| Json(SuccessResponse::new(result)));
        },
        (_, _, Some(chart), ChartRequest::Statistics(query)) => {
            return chart_statistics::statistics_chart(&state, chart, key, query)
                .await
                .map(|result| Json(SuccessResponse::new(result)));
        },
        (Some(chart), _, _, ChartRequest::Home(query)) => (chart, query),
        _ => return Err(invalid_query("Request body does not match this chart")),
    };
    if query
        .chart_key
        .as_ref()
        .is_some_and(|requested| requested != &key)
    {
        return Err(invalid_query("chart_key must match the URL"));
    }
    let now = Utc::now();
    let end = query.end_time.unwrap_or(now);
    let end = DateTime::from_timestamp_millis(end.timestamp_millis())
        .filter(|end| *end <= now + TimeDelta::seconds(5))
        .ok_or_else(|| invalid_query("Invalid end_time"))?;
    let start = end
        .checked_sub_signed(WINDOW)
        .ok_or_else(|| invalid_query("Invalid end_time"))?;

    let ids = query.instance_ids.unwrap_or_default();
    let devices = state.homepage_devices.inventory().await.map_err(|error| {
        tracing::warn!(%error, "Unable to load homepage chart sources");
        unavailable("Station topology unavailable")
    })?;
    let series = [
        (Source::Pv, ids.pv),
        (Source::Diesel, ids.dg),
        (Source::Storage, ids.ess),
    ]
    .into_iter()
    .map(|(source, id)| {
        let device = source.select(&devices.devices, id);
        if let Some(id) = id
            && device.is_none()
        {
            return Err(invalid_query(format!(
                "Instance {id} does not match this source in the saved station topology"
            )));
        }
        let points = device
            .map(|device| {
                device
                    .points
                    .as_ref()
                    .map(|points| (device.id, points))
                    .ok_or_else(|| {
                        unavailable(format!(
                            "Point definitions unavailable for instance {}",
                            device.id
                        ))
                    })
            })
            .transpose()?;
        Ok(source.series(chart, points))
    })
    .collect::<Result<Vec<_>, _>>()?;
    let mut seen = HashSet::new();
    let queries: Vec<_> = series
        .iter()
        .flat_map(|series| &series.terms)
        .filter_map(|(key, _)| seen.insert(key).then_some(key.clone()))
        .collect();
    let history = if queries.is_empty() {
        Vec::new()
    } else {
        load_history(
            &state.homepage_devices.http,
            BatchRequest {
                start_time: start,
                end_time: end,
                interval_seconds: Some(INTERVAL_SECONDS),
                aggregation: None,
                limit_per_series: None,
                series: queries,
            },
            Duration::from_secs(3),
        )
        .await?
    };

    let notes = series
        .iter()
        .filter(|series| series.terms.is_empty())
        .map(|series| format!("No compatible measurement configured for {}", series.name))
        .collect();
    let (option, empty) = build_option(chart, start, end, series, history);
    Ok(Json(SuccessResponse::new(ChartResult {
        chart_key: key,
        option,
        statistics: None,
        meta: ChartMeta {
            unit: Some(chart.unit().to_owned()),
            description: None,
            empty,
            truncated: false,
            notes,
            generated_at: now,
            source_range: SourceRange { start, end },
            interval_seconds: Some(INTERVAL_SECONDS),
            aggregation: None,
            series: Vec::new(),
            time_zone: query.time_zone,
        },
    })))
}

pub(crate) async fn load_history(
    client: &reqwest::Client,
    request: BatchRequest,
    timeout: Duration,
) -> Result<Vec<HistorySeries>, AppError> {
    let base = std::env::var("HISSRV_URL").unwrap_or_else(|_| "http://localhost:6004".into());
    let result = async {
        client
            .post(format!(
                "{}/hisApi/data/batch-query",
                base.trim_end_matches('/')
            ))
            .timeout(timeout)
            .json(&request)
            .send()
            .await?
            .error_for_status()?
            .json::<SuccessResponse<BatchResponse>>()
            .await
    }
    .await
    .map_err(|error| {
        tracing::warn!(%error, "Chart history request failed");
        unavailable("Historical data unavailable")
    })?;
    if !result.success
        || result.data.interval_seconds != request.interval_seconds
        || request
            .aggregation
            .is_some_and(|mode| result.data.aggregation.as_deref() != Some(mode))
    {
        return Err(unavailable("Unexpected historical data response"));
    }
    Ok(result.data.series)
}

fn build_option(
    chart: Chart,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    series: Vec<ChartSeries>,
    history: Vec<HistorySeries>,
) -> (Value, bool) {
    let history: HashMap<_, HashMap<_, _>> = history
        .into_iter()
        .map(|series| {
            (
                series.key,
                series
                    .data
                    .into_iter()
                    .map(|sample| (sample.time.timestamp_millis(), sample.value))
                    .collect(),
            )
        })
        .collect();
    let ticks = (start.timestamp_millis()..end.timestamp_millis())
        .step_by(INTERVAL_SECONDS as usize * 1_000);
    let mut empty = true;
    let mut option_series = Vec::new();
    for series in series {
        let mut previous = None;
        let data: Vec<_> = ticks
            .clone()
            .map(|time| {
                let sample: Option<f64> = if series.terms.is_empty() {
                    None
                } else {
                    series
                        .terms
                        .iter()
                        .map(|(key, factor)| {
                            history
                                .get(key)?
                                .get(&time)
                                .copied()
                                .flatten()
                                .map(|value| value * factor)
                        })
                        .sum()
                };
                let sample = sample.filter(|value| value.is_finite());
                let value = match chart {
                    Chart::Power => sample,
                    Chart::Energy => previous
                        .zip(sample)
                        .and_then(|(before, after)| (after >= before).then_some(after - before)),
                };
                previous = sample;
                let value = value.filter(|value| value.is_finite()).map(|value| {
                    let scaled = value * 1000.0;
                    if scaled.is_finite() {
                        scaled.round() / 1000.0
                    } else {
                        value
                    }
                });
                empty &= value.is_none();
                (time, value)
            })
            .collect();
        let mut option = json!({
            "name": series.name,
            "colorToken": series.color_token,
            "data": data,
        });
        match chart {
            Chart::Power => {
                option["type"] = json!("line");
                option["showSymbol"] = json!(false);
            },
            Chart::Energy => {
                option["type"] = json!("bar");
                option["stack"] = json!("energy");
            },
        }
        option_series.push(option);
    }
    if empty {
        option_series.clear();
    }
    (
        json!({
            "grid": {"left": 50, "right": 20, "top": 40, "bottom": 30},
            "tooltip": {"trigger": "axis"},
            "legend": {"show": true},
            "xAxis": {"type": "time", "min": start.timestamp_millis(), "max": end.timestamp_millis()},
            "yAxis": {"type": "value", "name": chart.unit()},
            "series": option_series,
        }),
        empty,
    )
}

pub(crate) fn invalid_query(message: impl Into<String>) -> AppError {
    AppError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorInfo::new(message)
            .with_code(422)
            .with_details("CHART_INVALID_QUERY"),
    )
}

pub(crate) fn unavailable(message: impl Into<String>) -> AppError {
    AppError::service_unavailable(message).with_details("CHART_UPSTREAM_UNAVAILABLE")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_statistics_without_compare_keep_the_statistics_request_type() -> anyhow::Result<()> {
        let mut request = json!({
            "period": "custom",
            "time_zone": "Asia/Shanghai",
            "start_time": "2026-12-10T01:48:55Z",
            "end_time": "2026-12-10T07:48:55Z"
        });
        assert!(matches!(
            serde_json::from_value::<ChartRequest>(request.clone())?,
            ChartRequest::Statistics(_)
        ));

        request["points"] = json!([{"instance_id": 1, "point_id": 1}]);
        assert!(matches!(
            serde_json::from_value::<ChartRequest>(request)?,
            ChartRequest::History(_)
        ));
        Ok(())
    }

    #[test]
    fn energy_buckets_keep_zero_and_break_on_reset_or_missing_sample() -> anyhow::Result<()> {
        let start = DateTime::from_timestamp(1_800_000_000, 0)
            .ok_or_else(|| anyhow::anyhow!("invalid test time"))?;
        let step = TimeDelta::seconds(INTERVAL_SECONDS);
        let end = start + step * 7;
        let key = SeriesKey {
            redis_key: KeySpaceConfig::production_cached().instance_measurement_key(1),
            point_id: "1".into(),
        };
        let values = [
            Some(20.0),
            Some(22.0),
            Some(22.0),
            None,
            Some(23.0),
            Some(1.0),
            Some(4.0),
        ];
        let history = HistorySeries {
            key: key.clone(),
            truncated: false,
            summary: None,
            data: values
                .into_iter()
                .enumerate()
                .map(|(i, value)| HistoryPoint {
                    time: start + step * i as i32,
                    value,
                    observed_at: None,
                    counter_reset: None,
                })
                .collect(),
        };
        let series = ChartSeries {
            name: "PV",
            color_token: "chart.pv",
            terms: vec![(key, 1.0)],
        };
        let (option, empty) = build_option(Chart::Energy, start, end, vec![series], vec![history]);
        assert!(!empty);
        assert_eq!(
            option["series"][0]["data"],
            json!([
                [start.timestamp_millis(), null],
                [(start + step).timestamp_millis(), 2.0],
                [(start + step * 2).timestamp_millis(), 0.0],
                [(start + step * 3).timestamp_millis(), null],
                [(start + step * 4).timestamp_millis(), null],
                [(start + step * 5).timestamp_millis(), null],
                [(start + step * 6).timestamp_millis(), 3.0]
            ])
        );
        Ok(())
    }
}
