//! Resolve instance measurement enum values once for WebSocket and MQTT delivery.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use anyhow::Result;
use tokio::time::{Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;
use voltage_model::measurement_enums::{
    MeasurementEnumSample, MeasurementEnumSnapshot, encode_snapshot, numeric_enum_key,
};
use voltage_rtdb::{Bytes, KeySpaceConfig, Rtdb, SystemTimeProvider, TimeProvider};

use crate::config::EnumOption;
use crate::dto::{PointEnumValuesRequest, PointType};
use crate::error::ModSrvError;
use crate::instance_manager::InstanceManager;

pub(crate) type EnumValues = BTreeMap<String, String>;
type ReadingToKey = HashMap<u64, u64>;
type EnumCatalog = HashMap<String, Vec<crate::config::MeasurementPoint>>;
type InstanceMappings = HashMap<u32, Vec<(String, ReadingToKey)>>;
type LastReadings = HashMap<u32, HashMap<String, (Option<Bytes>, MeasurementEnumSample)>>;

pub(crate) fn effective_enum_options(
    template: &[EnumOption],
    overrides: Option<&EnumValues>,
) -> Vec<EnumOption> {
    let mut options = template.to_vec();
    if let Some(overrides) = overrides {
        for option in &mut options {
            if let Some(value) = overrides.get(&option.key) {
                option.value.clone_from(value);
            }
        }
    }
    options
}

pub(crate) fn enum_value_overrides(
    template: &[EnumOption],
    request: PointEnumValuesRequest,
) -> Result<EnumValues, ModSrvError> {
    let mut overrides = EnumValues::new();
    for option in request.enum_data {
        if !template.iter().any(|item| item.key == option.key) {
            return Err(ModSrvError::InvalidData(format!(
                "Unknown enum key '{}'",
                option.key
            )));
        }
        if overrides
            .insert(option.key.clone(), option.value.trim().to_string())
            .is_some()
        {
            return Err(ModSrvError::InvalidData(format!(
                "Duplicate enum key '{}'",
                option.key
            )));
        }
    }
    Ok(overrides)
}

pub(crate) fn finite_reading(value: &str) -> Option<u64> {
    let value = value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())?;
    Some(if value == 0.0 { 0 } else { value.to_bits() })
}

fn build_mapping(options: &[EnumOption]) -> Result<ReadingToKey> {
    let mut mapping = HashMap::new();
    for option in options {
        let key = numeric_enum_key(&option.key).ok_or_else(|| {
            anyhow::anyhow!("Enum key '{}' cannot be sent as a JSON integer", option.key)
        })?;
        if option.value.is_empty() {
            continue;
        }
        let reading = finite_reading(&option.value).ok_or_else(|| {
            anyhow::anyhow!(
                "Enum option '{}' requires a finite device value",
                option.key
            )
        })?;
        if mapping.insert(reading, key).is_some() {
            anyhow::bail!("Measurement enum options must have distinct device values");
        }
    }
    Ok(mapping)
}

pub(crate) async fn write_enum_overrides(
    db: &mut sqlx::SqliteConnection,
    instance_id: u32,
    point_type: PointType,
    point_id: u32,
    overrides: &EnumValues,
) -> crate::error::Result<()> {
    let statement = match point_type {
        PointType::Measurement => {
            "INSERT INTO instance_measurement_enums(instance_id, measurement_id, values_json)
             VALUES (?, ?, ?)
             ON CONFLICT(instance_id, measurement_id) DO UPDATE SET values_json = excluded.values_json"
        },
        PointType::Action => {
            "INSERT INTO instance_action_enums(instance_id, action_id, values_json)
             VALUES (?, ?, ?)
             ON CONFLICT(instance_id, action_id) DO UPDATE SET values_json = excluded.values_json"
        },
    };
    sqlx::query(statement)
        .bind(instance_id)
        .bind(point_id)
        .bind(serde_json::to_string(overrides)?)
        .execute(db)
        .await?;
    Ok(())
}

impl<R: Rtdb> InstanceManager<R> {
    pub(crate) async fn measurement_enum_overrides(
        &self,
        instance_id: u32,
    ) -> Result<HashMap<u32, EnumValues>> {
        let rows = sqlx::query_as::<_, (u32, String)>(
            "SELECT measurement_id, values_json FROM instance_measurement_enums WHERE instance_id = ?",
        )
        .bind(instance_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, json)| Ok((id, serde_json::from_str(&json)?)))
            .collect()
    }

    pub(crate) async fn replace_measurement_enum_values(
        &self,
        instance_id: u32,
        point_id: u32,
        request: PointEnumValuesRequest,
    ) -> Result<Vec<EnumOption>, ModSrvError> {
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
            .measurements
            .iter()
            .find(|point| point.measurement_id == point_id && point.value_type == "enum")
            .ok_or_else(|| {
                ModSrvError::InvalidData(format!("Measurement {point_id} is not an enum point"))
            })?;

        let overrides = enum_value_overrides(&point.enum_data, request)?;
        let options = effective_enum_options(&point.enum_data, Some(&overrides));
        build_mapping(&options).map_err(|error| ModSrvError::InvalidData(error.to_string()))?;
        write_enum_overrides(
            &mut tx,
            instance_id,
            PointType::Measurement,
            point_id,
            &overrides,
        )
        .await?;
        tx.commit().await?;
        Ok(options)
    }

    fn measurement_enum_catalog(&self) -> EnumCatalog {
        self.product_loader
            .get_all_products()
            .into_iter()
            .filter_map(|mut product| {
                product
                    .measurements
                    .retain(|point| point.value_type == "enum");
                (!product.measurements.is_empty())
                    .then_some((product.product_name, product.measurements))
            })
            .collect()
    }

    async fn load_measurement_enum_mappings(
        &self,
        catalog: &EnumCatalog,
    ) -> Result<InstanceMappings> {
        let instances =
            sqlx::query_as::<_, (u32, String)>("SELECT instance_id, product_name FROM instances")
                .fetch_all(&self.pool)
                .await?;
        let rows = sqlx::query_as::<_, (u32, u32, String)>(
            "SELECT instance_id, measurement_id, values_json FROM instance_measurement_enums",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut overrides = HashMap::with_capacity(rows.len());
        for (instance_id, point_id, json) in rows {
            match serde_json::from_str::<EnumValues>(&json) {
                Ok(values) => {
                    overrides.insert((instance_id, point_id), values);
                },
                Err(error) => {
                    tracing::warn!(instance_id, point_id, %error, "Invalid measurement enum configuration")
                },
            }
        }
        let mut mappings = InstanceMappings::new();
        for (instance_id, product_name) in instances {
            let instance_mappings = mappings.entry(instance_id).or_default();
            for point in catalog.get(&product_name).into_iter().flatten() {
                let options = effective_enum_options(
                    &point.enum_data,
                    overrides.get(&(instance_id, point.measurement_id)),
                );
                let mapping = match build_mapping(&options) {
                    Ok(mapping) => mapping,
                    Err(error) => {
                        tracing::warn!(instance_id, point_id = point.measurement_id, %error, "Invalid measurement enum mapping");
                        ReadingToKey::new()
                    },
                };
                instance_mappings.push((point.measurement_id.to_string(), mapping));
            }
        }
        Ok(mappings)
    }

    async fn resolve_measurement_enums(
        &self,
        mappings: &InstanceMappings,
        last: &mut LastReadings,
    ) -> Result<MeasurementEnumSnapshot> {
        let keyspace = KeySpaceConfig::production_cached();
        let mut snapshot = MeasurementEnumSnapshot::with_capacity(mappings.len());
        for (&instance_id, points) in mappings {
            if points.is_empty() {
                snapshot.insert(instance_id, HashMap::new());
                continue;
            }
            let fields: Vec<_> = points.iter().map(|(id, _)| id.as_str()).collect();
            let value_key = keyspace.instance_measurement_key(instance_id);
            let timestamp_key = keyspace.instance_measurement_ts_key(instance_id);
            let (values, timestamps) = tokio::try_join!(
                self.rtdb.hash_mget(&value_key, &fields),
                self.rtdb.hash_mget(&timestamp_key, &fields),
            )?;
            let cache = last.entry(instance_id).or_default();
            let mut samples = HashMap::with_capacity(points.len());
            for (((point_id, mapping), value), timestamp) in
                points.iter().zip(values).zip(timestamps)
            {
                let timestamp_ms = timestamp
                    .as_deref()
                    .and_then(|bytes| std::str::from_utf8(bytes).ok())
                    .and_then(|ts| ts.parse::<i64>().ok())
                    .filter(|ts| *ts > 0);
                let entry = cache.entry(point_id.clone()).or_insert((
                    None,
                    MeasurementEnumSample {
                        key: None,
                        timestamp_ms: None,
                    },
                ));
                let key = if timestamp_ms.is_none() {
                    None
                } else if entry.0 == value && entry.1.timestamp_ms.is_some() {
                    entry.1.key
                } else {
                    value
                        .as_deref()
                        .and_then(|bytes| std::str::from_utf8(bytes).ok())
                        .and_then(finite_reading)
                        .and_then(|reading| mapping.get(&reading).copied())
                };
                let sample = MeasurementEnumSample { key, timestamp_ms };
                *entry = (value, sample);
                samples.insert(point_id.clone(), sample);
            }
            snapshot.insert(instance_id, samples);
        }
        Ok(snapshot)
    }

    /// Publish a single snapshot that both delivery services consume.
    pub async fn run_measurement_enum_projection(&self, shutdown: CancellationToken) {
        let key = KeySpaceConfig::production_cached().measurement_enum_snapshot_key();
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let catalog = self.measurement_enum_catalog();
        let mut mappings = None;
        let mut last = LastReadings::new();
        let mut published = None;
        let mut reload_at = Instant::now();

        loop {
            tokio::select! {
                _ = shutdown.cancelled() => return,
                _ = tick.tick() => {},
            }
            let reload = Instant::now() >= reload_at;
            if reload {
                reload_at = Instant::now() + Duration::from_secs(1);
                match self.load_measurement_enum_mappings(&catalog).await {
                    Ok(current) if mappings.as_ref() != Some(&current) => {
                        mappings = Some(current);
                        last.clear();
                    },
                    Ok(_) => {},
                    Err(error) => {
                        tracing::warn!(%error, "Failed to load measurement enum mappings");
                        mappings = None;
                        continue;
                    },
                }
            }
            let Some(mappings) = &mappings else { continue };
            match self.resolve_measurement_enums(mappings, &mut last).await {
                Ok(snapshot) if reload || published.as_ref() != Some(&snapshot) => {
                    match self
                        .publish_measurement_enum_snapshot(&key, &snapshot)
                        .await
                    {
                        Ok(()) => published = Some(snapshot),
                        Err(error) => {
                            tracing::warn!(%error, "Failed to publish measurement enum snapshot")
                        },
                    }
                },
                Ok(_) => {},
                Err(error) => {
                    tracing::warn!(%error, "Failed to read measurements for enum snapshot")
                },
            }
        }
    }

    async fn publish_measurement_enum_snapshot(
        &self,
        key: &str,
        snapshot: &MeasurementEnumSnapshot,
    ) -> Result<()> {
        self.rtdb
            .set(
                key,
                Bytes::from(encode_snapshot(snapshot, SystemTimeProvider.now_millis())?),
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::shm_dispatch::NoopDispatch;
    use crate::test_products::{TEST_PRODUCT, product_loader_with_fixture};
    use std::sync::Arc;
    use voltage_rtdb::MemoryRtdb;

    #[tokio::test]
    async fn instance_device_values_resolve_to_shared_numeric_catalog_keys() -> Result<()> {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await?;
        common::test_utils::schema::init_modsrv_schema(&pool).await?;
        sqlx::query(
            "INSERT INTO instances (instance_id, instance_name, product_name)
             VALUES (200, 'diesel', ?1), (201, 'other', ?1)",
        )
        .bind(TEST_PRODUCT)
        .execute(&pool)
        .await?;
        let rtdb = Arc::new(MemoryRtdb::new());
        let manager = InstanceManager::new(
            pool.clone(),
            Arc::clone(&rtdb),
            Arc::new(voltage_routing::RoutingCache::new()),
            product_loader_with_fixture(pool),
            Arc::new(NoopDispatch),
        );

        let request = |value: &str| -> serde_json::Result<PointEnumValuesRequest> {
            serde_json::from_value(serde_json::json!({
                "enumData": [{"key": "1", "value": "0"}, {"key": "2", "value": value}]
            }))
        };
        assert!(
            manager
                .replace_measurement_enum_values(200, 3, request("-0")?)
                .await
                .is_err()
        );
        let options = manager
            .replace_measurement_enum_values(200, 3, request("22")?)
            .await?;
        assert_eq!(options[1].key, "2");
        assert_eq!(options[1].value, "22");
        assert_eq!(options[1].label, "Running");

        let keyspace = KeySpaceConfig::production_cached();
        for id in [200, 201] {
            rtdb.hash_set(
                &keyspace.instance_measurement_key(id),
                "3",
                Bytes::from("22"),
            )
            .await?;
            rtdb.hash_set(
                &keyspace.instance_measurement_ts_key(id),
                "3",
                Bytes::from("1000"),
            )
            .await?;
        }
        let mappings = manager
            .load_measurement_enum_mappings(&manager.measurement_enum_catalog())
            .await?;
        let mut last = LastReadings::new();
        let snapshot = manager
            .resolve_measurement_enums(&mappings, &mut last)
            .await?;
        manager
            .publish_measurement_enum_snapshot(&keyspace.measurement_enum_snapshot_key(), &snapshot)
            .await?;
        let shared = voltage_rtdb::measurement_enum_snapshot(rtdb.as_ref()).await?;
        assert_eq!(shared[&200]["3"].key, Some(2));
        assert_eq!(shared[&200]["3"].timestamp_ms, Some(1000));
        assert_eq!(shared[&201]["3"].key, None);
        assert!(!shared[&200].contains_key("1"));
        assert_eq!(
            rtdb.hash_get(&keyspace.instance_measurement_key(200), "3")
                .await?,
            Some(Bytes::from("22")),
        );

        rtdb.hash_set(
            &keyspace.instance_measurement_key(200),
            "3",
            Bytes::from("99"),
        )
        .await?;
        let snapshot = manager
            .resolve_measurement_enums(&mappings, &mut last)
            .await?;
        assert_eq!(snapshot[&200]["3"].key, None);
        rtdb.hash_set(
            &keyspace.instance_measurement_key(200),
            "3",
            Bytes::from("0"),
        )
        .await?;
        rtdb.hash_set(
            &keyspace.instance_measurement_ts_key(200),
            "3",
            Bytes::from("0"),
        )
        .await?;
        let snapshot = manager
            .resolve_measurement_enums(&mappings, &mut last)
            .await?;
        assert_eq!(snapshot[&200]["3"].key, None);
        Ok(())
    }
}
