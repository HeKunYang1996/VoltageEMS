//! Instance-specific device values for catalog action enums.

use std::collections::HashMap;

use voltage_model::PointType;
use voltage_rtdb::Rtdb;

use crate::config::EnumOption;
use crate::dto::{InstanceActionPoint, PointEnumValuesRequest};
use crate::error::ModSrvError;
use crate::instance_manager::InstanceManager;
use crate::measurement_enums::{
    EnumValues, effective_enum_options, enum_value_overrides, write_enum_overrides,
};

pub(crate) fn configured_device_value(
    instance_id: u32,
    action_id: &str,
    option: &EnumOption,
) -> crate::error::Result<f64> {
    if option.value.trim().is_empty() {
        return Err(ModSrvError::InvalidData(format!(
            "No device value is configured for enum key '{}'",
            option.key
        )));
    }
    let value: f64 = option.value.trim().parse().map_err(|_| {
        ModSrvError::InvalidData(format!(
            "Invalid device value for enum key '{}'",
            option.key
        ))
    })?;
    voltage_routing::validate_action_value(instance_id, action_id, value)
        .map_err(|error| ModSrvError::InvalidData(error.to_string()))
}

impl<R: Rtdb + 'static> InstanceManager<R> {
    pub(crate) async fn action_enum_overrides(
        &self,
        instance_id: u32,
    ) -> anyhow::Result<HashMap<u32, EnumValues>> {
        let rows = sqlx::query_as::<_, (u32, String)>(
            "SELECT action_id, values_json FROM instance_action_enums WHERE instance_id = ?",
        )
        .bind(instance_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, json)| Ok((id, serde_json::from_str(&json)?)))
            .collect()
    }

    pub(crate) async fn action_enum_override(
        &self,
        instance_id: u32,
        point_id: u32,
    ) -> crate::error::Result<Option<EnumValues>> {
        let json = sqlx::query_scalar::<_, String>(
            "SELECT values_json FROM instance_action_enums WHERE instance_id = ? AND action_id = ?",
        )
        .bind(instance_id)
        .bind(point_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(json.as_deref().map(serde_json::from_str).transpose()?)
    }

    pub(crate) async fn replace_action_enum_values(
        &self,
        instance_id: u32,
        point_id: u32,
        request: PointEnumValuesRequest,
    ) -> crate::error::Result<Vec<EnumOption>> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let product_name = sqlx::query_scalar::<_, String>(
            "SELECT product_name FROM instances WHERE instance_id = ?",
        )
        .bind(instance_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ModSrvError::InstanceNotFound(instance_id.to_string()))?;
        let product = self.product_loader.get_product(&product_name)?;
        let point = product
            .actions
            .iter()
            .find(|point| point.action_id == point_id && point.value_type == "enum")
            .ok_or_else(|| {
                ModSrvError::InvalidData(format!("Action {point_id} is not an enum point"))
            })?;

        let overrides = enum_value_overrides(&point.enum_data, request)?;
        let options = effective_enum_options(&point.enum_data, Some(&overrides));
        let action_id = point_id.to_string();
        for option in options.iter().filter(|option| !option.value.is_empty()) {
            configured_device_value(instance_id, &action_id, option)?;
        }
        write_enum_overrides(
            &mut tx,
            instance_id,
            crate::dto::PointType::Action,
            point_id,
            &overrides,
        )
        .await?;
        tx.commit().await?;
        Ok(options)
    }

    pub(crate) async fn execute_enum_action(
        &self,
        instance_id: u32,
        point_id: u32,
        enum_key: &str,
    ) -> crate::error::Result<f64> {
        let point = self.load_single_action_point(instance_id, point_id).await?;
        self.execute_loaded_enum_action(instance_id, &point, enum_key)
            .await
    }

    pub(crate) async fn execute_loaded_enum_action(
        &self,
        instance_id: u32,
        point: &InstanceActionPoint,
        enum_key: &str,
    ) -> crate::error::Result<f64> {
        let point_id = point.action_id;
        if point.value_type != "enum" {
            return Err(ModSrvError::InvalidData(format!(
                "Action {point_id} is not an enum point"
            )));
        }
        let option = point
            .enum_data
            .iter()
            .find(|option| option.key == enum_key)
            .ok_or_else(|| ModSrvError::InvalidData(format!("Unknown enum key '{enum_key}'")))?;
        let action_id = point_id.to_string();
        let value = configured_device_value(instance_id, &action_id, option)?;

        let target = self
            .routing_cache
            .lookup_m2c_by_parts(instance_id, PointType::Adjustment, point_id)
            .filter(|target| {
                point.routing.as_ref().is_some_and(|routing| {
                    routing.enabled
                        && routing.channel_id.and_then(|id| u32::try_from(id).ok())
                            == Some(target.channel_id)
                        && routing.channel_type.as_deref() == Some(target.point_type.as_str())
                        && routing.channel_point_id == Some(target.point_id)
                })
            })
            .ok_or_else(|| {
                ModSrvError::InvalidRouting(format!(
                    "Action {point_id} of instance {instance_id} has no active binding"
                ))
            })?;
        if target.point_type == PointType::Control && value != 0.0 && value != 1.0 {
            return Err(ModSrvError::InvalidRouting(
                "C point bindings accept only 0 or 1; bind to an A point to dispatch other values"
                    .to_string(),
            ));
        }

        self.execute_action_with_target(instance_id, &action_id, value, Some(target))
            .await?;
        Ok(value)
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)] // Test-only assertions and lock access.
mod tests {
    use super::*;
    use crate::api::instance_management_handlers::execute_cloud_action;
    use crate::dto::CloudPointWriteRequest;
    use crate::infra::shm_dispatch::{ActionDispatch, DispatchOutcome};
    use crate::test_products::{TEST_PRODUCT, product_loader_with_fixture};
    use common::test_utils::schema::{init_comsrv_schema, init_modsrv_schema};
    use std::sync::{Arc, Mutex};
    use voltage_routing::{RouteContext, RoutingCache};
    use voltage_rtdb::MemoryRtdb;

    #[derive(Default)]
    struct RecordingDispatch(Mutex<Vec<(u32, u32, f64)>>);

    #[async_trait::async_trait]
    impl ActionDispatch for RecordingDispatch {
        async fn dispatch(&self, ctx: &RouteContext, value: f64) -> DispatchOutcome {
            self.0
                .lock()
                .unwrap()
                .push((ctx.target_channel_id, ctx.target_point_id, value));
            DispatchOutcome::Delivered
        }
    }

    #[tokio::test]
    async fn action_enum_resolves_per_instance_and_preserves_direct_values() -> anyhow::Result<()> {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await?;
        init_comsrv_schema(&pool).await?;
        init_modsrv_schema(&pool).await?;
        sqlx::query(
            "INSERT INTO instances (instance_id, instance_name, product_name)
             VALUES (200, 'first', ?1), (201, 'second', ?1)",
        )
        .bind(TEST_PRODUCT)
        .execute(&pool)
        .await?;
        sqlx::query(
            "INSERT INTO channels (channel_id, name) VALUES (3001, 'first'), (3002, 'second')",
        )
        .execute(&pool)
        .await?;
        sqlx::query(
            "INSERT INTO action_routing (instance_id, instance_name, action_id, channel_id, channel_type, channel_point_id)
             VALUES (200, 'first', 1, 3001, 'A', 2), (201, 'second', 1, 3002, 'A', 3),
                    (200, 'first', 3, 3001, 'A', 4)",
        )
        .execute(&pool)
        .await?;

        let dispatch = Arc::new(RecordingDispatch::default());
        let manager = InstanceManager::new(
            pool.clone(),
            Arc::new(MemoryRtdb::new()),
            Arc::new(RoutingCache::new()),
            product_loader_with_fixture(pool.clone()),
            dispatch.clone(),
        );
        let request = |key: &str, value: &str| -> serde_json::Result<PointEnumValuesRequest> {
            serde_json::from_value(serde_json::json!({
                "enumData": [{"key": key, "value": value}]
            }))
        };

        assert!(matches!(
            manager.execute_enum_action(200, 1, "1").await,
            Err(ModSrvError::InvalidData(_))
        ));
        let options = manager
            .replace_action_enum_values(200, 1, request("1", "22")?)
            .await?;
        assert_eq!(options[0].label, "Start");
        assert_eq!(options[0].value, "22");
        manager
            .replace_action_enum_values(201, 1, request("1", "33")?)
            .await?;
        assert!(
            manager
                .replace_action_enum_values(200, 1, request("1", "NaN")?)
                .await
                .is_err()
        );
        assert!(
            manager
                .replace_action_enum_values(200, 1, request("999", "41")?)
                .await
                .is_err()
        );
        let (_, actions, _) = manager.load_instance_points(200).await?;
        assert_eq!(
            actions
                .iter()
                .find(|action| action.action_id == 1)
                .unwrap()
                .enum_data[0]
                .value,
            "22"
        );
        assert_eq!(
            manager.load_single_action_point(201, 1).await?.enum_data[0].value,
            "33"
        );

        assert!(matches!(
            manager.execute_enum_action(200, 1, "1").await,
            Err(ModSrvError::InvalidRouting(_))
        ));
        manager.refresh_routing().await?;
        assert_eq!(manager.execute_enum_action(200, 1, "1").await?, 22.0);
        assert_eq!(manager.execute_enum_action(201, 1, "1").await?, 33.0);
        manager.execute_action(200, "1", 1.0).await?;

        let cloud_write = |point_id: &str, value| -> serde_json::Result<CloudPointWriteRequest> {
            serde_json::from_value(serde_json::json!({
                "source": "inst", "device": "first", "data_type": "A",
                "key": point_id, "value": value, "msgId": "test"
            }))
        };
        let enum_write = cloud_write("1", serde_json::json!(1))?;
        assert_eq!(
            execute_cloud_action(&manager, 200, 1, &enum_write).await?,
            22.0
        );
        let string_key = cloud_write("1", serde_json::json!("1"))?;
        assert_eq!(
            execute_cloud_action(&manager, 201, 1, &string_key).await?,
            33.0
        );
        let ordinary_write = cloud_write("3", serde_json::json!(1))?;
        assert_eq!(
            execute_cloud_action(&manager, 200, 3, &ordinary_write).await?,
            1.0
        );
        let unknown_key = cloud_write("1", serde_json::json!(22))?;
        assert!(matches!(
            execute_cloud_action(&manager, 200, 1, &unknown_key).await,
            Err(ModSrvError::InvalidData(_))
        ));

        sqlx::query("UPDATE action_routing SET channel_type = 'C' WHERE instance_id = 200")
            .execute(&pool)
            .await?;
        assert!(matches!(
            manager.execute_enum_action(200, 1, "1").await,
            Err(ModSrvError::InvalidRouting(_))
        ));
        manager.refresh_routing().await?;
        assert!(matches!(
            manager.execute_enum_action(200, 1, "1").await,
            Err(ModSrvError::InvalidRouting(_))
        ));
        manager
            .replace_action_enum_values(200, 1, request("1", "0")?)
            .await?;
        assert_eq!(manager.execute_enum_action(200, 1, "1").await?, 0.0);
        assert_eq!(
            *dispatch.0.lock().unwrap(),
            vec![
                (3001, 2, 22.0),
                (3002, 3, 33.0),
                (3001, 2, 1.0),
                (3001, 2, 22.0),
                (3002, 3, 33.0),
                (3001, 4, 1.0),
                (3001, 2, 0.0)
            ]
        );
        Ok(())
    }
}
