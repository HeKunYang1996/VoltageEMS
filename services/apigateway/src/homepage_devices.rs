use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use common::SuccessResponse;
use futures::{StreamExt, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use voltage_rtdb::{KeySpaceConfig, MeasurementEnumPoints, Rtdb, measurement_enum_snapshot};

const INVENTORY_REFRESH: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
pub(crate) const STALE_AFTER_MS: i64 = 60_000;

pub(crate) struct HomepageDevices {
    pub(crate) http: reqwest::Client,
    cached: Mutex<Option<(Instant, Arc<Inventory>)>>,
}

impl HomepageDevices {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(REQUEST_TIMEOUT)
                .build()?,
            cached: Mutex::new(None),
        })
    }

    /// Share topology/point metadata between homepage clients and chart requests.
    pub(crate) async fn inventory(&self) -> Result<Arc<Inventory>> {
        let mut cache = self.cached.lock().await;
        if let Some((fetched, devices)) = cache.as_ref()
            && fetched.elapsed() < INVENTORY_REFRESH
        {
            return Ok(Arc::clone(devices));
        }

        let devices = Arc::new(
            tokio::time::timeout(REQUEST_TIMEOUT, self.fetch_inventory())
                .await
                .context("Homepage inventory request timed out")??,
        );
        *cache = Some((Instant::now(), Arc::clone(&devices)));
        Ok(devices)
    }

    async fn fetch_inventory(&self) -> Result<Inventory> {
        let base_url = common::modsrv_url();
        let base_url = base_url.trim_end_matches('/');
        let topology = self
            .http
            .get(format!("{base_url}/api/station/topology"))
            .send()
            .await?
            .error_for_status()?
            .json::<SuccessResponse<Topology>>()
            .await?
            .data;
        let load_connections = topology.flow_json.load_connections();
        let load_meters: HashSet<_> = load_connections.iter().map(|&(meter, _)| meter).collect();
        let linked_load_meters = topology.flow_json.linked_load_meters(&load_meters);
        let mut seen = HashSet::new();
        let nodes = topology
            .flow_json
            .nodes
            .into_iter()
            .map(|node| node.data)
            .filter(|node| {
                node.instance_id > 0
                    && !matches!(
                        node.product_name.to_ascii_lowercase().as_str(),
                        "station" | "env" | "environment" | "ess" | "generator"
                    )
                    && seen.insert(node.instance_id)
            });

        let devices = stream::iter(nodes)
            .map(|node| async move {
                let points = self.fetch_points(base_url, node.instance_id).await;
                if let Err(error) = &points {
                    tracing::debug!(instance_id = node.instance_id, %error, "Homepage instance points unavailable");
                }
                Device {
                    id: node.instance_id,
                    label: node.label,
                    product_name: node.product_name,
                    product_type: node.product_type,
                    points: points.ok(),
                }
            })
            .buffered(6)
            .collect()
            .await;
        Ok(Inventory {
            devices,
            load_meters,
            metered_loads: load_connections.iter().map(|&(_, load)| load).collect(),
            load_connections,
            linked_load_meters,
        })
    }

    pub(crate) async fn fetch_points(&self, base_url: &str, id: u32) -> Result<DevicePoints> {
        Ok(self
            .http
            .get(format!("{base_url}/api/instances/{id}/points"))
            .send()
            .await?
            .error_for_status()?
            .json::<SuccessResponse<DevicePoints>>()
            .await?
            .data)
    }

    pub(crate) async fn statuses(&self, rtdb: &impl Rtdb, now_ms: i64) -> Result<Vec<Value>> {
        let inventory = self.inventory().await?;
        let enums = measurement_enum_snapshot(rtdb).await.unwrap_or_default();
        let empty_enums = MeasurementEnumPoints::new();
        let mut statuses = Vec::with_capacity(inventory.devices.len());
        for device in &inventory.devices {
            let connection_state = match device.points.as_ref() {
                Some(points) => Some(
                    connection_state(
                        rtdb,
                        device.id,
                        points,
                        enums.get(&device.id).unwrap_or(&empty_enums),
                        now_ms,
                    )
                    .await,
                ),
                None => None,
            };
            statuses.push(json!({
                "instance_id": device.id,
                "instance_name": device.points.as_ref().map_or(device.label.as_str(), |p| &p.instance_name),
                "product_name": device.product_name,
                "product_type": device.product_type,
                "connection_state": connection_state,
            }));
        }
        Ok(statuses)
    }
}

#[derive(Deserialize)]
struct Topology {
    flow_json: Flow,
}

#[derive(Deserialize)]
struct Flow {
    nodes: Vec<Node>,
    #[serde(default)]
    edges: Vec<Edge>,
}

#[derive(Deserialize)]
struct Node {
    #[serde(default)]
    id: String,
    data: NodeData,
}

#[derive(Deserialize)]
struct Edge {
    source: String,
    target: String,
}

impl Flow {
    fn linked_load_meters(&self, meters: &HashSet<u32>) -> Vec<(u32, u32)> {
        let nodes: HashMap<_, _> = self
            .nodes
            .iter()
            .map(|node| (&node.id, node.data.instance_id))
            .collect();
        self.edges
            .iter()
            .filter_map(|edge| {
                let (&a, &b) = (nodes.get(&edge.source)?, nodes.get(&edge.target)?);
                (meters.contains(&a) && meters.contains(&b)).then_some((a, b))
            })
            .collect()
    }

    fn load_connections(&self) -> Vec<(u32, u32)> {
        let nodes: HashMap<_, _> = self
            .nodes
            .iter()
            .map(|node| (&node.id, &node.data))
            .collect();
        self.edges
            .iter()
            .filter_map(|edge| {
                let source = *nodes.get(&edge.source)?;
                let target = *nodes.get(&edge.target)?;
                match (
                    product_kind(&source.product_name),
                    product_kind(&target.product_name),
                ) {
                    (DeviceKind::Meter, DeviceKind::Load) => {
                        Some((source.instance_id, target.instance_id))
                    },
                    (DeviceKind::Load, DeviceKind::Meter) => {
                        Some((target.instance_id, source.instance_id))
                    },
                    _ => None,
                }
            })
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeData {
    instance_id: u32,
    label: String,
    product_name: String,
    product_type: Option<String>,
}

pub(crate) struct Device {
    pub(crate) id: u32,
    label: String,
    pub(crate) product_name: String,
    pub(crate) product_type: Option<String>,
    pub(crate) points: Option<DevicePoints>,
}

pub(crate) struct Inventory {
    pub(crate) devices: Vec<Device>,
    pub(crate) load_meters: HashSet<u32>,
    pub(crate) metered_loads: HashSet<u32>,
    pub(crate) load_connections: Vec<(u32, u32)>,
    pub(crate) linked_load_meters: Vec<(u32, u32)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceKind {
    Inverter,
    Hybrid,
    Battery,
    Diesel,
    Meter,
    Load,
    Other,
}

pub(crate) fn product_kind(name: &str) -> DeviceKind {
    let normalized: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let name = normalized
        .strip_prefix("singlephase")
        .or_else(|| normalized.strip_prefix("threephase"))
        .unwrap_or(&normalized);
    match name {
        "acinverter" | "pvinverter" => DeviceKind::Inverter,
        "hybridinverter" => DeviceKind::Hybrid,
        "battery" | "batterybank" | "bms" => DeviceKind::Battery,
        "diesel" | "dieselgenerator" => DeviceKind::Diesel,
        name if name.contains("meter") => DeviceKind::Meter,
        name if name.contains("load") => DeviceKind::Load,
        _ => DeviceKind::Other,
    }
}

#[derive(Deserialize)]
pub(crate) struct DevicePoints {
    pub(crate) instance_name: String,
    pub(crate) measurements: Vec<Point>,
    actions: Vec<Point>,
    #[serde(default)]
    pub(crate) properties: Vec<Property>,
}

#[derive(Deserialize)]
pub(crate) struct Property {
    pub(crate) name: String,
    pub(crate) unit: Option<String>,
    pub(crate) value: Option<Value>,
}

#[derive(Deserialize)]
pub(crate) struct Point {
    #[serde(alias = "measurement_id", alias = "action_id")]
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) unit: Option<String>,
    #[serde(rename = "type", default)]
    value_type: String,
    #[serde(rename = "enumData", default)]
    enum_data: Vec<serde::de::IgnoredAny>,
    routing: Option<Routing>,
}

#[derive(Deserialize)]
struct Routing {
    enabled: bool,
    channel_id: Option<i32>,
    channel_point_id: Option<u32>,
    channel_type: Option<String>,
}

impl Point {
    pub(crate) fn is_enum(&self) -> bool {
        self.value_type.eq_ignore_ascii_case("enum") || !self.enum_data.is_empty()
    }

    pub(crate) fn is_numeric(&self) -> bool {
        !self.is_enum()
            && matches!(
                self.value_type.to_ascii_lowercase().as_str(),
                "" | "number" | "float" | "double" | "integer"
            )
            && !self
                .name
                .trim_end()
                .to_ascii_lowercase()
                .ends_with(" array")
    }

    fn is_bound(&self) -> bool {
        self.routing.as_ref().is_some_and(|route| {
            route.enabled
                && route.channel_id.is_some_and(|id| id > 0)
                && route.channel_point_id.is_some()
                && matches!(route.channel_type.as_deref(), Some("T" | "S" | "C" | "A"))
        })
    }
}

async fn connection_state(
    rtdb: &impl Rtdb,
    instance_id: u32,
    points: &DevicePoints,
    enum_points: &MeasurementEnumPoints,
    now_ms: i64,
) -> Value {
    let keys = KeySpaceConfig::production_cached();
    let measurement_key = keys.instance_measurement_key(instance_id);
    let measurement_ts = keys.instance_measurement_ts_key(instance_id);
    let action_key = keys.instance_action_key(instance_id);
    let action_ts = keys.instance_action_ts_key(instance_id);
    let (measurements, actions) = tokio::join!(
        count_available(
            rtdb,
            &points.measurements,
            &measurement_key,
            &measurement_ts,
            Some(enum_points),
            now_ms
        ),
        count_available(rtdb, &points.actions, &action_key, &action_ts, None, now_ms),
    );
    let available = measurements + actions;
    let total = points.measurements.len() + points.actions.len();
    let (status, text) = match available {
        0 => ("disconnected", "Disconnected"),
        count if count == total => ("connected", "Connected"),
        _ => ("partial", "Partially connected"),
    };
    json!({"status": status, "text": text, "available_points": available, "total_points": total})
}

async fn count_available(
    rtdb: &impl Rtdb,
    points: &[Point],
    value_key: &str,
    timestamp_key: &str,
    measurement_enums: Option<&MeasurementEnumPoints>,
    now_ms: i64,
) -> usize {
    let bound: Vec<_> = points.iter().filter(|point| point.is_bound()).collect();
    if bound.is_empty() {
        return 0;
    }
    let ids: Vec<_> = bound.iter().map(|point| point.id.to_string()).collect();
    let fields: Vec<_> = ids.iter().map(String::as_str).collect();
    let (values, timestamps) = tokio::join!(
        rtdb.hash_mget(value_key, &fields),
        rtdb.hash_mget(timestamp_key, &fields)
    );
    let (Ok(values), Ok(timestamps)) = (values, timestamps) else {
        return 0;
    };
    bound
        .iter()
        .zip(fields)
        .zip(values.iter().zip(&timestamps))
        .filter(|((point, field), (value, timestamp))| {
            let timestamp_ms =
                if let Some(enum_points) = measurement_enums.filter(|_| point.is_enum()) {
                    enum_points.get(*field).and_then(|sample| {
                        sample
                            .key
                            .and(sample.timestamp_ms)
                            .filter(|_| value.is_some())
                    })
                } else {
                    value
                        .as_deref()
                        .and_then(finite_number)
                        .and(timestamp.as_deref().and_then(sample_timestamp))
                };
            timestamp_ms
                .is_some_and(|ts| ts > 0 && ts <= now_ms + 5000 && now_ms - ts <= STALE_AFTER_MS)
        })
        .count()
}

pub(crate) fn finite_number(bytes: &[u8]) -> Option<f64> {
    std::str::from_utf8(bytes)
        .ok()?
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

pub(crate) fn sample_timestamp(bytes: &[u8]) -> Option<i64> {
    std::str::from_utf8(bytes)
        .ok()?
        .parse::<i64>()
        .ok()
        .filter(|ts| *ts > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;

    #[tokio::test]
    async fn device_status_counts_bound_fresh_points_and_keeps_zero() -> Result<()> {
        let rtdb = voltage_rtdb::MemoryRtdb::new();
        let keys = KeySpaceConfig::production_cached();
        let now_ms = 1_800_000_000_000;
        let points: DevicePoints = serde_json::from_value(json!({
            "instance_name": "battery",
            "measurements": [
                {
                    "measurement_id": 1, "name": "Battery Power", "unit": "kW",
                    "routing": {"enabled": true, "channel_id": 1, "channel_point_id": 0, "channel_type": "T"}
                },
                {
                    "measurement_id": 2, "name": "SOC", "unit": "%",
                    "routing": {"enabled": true, "channel_id": 1, "channel_point_id": 2, "channel_type": "T"}
                }
            ],
            "actions": [{"action_id": 1, "name": "Power Set", "unit": "kW"}]
        }))?;
        for (field, value, timestamp) in [("1", "0", now_ms), ("2", "40", now_ms - 60_001)] {
            rtdb.hash_set(&keys.instance_measurement_key(1), field, Bytes::from(value))
                .await?;
            rtdb.hash_set(
                &keys.instance_measurement_ts_key(1),
                field,
                Bytes::from(timestamp.to_string()),
            )
            .await?;
        }
        let state =
            connection_state(&rtdb, 1, &points, &MeasurementEnumPoints::new(), now_ms).await;
        assert_eq!(state["status"], "partial");
        assert_eq!(state["available_points"], 1);
        assert_eq!(state["total_points"], 3);
        Ok(())
    }
}
