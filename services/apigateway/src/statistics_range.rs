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
    /// Optional shared refresh cutoff, never later than the server clock.
    #[schema(value_type = Option<String>, format = DateTime)]
    as_of: Option<DateTime<Utc>>,
    #[schema(minimum = 1, default = 300)]
    max_sample_age_seconds: Option<u32>,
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
    pub(crate) fn sample_age(&self) -> u32 {
        self.max_sample_age_seconds.unwrap_or(300)
    }

    pub(crate) fn ranges(
        &self,
        key: &str,
        now: DateTime<Utc>,
    ) -> Result<(Range, Range, Option<Range>), &'static str> {
        if self.chart_key.as_deref().is_some_and(|chart| chart != key) {
            return Err("chart_key must match the URL");
        }
        if self.sample_age() == 0 {
            return Err("max_sample_age_seconds must be positive");
        }
        let zone: Tz = self
            .time_zone
            .parse()
            .map_err(|_| "time_zone must be an IANA time zone")?;
        let now = millis(self.as_of.map_or(now, |as_of| as_of.min(now)))?;
        let (start, planned_end) = match self.period {
            Period::Custom => {
                let required = "Custom periods require start_time and end_time";
                (
                    self.start_time.ok_or(required)?,
                    self.end_time.ok_or(required)?,
                )
            },
            period => {
                let (start, end) = calendar_dates(now.with_timezone(&zone).date_naive(), period)
                    .ok_or("Invalid calendar range")?;
                (
                    midnight(zone, start).ok_or("Invalid day boundary")?,
                    midnight(zone, end).ok_or("Invalid day boundary")?,
                )
            },
        };
        let start = millis(start)?;
        let planned_end = millis(planned_end)?;
        if planned_end <= start {
            return Err("Statistics require a positive time range");
        }
        let planned = Range {
            start,
            end: planned_end,
            zone,
        };
        let range = Range {
            end: planned_end.min(now).max(start),
            ..planned
        };
        let previous = (self.compare && key == "statistics.indicators" && range.end > start)
            .then(|| previous_range(planned, range.end))
            .flatten();
        Ok((range, planned, previous))
    }
}

fn millis(time: DateTime<Utc>) -> Result<DateTime<Utc>, &'static str> {
    DateTime::from_timestamp_millis(time.timestamp_millis()).ok_or("Invalid timestamp")
}

fn previous_range(planned: Range, end: DateTime<Utc>) -> Option<Range> {
    let Range {
        start,
        end: planned_end,
        zone,
    } = planned;
    let first = start.with_timezone(&zone).date_naive();
    let finished = end == planned_end;
    let local_end = end.with_timezone(&zone).naive_local();
    let month = first.day() == 1
        && midnight(zone, first)? == start
        && midnight(zone, first.checked_add_months(Months::new(1))?) == Some(planned_end);
    let day_count = [1, 7].into_iter().find(|days| {
        midnight(zone, first) == Some(start)
            && first
                .checked_add_days(Days::new(*days))
                .and_then(|date| midnight(zone, date))
                == Some(planned_end)
    });
    let (prev_start, prev_end) = if month {
        let prev_first = first.checked_sub_months(Months::new(1))?;
        let prev_start = midnight(zone, prev_first)?;
        let same_date = prev_first.with_day(local_end.day());
        let prev_end = if finished {
            start
        } else {
            same_date
                .and_then(|date| local_cutoff(zone, date, local_end.time()))
                .unwrap_or(start)
        };
        (prev_start, prev_end)
    } else if let Some(days) = day_count {
        let prev_start = midnight(zone, first.checked_sub_days(Days::new(days))?)?;
        let prev_end = if finished {
            start
        } else {
            local_cutoff(
                zone,
                local_end.date().checked_sub_days(Days::new(days))?,
                local_end.time(),
            )?
        };
        (prev_start, prev_end)
    } else {
        // Compatibility for API callers explicitly requesting a non-calendar comparison.
        let prev_start = start.checked_sub_signed(planned_end - start)?;
        (prev_start, prev_start.checked_add_signed(end - start)?)
    };
    Some(Range {
        start: prev_start,
        end: prev_end.min(start).max(prev_start),
        zone,
    })
}

fn local_cutoff(zone: Tz, date: NaiveDate, clock: chrono::NaiveTime) -> Option<DateTime<Utc>> {
    let local = date.and_time(clock);
    (0..=180).find_map(|minute| {
        zone.from_local_datetime(&local.checked_add_signed(TimeDelta::minutes(minute))?)
            .earliest()
            .map(|value| value.with_timezone(&Utc))
    })
}

/// Select the display granularity using the user's full calendar selection.
pub(crate) fn default_bucket_seconds(range: Range) -> i64 {
    let start = range.start.with_timezone(&range.zone).date_naive();
    let end = range.end.with_timezone(&range.zone).date_naive();
    let dates = (end - start).num_days() + i64::from(midnight(range.zone, end) != Some(range.end));
    let through_year = |years: u32| {
        start
            .checked_add_months(Months::new(years * 12))
            .and_then(|date| midnight(range.zone, date))
            .is_some_and(|boundary| range.end <= boundary)
    };
    match dates {
        ..=7 => 300,
        8..=31 => 900,
        32..=90 => 1800,
        91..=180 => 3600,
        _ if through_year(1) => 7200,
        _ if through_year(2) => 14400,
        _ if through_year(5) => 43200,
        _ => 86400,
    }
}

fn calendar_dates(today: NaiveDate, period: Period) -> Option<(NaiveDate, NaiveDate)> {
    let (start, end) = match period {
        Period::Today | Period::Yesterday => {
            let start = if matches!(period, Period::Yesterday) {
                today.pred_opt()?
            } else {
                today
            };
            (start, start.succ_opt())
        },
        Period::Week => {
            let start =
                today.checked_sub_days(Days::new(today.weekday().num_days_from_monday().into()))?;
            (start, start.checked_add_days(Days::new(7)))
        },
        Period::Month => {
            let start = today.with_day(1)?;
            (start, start.checked_add_months(Months::new(1)))
        },
        Period::Custom => unreachable!("Custom range already resolved"),
    };
    Some((start, end?))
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
        let (day, _, previous) = query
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
        let (range, _, previous) = query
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
    fn ongoing_calendar_month_compares_previous_local_date_and_time() {
        let query: StatisticsQuery = serde_json::from_value(json!({
            "period": "custom", "time_zone": "Asia/Shanghai", "compare": true,
            "start_time": "2026-12-01T00:00:00+08:00",
            "end_time": "2027-01-01T00:00:00+08:00"
        }))
        .unwrap();
        let (_, _, previous) = query
            .ranges(
                "statistics.indicators",
                "2026-12-18T12:00:00Z".parse().unwrap(),
            )
            .unwrap();
        let previous = previous.unwrap();
        assert_eq!(previous.start.to_rfc3339(), "2026-10-31T16:00:00+00:00");
        assert_eq!(previous.end.to_rfc3339(), "2026-11-18T12:00:00+00:00");
    }

    #[test]
    fn calendar_and_custom_use_the_same_dates_but_only_requested_comparison() {
        let now = "2026-03-31T14:30:00Z".parse().unwrap();
        let body = |compare| {
            serde_json::from_value::<StatisticsQuery>(json!({
                "period": "custom", "time_zone": "UTC", "compare": compare,
                "start_time": "2026-03-01T00:00:00Z", "end_time": "2026-04-01T00:00:00Z",
            }))
            .unwrap()
        };
        let (current, selected, previous) =
            body(true).ranges("statistics.indicators", now).unwrap();
        assert_eq!(current.end, now);
        assert_eq!(selected.end.to_rfc3339(), "2026-04-01T00:00:00+00:00");
        assert_eq!(previous.unwrap().end, current.start);
        assert!(
            body(false)
                .ranges("statistics.indicators", now)
                .unwrap()
                .2
                .is_none()
        );
        assert!(
            body(true)
                .ranges("statistics.energy_flow", now)
                .unwrap()
                .2
                .is_none()
        );
    }

    #[test]
    fn longer_periods_use_natural_day_and_year_thresholds() {
        let start = "2024-01-01T00:00:00Z".parse::<DateTime<Utc>>().unwrap();
        for (days, step) in [
            (7, 300),
            (8, 900),
            (31, 900),
            (32, 1800),
            (90, 1800),
            (91, 3600),
            (180, 3600),
            (181, 7200),
            (366, 7200),
            (367, 14400),
        ] {
            let end = start + TimeDelta::days(days);
            assert_eq!(
                default_bucket_seconds(Range {
                    start,
                    end,
                    zone: Tz::UTC
                }),
                step,
                "{days} days"
            );
        }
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
