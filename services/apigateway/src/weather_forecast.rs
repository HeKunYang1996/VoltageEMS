use std::ops::Range;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

const SOURCE: &str = "NWS";
const RANGE_HOURS: usize = 12;

#[derive(Debug, Clone, Copy, Serialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WeatherReason {
    NotConfigured,
    UnsupportedLocation,
    UpstreamUnavailable,
    NoForecast,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum WeatherStatus {
    Fresh,
    Stale,
    Unavailable,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Condition {
    Clear,
    PartlyCloudy,
    Cloudy,
    Rain,
    Thunderstorm,
    Snow,
    WintryMix,
    Fog,
    SmokeDust,
    Severe,
    Hot,
    Cold,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema, PartialEq, Eq)]
enum TemperatureUnit {
    F,
    C,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct TemperatureRange {
    min: f64,
    max: f64,
    #[schema(value_type = String, format = DateTime)]
    start: DateTime<Utc>,
    #[schema(value_type = String, format = DateTime)]
    end: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WeatherSummary {
    status: WeatherStatus,
    reason: Option<WeatherReason>,
    source: &'static str,
    short_forecast: Option<String>,
    condition: Option<Condition>,
    is_daytime: Option<bool>,
    #[schema(value_type = Option<String>, format = DateTime)]
    period_start: Option<DateTime<Utc>>,
    #[schema(value_type = Option<String>, format = DateTime)]
    period_end: Option<DateTime<Utc>>,
    temperature: Option<f64>,
    temperature_unit: Option<TemperatureUnit>,
    temperature_range: Option<TemperatureRange>,
    wind_direction: Option<String>,
    wind_speed: Option<String>,
    #[schema(value_type = Option<String>, format = DateTime)]
    fetched_at: Option<DateTime<Utc>>,
}

impl WeatherSummary {
    pub(crate) fn unavailable(reason: WeatherReason) -> Self {
        Self {
            status: WeatherStatus::Unavailable,
            reason: Some(reason),
            source: SOURCE,
            short_forecast: None,
            condition: None,
            is_daytime: None,
            period_start: None,
            period_end: None,
            temperature: None,
            temperature_unit: None,
            temperature_range: None,
            wind_direction: None,
            wind_speed: None,
            fetched_at: None,
        }
    }

    pub(crate) fn stale(mut self, reason: WeatherReason) -> Self {
        self.status = WeatherStatus::Stale;
        self.reason = Some(reason);
        self
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct HourlyForecast {
    properties: ForecastProperties,
}

#[derive(Debug, Deserialize)]
struct ForecastProperties {
    #[serde(default)]
    periods: Vec<ForecastPeriod>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ForecastPeriod {
    start_time: Option<DateTime<Utc>>,
    end_time: Option<DateTime<Utc>>,
    short_forecast: Option<String>,
    icon: Option<String>,
    is_daytime: Option<bool>,
    temperature: Option<ForecastTemperature>,
    temperature_unit: Option<TemperatureUnit>,
    wind_direction: Option<String>,
    wind_speed: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ForecastTemperature {
    Legacy(f64),
    Quantity {
        value: Option<f64>,
        #[serde(rename = "unitCode")]
        unit_code: String,
    },
}

impl ForecastPeriod {
    fn interval(&self) -> Option<Range<DateTime<Utc>>> {
        Some(self.start_time?..self.end_time?)
    }

    fn reading(&self) -> Option<(f64, TemperatureUnit)> {
        let (value, unit) = match self.temperature.as_ref()? {
            ForecastTemperature::Legacy(value) => (*value, self.temperature_unit?),
            ForecastTemperature::Quantity { value, unit_code } => {
                let unit = match unit_code.as_str() {
                    "wmoUnit:degC" => TemperatureUnit::C,
                    "wmoUnit:degF" => TemperatureUnit::F,
                    _ => return None,
                };
                (value.as_ref().copied()?, unit)
            },
        };
        value.is_finite().then_some((value, unit))
    }
}

impl HourlyForecast {
    pub(crate) fn summary_at(
        &self,
        now: DateTime<Utc>,
        fetched_at: DateTime<Utc>,
    ) -> Option<WeatherSummary> {
        let (period, interval) = self.properties.periods.iter().find_map(|period| {
            let interval = period.interval()?;
            interval.contains(&now).then_some((period, interval))
        })?;
        let (icon_condition, icon_daytime) = period
            .icon
            .as_deref()
            .map(icon_appearance)
            .unwrap_or_default();
        let (temperature, temperature_unit) = period.reading().unzip();

        Some(WeatherSummary {
            status: WeatherStatus::Fresh,
            reason: None,
            source: SOURCE,
            short_forecast: period.short_forecast.clone(),
            condition: icon_condition.or_else(|| text_condition(period.short_forecast.as_deref()?)),
            is_daytime: period.is_daytime.or(icon_daytime),
            period_start: Some(interval.start),
            period_end: Some(interval.end),
            temperature,
            temperature_unit,
            temperature_range: temperature_unit
                .and_then(|unit| self.temperature_range(interval.start, unit)),
            wind_direction: period.wind_direction.clone(),
            wind_speed: period.wind_speed.clone(),
            fetched_at: Some(fetched_at),
        })
    }

    fn temperature_range(
        &self,
        start: DateTime<Utc>,
        unit: TemperatureUnit,
    ) -> Option<TemperatureRange> {
        let end = start.checked_add_signed(TimeDelta::hours(RANGE_HOURS as i64))?;
        let mut hours: Vec<_> = self
            .properties
            .periods
            .iter()
            .filter_map(|period| {
                let interval = period.interval()?;
                (start..end)
                    .contains(&interval.start)
                    .then_some((interval, period))
            })
            .collect();
        if hours.len() != RANGE_HOURS {
            return None;
        }
        hours.sort_unstable_by_key(|(interval, _)| interval.start);

        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        let mut expected_start = start;
        for (interval, period) in hours {
            let expected_end = expected_start + TimeDelta::hours(1);
            let (value, period_unit) = period.reading()?;
            if interval != (expected_start..expected_end) || period_unit != unit {
                return None;
            }
            min = min.min(value);
            max = max.max(value);
            expected_start = expected_end;
        }

        Some(TemperatureRange {
            min,
            max,
            start,
            end,
        })
    }
}

fn icon_appearance(icon: &str) -> (Option<Condition>, Option<bool>) {
    let Some((_, path)) = icon.split_once("/icons/") else {
        return (None, None);
    };
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut parts = path.split('/').skip(1);
    let daytime = match parts.next() {
        Some("day") => Some(true),
        Some("night") => Some(false),
        _ => None,
    };
    let condition = parts.find_map(|part| {
        let code = part.split(',').next()?;
        let code = code.strip_prefix("wind_").unwrap_or(code);
        Some(match code {
            "skc" => Condition::Clear,
            "few" | "sct" => Condition::PartlyCloudy,
            "bkn" | "ovc" => Condition::Cloudy,
            "rain" | "rain_showers" | "rain_showers_hi" => Condition::Rain,
            "tsra" | "tsra_sct" | "tsra_hi" => Condition::Thunderstorm,
            "snow" | "blizzard" => Condition::Snow,
            "rain_snow" | "rain_sleet" | "snow_sleet" | "fzra" | "rain_fzra" | "snow_fzra"
            | "sleet" => Condition::WintryMix,
            "fog" => Condition::Fog,
            "smoke" | "dust" | "haze" => Condition::SmokeDust,
            "tornado" | "hurricane" | "tropical_storm" => Condition::Severe,
            "hot" => Condition::Hot,
            "cold" => Condition::Cold,
            _ => return None,
        })
    });
    (condition, daytime)
}

fn text_condition(text: &str) -> Option<Condition> {
    let text = text.to_ascii_lowercase();
    let rain = text.contains("rain") || text.contains("drizzle");
    let snow = text.contains("snow") || text.contains("flurries") || text.contains("blizzard");
    let condition = if [
        "tornado",
        "hurricane",
        "tropical storm",
        "severe thunderstorm",
    ]
    .into_iter()
    .any(|phrase| text.contains(phrase))
    {
        Condition::Severe
    } else if text.contains("thunder") {
        Condition::Thunderstorm
    } else if (rain && snow)
        || [
            "sleet",
            "wintry mix",
            "freezing rain",
            "freezing drizzle",
            "ice pellets",
        ]
        .into_iter()
        .any(|phrase| text.contains(phrase))
    {
        Condition::WintryMix
    } else if snow {
        Condition::Snow
    } else if rain || text.contains("showers") {
        Condition::Rain
    } else if text.contains("fog") {
        Condition::Fog
    } else if ["smoke", "dust", "haze", "hazy"]
        .into_iter()
        .any(|phrase| text.contains(phrase))
    {
        Condition::SmokeDust
    } else if text.contains("hot") {
        Condition::Hot
    } else if text.contains("cold") {
        Condition::Cold
    } else if [
        "partly cloudy",
        "partly sunny",
        "mostly sunny",
        "mostly clear",
    ]
    .into_iter()
    .any(|phrase| text.contains(phrase))
    {
        Condition::PartlyCloudy
    } else if text.contains("cloudy") || text.contains("overcast") {
        Condition::Cloudy
    } else if text.contains("clear") || text.contains("sunny") {
        Condition::Clear
    } else {
        return None;
    };
    Some(condition)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn timestamp() -> DateTime<Utc> {
        "2026-12-03T04:00:00Z".parse().unwrap()
    }

    #[test]
    fn selects_the_current_hour_and_requires_complete_same_unit_coverage() {
        let start = timestamp();
        let periods: Vec<_> = (0..13)
            .map(|hour| {
                json!({
                    "startTime": start + TimeDelta::hours(hour),
                    "endTime": start + TimeDelta::hours(hour + 1),
                    "temperature": 50 + hour,
                    "temperatureUnit": "F",
                })
            })
            .collect();
        let mut forecast: HourlyForecast =
            serde_json::from_value(json!({ "properties": { "periods": periods } })).unwrap();
        let current_start = start + TimeDelta::hours(1);
        let summary = forecast.summary_at(current_start, start).unwrap();
        assert_eq!(summary.period_start, Some(current_start));
        assert_eq!(summary.temperature, Some(51.0));
        let range = summary.temperature_range.unwrap();
        assert_eq!((range.min, range.max), (51.0, 62.0));
        assert_eq!(
            (range.start, range.end),
            (current_start, start + TimeDelta::hours(13))
        );

        forecast.properties.periods[3].temperature_unit = Some(TemperatureUnit::C);
        let summary = forecast.summary_at(current_start, start).unwrap();
        assert_eq!(summary.temperature, Some(51.0));
        assert!(summary.temperature_range.is_none());

        forecast.properties.periods.remove(3);
        let summary = forecast.summary_at(current_start, start).unwrap();
        assert!(summary.temperature_range.is_none());
        assert!(
            forecast
                .summary_at(start + TimeDelta::hours(13), start)
                .is_none()
        );
    }

    #[test]
    fn handles_optional_icons_and_formats_stale_and_unavailable_responses() {
        let start = timestamp();
        let forecast: HourlyForecast = serde_json::from_value(json!({
            "properties": { "periods": [{
                "startTime": "2026-12-02T23:00:00-05:00",
                "endTime": "2026-12-03T00:00:00-05:00",
                "shortForecast": "Mostly Clear",
                "temperature": { "unitCode": "wmoUnit:degC", "value": 0 },
                "isDaytime": false,
                "windSpeed": "5 to 10 mph",
            }] }
        }))
        .unwrap();
        let summary = forecast.summary_at(start, start).unwrap();
        let stale =
            serde_json::to_value(summary.stale(WeatherReason::UpstreamUnavailable)).unwrap();
        assert_eq!(stale["status"], "stale");
        assert_eq!(stale["reason"], "upstream_unavailable");
        assert_eq!(stale["condition"], "partly-cloudy");
        assert_eq!(stale["isDaytime"], false);
        assert_eq!(stale["temperature"].as_f64(), Some(0.0));
        assert_eq!(stale["temperatureUnit"], "C");
        assert_eq!(stale["windSpeed"], "5 to 10 mph");
        assert_eq!(stale["periodStart"], "2026-12-03T04:00:00Z");
        assert_eq!(stale["fetchedAt"], "2026-12-03T04:00:00Z");

        let unavailable =
            serde_json::to_value(WeatherSummary::unavailable(WeatherReason::NoForecast)).unwrap();
        assert_eq!(unavailable["status"], "unavailable");
        assert_eq!(unavailable["reason"], "no_forecast");
        assert!(unavailable["temperatureRange"].is_null());
        assert!(unavailable["fetchedAt"].is_null());
    }

    #[test]
    fn reads_daylight_and_condition_from_nws_icon_codes() {
        assert_eq!(
            icon_appearance("https://api.weather.gov/icons/land/night/tsra_sct,60?size=medium"),
            (Some(Condition::Thunderstorm), Some(false)),
        );
        assert_eq!(
            icon_appearance("https://api.weather.gov/icons/land/day/unknown?size=medium"),
            (None, Some(true)),
        );
        assert_eq!(
            text_condition("Rain and Snow Showers"),
            Some(Condition::WintryMix)
        );
        assert_eq!(text_condition("Unknown"), None);
    }
}
