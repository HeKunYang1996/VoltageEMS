use std::sync::Arc;
use std::time::Duration;

use axum::{Json, extract::State};
use chrono::{DateTime, Utc};
use common::api_types::{AppError, SuccessResponse};
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::state::AppState;
use crate::weather_forecast::{HourlyForecast, WeatherReason, WeatherSummary};
use crate::weather_location::{StationCoordinates, station_coordinates};

const NWS_HOST: &str = "api.weather.gov";
const FORECAST_TTL: Duration = Duration::from_secs(15 * 60);
const RETRY_DELAY: Duration = Duration::from_secs(60);

pub(crate) struct WeatherService {
    client: Client,
    cache: Mutex<Option<WeatherCache>>,
}

struct WeatherCache {
    coordinates: StationCoordinates,
    forecast: Option<CachedForecast>,
    retry: Option<(Instant, WeatherReason)>,
}

struct CachedForecast {
    hourly: HourlyForecast,
    fetched_at: DateTime<Utc>,
    expires_at: Instant,
}

impl WeatherCache {
    fn new(coordinates: StationCoordinates) -> Self {
        Self {
            coordinates,
            forecast: None,
            retry: None,
        }
    }

    fn current_summary(&self, now: DateTime<Utc>) -> Option<WeatherSummary> {
        let forecast = self.forecast.as_ref()?;
        forecast.hourly.summary_at(now, forecast.fetched_at)
    }

    fn fallback(&self, now: DateTime<Utc>, reason: WeatherReason) -> WeatherSummary {
        self.current_summary(now).map_or_else(
            || WeatherSummary::unavailable(reason),
            |summary| summary.stale(reason),
        )
    }

    fn cached_summary(&self, now: DateTime<Utc>, clock: Instant) -> Option<WeatherSummary> {
        if let Some((retry_at, reason)) = self.retry
            && clock < retry_at
        {
            return Some(self.fallback(now, reason));
        }

        self.forecast
            .as_ref()
            .filter(|forecast| clock < forecast.expires_at)?;
        self.current_summary(now)
    }
}

impl WeatherService {
    pub(crate) fn new() -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .user_agent("VoltageEMS Weather Gateway")
            .timeout(Duration::from_secs(4))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            client,
            cache: Mutex::new(None),
        })
    }

    async fn summary(&self, coordinates: Option<StationCoordinates>) -> WeatherSummary {
        // Only one request refreshes at a time, to avoid duplicate upstream calls.
        let mut cache = self.cache.lock().await;
        let Some(coordinates) = coordinates else {
            *cache = None;
            return WeatherSummary::unavailable(WeatherReason::NotConfigured);
        };
        if cache.as_ref().is_some_and(|c| c.coordinates != coordinates) {
            *cache = None;
        }
        let cache = cache.get_or_insert_with(|| WeatherCache::new(coordinates));
        if let Some(summary) = cache.cached_summary(Utc::now(), Instant::now()) {
            return summary;
        }

        let result = self.fetch(coordinates).await;
        let now = Utc::now();
        let clock = Instant::now();
        let reason = match result {
            Ok(hourly) => {
                if let Some(summary) = hourly.summary_at(now, now) {
                    cache.forecast = Some(CachedForecast {
                        hourly,
                        fetched_at: now,
                        expires_at: clock + FORECAST_TTL,
                    });
                    cache.retry = None;
                    return summary;
                }
                WeatherReason::NoForecast
            },
            Err(reason) => reason,
        };
        if reason == WeatherReason::UnsupportedLocation {
            cache.forecast = None;
        }
        cache.retry = Some((clock + RETRY_DELAY, reason));
        cache.fallback(now, reason)
    }

    async fn fetch(
        &self,
        coordinates: StationCoordinates,
    ) -> Result<HourlyForecast, WeatherReason> {
        let points = self
            .client
            .get(format!(
                "https://{NWS_HOST}/points/{:.4},{:.4}",
                coordinates.latitude, coordinates.longitude
            ))
            .header(reqwest::header::ACCEPT, "application/geo+json")
            .send()
            .await
            .map_err(upstream_error)?;
        if points.status() == StatusCode::NOT_FOUND {
            let problem = points.json::<NwsProblem>().await.map_err(upstream_error)?;
            return Err(match problem.kind.as_str() {
                "https://api.weather.gov/problems/InvalidPoint" => {
                    WeatherReason::UnsupportedLocation
                },
                _ => WeatherReason::UpstreamUnavailable,
            });
        }
        let grid = points
            .error_for_status()
            .map_err(upstream_error)?
            .json::<NwsPoint>()
            .await
            .map_err(upstream_error)?;
        let hourly = grid
            .properties
            .forecast_hourly
            .ok_or(WeatherReason::NoForecast)?;
        self.client
            .get(hourly_url(&hourly).ok_or(WeatherReason::UpstreamUnavailable)?)
            .header(reqwest::header::ACCEPT, "application/geo+json")
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(upstream_error)?
            .json::<HourlyForecast>()
            .await
            .map_err(upstream_error)
    }
}

#[derive(Deserialize)]
struct NwsPoint {
    properties: NwsGrid,
}

#[derive(Deserialize)]
struct NwsGrid {
    #[serde(rename = "forecastHourly")]
    forecast_hourly: Option<String>,
}

#[derive(Deserialize)]
struct NwsProblem {
    #[serde(rename = "type")]
    kind: String,
}

fn hourly_url(link: &str) -> Option<Url> {
    let url = Url::parse(link).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some(NWS_HOST)
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.path().starts_with("/gridpoints/")
        && url.path().ends_with("/forecast/hourly"))
    .then_some(url)
}

fn upstream_error(error: reqwest::Error) -> WeatherReason {
    tracing::debug!(error = %error.without_url(), "NWS weather request failed");
    WeatherReason::UpstreamUnavailable
}

/// Get the current hourly weather forecast for the local Station instance.
#[utoipa::path(get, path = "/api/v1/weather", tag = "Weather",
    security(("bearer_auth" = [])),
    responses((status = 200, description = "WeatherSummary in data, including unavailable weather states"),
        (status = 401, description = "Unauthorized"),
        (status = 500, description = "Unable to read local Station configuration")))]
pub(crate) async fn get_weather(
    State(state): State<Arc<AppState>>,
) -> Result<Json<SuccessResponse<WeatherSummary>>, AppError> {
    let coordinates = station_coordinates(&state.db).await.map_err(|error| {
        tracing::error!(%error, "Unable to read local Station coordinates");
        AppError::internal_error("Unable to read local Station configuration.")
    })?;
    Ok(Json(SuccessResponse::new(
        state.weather.summary(coordinates).await,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stale_cache_is_only_returned_for_the_current_period() -> anyhow::Result<()> {
        let fetched_at = "2026-12-03T04:05:00Z".parse::<DateTime<Utc>>()?;
        let period_end = "2026-12-03T05:00:00Z".parse::<DateTime<Utc>>()?;
        let hourly = serde_json::from_value(json!({"properties": {"periods": [{
            "startTime": "2026-12-03T04:00:00Z",
            "endTime": period_end,
            "temperature": 58,
            "temperatureUnit": "F",
            "shortForecast": "Clear"
        }]}}))?;
        let clock = Instant::now();
        let mut cache = WeatherCache::new(StationCoordinates {
            latitude: 39.7456,
            longitude: -97.0892,
        });
        cache.forecast = Some(CachedForecast {
            hourly,
            fetched_at,
            expires_at: clock + FORECAST_TTL,
        });
        let fresh = serde_json::to_value(cache.cached_summary(fetched_at, clock))?;
        assert_eq!(fresh["status"], "fresh");
        assert!(
            cache
                .cached_summary(fetched_at, clock + FORECAST_TTL)
                .is_none()
        );

        cache.retry = Some((clock + RETRY_DELAY, WeatherReason::UpstreamUnavailable));
        let stale = serde_json::to_value(cache.cached_summary(fetched_at, clock))?;
        assert_eq!(stale["status"], "stale");
        assert_eq!(stale["reason"], "upstream_unavailable");
        assert_eq!(stale["fetchedAt"], fresh["fetchedAt"]);

        let unavailable = serde_json::to_value(cache.cached_summary(period_end, clock))?;
        assert_eq!(unavailable["status"], "unavailable");
        assert!(unavailable["temperature"].is_null());
        assert!(unavailable["fetchedAt"].is_null());
        Ok(())
    }

    #[test]
    fn only_accepts_hourly_links_on_the_nws_origin() {
        assert!(
            hourly_url("https://api.weather.gov/gridpoints/TOP/31,80/forecast/hourly").is_some()
        );
        assert!(hourly_url("https://api.weather.gov/gridpoints/TOP/31,80/forecast").is_none());
        assert!(
            hourly_url("http://api.weather.gov/gridpoints/TOP/31,80/forecast/hourly").is_none()
        );
        assert!(
            hourly_url("https://api.weather.gov:6005/gridpoints/TOP/31,80/forecast/hourly")
                .is_none()
        );
        assert!(
            hourly_url("https://api.weather.gov@127.0.0.1/gridpoints/TOP/31,80/forecast/hourly")
                .is_none()
        );
    }
}
