use super::*;
use sqlx::postgres::PgPoolOptions;

// Each pool has one connection with a private temporary history table. The
// fixture never changes an existing history table or needs Redis/field devices.
async fn backend() -> PostgresBackend {
    let url = std::env::var("HISSRV_TEST_DATABASE_URL").expect("dedicated test PostgreSQL URL");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .unwrap();
    sqlx::query(
        "CREATE TEMP TABLE history (time TIMESTAMPTZ NOT NULL, redis_key TEXT, \
         point_id TEXT, value DOUBLE PRECISION, string_value TEXT, source_time TIMESTAMPTZ)",
    )
    .execute(&pool)
    .await
    .unwrap();
    PostgresBackend::new(pool)
}

fn start() -> DateTime<Utc> {
    "2026-11-05T00:00:00Z".parse().unwrap()
}

async fn seed(backend: &PostgresBackend, key: &str, point: &str, count: i64) {
    let points = (0..count)
        .map(|i| DataPoint {
            time: start() + Duration::seconds(i * 30),
            redis_key: key.into(),
            point_id: point.into(),
            value: Some(i as f64),
            string_value: None,
            source_time: None,
        })
        .collect();
    backend.write_batch(points).await.unwrap();
}

fn last(seconds: i64) -> Option<IntervalQuery> {
    Some(IntervalQuery {
        seconds,
        aggregation: crate::models::IntervalAggregation::Last,
    })
}

#[tokio::test]
#[ignore = "requires HISSRV_TEST_DATABASE_URL pointing to a test PostgreSQL server"]
async fn capped_history_spans_full_day_and_preserves_raw_samples() {
    let backend = backend().await;
    seed(&backend, "inst:1:M", "1", 2881).await;
    let end = start() + Duration::days(1);
    let result = backend
        .query_batch(&[("inst:1:M".into(), "1".into())], start(), end, 300, None)
        .await
        .unwrap();
    let data = &result[0].data;
    assert_eq!(result[0].count, 300);
    assert_eq!(data.first().unwrap().time, fmt_ts(&start()));
    assert_eq!(data.last().unwrap().time, fmt_ts(&end));
    assert_eq!(data.first().unwrap().value, Some(0.0));
    assert_eq!(data.last().unwrap().value, Some(2880.0));
    for pair in data.windows(2) {
        assert!(pair[0].time < pair[1].time);
    }
    for point in data {
        let index = (parse_time(&point.time).unwrap() - start()).num_seconds() / 30;
        assert_eq!(point.value, Some(index as f64));
    }
    backend.pool.close().await;
}

#[tokio::test]
#[ignore = "requires HISSRV_TEST_DATABASE_URL pointing to a test PostgreSQL server"]
async fn sampling_handles_small_budgets_sparse_series_and_missing_data() {
    let backend = backend().await;
    seed(&backend, "inst:1:M", "dense", 301).await;
    seed(&backend, "inst:2:M", "sparse", 3).await;
    let series = vec![
        ("inst:2:M".into(), "sparse".into()),
        ("inst:1:M".into(), "dense".into()),
        ("inst:3:M".into(), "missing".into()),
    ];
    for limit in [1, 2, 3, 300, 301, 5000] {
        let result = backend
            .query_batch(&series, start(), start() + Duration::days(1), limit, None)
            .await
            .unwrap();
        for (index, total) in [(0, 3), (1, 301)] {
            let data = &result[index].data;
            assert_eq!(data.len(), total.min(limit as usize));
            assert_eq!(result[index].redis_key, series[index].0);
            assert_eq!(data.last().unwrap().value, Some((total - 1) as f64));
            if limit > 1 {
                assert_eq!(data.first().unwrap().value, Some(0.0));
            }
        }
        assert_eq!(result[2].count, 0);
        assert!(result[2].data.is_empty());
    }
    backend.pool.close().await;
}

#[tokio::test]
#[ignore = "requires HISSRV_TEST_DATABASE_URL pointing to a test PostgreSQL server"]
async fn sampling_respects_requested_time_bounds_and_pair_filters() {
    let backend = backend().await;
    seed(&backend, "inst:1:M", "1", 30).await;
    seed(&backend, "inst:1:M", "2", 40).await;
    let begin = start() + Duration::seconds(90);
    let end = start() + Duration::seconds(600);
    let result = backend
        .query_batch(&[("inst:1:M".into(), "1".into())], begin, end, 5, None)
        .await
        .unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].count, 5);
    assert_eq!(result[0].data.first().unwrap().time, fmt_ts(&begin));
    assert_eq!(result[0].data.last().unwrap().time, fmt_ts(&end));
    assert!(
        backend
            .query_batch(&[], begin, end, 5, None)
            .await
            .unwrap()
            .is_empty()
    );
    let outside = backend
        .query_batch(
            &[("inst:1:M".into(), "1".into())],
            end + Duration::days(1),
            end + Duration::days(2),
            5,
            None,
        )
        .await
        .unwrap();
    assert_eq!(outside[0].count, 0);
    backend.pool.close().await;
}

#[tokio::test]
#[ignore = "requires HISSRV_TEST_DATABASE_URL pointing to a test PostgreSQL server"]
async fn interval_query_covers_full_day_without_legacy_truncation() {
    let backend = backend().await;
    seed(&backend, "fixture", "1", 2881).await;
    let end = start() + Duration::days(1);
    // One minute creates 1440 buckets even though the legacy cap is only 300.
    let result = backend
        .query_batch(
            &[("fixture".into(), "1".into())],
            start(),
            end,
            300,
            last(60),
        )
        .await
        .unwrap();
    assert_eq!(result[0].count, 1440);
    assert_eq!(result[0].data[0].time, fmt_ts(&start()));
    assert_eq!(result[0].data[0].value, Some(1.0));
    let last = result[0].data.last().unwrap();
    assert_eq!(last.time, fmt_ts(&(end - Duration::seconds(60))));
    assert_eq!(last.value, Some(2880.0));
    for (index, point) in result[0].data.iter().enumerate() {
        assert_eq!(
            point.time,
            fmt_ts(&(start() + Duration::seconds(index as i64 * 60)))
        );
    }
    backend.pool.close().await;
}

#[tokio::test]
#[ignore = "requires HISSRV_TEST_DATABASE_URL pointing to a test PostgreSQL server"]
async fn interval_query_keeps_gaps_boundaries_and_null_last_readings() {
    let backend = backend().await;
    let points = [
        (301, None),
        (-1, Some(999.0)),
        (299, Some(2.0)),
        (0, Some(1.0)),
        (300, Some(3.0)),
        (900, Some(5.0)),
        (901, Some(6.0)),
        (902, Some(999.0)),
    ]
    .into_iter()
    .map(|(second, value)| DataPoint {
        time: start() + Duration::seconds(second),
        redis_key: "fixture".into(),
        point_id: "1".into(),
        value,
        string_value: None,
        source_time: None,
    })
    .collect();
    backend.write_batch(points).await.unwrap();
    let series = [
        ("fixture".into(), "missing".into()),
        ("fixture".into(), "1".into()),
        ("fixture".into(), "1".into()),
    ];
    let end = start() + Duration::seconds(901);
    let result = backend
        .query_batch(&series, start(), end, 1, last(300))
        .await
        .unwrap();
    assert_eq!(result.len(), 3);
    assert_eq!(result[0].count, 4);
    assert!(result[0].data.iter().all(|point| point.value.is_none()));
    for item in &result[1..] {
        assert_eq!(item.count, 4);
        assert_eq!(
            item.data
                .iter()
                .map(|point| point.value)
                .collect::<Vec<_>>(),
            vec![Some(2.0), None, None, Some(6.0)]
        );
        for (index, point) in item.data.iter().enumerate() {
            assert_eq!(
                point.time,
                fmt_ts(&(start() + Duration::seconds(index as i64 * 300)))
            );
        }
    }
    // Exact end-time samples belong to the final bucket, without an extra bucket.
    let exact = backend
        .query_batch(
            &series[1..2],
            start(),
            start() + Duration::seconds(900),
            1,
            last(300),
        )
        .await
        .unwrap();
    assert_eq!(exact[0].count, 3);
    assert_eq!(exact[0].data.last().unwrap().value, Some(5.0));
    // Very large valid intervals must not overflow when forming bucket timestamps.
    let huge = backend
        .query_batch(&series[1..2], start(), end, 1, last(i64::MAX))
        .await
        .unwrap();
    assert_eq!(huge[0].count, 1);
    assert_eq!(huge[0].data[0].value, Some(6.0));
    backend.pool.close().await;
}

#[tokio::test]
#[ignore = "requires HISSRV_TEST_DATABASE_URL pointing to a test PostgreSQL server"]
async fn peak_query_preserves_the_real_peak_time_and_full_sample_summary() {
    let backend = backend().await;
    backend
        .write_batch(
            [(0, 1.0), (30, 9.0), (60, 3.0), (180, 99.0)]
                .into_iter()
                .map(|(sec, value)| DataPoint {
                    time: start() + Duration::seconds(sec),
                    redis_key: "fixture".into(),
                    point_id: "1".into(),
                    value: Some(value),
                    string_value: None,
                    source_time: None,
                })
                .collect(),
        )
        .await
        .unwrap();
    let series = backend
        .query_batch(
            &[("fixture".into(), "1".into())],
            start(),
            start() + Duration::seconds(180),
            1,
            Some(IntervalQuery {
                seconds: 60,
                aggregation: IntervalAggregation::Max,
            }),
        )
        .await
        .unwrap();
    let point = &series[0];
    assert_eq!(
        point
            .data
            .iter()
            .map(|sample| sample.value)
            .collect::<Vec<_>>(),
        [Some(9.0), Some(3.0), None]
    );
    let peak_time = fmt_ts(&(start() + Duration::seconds(30)));
    assert_eq!(
        point.data[0].observed_at.as_deref(),
        Some(peak_time.as_str())
    );
    let summary = point.summary.as_ref().unwrap();
    assert_eq!(
        (summary.minimum, summary.maximum, summary.average),
        (1.0, 9.0, 5.0)
    );
    assert_eq!(
        summary.maximum_time.parse::<DateTime<Utc>>().unwrap(),
        start() + Duration::seconds(30)
    );
    assert!(!point.truncated);
    let raw = backend
        .query_batch(
            &[("fixture".into(), "1".into())],
            start(),
            start() + Duration::seconds(180),
            2,
            None,
        )
        .await
        .unwrap();
    assert!(raw[0].truncated);
    backend.pool.close().await;
}

#[tokio::test]
#[ignore = "requires HISSRV_TEST_DATABASE_URL pointing to a test PostgreSQL server"]
async fn counter_buckets_check_both_boundaries_and_every_record_for_resets() {
    let backend = backend().await;
    backend
        .write_batch(
            [
                (-30, Some(10.0)),
                (50, Some(11.0)),
                (299, Some(14.0)),
                (310, Some(15.0)),
                (350, Some(1.0)),
                (600, Some(16.0)),
                (700, None),
                (900, Some(18.0)),
                (960, Some(19.0)),
            ]
            .into_iter()
            .map(|(secs, value)| DataPoint {
                time: start() + Duration::seconds(secs),
                redis_key: "inst:1:M".into(),
                point_id: "101".into(),
                value,
                string_value: None,
                source_time: None,
            })
            .collect(),
        )
        .await
        .unwrap();
    let result = backend
        .query_batch(
            &[("inst:1:M".into(), "101".into())],
            start(),
            start() + Duration::seconds(1261),
            5000,
            Some(IntervalQuery {
                seconds: 300,
                aggregation: IntervalAggregation::Counter,
            }),
        )
        .await
        .unwrap();
    let data = &result[0].data;
    assert_eq!(
        data.iter().map(|point| point.value).collect::<Vec<_>>(),
        [Some(4.0), None, None, Some(1.0), None]
    );
    let reset = data[1].counter_reset.as_ref().unwrap();
    assert_eq!(
        parse_time(&reset.time).unwrap(),
        start() + Duration::seconds(350)
    );
    assert_eq!(reset.value, 16.0);
    assert_eq!(reset.increase_before, Some(1.0));
    assert!(
        data[2].counter_reset.is_none(),
        "null inside bucket is a gap"
    );
    backend.pool.close().await;
}

#[tokio::test]
#[ignore = "requires HISSRV_TEST_DATABASE_URL pointing to a test PostgreSQL server"]
async fn profile_keeps_actual_extrema_integrates_both_signs_and_excludes_gaps() {
    let backend = backend().await;
    let records = [
        (-60, 4.0),
        (60, -2.0),
        (180, -3.0),
        (300, 10.0),
        (1_200, 5.0),
    ];
    backend
        .write_batch(
            records
                .into_iter()
                .map(|(seconds, value)| DataPoint {
                    time: start() + Duration::seconds(seconds),
                    redis_key: "inst:1:M".into(),
                    point_id: "1".into(),
                    value: Some(value),
                    string_value: None,
                    source_time: None,
                })
                .collect(),
        )
        .await
        .unwrap();
    let keys = [("inst:1:M".into(), "1".into())];
    let read = |aggregation| {
        backend.query_batch(
            &keys,
            start(),
            start() + Duration::seconds(1_800),
            100,
            Some(IntervalQuery {
                seconds: 300,
                aggregation,
            }),
        )
    };
    let power = read(IntervalAggregation::Profile).await.unwrap();
    let first = power[0].data[0].profile.as_ref().unwrap();
    assert_eq!((first.minimum, first.maximum), (Some(-3.0), Some(-2.0)));
    assert_eq!(
        parse_time(first.minimum_time.as_deref().unwrap()).unwrap(),
        start() + Duration::seconds(180)
    );
    assert_eq!(first.covered_seconds, 300.0);
    assert!((first.positive_hours - 4.0 / 60.0).abs() < 1e-9);
    assert!((first.negative_hours - 10.0 / 60.0).abs() < 1e-9);
    assert_eq!(
        power[0].data[1].profile.as_ref().unwrap().covered_seconds,
        0.0
    );
    assert!(power[0].data[2].profile.is_none());
    let soc = read(IntervalAggregation::SocProfile).await.unwrap();
    assert!(soc[0].data[0].profile.is_none());
    assert_eq!(soc[0].data[1].profile.as_ref().unwrap().maximum, Some(10.0));
}

#[tokio::test]
#[ignore = "requires HISSRV_TEST_DATABASE_URL pointing to a test PostgreSQL server"]
async fn overview_profiles_measure_intersections_and_do_not_extend_stale_state() {
    use common::statistics_history::{
        HistoryBucket, ProfileGroup, ProfileKind, ProfilePoint, ProfileRequest,
    };
    let backend = backend().await;
    sqlx::query(r#"
        INSERT INTO history (time, redis_key, point_id, value, source_time)
        SELECT $1::timestamptz + n * INTERVAL '1 minute', 'fixture', point, value,
               CASE WHEN point = 'stale' THEN $1::timestamptz END
        FROM generate_series(0, 59) AS m(n)
        CROSS JOIN LATERAL (VALUES
            ('power', CASE WHEN n < 4 THEN 100 ELSE 0 END),
            ('soc', CASE WHEN n < 10 THEN 10 WHEN n < 25 THEN 20 WHEN n < 40 THEN 80 ELSE 90 END),
            ('battery_state', CASE WHEN n < 20 THEN 2 WHEN n < 35 THEN 3 WHEN n < 50 THEN 1 ELSE 0 END),
            ('diesel_state', CASE WHEN n < 5 THEN 2 ELSE 1 END),
            ('diesel_power', CASE WHEN n < 2 THEN 20 WHEN n < 5 THEN 50 ELSE 0 END),
            ('first', CASE WHEN n < 15 THEN 4 END),
            ('second', CASE WHEN n >= 15 THEN 7 END),
            ('stale', 2)
        ) p(point, value)
    "#).bind(start()).execute(&backend.pool).await.unwrap();
    let group = |kind, points: &[(&str, bool)]| ProfileGroup {
        kind,
        points: points
            .iter()
            .map(|&(point, state)| ProfilePoint {
                redis_key: "fixture".into(),
                point_id: point.into(),
                factor: 1.0,
                state,
            })
            .collect(),
    };
    let hourly = HistoryBucket {
        start: start(),
        end: start() + Duration::hours(1),
    };
    let values = backend
        .statistics_profiles(&ProfileRequest {
            buckets: vec![hourly],
            groups: vec![
                group(ProfileKind::Soc, &[("soc", false)]),
                group(ProfileKind::BatteryState, &[("battery_state", false)]),
                group(
                    ProfileKind::DieselState,
                    &[("diesel_state", true), ("diesel_power", false)],
                ),
                group(ProfileKind::Power, &[("first", false), ("second", false)]),
                group(ProfileKind::DieselState, &[("stale", true)]),
            ],
            max_age_seconds: 300,
        })
        .await
        .unwrap();
    assert_eq!(values[0].bands_seconds, [600.0, 1800.0, 1200.0, 0.0, 0.0]);
    assert!((values[0].positive_hours - 56.6666666667).abs() < 1e-8);
    assert_eq!(values[1].bands_seconds, [900.0, 1200.0, 900.0, 0.0, 0.0]);
    assert_eq!(values[1].covered_seconds, 3000.0);
    assert_eq!(values[2].state_seconds, 3600.0);
    assert_eq!(values[2].running_seconds, 300.0);
    assert_eq!(values[2].bands_seconds, [120.0, 0.0, 180.0, 0.0, 0.0]);
    assert!((values[2].positive_hours * 3600.0 / values[2].covered_seconds - 38.0).abs() < 1e-8);
    assert_eq!(values[3].covered_seconds, 0.0);
    assert_eq!(values[4].state_seconds, 300.0);

    let bucket = HistoryBucket {
        start: start(),
        end: start() + Duration::minutes(5),
    };
    let power = backend
        .statistics_profiles(&ProfileRequest {
            buckets: vec![bucket],
            groups: vec![group(ProfileKind::Power, &[("power", false)])],
            max_age_seconds: 300,
        })
        .await
        .unwrap();
    assert_eq!(power[0].covered_seconds, 300.0);
    assert_eq!(
        power[0].positive_hours * 3600.0 / power[0].covered_seconds,
        80.0
    );
}

#[tokio::test]
#[ignore = "requires HISSRV_TEST_DATABASE_URL pointing to a test PostgreSQL server"]
async fn overview_counters_choose_one_source_per_day_and_keep_midnight_totals() {
    use common::statistics_history::{CounterSource, EnergyRequest, HistoryBucket, HistoryCounter};
    let backend = backend().await;
    let midnight = start();
    let from = midnight - Duration::minutes(5);
    let until = midnight + Duration::minutes(5);
    sqlx::query(
        r#"
        INSERT INTO history (time, redis_key, point_id, value)
        SELECT $1::timestamptz + n * INTERVAL '1 minute', 'fixture', 'daily',
               CASE WHEN n < 0 THEN 95 + (n + 5) * 1.25 WHEN n = 0 THEN 0 ELSE n * 1.6 END
        FROM generate_series(-5, 5) AS m(n)
    "#,
    )
    .bind(midnight)
    .execute(&backend.pool)
    .await
    .unwrap();
    let point = |point: &str, daily| HistoryCounter {
        redis_key: "fixture".into(),
        point_id: point.into(),
        factor: 1.0,
        daily,
    };
    let run = |buckets| {
        let backend = &backend;
        async move {
            backend
                .statistics_energy(&EnergyRequest {
                    buckets,
                    sources: vec![CounterSource {
                        primary: point("missing", false),
                        backup: Some(point("daily", true)),
                    }],
                    time_zone: "UTC".into(),
                    query_end: until,
                })
                .await
                .unwrap()
        }
    };
    let split = run(vec![
        HistoryBucket {
            start: from,
            end: midnight,
        },
        HistoryBucket {
            start: midnight,
            end: until,
        },
    ])
    .await;
    let combined = run(vec![HistoryBucket {
        start: from,
        end: until,
    }])
    .await;
    assert!(
        split
            .iter()
            .chain(&combined)
            .all(|p| p.used_backup && !p.used_primary)
    );
    // 95 to 100 before midnight plus 8 after the verified reset.
    assert_eq!(split.iter().map(|b| b.value.unwrap()).sum::<f64>(), 13.0);
    assert_eq!(combined[0].value, Some(13.0));
}
