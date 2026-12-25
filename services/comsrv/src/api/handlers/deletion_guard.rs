use std::collections::HashSet;

use common::api_types::{ConfigReference, ReferencedConfig};
use common::config_references::{point_consumers, table_exists};
use sqlx::SqliteConnection;
use voltage_model::PointType;

use crate::dto::AppError;

type InstanceRoutingReference = (i64, String, i64, Option<String>, Option<i64>);

pub(super) const POINT_TABLES: [(PointType, &str, &str); 4] = [
    (PointType::Telemetry, "telemetry", "telemetry_points"),
    (PointType::Signal, "signal", "signal_points"),
    (PointType::Control, "control", "control_points"),
    (PointType::Adjustment, "adjustment", "adjustment_points"),
];

pub(super) async fn existing_channel_points(
    db: &mut SqliteConnection,
    channel_id: u32,
) -> Result<HashSet<(PointType, u32)>, AppError> {
    let mut points = HashSet::new();
    for (kind, _, table) in POINT_TABLES {
        let ids: Vec<u32> = sqlx::query_scalar(&format!(
            "SELECT point_id FROM {table} WHERE channel_id = ?"
        ))
        .bind(channel_id)
        .fetch_all(&mut *db)
        .await
        .map_err(|e| AppError::internal_error(format!("Load {table}: {e}")))?;
        points.extend(ids.into_iter().map(|id| (kind, id)));
    }
    Ok(points)
}

pub(super) async fn check_channel_references(
    db: &mut SqliteConnection,
    channel_id: u32,
    points: Option<&HashSet<(PointType, u32)>>,
) -> Result<(), AppError> {
    if points.is_some_and(HashSet::is_empty) {
        return Ok(());
    }
    let target = |kind: &str, point_id: i64| {
        if points.is_none() {
            return Some(ReferencedConfig::Channel { channel_id });
        }
        let point_type = PointType::from_str(kind)?;
        let point_id = u32::try_from(point_id).ok()?;
        points.filter(|points| points.contains(&(point_type, point_id)))?;
        Some(ReferencedConfig::ChannelPoint {
            channel_id,
            point_type: point_type.as_str().into(),
            point_id,
        })
    };

    let references = channel_references(db, channel_id, target)
        .await
        .map_err(|error| {
            tracing::error!(channel_id, %error, "Failed to check configuration references");
            AppError::internal_error("Failed to check configuration references")
        })?;
    if references.is_empty() {
        Ok(())
    } else {
        Err(AppError::referenced_configuration(references))
    }
}

async fn channel_references(
    db: &mut SqliteConnection,
    channel_id: u32,
    target: impl Fn(&str, i64) -> Option<ReferencedConfig>,
) -> sqlx::Result<Vec<ConfigReference>> {
    let mut references = point_consumers(db, "comsrv", channel_id, &target).await?;
    for (table, instance_point) in [
        ("measurement_routing", "measurement_id"),
        ("action_routing", "action_id"),
    ] {
        if !table_exists(db, table).await? {
            continue;
        }
        let rows: Vec<InstanceRoutingReference> = sqlx::query_as(&format!(
            "SELECT instance_id, instance_name, {instance_point}, channel_type, channel_point_id
                 FROM {table} WHERE channel_id = ? ORDER BY instance_id, {instance_point}"
        ))
        .bind(channel_id)
        .fetch_all(&mut *db)
        .await?;
        for (id, name, instance_point_id, kind, point_id) in rows {
            if let Some(target) = target(kind.as_deref().unwrap_or(""), point_id.unwrap_or(-1)) {
                references.push(ConfigReference::new(
                    table,
                    id,
                    Some(name),
                    format!("{instance_point}={instance_point_id}"),
                    target,
                ));
            }
        }
    }

    if table_exists(db, "channel_routing").await? {
        let rows: Vec<(i64, String, i64, i64, String, i64)> = sqlx::query_as(
            "SELECT source_channel_id, source_type, source_point_id,
                    target_channel_id, target_type, target_point_id
             FROM channel_routing WHERE source_channel_id = ? OR target_channel_id = ?
             ORDER BY source_channel_id, source_type, source_point_id",
        )
        .bind(channel_id)
        .bind(channel_id)
        .fetch_all(db)
        .await?;
        for (source, source_type, source_point, dest, dest_type, dest_point) in rows {
            let id = format!("{source}:{source_type}:{source_point}");
            for (side, channel, kind, point) in [
                ("source", source, source_type.as_str(), source_point),
                ("target", dest, dest_type.as_str(), dest_point),
            ] {
                if channel == i64::from(channel_id)
                    && let Some(target) = target(kind, point)
                {
                    references.push(ConfigReference::new(
                        "channel_routing",
                        &id,
                        None,
                        side,
                        target,
                    ));
                }
            }
        }
    }
    Ok(references)
}
