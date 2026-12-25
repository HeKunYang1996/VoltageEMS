//! Instance Routing Management API Handlers
//!
//! This module provides API handlers for managing routing configurations.
//! It includes functions to create, update, delete, and validate routing
//! configurations between channels and model instances.

#![allow(clippy::disallowed_methods)] // json! macro used in multiple functions

use axum::{
    extract::{Path, State},
    response::Json,
};
use common::{AppError, SuccessResponse};
use serde_json::json;
use std::sync::Arc;

use crate::app_state::AppState;
use crate::dto::{InstanceRoutingUpdate, PointType, RoutingRequest};
use crate::error::ModSrvError;
use crate::routing_loader::{ActionRoutingRow, MeasurementRoutingRow};
use voltage_rtdb::Rtdb;

use super::routing_batch;

/// Create a new routing for an instance
///
/// Creates a new channel-to-instance point routing. Validates that both
/// the channel and instance points exist before creating.
#[utoipa::path(
    post,
    path = "/api/instances/{id}/routing",
    params(
        ("id" = u16, Path, description = "Instance ID")
    ),
    request_body = crate::dto::RoutingRequest,
    responses(
        (status = 200, description = "Routing created", body = serde_json::Value,
            example = json!({
                "routing": {
                    "instance_id": 1,
                    "channel": {
                        "id": 1,
                        "four_remote": "T",
                        "point_id": 101
                    },
                    "point_id": 101
                }
            })
        ),
        (status = 400, description = "Validation error"),
        (status = 404, description = "Instance not found"),
        (status = 500, description = "Database error")
    ),
    tag = "modsrv"
)]
pub async fn create_instance_routing(
    State(state): State<Arc<AppState>>,
    Path(id): Path<u32>,
    Json(routing): Json<RoutingRequest>,
) -> Result<Json<SuccessResponse<serde_json::Value>>, ModSrvError> {
    // Validate instance exists
    let instance_exists = match sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM instances WHERE instance_id = ?)",
    )
    .bind(id)
    .fetch_one(&state.instance_manager.pool)
    .await
    {
        Ok(exists) => exists,
        Err(e) => {
            return Err(ModSrvError::InternalError(format!("Database error: {}", e)));
        },
    };

    if !instance_exists {
        return Err(ModSrvError::InternalError(format!(
            "Not found: Instance {} does not exist",
            id
        )));
    }

    // Get instance name for validation
    let instance = state
        .instance_manager
        .get_instance(id)
        .await
        .map_err(|e| ModSrvError::InternalError(format!("Failed to get instance: {}", e)))?;
    let instance_name = &instance.core.instance_name;

    // Get routing type from request (explicit M/A specification)
    let routing_type = routing.point_type;

    // Validate based on routing type (determined by point_id, not four_remote)
    let validation_result = match routing_type {
        PointType::Measurement => {
            let routing_row = MeasurementRoutingRow {
                channel_id: routing.channel_id,
                channel_type: routing.four_remote,
                channel_point_id: routing.channel_point_id,
                measurement_id: routing.point_id,
            };
            state
                .instance_manager
                .validate_measurement_routing(&routing_row, instance_name)
                .await
        },
        PointType::Action => {
            let routing_row = ActionRoutingRow {
                action_id: routing.point_id,
                channel_id: routing.channel_id,
                channel_type: routing.four_remote,
                channel_point_id: routing.channel_point_id,
            };
            state
                .instance_manager
                .validate_action_routing(&routing_row, instance_name)
                .await
        },
    };

    match validation_result {
        Ok(validation) => {
            if !validation.is_valid {
                return Err(ModSrvError::InvalidData(format!(
                    "Invalid routing: {:?}",
                    validation.errors
                )));
            }
        },
        Err(e) => {
            return Err(ModSrvError::InvalidData(format!(
                "Validation failed: {}",
                e
            )));
        },
    }

    let mut tx = state
        .instance_manager
        .pool
        .begin_with("BEGIN IMMEDIATE")
        .await?;
    if routing.channel_id.is_some() {
        let errors = routing_batch::routing_errors(&mut tx, &routing).await?;
        if !errors.is_empty() {
            return Err(ModSrvError::InvalidRouting(errors.join(", ")));
        }
    }
    // Insert into database based on routing type (M or A)
    let insert_result = match routing_type {
        PointType::Measurement => {
            sqlx::query(
                r#"
                INSERT INTO measurement_routing
                (instance_id, instance_name, channel_id, channel_type, channel_point_id,
                 measurement_id, enabled)
                VALUES (?, (SELECT instance_name FROM instances WHERE instance_id = ?), ?, ?, ?, ?, true)
                "#,
            )
            .bind(id)
            .bind(id)
            .bind(routing.channel_id)
            .bind(routing.four_remote.map(|fr| fr.as_str()))
            .bind(routing.channel_point_id)
            .bind(routing.point_id)
            .execute(&mut *tx)
            .await
        },
        PointType::Action => {
            sqlx::query(
                r#"
                INSERT INTO action_routing
                (instance_id, instance_name, action_id, channel_id, channel_type,
                 channel_point_id, enabled)
                VALUES (?, (SELECT instance_name FROM instances WHERE instance_id = ?), ?, ?, ?, ?, true)
                "#,
            )
            .bind(id)
            .bind(id)
            .bind(routing.point_id)
            .bind(routing.channel_id)
            .bind(routing.four_remote.map(|fr| fr.as_str()))
            .bind(routing.channel_point_id)
            .execute(&mut *tx)
            .await
        },
    };

    // Check insert result
    if let Err(e) = insert_result {
        return Err(ModSrvError::InternalError(format!(
            "Failed to insert routing: {}",
            e
        )));
    }

    tx.commit().await?;

    state
        .instance_manager
        .refresh_routing()
        .await
        .map_err(|e| {
            ModSrvError::InternalError(format!("Failed to refresh routing after create: {}", e))
        })?;

    Ok(Json(SuccessResponse::new(json!({
        "routing": {
            "instance_id": id,
            "channel": {
                "id": routing.channel_id,
                "four_remote": routing.four_remote.map(|fr| fr.as_str()),
                "point_id": routing.channel_point_id
            },
            "point_id": routing.point_id
        }
    }))))
}

/// Update routings for an instance (UPSERT)
///
/// Updates or creates routings for the specified points. Uses UPSERT semantics:
/// - Points in the request: created if not exists, updated if exists
/// - Points NOT in the request: remain unchanged (not deleted)
///
/// The legacy array updates routings only. An object can also replace the
/// instance enum values in the same transaction. Invalid object updates
/// return field-specific business errors without saving any of the changes.
#[utoipa::path(
    put,
    path = "/api/instances/{id}/routing",
    params(
        ("id" = u16, Path, description = "Instance ID")
    ),
    request_body = InstanceRoutingUpdate,
    responses(
        (status = 200, description = "Routings updated", body = serde_json::Value,
            example = json!({"message": "Updated 5 routings"})
        ),
        (status = 422, description = "Validation errors (object requests include error.field_errors)"),
        (status = 500, description = "Transaction error")
    ),
    tag = "modsrv"
)]
pub async fn update_instance_routing(
    State(state): State<Arc<AppState>>,
    Path(id): Path<u32>,
    Json(update): Json<InstanceRoutingUpdate>,
) -> Result<Json<SuccessResponse<serde_json::Value>>, AppError> {
    match update {
        InstanceRoutingUpdate::Legacy(routings) => update_legacy_routing(&state, id, routings)
            .await
            .map_err(Into::into),
        InstanceRoutingUpdate::Batch(update) => {
            routing_batch::update_routing_with_enums(&state, id, update).await
        },
    }
}

async fn update_legacy_routing(
    state: &AppState,
    id: u32,
    routings: Vec<RoutingRequest>,
) -> Result<Json<SuccessResponse<serde_json::Value>>, ModSrvError> {
    let mut tx = state
        .instance_manager
        .pool
        .begin_with("BEGIN IMMEDIATE")
        .await?;
    let product_name: String =
        sqlx::query_scalar("SELECT product_name FROM instances WHERE instance_id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ModSrvError::InstanceNotFound(id.to_string()))?;
    let mut pending_unbinds = Vec::new();
    let count = routings.len();
    for routing in routings {
        if routing.channel_id.is_none() {
            pending_unbinds.push((routing.point_type, routing.point_id));
        } else {
            let product = state
                .instance_manager
                .product_loader()
                .get_product(&product_name)
                .map_err(|e| ModSrvError::InvalidData(e.to_string()))?;
            if routing_batch::point_definition(&product, routing.point_type, routing.point_id)
                .is_none()
            {
                return Err(ModSrvError::InvalidData(format!(
                    "Point {}{} is not defined by product {product_name}",
                    routing.point_type.as_str(),
                    routing.point_id
                )));
            }
            let errors = routing_batch::routing_errors(&mut tx, &routing).await?;
            if !errors.is_empty() {
                return Err(ModSrvError::InvalidRouting(errors.join(", ")));
            }
        }
        write_routing(&mut tx, id, &routing).await?;
    }
    tx.commit().await?;
    refresh_after_routing_update(state, id, pending_unbinds).await?;
    Ok(Json(SuccessResponse::new(json!({
        "message": format!("Updated {count} routings")
    }))))
}

pub(super) async fn write_routing(
    db: &mut sqlx::SqliteConnection,
    instance_id: u32,
    routing: &RoutingRequest,
) -> Result<(), sqlx::Error> {
    let (table, point_column) = match routing.point_type {
        PointType::Measurement => ("measurement_routing", "measurement_id"),
        PointType::Action => ("action_routing", "action_id"),
    };
    if routing.channel_id.is_none() {
        sqlx::query(&format!(
            "DELETE FROM {table} WHERE instance_id = ? AND {point_column} = ?"
        ))
        .bind(instance_id)
        .bind(routing.point_id)
        .execute(db)
        .await?;
    } else {
        sqlx::query(&format!(
            "INSERT INTO {table}
             (instance_id, instance_name, channel_id, channel_type, channel_point_id, {point_column}, enabled)
             VALUES (?, (SELECT instance_name FROM instances WHERE instance_id = ?), ?, ?, ?, ?, true)
             ON CONFLICT(instance_id, {point_column}) DO UPDATE SET
                channel_id = excluded.channel_id,
                channel_type = excluded.channel_type,
                channel_point_id = excluded.channel_point_id,
                instance_name = excluded.instance_name,
                enabled = true"
        ))
        .bind(instance_id)
        .bind(instance_id)
        .bind(routing.channel_id)
        .bind(routing.four_remote.map(|kind| kind.as_str()))
        .bind(routing.channel_point_id)
        .bind(routing.point_id)
        .execute(db)
        .await?;
    }
    Ok(())
}

pub(super) async fn refresh_after_routing_update(
    state: &AppState,
    id: u32,
    pending_unbinds: Vec<(PointType, u32)>,
) -> Result<(), ModSrvError> {
    // Now that SQL state is durable, clear Redis fields for each unbind.
    // Best-effort: HDEL errors are logged but do not fail the request —
    // the SQL row is authoritative, and the next routing reload sweeps
    // any drift on inst:{id}:M / :A.
    let keyspace = voltage_model::KeySpaceConfig::production_cached();
    let rtdb = &state.instance_manager.rtdb;
    for (routing_type, point_id) in pending_unbinds {
        let (val_key, ts_key) = match routing_type {
            PointType::Measurement => (
                keyspace.instance_measurement_key(id),
                keyspace.instance_measurement_ts_key(id),
            ),
            PointType::Action => (
                keyspace.instance_action_key(id),
                keyspace.instance_action_ts_key(id),
            ),
        };
        let field = point_id.to_string();
        for k in [&val_key, &ts_key] {
            if let Err(e) = rtdb.hash_del(k, &field).await {
                tracing::warn!("Redis HDEL on unbind {}:{}: {}", k, field, e);
            }
        }
    }

    state
        .instance_manager
        .refresh_routing()
        .await
        .map_err(|e| {
            ModSrvError::InternalError(format!("Failed to refresh routing after update: {}", e))
        })?;
    Ok(())
}

/// Delete all C2M and M2C routings for an instance.
///
/// **Destructive**: removes every row matching `instance_id = ?` from both
/// `measurement_routing` and `action_routing`. The instance itself is
/// preserved (product model unchanged), but all channel associations are
/// severed — measurements stop flowing in and control commands have no
/// path to the device. Typical use: clear old routings before
/// reconfiguring a replaced device. Triggers a routing-cache reload on
/// completion.
#[utoipa::path(
    delete,
    path = "/api/instances/{id}/routing",
    params(
        ("id" = u16, Path, description = "Instance ID")
    ),
    responses(
        (status = 200, description = "Routings deleted", body = serde_json::Value,
            example = json!({"message": "Deleted 5 routings (3 measurement, 2 action)"})
        ),
        (status = 500, description = "Database error")
    ),
    tag = "modsrv"
)]
pub async fn delete_instance_routing(
    State(state): State<Arc<AppState>>,
    Path(id): Path<u32>,
) -> Result<Json<SuccessResponse<serde_json::Value>>, ModSrvError> {
    match state.instance_manager.delete_all_routing(id).await {
        Ok((measurement_count, action_count)) => {
            let total_count = measurement_count + action_count;

            // Order matters to avoid a sync-vs-DEL race:
            //   1. SQL rows already gone (above)
            //   2. refresh_routing() — propagates the new (empty) C2M
            //      mapping so concurrent ShmRedisSync ticks and any future
            //      sync_measurement call no longer target this instance.
            //   3. DEL the four Redis hashes to sweep residue.
            // If we DEL'd first, a sync_measurement holding the old routing
            // could repopulate inst:{id}:M between DEL and refresh.
            state
                .instance_manager
                .refresh_routing()
                .await
                .map_err(|e| {
                    ModSrvError::InternalError(format!(
                        "Failed to refresh routing after delete: {}",
                        e
                    ))
                })?;

            let keyspace = voltage_model::KeySpaceConfig::production_cached();
            let rtdb = &state.instance_manager.rtdb;
            for key in [
                keyspace.instance_measurement_key(id),
                keyspace.instance_measurement_ts_key(id),
                keyspace.instance_action_key(id),
                keyspace.instance_action_ts_key(id),
            ] {
                if let Err(e) = rtdb.del(&key).await {
                    tracing::warn!("Redis DEL on bulk routing delete {}: {}", key, e);
                }
            }

            Ok(Json(SuccessResponse::new(json!({
                "message": format!(
                    "Deleted {} routings ({} measurement, {} action)",
                    total_count, measurement_count, action_count
                )
            }))))
        },
        Err(e) => Err(ModSrvError::InternalError(format!(
            "Failed to delete routings: {}",
            e
        ))),
    }
}

/// Validate routing completeness and integrity for an instance.
///
/// Checks that every `measurement_point` maps to a real channel point, that
/// every `action_point` does the same, that the referenced channel is enabled,
/// that each `point_id` exists in the corresponding `{type}_points` table, and
/// that types are compatible (M must map to T/S; A must map to C/A). Returns
/// an `issues` list for use in the configuration health-check UI. Read-only —
/// no state is modified.
#[utoipa::path(
    post,
    path = "/api/instances/{id}/routing/validate",
    params(
        ("id" = u16, Path, description = "Instance ID")
    ),
    request_body = [crate::dto::RoutingRequest],
    responses(
        (status = 200, description = "Validation completed", body = serde_json::Value,
            example = json!({
                "instance_id": 1,
                "validations": [
                    {"channel": "1:T:101", "valid": true, "errors": []},
                    {"channel": "1:T:102", "valid": false, "errors": ["Point not found"]}
                ]
            })
        )
    ),
    tag = "modsrv"
)]
pub async fn validate_instance_routing(
    State(state): State<Arc<AppState>>,
    Path(id): Path<u32>,
    Json(routings): Json<Vec<RoutingRequest>>,
) -> Result<Json<SuccessResponse<serde_json::Value>>, ModSrvError> {
    // Get instance name for validation
    let instance = state
        .instance_manager
        .get_instance(id)
        .await
        .map_err(|e| ModSrvError::InternalError(format!("Failed to get instance: {}", e)))?;
    let instance_name = &instance.core.instance_name;

    let mut results = Vec::new();

    for routing in routings {
        // Save channel info for response
        let channel_info = format!(
            "{}:{}:{}",
            routing
                .channel_id
                .map_or("null".to_string(), |v| v.to_string()),
            routing
                .four_remote
                .as_ref()
                .map_or("null".to_string(), |fr| fr.to_string()),
            routing
                .channel_point_id
                .map_or("null".to_string(), |v| v.to_string())
        );

        // If all three channel fields are null, skip validation (unbound routing)
        if routing.channel_id.is_none()
            && routing.four_remote.is_none()
            && routing.channel_point_id.is_none()
        {
            results.push(json!({
                "channel": &channel_info,
                "valid": true,
                "errors": Vec::<String>::new()
            }));
            continue;
        }

        // Get routing type from request (explicit M/A specification)
        let routing_type = routing.point_type;

        // Validate based on routing type
        let validation_result = match routing_type {
            PointType::Measurement => {
                // Measurement routing (T/S → M)
                let routing_row = MeasurementRoutingRow {
                    channel_id: routing.channel_id,
                    channel_type: routing.four_remote,
                    channel_point_id: routing.channel_point_id,
                    measurement_id: routing.point_id,
                };
                state
                    .instance_manager
                    .validate_measurement_routing(&routing_row, instance_name)
                    .await
            },
            PointType::Action => {
                // Action routing (A → C/A)
                let routing_row = ActionRoutingRow {
                    action_id: routing.point_id,
                    channel_id: routing.channel_id,
                    channel_type: routing.four_remote,
                    channel_point_id: routing.channel_point_id,
                };
                state
                    .instance_manager
                    .validate_action_routing(&routing_row, instance_name)
                    .await
            },
        };

        match validation_result {
            Ok(validation) => {
                results.push(json!({
                    "channel": &channel_info,
                    "valid": validation.is_valid,
                    "errors": validation.errors
                }));
            },
            Err(e) => {
                results.push(json!({
                    "channel": &channel_info,
                    "valid": false,
                    "errors": vec![e.to_string()]
                }));
            },
        }
    }

    Ok(Json(SuccessResponse::new(json!({
        "instance_id": id,
        "validations": results
    }))))
}
