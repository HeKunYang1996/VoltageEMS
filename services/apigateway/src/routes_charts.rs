use std::collections::HashMap;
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

use crate::chart_history::{self, HistoryChart, HistoryChartQuery, HistorySeriesMeta};
use crate::chart_statistics::{self, StatisticsChart, StatisticsDetails, StatisticsQuery};
use crate::state::AppState;
use crate::statistics_energy::{
    EnergyData, Metric, complete_sum, counter_value, energy_sources, power_channel, power_point,
    ticks,
};
use crate::statistics_range::Range;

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
    #[serde(flatten)]
    pub(crate) diagnostics: ChartDiagnostics,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) interval_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) aggregation: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) series: Vec<HistorySeriesMeta>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) time_zone: Option<String>,
}

#[derive(Default, Serialize)]
pub(crate) struct ChartDiagnostics {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) comparison_range: Option<SourceRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sample_range: Option<SourceRange>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) sources: Vec<ChartSourceMeta>,
}

#[derive(Serialize)]
pub(crate) struct ChartSourceMeta {
    pub(crate) series: &'static str,
    pub(crate) instance_id: u32,
    pub(crate) point_id: Option<String>,
    pub(crate) point_name: Option<String>,
    pub(crate) boundary: &'static str,
    pub(crate) sample_range: Option<SourceRange>,
    pub(crate) covered_buckets: usize,
    pub(crate) expected_buckets: usize,
}

#[derive(Clone, Serialize)]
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
    pub(crate) first_sample_at: Option<DateTime<Utc>>,
    pub(crate) profile: Option<BucketProfile>,
}

#[derive(Deserialize)]
pub(crate) struct BucketProfile {
    pub(crate) minimum: Option<f64>,
    pub(crate) minimum_time: Option<DateTime<Utc>>,
    pub(crate) maximum: Option<f64>,
    pub(crate) maximum_time: Option<DateTime<Utc>>,
    pub(crate) covered_seconds: f64,
    pub(crate) positive_hours: f64,
    pub(crate) negative_hours: f64,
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

pub(crate) fn unit_factor(unit: &str, target: &str) -> Option<f64> {
    match (unit.trim().to_ascii_lowercase().as_str(), target) {
        ("w", "kW") | ("wh", "kWh") => Some(0.001),
        ("kw", "kW") | ("kwh", "kWh") | ("%", "%") | ("l/kwh", "L/kWh") => Some(1.0),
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

    let zone = query
        .time_zone
        .as_deref()
        .unwrap_or("UTC")
        .parse()
        .map_err(|_| invalid_query("time_zone must be an IANA time zone"))?;
    let range = Range { start, end, zone };
    let ids = query.instance_ids.unwrap_or_default();
    let inventory = state.homepage_devices.inventory().await.map_err(|error| {
        tracing::warn!(%error, "Unable to load homepage chart sources");
        unavailable("Station topology unavailable")
    })?;
    for (channel, expected) in [(0, ids.pv), (1, ids.dg), (3, ids.ess)] {
        if let Some(id) = expected
            && !inventory
                .devices
                .iter()
                .any(|device| device.id == id && power_channel(device, &inventory) == Some(channel))
        {
            return Err(invalid_query(format!(
                "Instance {id} does not match the requested source in the saved station topology"
            )));
        }
    }
    let client = &state.homepage_devices.http;
    let mut diagnostics = Vec::new();
    let mut notes = Vec::new();
    let (series, step, aggregation) = match chart {
        Chart::Power => {
            let selected: Vec<_> = inventory
                .devices
                .iter()
                .filter_map(|device| {
                    let channel = power_channel(device, &inventory)?;
                    let id = match channel {
                        0 => ids.pv,
                        1 => ids.dg,
                        3 => ids.ess,
                        _ => return None,
                    };
                    (id.is_none_or(|id| device.id == id))
                        .then(|| (channel, device.id, power_point(device, channel)))
                })
                .collect();
            let keys = chart_statistics::history_keys(
                selected.iter().filter_map(|(_, _, point)| point.as_ref()),
            );
            let step = INTERVAL_SECONDS;
            let history =
                chart_statistics::fetch_history(client, &keys, range, Some(step), None).await?;
            let times: Vec<_> = ticks(range, step).collect();
            let series = [(0, "PV", "chart.pv", "PV DC input"), (1, "DG", "chart.dg", "Generator AC output"),
                (3, "ESS", "chart.ess", "Battery DC side")].into_iter().map(|(channel, name, color, boundary)| {
                let lookups: Vec<_> = selected.iter().filter(|(source, ..)| *source == channel)
                    .map(|(_, id, point)| {
                        diagnostics.push(chart_statistics::source_meta(name, *id, boundary, point.as_ref(), &history,
                            times.len(), |sample| sample.value.is_some()));
                        if point.is_none() { notes.push(format!("No {name} power measurement for instance {id}")); }
                        let point = point.as_ref()?;
                        Some(history.get(&point.key)?.data.iter()
                            .map(|s| (s.time, s.value.and_then(|v| point.value(v))))
                            .collect::<HashMap<_, _>>())
                    }).collect();
                let data: Vec<_> = times.iter().map(|time| (time.timestamp_millis(), complete_sum(
                    lookups.iter().map(|values| values.as_ref()?.get(time).copied().flatten())
                ))).collect();
                json!({"name": name, "type": "line", "showSymbol": false, "colorToken": color, "data": data})
            }).collect::<Vec<_>>();
            (series, step, "last")
        },
        Chart::Energy => {
            let sources: Vec<_> = energy_sources(&inventory)
                .into_iter()
                .filter(|source| {
                    let selected = match source.metric {
                        Metric::Pv => ids.pv,
                        Metric::Diesel => ids.dg,
                        Metric::Charge | Metric::Discharge => ids.ess,
                        Metric::Load => return false,
                    };
                    selected.is_none_or(|id| source.id == id)
                })
                .collect();
            let keys =
                chart_statistics::history_keys(sources.iter().filter_map(|s| s.point.as_ref()));
            let step = chart_statistics::HOUR;
            let history =
                chart_statistics::fetch_history(client, &keys, range, Some(step), Some("counter"))
                    .await?;
            let measured = EnergyData::new(&sources, &history, range, Some(step));
            notes = crate::statistics_energy::source_notes(&sources);
            diagnostics = sources
                .iter()
                .map(|s| {
                    chart_statistics::source_meta(
                        s.metric.key(),
                        s.id,
                        s.boundary,
                        s.point.as_ref(),
                        &history,
                        measured.times.len(),
                        |sample| {
                            s.point.as_ref().is_some_and(|point| {
                                counter_value(point, sample, range, step).is_some()
                            })
                        },
                    )
                })
                .collect();
            let series = [("PV", "chart.pv", "generation", 0), ("DG", "chart.dg", "generation", 1),
                ("ESS Discharge", "chart.ess", "generation", 4), ("ESS Charge", "color.primary", "charge", 3)]
                .into_iter().map(|(name, color, stack, idx)| {
                    let values: Vec<_> = measured.times.iter().map(|t| t.timestamp_millis())
                        .zip(&measured.values[idx]).collect();
                    json!({"name": name, "type": "bar", "stack": stack, "colorToken": color, "data": values})
                }).collect::<Vec<_>>();
            (series, step, "counter")
        },
    };
    let empty = series.iter().all(|series| {
        series["data"]
            .as_array()
            .is_none_or(|data| data.iter().all(|datum| datum[1].is_null()))
    });
    let option = json!({
        "grid": {"left": 50, "right": 25, "top": 35, "bottom": 24},
        "tooltip": {"trigger": "axis"}, "legend": {"show": true},
        "xAxis": {"type": "time", "min": start.timestamp_millis(), "max": end.timestamp_millis()},
        "yAxis": [{"type": "value", "name": chart.unit()}],
        "series": if empty { Vec::new() } else { series },
    });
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
            source_range: range.source(),
            diagnostics: chart_statistics::chart_diagnostics(diagnostics, None),
            interval_seconds: Some(step),
            aggregation: Some(aggregation),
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
}
