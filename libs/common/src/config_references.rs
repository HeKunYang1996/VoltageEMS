//! References stored by services that share the configuration database.

use crate::api_types::{ConfigReference, ReferencedConfig};
use sqlx::SqliteConnection;
use std::collections::HashSet;
use voltage_model::PointType;

pub async fn table_exists(db: &mut SqliteConnection, table: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?)",
    )
    .bind(table)
    .fetch_one(db)
    .await
}

pub async fn channel_point_exists(
    db: &mut SqliteConnection,
    channel_id: i64,
    kind: PointType,
    point_id: i64,
) -> sqlx::Result<bool> {
    let table = match kind {
        PointType::Telemetry => "telemetry_points",
        PointType::Signal => "signal_points",
        PointType::Control => "control_points",
        PointType::Adjustment => "adjustment_points",
    };
    sqlx::query_scalar(&format!(
        "SELECT EXISTS(SELECT 1 FROM {table} WHERE channel_id = ? AND point_id = ?)"
    ))
    .bind(channel_id)
    .bind(point_id)
    .fetch_one(db)
    .await
}

pub async fn instance_exists(db: &mut SqliteConnection, id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM instances WHERE instance_id = ?)")
        .bind(id)
        .fetch_one(db)
        .await
}

/// Validate a binding owned by one of the local configuration services.
pub async fn binding_target_exists(
    db: &mut SqliteConnection,
    service: &str,
    device: i64,
    kind: &str,
    point: i64,
) -> sqlx::Result<bool> {
    match (service, kind) {
        ("inst", _) => instance_exists(db, device).await,
        ("comsrv", "online") => {
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM channels WHERE channel_id = ?)")
                .bind(device)
                .fetch_one(db)
                .await
        },
        ("comsrv", kind) => match PointType::from_str(kind) {
            Some(kind) => channel_point_exists(db, device, kind, point).await,
            None => Ok(true),
        },
        _ => Ok(true),
    }
}

/// Find alert bindings and explicit point operands in saved homepage formulas.
/// On a fresh installation either service may not have created its tables yet.
pub async fn point_consumers(
    db: &mut SqliteConnection,
    service: &str,
    device_id: u32,
    target: impl Fn(&str, i64) -> Option<ReferencedConfig>,
) -> sqlx::Result<Vec<ConfigReference>> {
    let mut references = Vec::new();
    if table_exists(db, "alert_rule").await? {
        let rows: Vec<(i64, String, String, i64)> = sqlx::query_as(
            "SELECT id, rule_name, data_type, point_id FROM alert_rule
             WHERE service_type = ? AND channel_id = ? ORDER BY id",
        )
        .bind(service)
        .bind(device_id)
        .fetch_all(&mut *db)
        .await?;
        for (id, name, kind, point_id) in rows {
            if let Some(target) = target(&kind, point_id) {
                references.push(ConfigReference::new(
                    "alarm_rule",
                    id,
                    Some(name),
                    if kind == "online" {
                        "channel_id"
                    } else {
                        "point_id"
                    },
                    target,
                ));
            }
        }
    }

    if table_exists(db, "calculated_points").await? {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT id, name, formula FROM calculated_points WHERE formula IS NOT NULL ORDER BY id",
        )
        .fetch_all(&mut *db)
        .await?;
        for (id, name, formula) in rows {
            let mut seen = HashSet::new();
            for (namespace, owner, kind, point_id) in formula_points(&formula) {
                if namespace == service
                    && owner == device_id
                    && seen.insert((kind, point_id))
                    && let Some(target) = target(kind, i64::from(point_id))
                {
                    references.push(ConfigReference::new(
                        "homepage",
                        id,
                        Some(name.clone()),
                        format!("formula ({namespace}:{owner}:{kind}:{point_id})"),
                        target,
                    ));
                }
            }
        }
    }
    Ok(references)
}

/// Match whole operands in the homepage editor's persisted expression format.
pub fn formula_points(formula: &str) -> impl Iterator<Item = (&str, u32, &str, u32)> {
    formula
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, ':' | '_' | '.')))
        .filter_map(|operand| {
            let mut parts = operand.split(':');
            let namespace = parts.next()?;
            let owner = parts.next()?.parse().ok()?;
            let kind = parts.next()?;
            let point_id = parts.next()?.parse().ok()?;
            let known_kind = match namespace {
                "comsrv" => matches!(kind, "T" | "S" | "C" | "A"),
                "inst" => matches!(kind, "P" | "M" | "A"),
                _ => false,
            };
            (known_kind && parts.next().is_none()).then_some((namespace, owner, kind, point_id))
        })
}
