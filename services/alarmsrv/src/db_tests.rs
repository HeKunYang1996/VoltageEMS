use super::*;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn pool() -> SqlitePool {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(":memory:")
                .foreign_keys(true),
        )
        .await
        .unwrap();
    create_tables(&pool).await.unwrap();
    pool
}

async fn rule(pool: &SqlitePool) -> AlertRule {
    let id = insert_rule(
        pool,
        "inst",
        1,
        "M",
        1,
        "Temperature",
        2,
        ">",
        30.0,
        true,
        None,
    )
    .await
    .unwrap();
    get_rule_by_id(pool, id).await.unwrap().unwrap()
}

async fn count(pool: &SqlitePool, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn event_list_and_export_share_exact_device_filters() {
    let pool = pool().await;
    sqlx::query(
        "INSERT INTO alert_event
            (id, rule_id, rule_snapshot, service_type, channel_id, data_type, point_id,
             rule_name, warning_level, operator, threshold_value, event_type, triggered_at)
         VALUES
            (1, 1, '{}', 'inst',    12, 'M', 1, 'Power', 2, '>', 30, 'recovery', 100),
            (2, 1, '{}', 'inst',    12, 'M', 1, 'Power', 2, '>', 30, 'recovery', 100),
            (3, 2, '{}', 'inst',   120, 'M', 1, 'Power', 2, '>', 30, 'recovery', 100),
            (4, 3, '{}', 'comsrv',  12, 'T', 1, 'Power', 2, '>', 30, 'recovery', 100),
            (5, 1, '{}', 'inst',    12, 'M', 1, 'Power', 1, '>', 30, 'recovery', 100),
            (6, 1, '{}', 'inst',    12, 'M', 1, 'Power', 2, '>', 30, 'recovery',  99),
            (7, 1, '{}', 'inst',    12, 'M', 1, 'Power', 2, '>', 30, 'recovery', 101)",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut params = EventQueryParams {
        service_type: Some("inst".into()),
        channel_id: Some(12),
        warning_level: Some(2),
        start_time: Some(100),
        end_time: Some(100),
        page: Some(1),
        page_size: Some(1),
        ..Default::default()
    };
    let first = list_events(&pool, &params).await.unwrap();
    assert_eq!(first.total, 2);
    assert_eq!(first.list.iter().map(|row| row.id).collect::<Vec<_>>(), [2]);

    params.page = Some(2);
    let second = list_events(&pool, &params).await.unwrap();
    assert_eq!(second.total, 2);
    assert_eq!(
        second.list.iter().map(|row| row.id).collect::<Vec<_>>(),
        [1]
    );
    let exported = get_all_events_for_export(&pool, &params).await.unwrap();
    assert_eq!(
        exported.iter().map(|row| row.id).collect::<Vec<_>>(),
        [2, 1]
    );
}

#[tokio::test]
async fn delete_rule_preserves_history_and_original_rule_id() {
    let pool = pool().await;
    let rule = rule(&pool).await;
    let alert_id = insert_alert(&pool, &rule, 35.0).await.unwrap();
    let alert = get_alert_by_id(&pool, alert_id).await.unwrap().unwrap();
    resolve_alert(&pool, &alert, 20.0).await.unwrap();
    let before: AlertEvent = sqlx::query_as("SELECT * FROM alert_event")
        .fetch_one(&pool)
        .await
        .unwrap();

    let resolved = delete_rule(&pool, rule.id).await.unwrap().unwrap();
    assert!(resolved.is_empty());
    assert_eq!(count(&pool, "alert_rule").await, 0);
    let after: AlertEvent = sqlx::query_as("SELECT * FROM alert_event")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(after.rule_id, rule.id);
    assert_eq!(
        serde_json::to_value(before).unwrap(),
        serde_json::to_value(after).unwrap()
    );
    assert!(delete_rule(&pool, rule.id).await.unwrap().is_none());
}

#[tokio::test]
async fn delete_rule_resolves_active_alerts_atomically() {
    let pool = pool().await;
    let rule = rule(&pool).await;
    let alert_id = insert_alert(&pool, &rule, 35.0).await.unwrap();

    let resolved = delete_rule(&pool, rule.id).await.unwrap().unwrap();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].id, alert_id);
    assert_eq!(count(&pool, "alert_rule").await, 0);
    assert_eq!(count(&pool, "alert").await, 0);
    assert_eq!(count(&pool, "alert_event").await, 1);
    let event: AlertEvent = sqlx::query_as("SELECT * FROM alert_event")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(event.rule_id, rule.id);
    assert_eq!(event.trigger_value, Some(35.0));
    assert_eq!(event.event_type, "recovery");
}

#[tokio::test]
async fn failed_delete_rolls_back_alert_recovery() {
    let pool = pool().await;
    let rule = rule(&pool).await;
    let alert_id = insert_alert(&pool, &rule, 35.0).await.unwrap();
    sqlx::query(
        "CREATE TRIGGER reject_delete BEFORE DELETE ON alert_rule \
         BEGIN SELECT RAISE(ABORT, 'test delete failure'); END",
    )
    .execute(&pool)
    .await
    .unwrap();

    assert!(delete_rule(&pool, rule.id).await.is_err());
    assert!(get_rule_by_id(&pool, rule.id).await.unwrap().is_some());
    assert!(get_alert_by_id(&pool, alert_id).await.unwrap().is_some());
    assert_eq!(count(&pool, "alert_event").await, 0);
}

async fn legacy_history(pool: &SqlitePool, empty: bool) {
    sqlx::query("DROP TABLE alert_event")
        .execute(pool)
        .await
        .unwrap();
    // Older tables gained name columns through ALTER TABLE, so their column
    // order differs from the current CREATE TABLE definition.
    let old_schema = ALERT_EVENT_SCHEMA
        .replace("            device_name     TEXT,\n", "")
        .replace("            point_name      TEXT,\n", "")
        .replace("            unit            TEXT,\n", "")
        .replace(
            "duration        INTEGER",
            "duration        INTEGER, FOREIGN KEY (rule_id) REFERENCES alert_rule(id)",
        );
    sqlx::query(&old_schema).execute(pool).await.unwrap();
    let rule = rule(pool).await;
    sqlx::query(
        "INSERT INTO alert_event (id, rule_id, rule_snapshot, event_type, triggered_at) \
         VALUES (42, ?, '{\"rule_name\":\"original\"}', 'recovery', 123)",
    )
    .bind(rule.id)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO alert_event (id, event_type) VALUES (90, 'recovery')")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM alert_event WHERE id = 90 OR ?")
        .bind(empty)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("CREATE INDEX idx_history_rule ON alert_event(rule_id)")
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn startup_migrates_legacy_history_without_losing_records_or_indexes() {
    let pool = pool().await;
    legacy_history(&pool, false).await;
    create_tables(&pool).await.unwrap();
    create_tables(&pool).await.unwrap(); // Migration is safe on every startup.

    let record: (i64, i64, String, i64, Option<String>) = sqlx::query_as(
        "SELECT id, rule_id, rule_snapshot, triggered_at, device_name FROM alert_event",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        record,
        (42, 1, "{\"rule_name\":\"original\"}".into(), 123, None)
    );
    let index_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE name = 'idx_history_rule'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(index_count, 1);
    assert!(delete_rule(&pool, 1).await.unwrap().is_some());
    assert_eq!(count(&pool, "alert_event").await, 1);
    let id: i64 =
        sqlx::query_scalar("INSERT INTO alert_event (event_type) VALUES ('recovery') RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(id > 90);
}

#[tokio::test]
async fn migration_preserves_sequence_even_when_history_is_empty() {
    let pool = pool().await;
    legacy_history(&pool, true).await;
    create_tables(&pool).await.unwrap();
    let id: i64 =
        sqlx::query_scalar("INSERT INTO alert_event (event_type) VALUES ('recovery') RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(id > 90);
}

#[tokio::test]
async fn alert_overview_counts_episodes_and_ranks_only_devices() {
    let pool = pool().await;
    let rule = rule(&pool).await;
    sqlx::query(
        "INSERT INTO alert (rule_id, service_type, channel_id, data_type, point_id,
                            warning_level, status, triggered_at)
         VALUES (?1, 'inst', 12, 'M', 1, 2, 'active', 100),
                (?1, 'inst', 13, 'M', 1, 2, 'active', 101)",
    )
    .bind(rule.id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO alert_event (rule_id, service_type, channel_id, data_type, point_id,
                                  device_name, warning_level, event_type, triggered_at, recovered_at)
         VALUES (?1, 'inst',   12, 'M', 1, 'Previous name', 2, 'trigger',  100, NULL),
                (?1, 'inst',   12, 'M', 1, 'Battery',       1, 'recovery', 100, 300),
                (?1, 'inst',   12, 'M', 1, NULL,            2, 'recovery', 150, 155),
                (?1, 'comsrv', 12, 'T', 1, NULL,            3, 'recovery', 100, 160),
                (?1, 'inst',   99, 'M', 1, NULL,            1, 'trigger',   99, NULL),
                (?1, 'inst',   99, 'M', 1, NULL,            1, 'trigger',  200, NULL)",
    )
    .bind(rule.id)
    .execute(&pool)
    .await
    .unwrap();

    let overview = alert_overview(&pool, 100, 200).await.unwrap();
    assert_eq!(overview.levels, [1, 2, 1]);
    assert_eq!(overview.unassigned, 1);
    let ranking: Vec<_> = overview
        .devices
        .iter()
        .map(|row| (row.instance_id, row.name.as_str(), row.total, row.critical))
        .collect();
    assert_eq!(
        ranking,
        [(12, "Battery", 2, 1), (13, "Unnamed device", 1, 0)]
    );
    let filter = |channel_id| EventQueryParams {
        overview: true,
        service_type: Some("inst".into()),
        channel_id: Some(channel_id),
        device_version: Some("legacy".into()),
        start_time: Some(100),
        end_time_exclusive: Some(200),
        page: Some(1),
        page_size: Some(20),
        ..Default::default()
    };
    let recovered = list_events(&pool, &filter(12)).await.unwrap();
    assert_eq!(recovered.total, 2);
    assert_eq!(recovered.list.len(), 2);
    let active = list_events(&pool, &filter(13)).await.unwrap();
    assert_eq!(active.total, 1);
    assert_eq!(active.list[0].event_type, "trigger");
    assert!(active.list[0].recovered_at.is_none());
}

#[tokio::test]
async fn overview_keeps_deleted_device_names_and_separates_reused_ids() {
    let pool = pool().await;
    common::test_utils::schema::init_modsrv_schema(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO instances (instance_id, instance_name, product_name, created_at)
                 VALUES (12, 'Replacement', 'Battery', '2026-12-01 00:00:00')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r#"INSERT INTO alert_event (rule_id, rule_snapshot, service_type, channel_id, data_type, point_id,
                                     device_name, warning_level, event_type, triggered_at)
           VALUES
               (1, '{"instance_created_at":"2026-01-01 00:00:00"}', 'inst', 12, 'M', 1, 'Original',
                1, 'recovery', unixepoch('2026-11-01')),
               (1, '{}', 'inst', 12, 'M', 1, 'Replacement', 2, 'recovery', unixepoch('2026-12-02')),
               (2, '{}', 'inst', 14, 'M', 1, 'Removed', 3, 'recovery', unixepoch('2026-12-03'))"#,
    ).execute(&pool).await.unwrap();
    let overview = alert_overview(&pool, 0, i64::MAX).await.unwrap();
    assert_eq!(overview.levels, [1, 1, 1]);
    let row = |name| {
        overview
            .devices
            .iter()
            .find(|row| row.name == name)
            .unwrap()
    };
    assert_eq!(row("Original").is_deleted, Some(true));
    assert_eq!(row("Removed").is_deleted, Some(true));
    assert_eq!(row("Replacement").is_deleted, Some(false));
    assert_eq!(row("Original").instance_id, row("Replacement").instance_id);
    let history = list_events(
        &pool,
        &EventQueryParams {
            service_type: Some("inst".to_owned()),
            channel_id: Some(12),
            device_version: Some(row("Original").device_version.clone()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(history.total, 1);
    assert_eq!(history.list[0].device_name.as_deref(), Some("Original"));
}
