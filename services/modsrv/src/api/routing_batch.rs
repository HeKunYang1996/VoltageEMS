//! Atomic updates to an instance's routings and enum overrides.

use std::collections::{HashMap, HashSet};

use axum::{Json, http::StatusCode};
use common::{AppError, ErrorInfo, FourRemote, SuccessResponse};
use serde_json::{Value, json};
use sqlx::SqliteConnection;
use voltage_model::measurement_enums::numeric_enum_key;

use super::routing_management_handlers::{refresh_after_routing_update, write_routing};
use crate::action_enums::configured_device_value;
use crate::app_state::AppState;
use crate::config::{EnumOption, Product};
use crate::dto::{PointEnumValue, PointType, RoutingRequest, RoutingWithEnums};
use crate::error::ModSrvError;
use crate::measurement_enums::{
    EnumValues, effective_enum_options, finite_reading, write_enum_overrides,
};

type FieldErrors = HashMap<String, Vec<String>>;

#[derive(Default)]
struct PointUpdate<'a> {
    routing: Option<&'a RoutingRequest>,
    enum_data: Option<&'a [PointEnumValue]>,
}

pub(super) async fn update_routing_with_enums(
    state: &AppState,
    instance_id: u32,
    request: RoutingWithEnums,
) -> Result<Json<SuccessResponse<Value>>, AppError> {
    let mut tx = state
        .instance_manager
        .pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(ModSrvError::from)?;
    let product_name: String =
        sqlx::query_scalar("SELECT product_name FROM instances WHERE instance_id = ?")
            .bind(instance_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ModSrvError::from)?
            .ok_or_else(|| ModSrvError::InstanceNotFound(instance_id.to_string()))?;
    let product = state
        .instance_manager
        .product_loader()
        .get_product(&product_name)
        .map_err(|_| {
            validation_error(HashMap::from([(
                "product_name".into(),
                vec![format!("Product '{product_name}' is unavailable")],
            )]))
        })?;

    let mut errors = FieldErrors::new();
    let mut points = HashMap::<(PointType, u32), PointUpdate<'_>>::new();
    for routing in &request.routing {
        let key = (routing.point_type, routing.point_id);
        if points
            .entry(key)
            .or_default()
            .routing
            .replace(routing)
            .is_some()
        {
            add_error(
                &mut errors,
                format!("{}.{}.routing", key.0.as_str(), key.1),
                "Duplicate routing",
            );
        }
    }
    for update in &request.enum_data {
        let key = (update.point_type, update.point_id);
        if points
            .entry(key)
            .or_default()
            .enum_data
            .replace(&update.enum_data)
            .is_some()
        {
            add_error(
                &mut errors,
                format!("{}.{}.enumData", key.0.as_str(), key.1),
                "Duplicate enum update",
            );
        }
    }

    let mut overrides_to_write = Vec::with_capacity(request.enum_data.len());
    for ((point_type, point_id), update) in points {
        let field = format!("{}.{point_id}", point_type.as_str());
        let definition = point_definition(&product, point_type, point_id);
        let new_binding = update
            .routing
            .filter(|routing| routing.channel_id.is_some());
        if let Some(routing) = new_binding {
            let routing_field = format!("{field}.routing");
            if definition.is_none() {
                add_error(
                    &mut errors,
                    routing_field.clone(),
                    format!(
                        "Point {}{point_id} is not defined by product {product_name}",
                        point_type.as_str()
                    ),
                );
            }
            for message in routing_errors(&mut tx, routing).await? {
                add_error(&mut errors, routing_field.clone(), message);
            }
        }

        let template = match definition {
            Some(("enum", options)) if update.enum_data.is_some() || new_binding.is_some() => {
                options
            },
            None if update.enum_data.is_some() => {
                add_error(
                    &mut errors,
                    field,
                    format!(
                        "Point {}{point_id} is not defined by product {product_name}",
                        point_type.as_str()
                    ),
                );
                continue;
            },
            Some(_) if update.enum_data.is_some() => {
                add_error(
                    &mut errors,
                    format!("{field}.enumData"),
                    "Point is not an enum point",
                );
                continue;
            },
            _ => continue,
        };

        let values = if let Some(enum_data) = update.enum_data {
            collect_overrides(template, enum_data, &field, &mut errors)
        } else {
            read_overrides(&mut tx, instance_id, point_type, point_id).await?
        };
        let options = effective_enum_options(template, Some(&values));
        match point_type {
            PointType::Measurement => validate_measurement_enums(&options, &field, &mut errors),
            PointType::Action => {
                let bound_to_control = match update.routing {
                    Some(routing) => {
                        new_binding.is_some() && routing.four_remote == Some(FourRemote::Control)
                    },
                    None => has_control_binding(&mut tx, instance_id, point_id).await?,
                };
                validate_action_enums(
                    instance_id,
                    point_id,
                    &options,
                    bound_to_control,
                    &field,
                    &mut errors,
                );
            },
        }
        if update.enum_data.is_some() {
            overrides_to_write.push((point_type, point_id, values));
        }
    }

    if !errors.is_empty() {
        tx.rollback().await.map_err(ModSrvError::from)?;
        return Err(validation_error(errors));
    }

    let mut unbinds = Vec::new();
    for routing in &request.routing {
        write_routing(&mut tx, instance_id, routing)
            .await
            .map_err(ModSrvError::from)?;
        if routing.channel_id.is_none() {
            unbinds.push((routing.point_type, routing.point_id));
        }
    }
    for (point_type, point_id, values) in &overrides_to_write {
        write_enum_overrides(&mut tx, instance_id, *point_type, *point_id, values).await?;
    }
    tx.commit().await.map_err(ModSrvError::from)?;

    if !request.routing.is_empty() {
        refresh_after_routing_update(state, instance_id, unbinds)
            .await
            .map_err(|error| {
                AppError::internal_error(format!(
                    "Configuration saved, but routing cache refresh failed: {error}"
                ))
            })?;
    }

    Ok(Json(SuccessResponse::new(json!({
        "message": "Routing updated",
        "routing_updated": request.routing.len(),
        "enum_points_updated": overrides_to_write.len()
    }))))
}

pub(super) fn point_definition(
    product: &Product,
    point_type: PointType,
    point_id: u32,
) -> Option<(&str, &[EnumOption])> {
    match point_type {
        PointType::Measurement => product
            .measurements
            .iter()
            .find(|point| point.measurement_id == point_id)
            .map(|point| (point.value_type.as_str(), point.enum_data.as_slice())),
        PointType::Action => product
            .actions
            .iter()
            .find(|point| point.action_id == point_id)
            .map(|point| (point.value_type.as_str(), point.enum_data.as_slice())),
    }
}

pub(super) async fn routing_errors(
    db: &mut SqliteConnection,
    routing: &RoutingRequest,
) -> crate::Result<Vec<String>> {
    let (Some(channel_id), Some(kind), Some(channel_point_id)) = (
        routing.channel_id,
        routing.four_remote,
        routing.channel_point_id,
    ) else {
        return Ok(vec![
            "A binding requires channel_id, four_remote and channel_point_id".into(),
        ]);
    };
    let (valid_direction, expected) = match routing.point_type {
        PointType::Measurement => (kind.is_input(), "T or S"),
        PointType::Action => (kind.is_output(), "C or A"),
    };
    if !valid_direction {
        return Ok(vec![format!(
            "Invalid channel_type {kind}. Must be {expected}"
        )]);
    }

    let table = match kind {
        FourRemote::Telemetry => "telemetry_points",
        FourRemote::Signal => "signal_points",
        FourRemote::Control => "control_points",
        FourRemote::Adjustment => "adjustment_points",
    };
    let (channel_exists, point_exists): (bool, bool) = sqlx::query_as(&format!(
        "SELECT EXISTS (SELECT 1 FROM channels WHERE channel_id = ?),
                EXISTS (SELECT 1 FROM {table} WHERE channel_id = ? AND point_id = ?)"
    ))
    .bind(channel_id)
    .bind(channel_id)
    .bind(channel_point_id)
    .fetch_one(db)
    .await?;

    Ok(if !channel_exists {
        vec![format!("Channel {channel_id} does not exist")]
    } else if !point_exists {
        vec![format!(
            "Channel point {channel_id}:{kind}:{channel_point_id} does not exist"
        )]
    } else {
        Vec::new()
    })
}

async fn read_overrides(
    db: &mut SqliteConnection,
    instance_id: u32,
    point_type: PointType,
    point_id: u32,
) -> crate::Result<EnumValues> {
    let statement = match point_type {
        PointType::Measurement => {
            "SELECT values_json FROM instance_measurement_enums WHERE instance_id = ? AND measurement_id = ?"
        },
        PointType::Action => {
            "SELECT values_json FROM instance_action_enums WHERE instance_id = ? AND action_id = ?"
        },
    };
    let raw: Option<String> = sqlx::query_scalar(statement)
        .bind(instance_id)
        .bind(point_id)
        .fetch_optional(db)
        .await?;
    Ok(raw
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default())
}

async fn has_control_binding(
    db: &mut SqliteConnection,
    instance_id: u32,
    point_id: u32,
) -> crate::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM action_routing
         WHERE instance_id = ? AND action_id = ? AND enabled = TRUE
           AND channel_type = 'C' AND channel_id IS NOT NULL AND channel_point_id IS NOT NULL)",
    )
    .bind(instance_id)
    .bind(point_id)
    .fetch_one(db)
    .await?)
}

fn collect_overrides(
    template: &[EnumOption],
    updates: &[PointEnumValue],
    field: &str,
    errors: &mut FieldErrors,
) -> EnumValues {
    let mut seen = HashSet::new();
    let mut values = EnumValues::new();
    for option in updates {
        if !seen.insert(&option.key) {
            add_error(
                errors,
                format!("{field}.enumData.{}", option.key),
                format!("Duplicate enum key {}", option.key),
            );
        } else if template.iter().any(|item| item.key == option.key) {
            values.insert(option.key.clone(), option.value.trim().to_owned());
        } else {
            add_error(
                errors,
                format!("{field}.enumData.{}", option.key),
                format!("Unknown enum key {}", option.key),
            );
        }
    }
    values
}

fn validate_measurement_enums(options: &[EnumOption], field: &str, errors: &mut FieldErrors) {
    let mut readings: HashMap<u64, Vec<&EnumOption>> = HashMap::new();
    for option in options {
        if numeric_enum_key(&option.key).is_none() {
            add_error(
                errors,
                format!("{field}.enumData.{}", option.key),
                "Measurement enum key must be a valid JSON integer",
            );
        }
        if option.value.is_empty() {
            continue;
        }
        match finite_reading(&option.value) {
            Some(value) => readings.entry(value).or_default().push(option),
            None => add_error(
                errors,
                format!("{field}.enumData.{}", option.key),
                "Device value must be a finite number",
            ),
        }
    }
    for group in readings.values().filter(|group| group.len() > 1) {
        for option in group {
            add_error(
                errors,
                format!("{field}.enumData.{}", option.key),
                format!("Duplicate device value {}", option.value),
            );
        }
    }
}

fn validate_action_enums(
    instance_id: u32,
    point_id: u32,
    options: &[EnumOption],
    bound_to_control: bool,
    field: &str,
    errors: &mut FieldErrors,
) {
    let action_id = point_id.to_string();
    for option in options.iter().filter(|item| !item.value.is_empty()) {
        let message = match configured_device_value(instance_id, &action_id, option) {
            Ok(value) if bound_to_control && value != 0.0 && value != 1.0 => {
                "Control point only accepts 0 or 1"
            },
            Ok(_) => continue,
            Err(_) => "Device value must be a finite number",
        };
        add_error(errors, format!("{field}.enumData.{}", option.key), message);
    }
}

fn add_error(errors: &mut FieldErrors, field: String, message: impl Into<String>) {
    errors.entry(field).or_default().push(message.into());
}

fn validation_error(field_errors: FieldErrors) -> AppError {
    let mut error = ErrorInfo::new("Routing or enum validation failed").with_code(422);
    error.field_errors = field_errors;
    AppError::new(StatusCode::UNPROCESSABLE_ENTITY, error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use axum::{Router, body, http::Request};
    use common::test_utils::schema::{init_comsrv_schema, init_modsrv_schema};
    use sqlx::SqlitePool;
    use tower::ServiceExt;
    use voltage_routing::RoutingCache;
    use voltage_rtdb::helpers::create_test_rtdb;

    use crate::infra::shm_dispatch::ShmDispatch;
    use crate::instance_manager::InstanceManager;
    use crate::test_products::{TEST_PRODUCT, product_loader_with_fixture};

    async fn request(
        app: &Router,
        method: &str,
        suffix: &str,
        body: Value,
    ) -> anyhow::Result<(StatusCode, Value)> {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(format!("/api/instances/200/{suffix}"))
                    .header("Content-Type", "application/json")
                    .body(body::Body::from(body.to_string()))?,
            )
            .await?;
        let status = response.status();
        let body = body::to_bytes(response.into_body(), 256 * 1024).await?;
        Ok((status, serde_json::from_slice(&body)?))
    }

    #[tokio::test]
    async fn bulk_routing_preserves_legacy_and_saves_enum_updates_atomically() -> anyhow::Result<()>
    {
        let pool = SqlitePool::connect("sqlite::memory:").await?;
        init_modsrv_schema(&pool).await?;
        init_comsrv_schema(&pool).await?;
        sqlx::query(
            "INSERT INTO instances (instance_id, instance_name, product_name)
             VALUES (200, 'diesel', ?)",
        )
        .bind(TEST_PRODUCT)
        .execute(&pool)
        .await?;
        sqlx::raw_sql(
            "INSERT INTO channels (channel_id, name) VALUES (2, 'diesel channel');
             INSERT INTO control_points (point_id, channel_id, signal_name) VALUES (5, 2, 'start');
             INSERT INTO adjustment_points (point_id, channel_id, signal_name) VALUES (8, 2, 'numeric start');"
        ).execute(&pool).await?;
        let dispatch = Arc::new(ShmDispatch::new());
        let manager = Arc::new(InstanceManager::new(
            pool.clone(),
            create_test_rtdb(),
            Arc::new(RoutingCache::new()),
            product_loader_with_fixture(pool.clone()),
            dispatch.clone(),
        ));
        let app = crate::routes::create_routes(Arc::new(AppState::new(
            Arc::default(),
            manager,
            dispatch,
        )));

        let control = json!({"point_type":"A","point_id":1,"channel_id":2,"channel_point_id":5,"four_remote":"C"});
        let adjustment = json!({"point_type":"A","point_id":1,"channel_id":2,"channel_point_id":8,"four_remote":"A"});
        let (status, legacy) = request(&app, "PUT", "routing", json!([control])).await?;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            legacy,
            json!({"success":true,"data":{"message":"Updated 1 routings"}})
        );

        let (status, saved) = request(&app, "PUT", "routing", json!({
            "routing": [adjustment],
            "enumData": [
                {"point_type":"A","point_id":1,"enumData":[{"key":"1","value":" 22 "}]},
                {"point_type":"M","point_id":3,"enumData":[{"key":"1","value":"0"},{"key":"2","value":"22"}]}
            ]
        })).await?;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!(
            saved["data"],
            json!({"message":"Routing updated","routing_updated":1,"enum_points_updated":2})
        );
        let (status, before) = request(&app, "GET", "points", Value::Null).await?;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(before["data"]["actions"][0]["routing"]["channel_type"], "A");
        assert_eq!(before["data"]["actions"][0]["enumData"][0]["value"], "22");

        let (status, rejected) = request(&app, "PUT", "routing", json!({
            "routing": [
                control,
                {"point_type":"M","point_id":3,"channel_id":2,"channel_point_id":99,"four_remote":"T"}
            ],
            "enumData": [
                {"point_type":"M","point_id":3,"enumData":[{"key":"1","value":"0"},{"key":"2","value":"-0"}]},
                {"point_type":"A","point_id":2,"enumData":[{"key":"1","value":"12"},{"key":"9","value":"1"}]}
            ]
        })).await?;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{rejected}");
        assert_eq!(rejected["error"]["code"], 422);
        let fields = &rejected["error"]["field_errors"];
        assert_eq!(
            fields["A.1.enumData.1"],
            json!(["Control point only accepts 0 or 1"])
        );
        assert_eq!(fields["A.2.enumData.9"], json!(["Unknown enum key 9"]));
        for key in ["M.3.enumData.1", "M.3.enumData.2", "M.3.routing"] {
            assert!(fields.get(key).is_some(), "{rejected}");
        }
        assert_eq!(request(&app, "GET", "points", Value::Null).await?.1, before);

        let (status, _) = request(
            &app,
            "PUT",
            "routing",
            json!({
                "enumData": [
                    {"point_type":"A","point_id":1,"enumData":[]},
                    {"point_type":"M","point_id":3,"enumData":[{"key":"2","value":"33"}]}
                ]
            }),
        )
        .await?;
        assert_eq!(status, StatusCode::OK);
        let (_, after) = request(&app, "GET", "points", Value::Null).await?;
        let action = &after["data"]["actions"][0];
        assert_eq!(action["routing"], before["data"]["actions"][0]["routing"]);
        assert_eq!(action["enumData"][0]["value"], "");
        let options = &after["data"]["measurements"][2]["enumData"];
        assert_eq!(options[0]["value"], "");
        assert_eq!(options[1]["value"], "33");
        Ok(())
    }
}
