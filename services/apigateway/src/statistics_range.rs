use chrono::{DateTime, Datelike, Days, Months, NaiveDate, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use utoipa::ToSchema;

use crate::routes_charts::SourceRange;

#[derive(Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Period {
    Today,
    Yesterday,
    Week,
    Month,
    Custom,
}

#[derive(Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Granularity {
    Raw,
    Minute5,
    Hour,
    Day,
}

#[derive(Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum StorageView {
    Timeline,
    Daily,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StatisticsQuery {
    chart_key: Option<String>,
    period: Period,
    #[schema(value_type = Option<String>, format = DateTime)]
    start_time: Option<DateTime<Utc>>,
    #[schema(value_type = Option<String>, format = DateTime)]
    end_time: Option<DateTime<Utc>>,
    time_zone: String,
    pub(crate) granularity: Option<Granularity>,
    pub(crate) instance_id: Option<u32>,
    pub(crate) view: Option<StorageView>,
    #[serde(default)]
    compare: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Range {
    pub(crate) start: DateTime<Utc>,
    pub(crate) end: DateTime<Utc>,
    pub(crate) zone: Tz,
}

impl Range {
    pub(crate) fn source(self) -> SourceRange {
        SourceRange {
            start: self.start,
            end: self.end,
        }
    }

    pub(crate) fn seconds(self) -> i64 {
        (self.end - self.start).num_seconds()
    }

    /// Keep buckets on one local date, including ranges starting mid-hour
    /// and time zones with half-hour daylight-saving changes.
    pub(crate) fn parts(self, seconds: i64) -> Vec<Self> {
        let mut parts = Vec::new();
        let mut start = self.start;
        let mut date = start.with_timezone(&self.zone).date_naive();
        while let Some(next) = date.succ_opt() {
            date = next;
            let Some(boundary) = midnight(self.zone, date) else {
                break;
            };
            if boundary >= self.end {
                break;
            }
            if boundary > start && (boundary - start).num_milliseconds() % (seconds * 1_000) != 0 {
                parts.push(Self {
                    start,
                    end: boundary,
                    ..self
                });
                start = boundary;
            }
        }
        parts.push(Self { start, ..self });
        parts
    }

    pub(crate) fn days(self) -> impl Iterator<Item = Self> {
        std::iter::successors(
            (self.start < self.end).then(|| Self {
                end: self.bucket_end(self.start, 172_800),
                ..self
            }),
            move |part| {
                (part.end < self.end).then(|| Self {
                    start: part.end,
                    end: self.bucket_end(part.end, 172_800),
                    ..self
                })
            },
        )
    }

    pub(crate) fn bucket_end(self, start: DateTime<Utc>, seconds: i64) -> DateTime<Utc> {
        let end = (start + TimeDelta::seconds(seconds)).min(self.end);
        let date = start.with_timezone(&self.zone).date_naive();
        date.succ_opt()
            .and_then(|date| midnight(self.zone, date))
            .map_or(end, |next| next.min(end))
    }
}

impl StatisticsQuery {
    pub(crate) fn ranges(
        &self,
        key: &str,
        now: DateTime<Utc>,
    ) -> Result<(Range, Option<Range>), &'static str> {
        if self.chart_key.as_deref().is_some_and(|chart| chart != key) {
            return Err("chart_key must match the URL");
        }
        let zone: Tz = self
            .time_zone
            .parse()
            .map_err(|_| "time_zone must be an IANA time zone")?;
        let today = now.with_timezone(&zone).date_naive();
        let (start, planned_end, previous, calendar_month) = match self.period {
            Period::Custom => {
                let required = "Custom periods require start_time and end_time";
                let start = self.start_time.ok_or(required)?;
                let end = self.end_time.ok_or(required)?;
                let local_start = start.with_timezone(&zone).date_naive();
                let last_month = (local_start.day() == 1
                    && midnight(zone, local_start) == Some(start))
                .then(|| {
                    let next = local_start.checked_add_months(Months::new(1))?;
                    if midnight(zone, next)? != end {
                        return None;
                    }
                    midnight(zone, local_start.checked_sub_months(Months::new(1))?)
                })
                .flatten();
                (
                    start,
                    end,
                    last_month.or_else(|| start.checked_sub_signed(end - start)),
                    last_month.is_some(),
                )
            },
            period => {
                let (start, end, previous) =
                    calendar_dates(today, period).ok_or("Invalid calendar range")?;
                let boundary = |date| midnight(zone, date).ok_or("Invalid day boundary");
                (
                    boundary(start)?,
                    boundary(end)?,
                    Some(boundary(previous)?),
                    matches!(period, Period::Month),
                )
            },
        };
        if planned_end <= start || planned_end - start > TimeDelta::days(94) {
            return Err("Statistics require a positive time range of at most 94 days");
        }
        let millis = |time: DateTime<Utc>| {
            DateTime::from_timestamp_millis(time.timestamp_millis()).ok_or("Invalid timestamp")
        };
        let start = millis(start)?;
        let end = millis(planned_end.min(now))?.max(start);
        let previous = previous
            .map(millis)
            .transpose()?
            .filter(|_| self.compare && end > start)
            .map(|prev| Range {
                start: prev,
                end: if calendar_month || planned_end <= now {
                    start
                } else {
                    start.min(prev + (end - start))
                },
                zone,
            });
        Ok((Range { start, end, zone }, previous))
    }
}

fn calendar_dates(today: NaiveDate, period: Period) -> Option<(NaiveDate, NaiveDate, NaiveDate)> {
    let (start, end, previous) = match period {
        Period::Today | Period::Yesterday => {
            let start = if matches!(period, Period::Yesterday) {
                today.pred_opt()?
            } else {
                today
            };
            (start, start.succ_opt(), start.pred_opt())
        },
        Period::Week => {
            let start =
                today.checked_sub_days(Days::new(today.weekday().num_days_from_monday().into()))?;
            (
                start,
                start.checked_add_days(Days::new(7)),
                start.checked_sub_days(Days::new(7)),
            )
        },
        Period::Month => {
            let start = today.with_day(1)?;
            (
                start,
                start.checked_add_months(Months::new(1)),
                start.checked_sub_months(Months::new(1)),
            )
        },
        Period::Custom => unreachable!("Custom range already resolved"),
    };
    Some((start, end?, previous?))
}

pub(crate) fn midnight(zone: Tz, date: NaiveDate) -> Option<DateTime<Utc>> {
    let midnight = date.and_hms_opt(0, 0, 0)?;
    // Some time zones skip local midnight or a whole date on an offset change.
    (0..=1440)
        .find_map(|minute| {
            let time = midnight.checked_add_signed(TimeDelta::minutes(minute))?;
            zone.from_local_datetime(&time).earliest()
        })
        .map(|time| time.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn previous_day_uses_local_midnight_on_daylight_saving_transition() {
        let query: StatisticsQuery = serde_json::from_value(json!({
            "period": "yesterday", "time_zone": "America/New_York", "compare": true,
        }))
        .unwrap();
        let (day, previous) = query
            .ranges(
                "statistics.indicators",
                "2026-11-02T18:00:00Z".parse().unwrap(),
            )
            .unwrap();
        assert_eq!(day.start.to_rfc3339(), "2026-11-01T04:00:00+00:00");
        assert_eq!(day.seconds(), 25 * 3600);
        assert_eq!(previous.unwrap().seconds(), 24 * 3600);
    }

    #[test]
    fn custom_split_keeps_partial_hours_within_their_calendar_day() {
        let query: StatisticsQuery = serde_json::from_value(json!({
            "period": "custom", "time_zone": "Asia/Shanghai", "compare": true,
            "start_time": "2026-12-01T15:40:00Z", "end_time": "2026-12-02T02:00:00Z",
        }))
        .unwrap();
        let (range, previous) = query
            .ranges(
                "statistics.indicators",
                "2026-12-02T01:00:00Z".parse().unwrap(),
            )
            .unwrap();
        let parts = range.parts(3600);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].seconds(), 20 * 60);
        assert_eq!(parts[0].end, parts[1].start);
        assert_eq!(previous.unwrap().seconds(), range.seconds());
    }
    #[test]
    fn custom_calendar_month_compares_the_whole_previous_calendar_month() {
        let query: StatisticsQuery = serde_json::from_value(json!({
            "period": "custom", "time_zone": "Asia/Shanghai", "compare": true,
            "start_time": "2026-12-01T00:00:00+08:00",
            "end_time": "2027-01-01T00:00:00+08:00"
        }))
        .unwrap();
        let (_, previous) = query
            .ranges(
                "statistics.indicators",
                "2026-12-18T12:00:00Z".parse().unwrap(),
            )
            .unwrap();
        let previous = previous.unwrap();
        assert_eq!(previous.start.to_rfc3339(), "2026-10-31T16:00:00+00:00");
        assert_eq!(previous.end.to_rfc3339(), "2026-11-30T16:00:00+00:00");
    }

    #[test]
    fn storage_daily_windows_keep_a_25_hour_day_in_one_bucket() {
        let range = Range {
            start: "2026-11-01T04:00:00Z".parse().unwrap(),
            end: "2026-11-03T05:00:00Z".parse().unwrap(),
            zone: chrono_tz::America::New_York,
        };
        assert_eq!(
            range.days().map(|d| d.seconds() / 3600).collect::<Vec<_>>(),
            [25, 24]
        );
    }
}
