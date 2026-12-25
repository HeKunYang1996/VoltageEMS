//! Database operations for alert_rule, alert and alert_event tables.
//!
//! Uses runtime SQLx queries (no compile-time macros) as required by project conventions.

use anyhow::{Context, Result};
use chrono::{TimeZone, Utc};
use serde::Serialize;
use sqlx::{QueryBuilder, Sqlite, SqlitePool};
use tracing::{debug, info};

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;

use crate::device_names::{self, DeviceNames};
use crate::models::{
    Alert, AlertEvent, AlertQueryParams, AlertRule, AlertRuleView, EventQueryParams, PagedData,
    RuleQueryParams, resolve_pagination,
};

#[derive(Serialize)]
pub struct AlertOverview {
    pub levels: [i64; 3],
    pub other: i64,
    pub unassigned: i64,
    pub devices: Vec<AlertRank>,
}

#[derive(Serialize)]
pub struct AlertRank {
    pub instance_id: i64,
    pub name: String,
    pub total: i64,
    pub critical: i64,
    pub is_deleted: Option<bool>,
    pub device_version: String,
}

#[derive(sqlx::FromRow)]
struct OverviewRow {
    instance_id: Option<i64>,
    name: Option<String>,
    level: Option<i64>,
    total: i64,
    extra: i64,
    is_deleted: Option<bool>,
    device_version: Option<String>,
}

async fn has_instance_registry(pool: &SqlitePool) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('instances') WHERE name = 'created_at')",
    )
    .fetch_one(pool)
    .await?)
}

fn alert_episode_ctes(registry_available: bool) -> String {
    let inventory = if registry_available {
        "SELECT instance_id, created_at FROM instances"
    } else {
        "SELECT NULL AS instance_id, NULL AS created_at WHERE 0"
    };
    include_str!("alert_episodes.sql").replace("__inventory_query__", inventory)
}

pub async fn alert_overview(pool: &SqlitePool, start: i64, end: i64) -> Result<AlertOverview> {
    let registry_available = has_instance_registry(pool).await?;
    let sql = format!(
        "WITH time_bounds AS (SELECT ?1 AS start_at, ?2 AS end_at) {}, {}",
        alert_episode_ctes(registry_available),
        include_str!("alert_overview.sql")
    );
    let rows = sqlx::query_as::<_, OverviewRow>(&sql)
        .bind(start)
        .bind(end)
        .bind(registry_available)
        .fetch_all(pool)
        .await?;
    let mut result = AlertOverview {
        levels: [0; 3],
        other: 0,
        unassigned: 0,
        devices: Vec::new(),
    };
    for row in rows {
        if let Some(instance_id) = row.instance_id {
            result.devices.push(AlertRank {
                instance_id,
                name: row.name.unwrap_or_else(|| "Unnamed device".to_owned()),
                total: row.total,
                critical: row.extra,
                is_deleted: row.is_deleted,
                device_version: row.device_version.unwrap_or_else(|| "legacy".to_owned()),
            });
        } else {
            match row.level {
                Some(level @ 1..=3) => result.levels[level as usize - 1] = row.total,
                _ => result.other += row.total,
            }
            result.unassigned += row.extra;
        }
    }
    Ok(result)
}

// ============================================================================
// Schema creation
// ============================================================================

// History keeps the original rule ID and snapshot after the rule is deleted.
const ALERT_EVENT_SCHEMA: &str = r#"
        CREATE TABLE IF NOT EXISTS alert_event (
            id              INTEGER PRIMARY KEY AUTOINCREMENT,
            rule_id         INTEGER,
            rule_snapshot   TEXT,
            service_type    TEXT,
            channel_id      INTEGER,
            data_type       TEXT,
            point_id        INTEGER,
            rule_name       TEXT,
            warning_level   INTEGER,
            operator        TEXT,
            threshold_value REAL,
            device_name     TEXT,
            point_name      TEXT,
            unit            TEXT,
            trigger_value   REAL,
            recovery_value  REAL,
            event_type      TEXT    NOT NULL,
            triggered_at    INTEGER,
            recovered_at    INTEGER,
            duration        INTEGER
        )
"#;

const ALERT_EVENT_COLUMNS: &str = "id, rule_id, rule_snapshot, service_type, channel_id, \
    data_type, point_id, rule_name, warning_level, operator, threshold_value, \
    device_name, point_name, unit, trigger_value, recovery_value, event_type, \
    triggered_at, recovered_at, duration";

pub async fn create_tables(pool: &SqlitePool) -> Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS alert_rule (
            id           INTEGER PRIMARY KEY AUTOINCREMENT,
            service_type TEXT    NOT NULL,
            channel_id   INTEGER NOT NULL,
            data_type    TEXT    NOT NULL,
            point_id     INTEGER NOT NULL,
            rule_name    TEXT    NOT NULL,
            warning_level INTEGER NOT NULL DEFAULT 2,
            operator     TEXT    NOT NULL,
            value        REAL    NOT NULL,
            enabled      INTEGER NOT NULL DEFAULT 1,
            description  TEXT,
            created_at   INTEGER NOT NULL,
            updated_at   INTEGER NOT NULL
        )
        "#,
    )
    .execute(pool)
    .await
    .context("create alert_rule table")?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS alert (
            id              INTEGER PRIMARY KEY AUTOINCREMENT,
            rule_id         INTEGER,
            rule_snapshot   TEXT,
            service_type    TEXT,
            channel_id      INTEGER,
            data_type       TEXT,
            point_id        INTEGER,
            rule_name       TEXT,
            warning_level   INTEGER,
            operator        TEXT,
            threshold_value REAL,
            current_value   REAL,
            device_name     TEXT,
            point_name      TEXT,
            unit            TEXT,
            status          TEXT    NOT NULL DEFAULT 'active',
            triggered_at    INTEGER NOT NULL,
            FOREIGN KEY (rule_id) REFERENCES alert_rule(id)
        )
        "#,
    )
    .execute(pool)
    .await
    .context("create alert table")?;
    add_column_if_missing(pool, "alert", "device_name", "TEXT").await?;
    add_column_if_missing(pool, "alert", "point_name", "TEXT").await?;
    add_column_if_missing(pool, "alert", "unit", "TEXT").await?;

    sqlx::query(ALERT_EVENT_SCHEMA)
        .execute(pool)
        .await
        .context("create alert_event table")?;
    add_column_if_missing(pool, "alert_event", "device_name", "TEXT").await?;
    add_column_if_missing(pool, "alert_event", "point_name", "TEXT").await?;
    add_column_if_missing(pool, "alert_event", "unit", "TEXT").await?;

    migrate_alert_event_rule_reference(pool).await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_alert_event_triggered_at ON alert_event(triggered_at)",
    )
    .execute(pool)
    .await?;

    info!("Alert tables ready");
    Ok(())
}

/// Remove the old live-rule dependency without losing historical IDs, snapshots,
/// indexes, triggers or the AUTOINCREMENT high-water mark.
async fn migrate_alert_event_rule_reference(pool: &SqlitePool) -> Result<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let has_rule_fk: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_list('alert_event') WHERE \"table\" = 'alert_rule')",
    )
    .fetch_one(&mut *tx)
    .await?;
    if !has_rule_fk {
        tx.commit().await?;
        return Ok(());
    }

    let schema_objects: Vec<String> = sqlx::query_scalar(
        "SELECT sql FROM sqlite_master WHERE tbl_name = 'alert_event' \
         AND type IN ('index', 'trigger') AND sql IS NOT NULL",
    )
    .fetch_all(&mut *tx)
    .await?;
    let sequence: Option<i64> =
        sqlx::query_scalar("SELECT seq FROM sqlite_sequence WHERE name = 'alert_event'")
            .fetch_optional(&mut *tx)
            .await?;
    sqlx::query(&ALERT_EVENT_SCHEMA.replace("IF NOT EXISTS alert_event", "alert_event_new"))
        .execute(&mut *tx)
        .await?;
    sqlx::query(&format!(
        "INSERT INTO alert_event_new ({ALERT_EVENT_COLUMNS}) \
         SELECT {ALERT_EVENT_COLUMNS} FROM alert_event"
    ))
    .execute(&mut *tx)
    .await?;
    sqlx::query("DROP TABLE alert_event")
        .execute(&mut *tx)
        .await?;
    sqlx::query("ALTER TABLE alert_event_new RENAME TO alert_event")
        .execute(&mut *tx)
        .await?;
    for sql in schema_objects {
        sqlx::query(&sql).execute(&mut *tx).await?;
    }
    if let Some(sequence) = sequence {
        sqlx::query("UPDATE sqlite_sequence SET seq = MAX(seq, ?) WHERE name = 'alert_event'")
            .bind(sequence)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    info!("Migrated alert history to retain events independently of live rules");
    Ok(())
}

/// Idempotent `ALTER TABLE ... ADD COLUMN` for databases created before a
/// column existed. `CREATE TABLE IF NOT EXISTS` above only applies the new
/// column shape to brand-new installs; existing `voltage.db` files need this
/// to pick it up. `table`/`column`/`sql_type` are always fixed literals from
/// call sites in this file, never user input, so building the SQL with
/// `format!` here is safe.
async fn add_column_if_missing(
    pool: &SqlitePool,
    table: &str,
    column: &str,
    sql_type: &str,
) -> Result<()> {
    let has_column: bool = sqlx::query_scalar(&format!(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('{table}') WHERE name = ?"
    ))
    .bind(column)
    .fetch_one(pool)
    .await
    .with_context(|| format!("check column {}.{}", table, column))?;

    if !has_column {
        sqlx::query(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {sql_type}"
        ))
        .execute(pool)
        .await
        .with_context(|| format!("add column {}.{}", table, column))?;
        info!("Migration: added {}.{} column", table, column);
    }
    Ok(())
}

// ============================================================================
// AlertRule CRUD
// ============================================================================

#[allow(clippy::too_many_arguments)]
pub async fn insert_rule(
    db: impl sqlx::SqliteExecutor<'_>,
    service_type: &str,
    channel_id: i64,
    data_type: &str,
    point_id: i64,
    rule_name: &str,
    warning_level: i64,
    operator: &str,
    value: f64,
    enabled: bool,
    description: Option<&str>,
) -> Result<i64> {
    let now = Utc::now().timestamp();
    let enabled_int: i64 = if enabled { 1 } else { 0 };

    let id = sqlx::query_scalar::<_, i64>(
        r#"
        INSERT INTO alert_rule
            (service_type, channel_id, data_type, point_id, rule_name, warning_level,
             operator, value, enabled, description, created_at, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        RETURNING id
        "#,
    )
    .bind(service_type)
    .bind(channel_id)
    .bind(data_type)
    .bind(point_id)
    .bind(rule_name)
    .bind(warning_level)
    .bind(operator)
    .bind(value)
    .bind(enabled_int)
    .bind(description)
    .bind(now)
    .bind(now)
    .fetch_one(db)
    .await
    .context("insert alert_rule")?;

    debug!("Created rule id={}", id);
    Ok(id)
}

pub async fn get_rule_by_id(
    db: impl sqlx::SqliteExecutor<'_>,
    id: i64,
) -> Result<Option<AlertRule>> {
    let row = sqlx::query_as::<_, AlertRule>("SELECT * FROM alert_rule WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
        .context("get rule by id")?;
    Ok(row)
}

/// Resolves and attaches `device_name`/`point_name`/`unit` to each rule.
/// Live join (see `AlertRuleView` doc comment) — one query per rule, which
/// is fine for the admin-facing, paginated (max 200 rows) rule list.
pub async fn attach_rule_names(pool: &SqlitePool, rules: Vec<AlertRule>) -> Vec<AlertRuleView> {
    let mut views = Vec::with_capacity(rules.len());
    for rule in rules {
        let names: DeviceNames = device_names::resolve_for_rule(pool, &rule).await;
        views.push(AlertRuleView {
            rule,
            device_name: names.device_name,
            point_name: names.point_name,
            unit: names.unit,
        });
    }
    views
}

pub async fn list_rules(
    pool: &SqlitePool,
    params: &RuleQueryParams,
) -> Result<PagedData<AlertRuleView>> {
    let mut cond_strings: Vec<String> = Vec::new();

    // keyword: fuzzy match across rule_name, description, channel_id, point_id
    if params.keyword.is_some() {
        cond_strings.push(
            "(rule_name LIKE ? OR COALESCE(description,'') LIKE ? \
             OR CAST(channel_id AS TEXT) LIKE ? OR CAST(point_id AS TEXT) LIKE ?)"
                .to_string(),
        );
    }
    if params.service_type.is_some() {
        cond_strings.push("service_type = ?".to_string());
    }
    if params.channel_id.is_some() {
        cond_strings.push("channel_id = ?".to_string());
    }
    if params.data_type.is_some() {
        cond_strings.push("data_type = ?".to_string());
    }
    if params.enabled.is_some() {
        cond_strings.push("enabled = ?".to_string());
    }
    if params.warning_level.is_some() {
        cond_strings.push("warning_level = ?".to_string());
    }

    let where_clause = if cond_strings.is_empty() {
        "1=1".to_string()
    } else {
        cond_strings.join(" AND ")
    };

    let count_sql = format!("SELECT COUNT(*) FROM alert_rule WHERE {}", where_clause);
    let data_sql = format!(
        "SELECT * FROM alert_rule WHERE {} ORDER BY id ASC LIMIT ? OFFSET ?",
        where_clause
    );

    // Bind parameters helper closure
    macro_rules! bind_params {
        ($q:expr_2021) => {{
            let mut q = $q;
            if let Some(ref kw) = params.keyword {
                let pat = format!("%{}%", kw);
                q = q
                    .bind(pat.clone())
                    .bind(pat.clone())
                    .bind(pat.clone())
                    .bind(pat);
            }
            if let Some(ref v) = params.service_type {
                q = q.bind(v.clone());
            }
            if let Some(v) = params.channel_id {
                q = q.bind(v);
            }
            if let Some(ref v) = params.data_type {
                q = q.bind(v.clone());
            }
            if let Some(v) = params.enabled {
                q = q.bind(if v { 1i64 } else { 0i64 });
            }
            if let Some(v) = params.warning_level {
                q = q.bind(v);
            }
            q
        }};
    }

    let (eff_limit, offset, page, page_size) =
        resolve_pagination(params.page, params.page_size, params.skip, params.limit);

    let total: i64 = bind_params!(sqlx::query_scalar::<_, i64>(&count_sql))
        .fetch_one(pool)
        .await
        .context("count rules")?;

    let list: Vec<AlertRule> = bind_params!(sqlx::query_as::<_, AlertRule>(&data_sql))
        .bind(eff_limit)
        .bind(offset)
        .fetch_all(pool)
        .await
        .context("list rules")?;
    let list = attach_rule_names(pool, list).await;

    Ok(PagedData {
        total,
        list,
        page,
        page_size,
    })
}

pub async fn get_rules_by_channel(pool: &SqlitePool, channel_id: i64) -> Result<Vec<AlertRule>> {
    sqlx::query_as::<_, AlertRule>("SELECT * FROM alert_rule WHERE channel_id = ? ORDER BY id DESC")
        .bind(channel_id)
        .fetch_all(pool)
        .await
        .context("get rules by channel")
}

/// Check whether a rule with the given name already exists (case-insensitive).
pub async fn find_rule_by_name(
    db: impl sqlx::SqliteExecutor<'_>,
    rule_name: &str,
) -> Result<Option<AlertRule>> {
    sqlx::query_as::<_, AlertRule>(
        "SELECT * FROM alert_rule WHERE LOWER(rule_name) = LOWER(?) LIMIT 1",
    )
    .bind(rule_name)
    .fetch_optional(db)
    .await
    .context("find rule by name")
}

/// Check whether a rule already exists for the given (service_type, channel_id, data_type, point_id)
/// combination. Includes disabled rules; editing can exclude the current rule.
pub async fn find_rule_by_point(
    db: impl sqlx::SqliteExecutor<'_>,
    service_type: &str,
    channel_id: i64,
    data_type: &str,
    point_id: i64,
    exclude_id: Option<i64>,
) -> Result<Option<AlertRule>> {
    sqlx::query_as::<_, AlertRule>(
        "SELECT * FROM alert_rule WHERE service_type = ? AND channel_id = ? AND data_type = ? AND point_id = ? AND (? IS NULL OR id != ?) LIMIT 1",
    )
    .bind(service_type)
    .bind(channel_id)
    .bind(data_type)
    .bind(point_id)
    .bind(exclude_id)
    .bind(exclude_id)
    .fetch_optional(db)
    .await
    .context("find rule by point")
}

pub async fn get_all_enabled_rules(pool: &SqlitePool) -> Result<Vec<AlertRule>> {
    sqlx::query_as::<_, AlertRule>("SELECT * FROM alert_rule WHERE enabled = 1 ORDER BY id ASC")
        .fetch_all(pool)
        .await
        .context("get enabled rules")
}

#[allow(clippy::too_many_arguments)]
pub async fn update_rule(
    db: impl sqlx::SqliteExecutor<'_>,
    id: i64,
    service_type: Option<&str>,
    channel_id: Option<i64>,
    data_type: Option<&str>,
    point_id: Option<i64>,
    rule_name: Option<&str>,
    warning_level: Option<i64>,
    operator: Option<&str>,
    value: Option<f64>,
    enabled: Option<bool>,
    description: Option<Option<&str>>,
) -> Result<bool> {
    let now = Utc::now().timestamp();
    let mut set_clauses: Vec<String> = Vec::new();

    if service_type.is_some() {
        set_clauses.push("service_type = ?".into());
    }
    if channel_id.is_some() {
        set_clauses.push("channel_id = ?".into());
    }
    if data_type.is_some() {
        set_clauses.push("data_type = ?".into());
    }
    if point_id.is_some() {
        set_clauses.push("point_id = ?".into());
    }
    if rule_name.is_some() {
        set_clauses.push("rule_name = ?".into());
    }
    if warning_level.is_some() {
        set_clauses.push("warning_level = ?".into());
    }
    if operator.is_some() {
        set_clauses.push("operator = ?".into());
    }
    if value.is_some() {
        set_clauses.push("value = ?".into());
    }
    if enabled.is_some() {
        set_clauses.push("enabled = ?".into());
    }
    if description.is_some() {
        set_clauses.push("description = ?".into());
    }

    if set_clauses.is_empty() {
        return Ok(false);
    }

    set_clauses.push("updated_at = ?".into());
    let sql = format!(
        "UPDATE alert_rule SET {} WHERE id = ?",
        set_clauses.join(", ")
    );

    let mut q = sqlx::query(&sql);
    if let Some(v) = service_type {
        q = q.bind(v);
    }
    if let Some(v) = channel_id {
        q = q.bind(v);
    }
    if let Some(v) = data_type {
        q = q.bind(v);
    }
    if let Some(v) = point_id {
        q = q.bind(v);
    }
    if let Some(v) = rule_name {
        q = q.bind(v);
    }
    if let Some(v) = warning_level {
        q = q.bind(v);
    }
    if let Some(v) = operator {
        q = q.bind(v);
    }
    if let Some(v) = value {
        q = q.bind(v);
    }
    if let Some(v) = enabled {
        q = q.bind(if v { 1i64 } else { 0i64 });
    }
    if let Some(v) = description {
        q = q.bind(v);
    }
    q = q.bind(now).bind(id);

    let result = q.execute(db).await.context("update rule")?;
    Ok(result.rows_affected() > 0)
}

pub async fn set_rule_enabled(pool: &SqlitePool, id: i64, enabled: bool) -> Result<bool> {
    let now = Utc::now().timestamp();
    let result = sqlx::query("UPDATE alert_rule SET enabled = ?, updated_at = ? WHERE id = ?")
        .bind(if enabled { 1i64 } else { 0i64 })
        .bind(now)
        .bind(id)
        .execute(pool)
        .await
        .context("set rule enabled")?;
    Ok(result.rows_affected() > 0)
}

/// Resolve active alerts and delete the rule in one transaction. The caller
/// broadcasts recoveries only after the transaction has committed.
pub async fn delete_rule(pool: &SqlitePool, id: i64) -> Result<Option<Vec<Alert>>> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let resolved = resolve_alerts_by_rule_id_tx(&mut tx, id).await?;
    let result = sqlx::query("DELETE FROM alert_rule WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await
        .context("delete rule")?;
    tx.commit().await.context("commit delete rule")?;
    Ok((result.rows_affected() > 0).then_some(resolved))
}

// ============================================================================
// Alert CRUD
// ============================================================================

pub async fn get_alert_by_id(pool: &SqlitePool, id: i64) -> Result<Option<Alert>> {
    sqlx::query_as::<_, Alert>("SELECT * FROM alert WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .context("get alert by id")
}

pub async fn get_alert_by_rule_id(pool: &SqlitePool, rule_id: i64) -> Result<Option<Alert>> {
    sqlx::query_as::<_, Alert>("SELECT * FROM alert WHERE rule_id = ? LIMIT 1")
        .bind(rule_id)
        .fetch_optional(pool)
        .await
        .context("get alert by rule_id")
}

pub async fn get_all_active_alerts(pool: &SqlitePool) -> Result<Vec<Alert>> {
    sqlx::query_as::<_, Alert>(
        "SELECT * FROM alert WHERE status = 'active' ORDER BY warning_level DESC, triggered_at DESC",
    )
    .fetch_all(pool)
    .await
    .context("get all active alerts")
}

pub async fn list_alerts(pool: &SqlitePool, params: &AlertQueryParams) -> Result<PagedData<Alert>> {
    let mut cond_strings: Vec<String> = Vec::new();
    cond_strings.push("status = 'active'".to_string());

    if params.service_type.is_some() {
        cond_strings.push("service_type = ?".to_string());
    }
    if params.channel_id.is_some() {
        cond_strings.push("channel_id = ?".to_string());
    }
    if params.warning_level.is_some() {
        cond_strings.push("warning_level = ?".to_string());
    }
    if params.keyword.is_some() {
        cond_strings.push(
            "(rule_name LIKE ? OR CAST(channel_id AS TEXT) LIKE ? OR CAST(point_id AS TEXT) LIKE ?)"
                .to_string(),
        );
    }

    let where_clause = cond_strings.join(" AND ");
    let count_sql = format!("SELECT COUNT(*) FROM alert WHERE {}", where_clause);
    let data_sql = format!(
        "SELECT * FROM alert WHERE {} ORDER BY warning_level DESC, triggered_at DESC LIMIT ? OFFSET ?",
        where_clause
    );

    macro_rules! bind_alert_params {
        ($q:expr_2021) => {{
            let mut q = $q;
            if let Some(ref v) = params.service_type {
                q = q.bind(v.clone());
            }
            if let Some(v) = params.channel_id {
                q = q.bind(v);
            }
            if let Some(v) = params.warning_level {
                q = q.bind(v);
            }
            if let Some(ref k) = params.keyword {
                let pat = format!("%{}%", k);
                q = q.bind(pat.clone()).bind(pat.clone()).bind(pat);
            }
            q
        }};
    }

    let total: i64 = bind_alert_params!(sqlx::query_scalar::<_, i64>(&count_sql))
        .fetch_one(pool)
        .await
        .context("count alerts")?;

    let (eff_limit, offset, page, page_size) =
        resolve_pagination(params.page, params.page_size, params.skip, params.limit);

    let list: Vec<Alert> = bind_alert_params!(sqlx::query_as::<_, Alert>(&data_sql))
        .bind(eff_limit)
        .bind(offset)
        .fetch_all(pool)
        .await
        .context("list alerts")?;

    Ok(PagedData {
        total,
        list,
        page,
        page_size,
    })
}

/// Inserts a new active alert, resolving and permanently baking in the
/// device/point names at this moment (see `device_names::resolve_for_rule`
/// and the `Alert::device_name` doc comment for why this is a snapshot, not
/// a live join).
pub async fn insert_alert(pool: &SqlitePool, rule: &AlertRule, current_value: f64) -> Result<i64> {
    let now = Utc::now().timestamp();
    let names = device_names::resolve_for_rule(pool, rule).await;
    let snapshot = rule.snapshot(
        names.device_name_ref(),
        names.point_name_ref(),
        names.unit_ref(),
        names.instance_created_at.as_deref(),
    );

    let id = sqlx::query_scalar::<_, i64>(
        r#"
        INSERT INTO alert
            (rule_id, rule_snapshot, service_type, channel_id, data_type, point_id,
             rule_name, warning_level, operator, threshold_value, current_value,
             device_name, point_name, unit,
             status, triggered_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'active', ?)
        RETURNING id
        "#,
    )
    .bind(rule.id)
    .bind(&snapshot)
    .bind(&rule.service_type)
    .bind(rule.channel_id)
    .bind(&rule.data_type)
    .bind(rule.point_id)
    .bind(&rule.rule_name)
    .bind(rule.warning_level)
    .bind(&rule.operator)
    .bind(rule.value)
    .bind(current_value)
    .bind(&names.device_name)
    .bind(&names.point_name)
    .bind(&names.unit)
    .bind(now)
    .fetch_one(pool)
    .await
    .context("insert alert")?;

    Ok(id)
}

pub async fn update_alert_value(
    pool: &SqlitePool,
    alert_id: i64,
    current_value: f64,
) -> Result<()> {
    sqlx::query("UPDATE alert SET current_value = ? WHERE id = ?")
        .bind(current_value)
        .bind(alert_id)
        .execute(pool)
        .await
        .context("update alert value")?;
    Ok(())
}

/// Resolves an alert: inserts an alert_event record then deletes the alert row.
pub async fn resolve_alert(pool: &SqlitePool, alert: &Alert, recovery_value: f64) -> Result<i64> {
    let now = Utc::now().timestamp();
    let duration = now - alert.triggered_at;

    let mut tx = pool.begin().await.context("begin transaction")?;

    let event_id = sqlx::query_scalar::<_, i64>(
        r#"
        INSERT INTO alert_event
            (rule_id, rule_snapshot, service_type, channel_id, data_type, point_id,
             rule_name, warning_level, operator, threshold_value,
             device_name, point_name, unit,
             trigger_value, recovery_value, event_type,
             triggered_at, recovered_at, duration)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'recovery', ?, ?, ?)
        RETURNING id
        "#,
    )
    .bind(alert.rule_id)
    .bind(&alert.rule_snapshot)
    .bind(&alert.service_type)
    .bind(alert.channel_id)
    .bind(&alert.data_type)
    .bind(alert.point_id)
    .bind(&alert.rule_name)
    .bind(alert.warning_level)
    .bind(&alert.operator)
    .bind(alert.threshold_value)
    .bind(&alert.device_name)
    .bind(&alert.point_name)
    .bind(&alert.unit)
    .bind(alert.current_value)
    .bind(recovery_value)
    .bind(alert.triggered_at)
    .bind(now)
    .bind(duration)
    .fetch_one(&mut *tx)
    .await
    .context("insert alert_event")?;

    sqlx::query("DELETE FROM alert WHERE id = ?")
        .bind(alert.id)
        .execute(&mut *tx)
        .await
        .context("delete alert")?;

    tx.commit().await.context("commit resolve_alert")?;
    Ok(event_id)
}

/// Resolves all alerts for a rule (used when rule is disabled or deleted).
/// Returns the list of resolved alert IDs.
pub async fn resolve_alerts_by_rule_id(pool: &SqlitePool, rule_id: i64) -> Result<Vec<Alert>> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let alerts = resolve_alerts_by_rule_id_tx(&mut tx, rule_id).await?;
    tx.commit().await.context("commit bulk resolve")?;
    Ok(alerts)
}

async fn resolve_alerts_by_rule_id_tx(
    conn: &mut sqlx::SqliteConnection,
    rule_id: i64,
) -> Result<Vec<Alert>> {
    let alerts = sqlx::query_as::<_, Alert>("SELECT * FROM alert WHERE rule_id = ?")
        .bind(rule_id)
        .fetch_all(&mut *conn)
        .await
        .context("get alerts by rule_id")?;

    if alerts.is_empty() {
        return Ok(Vec::new());
    }

    let now = Utc::now().timestamp();
    for alert in &alerts {
        let duration = now - alert.triggered_at;

        sqlx::query(
            r#"
            INSERT INTO alert_event
                (rule_id, rule_snapshot, service_type, channel_id, data_type, point_id,
                 rule_name, warning_level, operator, threshold_value,
                 device_name, point_name, unit,
                 trigger_value, recovery_value, event_type,
                 triggered_at, recovered_at, duration)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, 'recovery', ?, ?, ?)
            "#,
        )
        .bind(alert.rule_id)
        .bind(&alert.rule_snapshot)
        .bind(&alert.service_type)
        .bind(alert.channel_id)
        .bind(&alert.data_type)
        .bind(alert.point_id)
        .bind(&alert.rule_name)
        .bind(alert.warning_level)
        .bind(&alert.operator)
        .bind(alert.threshold_value)
        .bind(&alert.device_name)
        .bind(&alert.point_name)
        .bind(&alert.unit)
        .bind(alert.current_value)
        .bind(alert.triggered_at)
        .bind(now)
        .bind(duration)
        .execute(&mut *conn)
        .await
        .context("insert alert_event in bulk resolve")?;

        sqlx::query("DELETE FROM alert WHERE id = ?")
            .bind(alert.id)
            .execute(&mut *conn)
            .await
            .context("delete alert in bulk resolve")?;
    }

    Ok(alerts)
}

// ============================================================================
// AlertEvent queries
// ============================================================================

fn event_query<'q>(
    select: &'static str,
    params: &'q EventQueryParams,
    registry_available: bool,
) -> QueryBuilder<'q, Sqlite> {
    let mut query = if params.overview {
        let mut query = QueryBuilder::new("WITH time_bounds AS (SELECT ");
        query.push_bind(params.start_time.unwrap_or(i64::MIN)).push(" AS start_at, ")
            .push_bind(params.end_time_exclusive.unwrap_or(i64::MAX)).push(" AS end_at) ")
            .push(alert_episode_ctes(registry_available))
            .push(r#", overview_events AS (
                SELECT CASE WHEN e.active = 1 THEN -e.id ELSE e.id END AS id,
                       COALESCE(e.rule_id, 0) AS rule_id, COALESCE(e.rule_snapshot, '{}') AS rule_snapshot,
                       COALESCE(e.service_type, '') AS service_type, COALESCE(e.channel_id, 0) AS channel_id,
                       COALESCE(e.data_type, '') AS data_type, COALESCE(e.point_id, 0) AS point_id,
                       COALESCE(h.rule_name, a.rule_name, '') AS rule_name,
                       COALESCE(e.warning_level, 0) AS warning_level,
                       COALESCE(h.operator, a.operator, '') AS operator,
                       CAST(COALESCE(h.threshold_value, a.threshold_value, 0.0) AS REAL) AS threshold_value,
                       e.device_name, COALESCE(h.point_name, a.point_name) AS point_name,
                       COALESCE(h.unit, a.unit) AS unit,
                       CAST(COALESCE(h.trigger_value, a.current_value) AS REAL) AS trigger_value,
                       CAST(h.recovery_value AS REAL) AS recovery_value,
                       COALESCE(h.event_type, 'trigger') AS event_type,
                       e.triggered_at, e.recovered_at, h.duration, e.device_version
                FROM episodes e LEFT JOIN alert a ON e.active = 1 AND a.id = e.id
                LEFT JOIN alert_event h ON e.active = 0 AND h.id = e.id
            ) "#).push(select).push(" FROM overview_events WHERE 1 = 1");
        query
    } else {
        let mut query = QueryBuilder::new(select);
        query.push(" FROM alert_event WHERE 1 = 1");
        query
    };
    if let Some(keyword) = &params.keyword {
        let pattern = format!("%{keyword}%");
        query
            .push(" AND (rule_name LIKE ")
            .push_bind(pattern.clone())
            .push(" OR CAST(channel_id AS TEXT) LIKE ")
            .push_bind(pattern.clone())
            .push(" OR CAST(point_id AS TEXT) LIKE ")
            .push_bind(pattern)
            .push(")");
    }
    if let Some(rule_id) = params.rule_id {
        query.push(" AND rule_id = ").push_bind(rule_id);
    }
    if let Some(event_type) = &params.event_type {
        query.push(" AND event_type = ").push_bind(event_type);
    }
    if let Some(service_type) = &params.service_type {
        query.push(" AND service_type = ").push_bind(service_type);
    }
    if let Some(channel_id) = params.channel_id {
        query.push(" AND channel_id = ").push_bind(channel_id);
    }
    if let Some(warning_level) = params.warning_level {
        query.push(" AND warning_level = ").push_bind(warning_level);
    }
    if let Some(start_time) = params.start_time {
        query.push(" AND triggered_at >= ").push_bind(start_time);
    }
    if let Some(end_time) = params.end_time {
        query.push(" AND triggered_at <= ").push_bind(end_time);
    }
    if let Some(end_time) = params.end_time_exclusive {
        query.push(" AND triggered_at < ").push_bind(end_time);
    }
    if let Some(version) = &params.device_version {
        if params.overview {
            query
                .push(" AND service_type = 'inst' AND device_version = ")
                .push_bind(version);
            return query;
        }
        // Use the same lifetime selection as Overview. Legacy alerts are tied
        // to the current incarnation only when their trigger falls within it.
        query.push(r#" AND service_type = 'inst' AND COALESCE(
            CASE WHEN json_valid(rule_snapshot) THEN json_extract(rule_snapshot, '$.instance_created_at') END, "#);
        if registry_available {
            query.push(
                "(SELECT created_at FROM instances WHERE instance_id = alert_event.channel_id
                AND unixepoch(created_at) <= alert_event.triggered_at), ",
            );
        }
        query.push("'legacy') = ").push_bind(version);
    }
    query
}

const EVENT_ORDER: &str = " ORDER BY triggered_at DESC, id DESC";

pub async fn list_events(
    pool: &SqlitePool,
    params: &EventQueryParams,
) -> Result<PagedData<AlertEvent>> {
    let (limit, offset, page, page_size) =
        resolve_pagination(params.page, params.page_size, params.skip, params.limit);
    let registry_available =
        (params.overview || params.device_version.is_some()) && has_instance_registry(pool).await?;
    let mut tx = pool.begin().await?;
    let total = event_query("SELECT COUNT(*)", params, registry_available)
        .build_query_scalar()
        .fetch_one(&mut *tx)
        .await
        .context("count events")?;

    let list = event_query("SELECT *", params, registry_available)
        .push(EVENT_ORDER)
        .push(" LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset)
        .build_query_as()
        .fetch_all(&mut *tx)
        .await
        .context("list events")?;
    tx.commit().await?;

    Ok(PagedData {
        total,
        list,
        page,
        page_size,
    })
}

pub async fn get_all_events_for_export(
    pool: &SqlitePool,
    params: &EventQueryParams,
) -> Result<Vec<AlertEvent>> {
    let registry_available =
        (params.overview || params.device_version.is_some()) && has_instance_registry(pool).await?;
    event_query("SELECT *", params, registry_available)
        .push(EVENT_ORDER)
        .build_query_as()
        .fetch_all(pool)
        .await
        .context("export events")
}

// ============================================================================
// Statistics
// ============================================================================

#[derive(Debug, Default)]
pub struct AlarmCounts {
    pub total: i64,
    pub low: i64,
    pub medium: i64,
    pub high: i64,
}

pub async fn get_active_alarm_counts(pool: &SqlitePool) -> Result<AlarmCounts> {
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM alert WHERE status = 'active'")
        .fetch_one(pool)
        .await
        .unwrap_or(0);

    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT warning_level, COUNT(*) FROM alert WHERE status = 'active' GROUP BY warning_level",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let mut counts = AlarmCounts {
        total,
        ..Default::default()
    };
    for (level, cnt) in rows {
        match level {
            1 => counts.low = cnt,
            2 => counts.medium = cnt,
            3 => counts.high = cnt,
            _ => {},
        }
    }
    Ok(counts)
}

pub async fn get_statistics(pool: &SqlitePool) -> Result<serde_json::Value> {
    let counts = get_active_alarm_counts(pool).await?;

    let today_events: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM alert_event WHERE triggered_at >= ?")
            .bind(today_start_timestamp())
            .fetch_one(pool)
            .await
            .unwrap_or(0);

    Ok(serde_json::json!({
        "active_count": counts.total,
        "by_level": {
            "1": counts.low,
            "2": counts.medium,
            "3": counts.high,
        },
        "today_events": today_events,
    }))
}

fn today_start_timestamp() -> i64 {
    let now = chrono::Local::now();
    let Some(today) = now.date_naive().and_hms_opt(0, 0, 0) else {
        return now.timestamp();
    };
    chrono::Local
        .from_local_datetime(&today)
        .single()
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|| now.timestamp())
}
