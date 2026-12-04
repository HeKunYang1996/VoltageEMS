/// Periodic data forwarding: SQLite/Redis → MQTT property topic.
///
/// Two background tasks:
/// - `run_data_forwarder` – scans Redis every `report_interval_secs` and
///   publishes to the property topic.
/// - `run_system_monitor` – collects system metrics every
///   `system_monitor_interval_secs` and publishes them.
///
/// `upload_once` is called directly by the call-data handler for on-demand
/// uploads.
use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use regex::Regex;
use rumqttc::QoS;
use sqlx::SqlitePool;
use tokio::time::{self, Duration};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, warn};
use voltage_rtdb::{MeasurementEnumView, Rtdb, measurement_enum_view};

use crate::models::{PropertyEntry, PropertyPayload};
use crate::state::AppState;
use crate::system_monitor;

// ── Public entry points ───────────────────────────────────────────────────────

pub async fn run_data_forwarder(state: Arc<AppState>, shutdown: CancellationToken) {
    loop {
        let interval = state.config.read().await.report_interval_secs;

        tokio::select! {
            _ = time::sleep(Duration::from_secs(interval)) => {}
            _ = shutdown.cancelled() => return,
        }

        upload_once(Arc::clone(&state)).await;
    }
}

pub async fn run_system_monitor(state: Arc<AppState>, shutdown: CancellationToken) {
    loop {
        let (enabled, interval) = {
            let cfg = state.config.read().await;
            (cfg.system_monitor_enabled, cfg.system_monitor_interval_secs)
        };

        tokio::select! {
            _ = time::sleep(Duration::from_secs(interval)) => {}
            _ = shutdown.cancelled() => return,
        }

        if !enabled {
            continue;
        }

        let metrics = system_monitor::collect();
        let device_sn = state.device.device_sn.clone();

        let entry = PropertyEntry {
            source: "gateway".to_string(),
            device: device_sn,
            data_type: "T".to_string(),
            value: serde_json::from_value(serde_json::to_value(&metrics).unwrap_or_default())
                .unwrap_or_default(),
        };

        let payload = PropertyPayload {
            timestamp: Utc::now().timestamp(),
            property: vec![entry],
        };

        if let Err(e) = publish_payload(&state, payload).await {
            warn!("System monitor upload failed: {}", e);
        }
    }
}

/// Triggered by `call-data` MQTT command or on timer tick.
pub async fn upload_once(state: Arc<AppState>) {
    let (patterns, excludes, batch_size) = {
        let cfg = state.config.read().await;
        (
            cfg.subscribe_patterns.clone(),
            cfg.exclude_patterns.clone(),
            cfg.report_batch_size,
        )
    };

    let exclude_res: Vec<Regex> = excludes.iter().filter_map(|p| Regex::new(p).ok()).collect();

    let mut enum_view = measurement_enum_view(state.rtdb.as_ref()).await;
    let entries = collect_redis_data(
        state.rtdb.as_ref(),
        &state.sqlite,
        &patterns,
        &exclude_res,
        &mut enum_view,
    )
    .await;
    if entries.is_empty() {
        debug!("No instance data to upload");
    } else {
        // Publish instance data in batches.
        for chunk in entries.chunks(batch_size) {
            let payload = PropertyPayload {
                timestamp: Utc::now().timestamp(),
                property: chunk.to_vec(),
            };
            if let Err(e) = publish_payload(&state, payload).await {
                error!("Data upload failed: {}", e);
            }
        }
    }

    // Homepage data uses the same MQTT topic but is a separate message, like
    // the independently published `source: gateway` system-monitor payload.
    // The SQLite query completes before Redis lookups or MQTT publishing, so
    // no SQLite connection is held across network I/O.
    match collect_homepage_data(&state.sqlite, state.rtdb.as_ref(), &state.device.device_sn).await {
        Ok(Some(entry)) => {
            let payload = PropertyPayload {
                timestamp: Utc::now().timestamp(),
                property: vec![entry],
            };
            if let Err(e) = publish_payload(&state, payload).await {
                error!("Homepage data upload failed: {}", e);
            }
        },
        Ok(None) => debug!("No homepage data to upload"),
        Err(e) => warn!("Failed to collect homepage data: {}", e),
    }
}

// ── Internal helpers ──────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct CalculatedPointRow {
    id: i64,
    formula: Option<String>,
}

/// Build a homepage virtual-device entry for the existing property protocol.
///
/// This is equivalent to a logical `homepage:{gatewaySN}:M` hash. Point IDs are
/// used as stable field names because display names are not unique.
async fn collect_homepage_data<R: Rtdb>(
    sqlite: &SqlitePool,
    rtdb: &R,
    gateway_sn: &str,
) -> anyhow::Result<Option<PropertyEntry>> {
    let points = sqlx::query_as::<_, CalculatedPointRow>(
        "SELECT id, formula FROM calculated_points ORDER BY id",
    )
    .fetch_all(sqlite)
    .await?;

    if points.is_empty() {
        return Ok(None);
    }

    // fetch_all has returned the pooled SQLite connection before Redis I/O.
    let mut value = HashMap::with_capacity(points.len());
    for point in points {
        let resolved = match point.formula.as_deref().map(str::trim) {
            Some(formula) if !formula.is_empty() => resolve_calculated_value(rtdb, formula).await,
            _ => serde_json::Value::Null,
        };
        value.insert(point.id.to_string(), resolved);
    }

    Ok(Some(PropertyEntry {
        source: "homepage".to_string(),
        device: gateway_sn.to_string(),
        data_type: "M".to_string(),
        value,
    }))
}

/// Formula syntax is `hash_key:field_id`; split at the final colon because
/// Redis hash keys themselves contain colons (for example `inst:200:M`).
async fn resolve_calculated_value<R: Rtdb>(rtdb: &R, formula: &str) -> serde_json::Value {
    let Some((hash_key, field_id)) = formula.rsplit_once(':') else {
        return serde_json::Value::Null;
    };
    if hash_key.is_empty() || field_id.is_empty() {
        return serde_json::Value::Null;
    }

    match rtdb.hash_get(hash_key, field_id).await {
        Ok(Some(bytes)) => std::str::from_utf8(&bytes)
            .ok()
            .and_then(|raw| raw.parse::<f64>().ok())
            .and_then(serde_json::Number::from_f64)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Ok(None) => serde_json::Value::Null,
        Err(e) => {
            warn!("Failed to resolve homepage formula '{}': {}", formula, e);
            serde_json::Value::Null
        },
    }
}

async fn collect_redis_data<R: Rtdb>(
    rtdb: &R,
    db: &SqlitePool,
    patterns: &[String],
    excludes: &[Regex],
    enum_view: &mut MeasurementEnumView,
) -> Vec<PropertyEntry> {
    let mut entries = Vec::new();

    for pattern in patterns {
        let keys = match rtdb.scan_match(pattern).await {
            Ok(k) => k,
            Err(e) => {
                warn!("SCAN '{}' failed: {}", pattern, e);
                continue;
            },
        };

        for key in keys {
            if excludes.iter().any(|re| re.is_match(&key)) {
                continue;
            }

            // Parse key into (source, device, data_type)
            let parts: Vec<&str> = key.splitn(3, ':').collect();
            let [source, device, data_type] = parts.as_slice() else {
                continue;
            };

            let enum_points = if *source == "inst"
                && *data_type == "M"
                && let Ok(instance_id) = device.parse::<u32>()
            {
                enum_view.points_for(db, instance_id).await
            } else {
                None
            };

            let fields = match rtdb.hash_get_all(&key).await {
                Ok(f) if !f.is_empty() || enum_points.is_some_and(|points| !points.is_empty()) => f,
                Ok(_) => continue,
                Err(e) => {
                    warn!("HGETALL '{}' failed: {}", key, e);
                    continue;
                },
            };

            let mut value: HashMap<String, serde_json::Value> = fields
                .into_iter()
                .filter(|(k, _)| !k.starts_with('_'))
                .map(|(k, v)| {
                    let parsed = enum_points
                        .and_then(|points| points.get(&k))
                        .map(|sample| serde_json::json!(sample.key))
                        .unwrap_or_else(|| crate::mqtt::parse_redis_value(&v));
                    (k, parsed)
                })
                .collect();

            if let Some(points) = enum_points {
                for id in points.keys() {
                    value.entry(id.clone()).or_insert(serde_json::Value::Null);
                }
            }
            if value.is_empty() {
                continue;
            }

            entries.push(PropertyEntry {
                source: source.to_string(),
                // Cloud side expects underscores (spaces from Redis key converted here)
                device: device.replace(' ', "_"),
                data_type: data_type.to_string(),
                value,
            });
        }
    }

    entries
}

async fn publish_payload(state: &AppState, payload: PropertyPayload) -> anyhow::Result<()> {
    let guard = state.mqtt_client.lock().await;
    let client = guard
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("MQTT not connected"))?;

    let json = serde_json::to_string(&payload)?;
    client
        .publish(&state.topics.property, QoS::AtLeastOnce, false, json)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use sqlx::SqlitePool;
    use voltage_rtdb::Rtdb;
    use voltage_rtdb::helpers::create_test_rtdb;

    use super::{collect_homepage_data, collect_redis_data};

    #[tokio::test]
    async fn instance_upload_uses_shared_numeric_enum_keys_and_keeps_other_values()
    -> anyhow::Result<()> {
        let rtdb = create_test_rtdb();
        let keyspace = voltage_rtdb::KeySpaceConfig::production_cached();
        let key = keyspace.instance_measurement_key(200);
        rtdb.hash_set(&key, "9", Bytes::from("22")).await?;
        rtdb.hash_set(&key, "10", Bytes::from("99")).await?;
        rtdb.hash_set(&key, "101", Bytes::from("12.5")).await?;
        let snapshot = serde_json::from_value(serde_json::json!({
            "200": {
                "9": {"key": 1, "timestamp_ms": 1000},
                "10": {"key": null, "timestamp_ms": 1000}
            }
        }))?;
        let db = SqlitePool::connect("sqlite::memory:").await?;
        let mut view = voltage_rtdb::MeasurementEnumView::new(snapshot);
        let entries = collect_redis_data(rtdb.as_ref(), &db, &[key], &[], &mut view).await;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].value["9"], serde_json::json!(1));
        assert!(entries[0].value["10"].is_null());
        assert_eq!(entries[0].value["101"], serde_json::json!(12.5));
        Ok(())
    }

    #[tokio::test]
    async fn instance_upload_masks_missing_or_expired_enum_results() -> anyhow::Result<()> {
        let db = SqlitePool::connect("sqlite::memory:").await?;
        common::test_utils::schema::init_modsrv_schema(&db).await?;
        let products = tempfile::tempdir()?;
        std::fs::write(
            products.path().join("TestEnumMeter.json"),
            r#"{
                "name": "TestEnumMeter", "type": "Meter",
                "M": [
                    {"id": 3, "name": "Mode", "type": "enum",
                     "enumData": [{"key": "2", "label": "Run", "value": "22"}]},
                    {"id": 101, "name": "Power", "type": "number"}
                ]
            }"#,
        )?;
        sqlx::query(
            "INSERT INTO service_config (service_name, key, value, type)
             VALUES ('modsrv', 'products_path', ?, 'string')",
        )
        .bind(products.path().to_string_lossy().as_ref())
        .execute(&db)
        .await?;
        sqlx::query(
            "INSERT INTO instances(instance_id, instance_name, product_name)
             VALUES (200, 'test-meter', 'TestEnumMeter')",
        )
        .execute(&db)
        .await?;
        let rtdb = create_test_rtdb();
        let keyspace = voltage_rtdb::KeySpaceConfig::production_cached();
        let key = keyspace.instance_measurement_key(200);
        rtdb.hash_set(&key, "3", Bytes::from("22")).await?;
        rtdb.hash_set(&key, "101", Bytes::from("12.5")).await?;

        for expired in [false, true] {
            if expired {
                let snapshot = serde_json::json!({
                    "published_at_ms": 1,
                    "instances": { "200": { "3": { "key": 2, "timestamp_ms": 1000 } } }
                });
                rtdb.set(
                    &keyspace.measurement_enum_snapshot_key(),
                    Bytes::from(snapshot.to_string()),
                )
                .await?;
            }
            let mut view = voltage_rtdb::measurement_enum_view(rtdb.as_ref()).await;
            let entries = collect_redis_data(
                rtdb.as_ref(),
                &db,
                std::slice::from_ref(&key),
                &[],
                &mut view,
            )
            .await;
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].value["3"], serde_json::Value::Null);
            assert_eq!(entries[0].value["101"], serde_json::json!(12.5));
        }
        Ok(())
    }

    #[tokio::test]
    async fn homepage_data_uses_point_ids_and_resolves_redis_formulas() {
        let sqlite = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query(
            "CREATE TABLE calculated_points (
                id INTEGER PRIMARY KEY,
                formula TEXT
            )",
        )
        .execute(&sqlite)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO calculated_points (id, formula) VALUES
                (1, 'inst:200:M:active_power'),
                (2, ''),
                (3, 'invalid'),
                (4, 'inst:200:M:missing')",
        )
        .execute(&sqlite)
        .await
        .unwrap();

        let rtdb = create_test_rtdb();
        rtdb.hash_set("inst:200:M", "active_power", Bytes::from("12.5"))
            .await
            .unwrap();

        let entry = collect_homepage_data(&sqlite, rtdb.as_ref(), "20f0bcc6c1a8cddf")
            .await
            .unwrap()
            .unwrap();

        assert_eq!(entry.source, "homepage");
        assert_eq!(entry.device, "20f0bcc6c1a8cddf");
        assert_eq!(entry.data_type, "M");
        assert_eq!(entry.value["1"], serde_json::json!(12.5));
        assert!(entry.value["2"].is_null());
        assert!(entry.value["3"].is_null());
        assert!(entry.value["4"].is_null());
    }

    #[tokio::test]
    async fn homepage_data_is_absent_when_no_points_are_configured() {
        let sqlite = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query(
            "CREATE TABLE calculated_points (
                id INTEGER PRIMARY KEY,
                formula TEXT
            )",
        )
        .execute(&sqlite)
        .await
        .unwrap();

        let rtdb = create_test_rtdb();
        let entry = collect_homepage_data(&sqlite, rtdb.as_ref(), "gateway-sn")
            .await
            .unwrap();
        assert!(entry.is_none());
    }
}
