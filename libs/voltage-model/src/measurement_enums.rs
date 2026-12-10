//! Shared snapshot of the resolved wire values for instance enum measurements.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

use crate::product_lib::ProductLibrary;

const SNAPSHOT_MAX_AGE_MS: i64 = 5_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeasurementEnumSample {
    pub key: Option<u64>,
    pub timestamp_ms: Option<i64>,
}

pub type MeasurementEnumPoints = HashMap<String, MeasurementEnumSample>;
pub type MeasurementEnumSnapshot = HashMap<u32, MeasurementEnumPoints>;

#[derive(Serialize, Deserialize)]
struct Snapshot<T> {
    published_at_ms: i64,
    instances: T,
}

/// One view per delivery batch. Missing instances can be identified from their
/// product definitions even when Redis has no projection yet.
#[derive(Default)]
pub struct MeasurementEnumView {
    projected: MeasurementEnumSnapshot,
    catalog_points: Option<MeasurementEnumSnapshot>,
}

impl MeasurementEnumView {
    pub fn new(projected: MeasurementEnumSnapshot) -> Self {
        Self {
            projected,
            catalog_points: None,
        }
    }

    pub async fn points_for(
        &mut self,
        db: &SqlitePool,
        instance_id: u32,
    ) -> Option<&MeasurementEnumPoints> {
        if let Some(points) = self.projected.get(&instance_id) {
            return Some(points);
        }
        if self.catalog_points.is_none() {
            self.catalog_points = Some(match load_catalog_points(db).await {
                Ok(points) => points,
                Err(error) => {
                    tracing::warn!(%error, "Unable to identify instance measurement enum points");
                    MeasurementEnumSnapshot::new()
                },
            });
        }
        self.catalog_points.as_ref()?.get(&instance_id)
    }
}

async fn load_catalog_points(db: &SqlitePool) -> anyhow::Result<MeasurementEnumSnapshot> {
    let rows =
        sqlx::query_as::<_, (u32, String)>("SELECT instance_id, product_name FROM instances")
            .fetch_all(db)
            .await?;
    let configured_path = sqlx::query_scalar::<_, String>(
        "SELECT value FROM service_config
         WHERE key = 'products_path' AND service_name IN ('modsrv', 'global')
         ORDER BY service_name = 'modsrv' DESC LIMIT 1",
    )
    .fetch_optional(db)
    .await?;

    let products_dir = match configured_path.as_deref().map(Path::new) {
        Some(path) if path.is_dir() => Some(path.to_path_buf()),
        Some(path) => {
            // In Docker, modsrv sees /app/config and the delivery services
            // see the same directory beside the shared voltage.db file.
            let relative = path
                .strip_prefix("/app/config")
                .or_else(|_| path.strip_prefix("config"))
                .or_else(|_| path.strip_prefix("./config"));
            if let Ok(relative) = relative {
                sqlx::query_as::<_, (i32, String, String)>("PRAGMA database_list")
                    .fetch_all(db)
                    .await?
                    .into_iter()
                    .find(|(_, name, _)| name == "main")
                    .and_then(|(_, _, path)| {
                        PathBuf::from(path)
                            .parent()
                            .map(|parent| parent.join("config").join(relative))
                    })
                    .filter(|path| path.is_dir())
            } else {
                None
            }
        },
        None => None,
    };
    let catalog = match ProductLibrary::load(products_dir.as_deref()) {
        Ok(catalog) => catalog,
        Err(error) => {
            tracing::warn!(%error, "Unable to load external products for enum fallback");
            ProductLibrary::builtin_only()
        },
    };
    Ok(rows
        .into_iter()
        .map(|(instance_id, product_name)| {
            let points = catalog
                .get(&product_name)
                .into_iter()
                .flat_map(|product| &product.measurements)
                .filter(|point| point.value_type == "enum")
                .map(|point| (point.id.to_string(), MeasurementEnumSample::default()))
                .collect();
            (instance_id, points)
        })
        .collect())
}

/// Keys are decimal strings in the catalog and exact JSON integers on the wire.
pub fn numeric_enum_key(key: &str) -> Option<u64> {
    key.parse::<u64>()
        .ok()
        .filter(|number| *number <= 9_007_199_254_740_991 && number.to_string() == key)
}

pub fn encode_snapshot(
    points: &MeasurementEnumSnapshot,
    published_at_ms: i64,
) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(&Snapshot {
        published_at_ms,
        instances: points,
    })
}

pub fn decode_snapshot(bytes: &[u8], now_ms: i64) -> serde_json::Result<MeasurementEnumSnapshot> {
    let mut snapshot: Snapshot<MeasurementEnumSnapshot> = serde_json::from_slice(bytes)?;
    let age_ms = now_ms.saturating_sub(snapshot.published_at_ms);
    if !(0..SNAPSHOT_MAX_AGE_MS).contains(&age_ms) {
        for points in snapshot.instances.values_mut() {
            for sample in points.values_mut() {
                *sample = MeasurementEnumSample::default();
            }
        }
    }
    Ok(snapshot.instances)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurement_enum_snapshot_expiry_keeps_point_identity_and_clears_value_and_time()
    -> serde_json::Result<()> {
        let sample = MeasurementEnumSample {
            key: Some(0),
            timestamp_ms: Some(10),
        };
        let snapshot = MeasurementEnumSnapshot::from([
            (
                200,
                MeasurementEnumPoints::from([("3".to_string(), sample)]),
            ),
            (201, MeasurementEnumPoints::new()),
        ]);
        let encoded = encode_snapshot(&snapshot, 3000)?;
        assert_eq!(decode_snapshot(&encoded, 7999)?[&200]["3"], sample);
        for now in [2999, 8000, 9000] {
            let samples = decode_snapshot(&encoded, now)?;
            assert_eq!(samples[&200]["3"], MeasurementEnumSample::default());
            assert!(samples[&201].is_empty());
        }
        Ok(())
    }
}
