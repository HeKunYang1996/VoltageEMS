use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use common::{
    AppError, SuccessResponse,
    statistics_history::{
        HistoryBucket, HistoryProfile, ProfileGroup, ProfileRequest, ProfileResponse,
    },
};
use futures::{StreamExt, TryStreamExt, stream};

use crate::{
    routes_charts::unavailable,
    statistics_energy::ticks,
    statistics_range::{Granularity, Range, default_bucket_seconds},
};

const MAX_BUCKETS: usize = 5_000;

pub(crate) struct Buckets {
    pub(crate) items: Vec<HistoryBucket>,
    pub(crate) interval: Option<i64>,
    pub(crate) coarsened: bool,
}

impl Buckets {
    pub(crate) fn new(range: Range, planned: Range, granularity: Option<Granularity>) -> Self {
        let requested = match granularity {
            Some(Granularity::Raw | Granularity::Minute5) => 300,
            Some(Granularity::Hour) => 3600,
            Some(Granularity::Day) => 86400,
            None => default_bucket_seconds(planned),
        };
        for step in [300, 900, 1800, 3600, 7200, 14400, 43200] {
            if step < requested {
                continue;
            }
            let items: Vec<_> = ticks(range, step)
                .take(MAX_BUCKETS + 1)
                .map(|start| HistoryBucket {
                    start,
                    end: range.bucket_end(start, step),
                })
                .collect();
            if items.len() <= MAX_BUCKETS {
                return Self {
                    items,
                    interval: Some(step),
                    coarsened: step != requested || matches!(granularity, Some(Granularity::Raw)),
                };
            }
        }
        let mut stride = ((range.seconds() / 86_400) as u64 + 1)
            .div_ceil(MAX_BUCKETS as u64)
            .max(1);
        loop {
            let mut items: Vec<HistoryBucket> = Vec::new();
            for (index, day) in range.days().enumerate() {
                if (index as u64).is_multiple_of(stride) {
                    items.push(HistoryBucket {
                        start: day.start,
                        end: day.end,
                    });
                    if items.len() > MAX_BUCKETS {
                        break;
                    }
                } else if let Some(bucket) = items.last_mut() {
                    bucket.end = day.end;
                }
            }
            if items.len() <= MAX_BUCKETS {
                return Self {
                    items,
                    interval: None,
                    coarsened: requested < 86400 || stride > 1,
                };
            }
            stride += 1;
        }
    }

    pub(super) fn times(&self) -> Vec<DateTime<Utc>> {
        self.items.iter().map(|bucket| bucket.start).collect()
    }
}

pub(super) fn seconds(bucket: &HistoryBucket) -> f64 {
    (bucket.end - bucket.start).num_milliseconds() as f64 / 1000.0
}

pub(super) fn fully_covered(profile: &HistoryProfile, bucket: &HistoryBucket) -> bool {
    profile.covered_seconds > 0.0 && profile.covered_seconds + 1e-6 >= seconds(bucket)
}

pub(super) async fn profiles(
    client: &reqwest::Client,
    groups: &[ProfileGroup],
    buckets: &[HistoryBucket],
    max_age_seconds: u32,
) -> Result<Vec<Vec<HistoryProfile>>, AppError> {
    let mut all = vec![vec![HistoryProfile::default(); buckets.len()]; groups.len()];
    let base = std::env::var("HISSRV_URL").unwrap_or_else(|_| "http://localhost:6004".into());
    let url = format!(
        "{}/hisApi/data/statistics-profile",
        base.trim_end_matches('/')
    );
    // Work is pushed to SQL. Shard at existing bucket boundaries, so guards
    // never remove trailing data and every shard can retrieve its own prefix.
    let mut blocks = Vec::new();
    let mut at = 0;
    while let Some(first) = buckets.get(at) {
        let end = first.start + TimeDelta::days(31);
        let width = buckets[at..]
            .iter()
            .take(1000)
            .take_while(|b| b.end <= end)
            .count()
            .max(1);
        blocks.push(at..at + width);
        at += width;
    }
    let requests: Vec<_> = (0..groups.len())
        .step_by(20)
        .flat_map(|offset| blocks.iter().cloned().map(move |range| (offset, range)))
        .collect();
    let mut responses =
        std::pin::pin!(
            stream::iter(requests)
                .map(|(offset, range)| {
                    let url = &url;
                    let groups = &groups[offset..(offset + 20).min(groups.len())];
                    async move {
                        let request = ProfileRequest {
                            buckets: buckets[range.clone()].to_vec(),
                            groups: groups.to_vec(),
                            max_age_seconds,
                        };
                        let result = async {
                            client
                                .post(url)
                                .timeout(Duration::from_secs(22))
                                .json(&request)
                                .send()
                                .await?
                                .error_for_status()?
                                .json::<SuccessResponse<ProfileResponse>>()
                                .await
                        }
                        .await
                        .map_err(|error| {
                            tracing::warn!(%error, "Statistics profile unavailable");
                            unavailable("Statistics history unavailable")
                        })?;
                        if !result.success
                            || result.data.profiles.len() != groups.len() * range.len()
                            || result.data.profiles.iter().enumerate().any(|(i, p)| {
                                p.group != i / range.len() || p.bucket != i % range.len()
                            })
                        {
                            return Err(unavailable("Unexpected statistics history response"));
                        }
                        Ok((offset, range.start, result.data.profiles))
                    }
                })
                .buffer_unordered(2)
        );
    while let Some((group_offset, bucket_offset, profiles)) = responses.try_next().await? {
        for profile in profiles {
            let (group, bucket) = (group_offset + profile.group, bucket_offset + profile.bucket);
            all[group][bucket] = profile;
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_year_buckets_preserve_tail_and_dst_boundaries() {
        let start = "2000-01-01T05:00:00Z".parse().unwrap();
        let end = "2026-11-01T17:12:09Z".parse().unwrap();
        let range = Range {
            start,
            end,
            zone: chrono_tz::America::New_York,
        };
        let buckets = Buckets::new(range, range, None);
        assert!(buckets.items.len() <= MAX_BUCKETS);
        assert_eq!(buckets.items[0].start, start);
        assert_eq!(buckets.items.last().unwrap().end, end);
        assert!(
            buckets
                .items
                .windows(2)
                .all(|pair| pair[0].end == pair[1].start)
        );
        assert!(buckets.interval.is_none());
        assert!(buckets.coarsened);
    }
}
