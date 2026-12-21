use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use bytes::Bytes;
use chrono::Utc;
use dashmap::DashMap;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};
use voltage_rtdb::{KeySpaceConfig, MeasurementEnumPoints, Rtdb, measurement_enum_view};

use crate::homepage_devices::{
    HomepageDevices, Inventory, STALE_AFTER_MS, finite_number, sample_timestamp,
};
use crate::statistics_energy::{Measurement, power_channel, power_point};

// ── Subscription State ────────────────────────────────────────────────────────

/// Cached metadata for a homepage calculated point.
#[derive(Debug, Clone)]
pub struct HomepagePoint {
    pub id: i64,
    pub name: String,
    pub unit: String,
    pub imgurl: String,
    /// Redis lookup: "hash_key:field_id" → HGET hash_key field_id
    pub formula: String,
}

#[derive(Debug, Clone, Default)]
pub struct Subscription {
    pub source: String,
    pub channels: Vec<i64>,
    pub data_types: Vec<String>,
    pub interval_ms: u64,
}

#[derive(Debug)]
struct ClientHandle {
    tx: mpsc::UnboundedSender<String>,
    sub: RwLock<Subscription>,
    data_type_ws: String,
    connected_at: i64,
    last_activity: Arc<AtomicI64>,
}

// ── WebSocket Hub ─────────────────────────────────────────────────────────────

pub struct WsHub {
    clients: DashMap<String, Arc<ClientHandle>>,
    rtdb: Arc<voltage_rtdb::RedisRtdb>,
    db: SqlitePool,
}

impl WsHub {
    pub fn new(rtdb: Arc<voltage_rtdb::RedisRtdb>, db: SqlitePool) -> Arc<Self> {
        Arc::new(Self {
            clients: DashMap::new(),
            rtdb,
            db,
        })
    }

    pub fn register(
        &self,
        client_id: String,
        data_type_ws: String,
    ) -> mpsc::UnboundedReceiver<String> {
        let (tx, rx) = mpsc::unbounded_channel();
        let now = Utc::now().timestamp();

        let handle = Arc::new(ClientHandle {
            tx,
            sub: RwLock::new(Subscription {
                source: "inst".to_string(),
                channels: Vec::new(),
                data_types: Vec::new(),
                interval_ms: 1000,
            }),
            data_type_ws,
            connected_at: now,
            last_activity: Arc::new(AtomicI64::new(now)),
        });

        self.clients.insert(client_id, handle);
        rx
    }

    pub fn deregister(&self, client_id: &str) {
        self.clients.remove(client_id);
        info!("WS client disconnected: {}", client_id);
    }

    pub fn update_subscription(
        &self,
        client_id: &str,
        source: String,
        channels: Vec<i64>,
        data_types: Vec<String>,
        interval_ms: u64,
    ) {
        if let Some(handle) = self.clients.get(client_id)
            && let Ok(mut sub) = handle.sub.write()
        {
            sub.source = source;
            sub.channels = channels;
            sub.data_types = data_types;
            sub.interval_ms = interval_ms;
        }
    }

    fn clear_subscription(&self, client_id: &str, source: &str) {
        if let Some(handle) = self.clients.get(client_id)
            && let Ok(mut sub) = handle.sub.write()
            && sub.source == source
        {
            *sub = Subscription::default();
        }
    }

    pub fn update_activity(&self, client_id: &str) {
        if let Some(handle) = self.clients.get(client_id) {
            handle
                .last_activity
                .store(Utc::now().timestamp(), Ordering::Relaxed);
        }
    }

    pub fn send_to(&self, client_id: &str, msg: String) -> bool {
        match self.clients.get(client_id) {
            Some(handle) => handle.tx.send(msg).is_ok(),
            _ => false,
        }
    }

    pub fn broadcast(&self, msg: &str) -> (usize, Vec<String>) {
        let mut count = 0;
        let mut ids = Vec::new();
        for entry in self.clients.iter() {
            if entry.tx.send(msg.to_string()).is_ok() {
                count += 1;
                ids.push(entry.key().clone());
            }
        }
        (count, ids)
    }

    #[allow(dead_code)]
    pub fn connection_count(&self) -> usize {
        self.clients.len()
    }

    pub fn get_status(&self) -> Value {
        let mut connections = serde_json::Map::new();
        let mut subscriptions_map = serde_json::Map::new();

        for entry in self.clients.iter() {
            let id = entry.key();
            let Ok(sub) = entry.sub.read() else {
                continue;
            };

            connections.insert(
                id.clone(),
                json!({
                    "data_type": entry.data_type_ws,
                    "connected_at": entry.connected_at,
                    "last_activity": entry.last_activity.load(Ordering::Relaxed),
                }),
            );

            subscriptions_map.insert(
                id.clone(),
                json!({
                    "source": &sub.source,
                    "channels": &sub.channels,
                    "data_types": &sub.data_types,
                    "interval": sub.interval_ms,
                }),
            );
        }

        json!({
            "running": true,
            "connection_count": self.clients.len(),
            "connections_info": connections,
            "subscriptions": subscriptions_map,
        })
    }

    /// Cleanup clients that have been inactive for > 5 minutes.
    pub fn cleanup_inactive(&self) {
        let now = Utc::now().timestamp();
        let inactive: Vec<String> = self
            .clients
            .iter()
            .filter(|e| now - e.last_activity.load(Ordering::Relaxed) > 300)
            .map(|e| e.key().clone())
            .collect();

        for id in inactive {
            warn!("Removing inactive WS client: {}", id);
            self.clients.remove(&id);
        }
    }
}

// ── Background Tasks ──────────────────────────────────────────────────────────

/// Sentinel string sent via the text channel to trigger a WebSocket Ping frame.
/// The send_task converts this to `Message::Ping` so the browser WebSocket
/// library handles keepalive natively without surfacing an "unknown message
/// type" warning in application-level code.
const WS_PING_SENTINEL: &str = "\x00__ping__\x00";

/// Periodic heartbeat: sends a native WebSocket Ping frame to every client.
/// The browser responds automatically with a Pong; no application-level
/// handler is needed on the frontend.
pub async fn run_heartbeat(hub: Arc<WsHub>, shutdown: CancellationToken) {
    let mut interval = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => break,
            _ = interval.tick() => {
                hub.broadcast(WS_PING_SENTINEL);
                hub.cleanup_inactive();
            }
        }
    }
}

/// Periodic data push to subscribed clients.
pub async fn run_data_push(hub: Arc<WsHub>, shutdown: CancellationToken, interval_secs: u64) {
    let mut interval = tokio::time::interval(Duration::from_secs(interval_secs.max(1)));
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => break,
            _ = interval.tick() => {
                push_subscribed_data(&hub).await;
            }
        }
    }
}

async fn push_subscribed_data(hub: &Arc<WsHub>) {
    let client_ids: Vec<String> = hub.clients.iter().map(|e| e.key().clone()).collect();
    let mut enum_view = None;

    for client_id in client_ids {
        let (source, channels, data_types) = {
            let Some(handle) = hub.clients.get(&client_id) else {
                continue;
            };
            let Ok(sub) = handle.sub.read() else {
                continue;
            };
            if sub.channels.is_empty() || sub.source == "homepage" {
                continue;
            }
            (
                sub.source.clone(),
                sub.channels.clone(),
                sub.data_types.clone(),
            )
        };

        if source == "rule" {
            if let Some(rule_id) = channels.first() {
                push_rule_data(hub, &client_id, *rule_id).await;
            }
            continue;
        }

        // Standard source:channel_id:data_type subscriptions
        let mut all_updates = Vec::new();
        for channel_id in &channels {
            for dt in &data_types {
                let enum_points = if source == "inst"
                    && dt == "M"
                    && let Ok(instance_id) = u32::try_from(*channel_id)
                {
                    if enum_view.is_none() {
                        enum_view = Some(measurement_enum_view(hub.rtdb.as_ref()).await);
                    }
                    if let Some(view) = enum_view.as_mut() {
                        view.points_for(&hub.db, instance_id).await
                    } else {
                        None
                    }
                } else {
                    None
                };
                let val_key = format!("{}:{}:{}", source, channel_id, dt);
                let ts_key = format!("{}:{}:{}:ts", source, channel_id, dt);

                let values_raw = match hub.rtdb.hash_get_all(&val_key).await {
                    Ok(v)
                        if !v.is_empty()
                            || enum_points.is_some_and(|points| !points.is_empty()) =>
                    {
                        v
                    },
                    Err(e) => {
                        debug!("HGETALL {} error: {}", val_key, e);
                        continue;
                    },
                    _ => continue,
                };

                let ts_raw = hub.rtdb.hash_get_all(&ts_key).await.unwrap_or_default();

                let (values_obj, ts_obj) = subscription_values(&values_raw, &ts_raw, enum_points);

                all_updates.push(json!({
                    "source": source,
                    "channel_id": channel_id,
                    "data_type": dt,
                    "values": values_obj,
                    "ts": ts_obj,
                }));
            }
        }

        if !all_updates.is_empty() {
            let now = Utc::now().timestamp();
            let msg = json!({
                "type": "data_batch",
                "id": format!("batch_{}", now),
                "timestamp": now,
                "data": { "updates": all_updates },
            })
            .to_string();
            hub.send_to(&client_id, msg);
        }
    }
}

/// Resolve the values and timestamps sent in a standard subscription update.
fn subscription_values(
    values_raw: &HashMap<String, Bytes>,
    ts_raw: &HashMap<String, Bytes>,
    enum_points: Option<&MeasurementEnumPoints>,
) -> (
    serde_json::Map<String, Value>,
    serde_json::Map<String, Value>,
) {
    let mut values_obj: serde_json::Map<String, Value> = values_raw
        .iter()
        .map(|(k, v)| {
            if let Some(sample) = enum_points.and_then(|points| points.get(k)) {
                return (k.clone(), json!(sample.key));
            }
            let num = String::from_utf8_lossy(v)
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
                .unwrap_or(Value::Null);
            (k.clone(), num)
        })
        .collect();

    let mut ts_obj: serde_json::Map<String, Value> = ts_raw
        .iter()
        .map(|(k, v)| {
            let ts = String::from_utf8_lossy(v)
                .parse::<i64>()
                .ok()
                .map(serde_json::Number::from)
                .map(Value::Number)
                .unwrap_or(Value::Null);
            (k.clone(), ts)
        })
        .collect();

    if let Some(points) = enum_points {
        for (id, sample) in points {
            if let Some(value) = values_obj.get(id)
                && !value.is_null()
            {
                ts_obj.insert(id.clone(), json!(sample.timestamp_ms));
            } else {
                values_obj.insert(id.clone(), Value::Null);
                ts_obj.insert(id.clone(), Value::Null);
            }
        }
    }
    (values_obj, ts_obj)
}

/// Load calculated_points from SQLite once at subscribe time.
async fn load_homepage_points(db: &SqlitePool) -> Vec<HomepagePoint> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        name: String,
        formula: Option<String>,
        unit: Option<String>,
        imgurl: Option<String>,
    }

    match sqlx::query_as::<_, Row>(
        "SELECT id, name, formula, unit, imgurl FROM calculated_points ORDER BY id",
    )
    .fetch_all(db)
    .await
    {
        Ok(rows) => rows
            .into_iter()
            .map(|r| HomepagePoint {
                id: r.id,
                name: r.name,
                unit: r.unit.unwrap_or_default(),
                imgurl: r.imgurl.unwrap_or_default(),
                formula: r.formula.unwrap_or_default(),
            })
            .collect(),
        Err(e) => {
            error!("Failed to load calculated_points: {}", e);
            Vec::new()
        },
    }
}

/// Build one station-wide snapshot per tick for all homepage subscribers.
pub(crate) async fn run_homepage_push(
    hub: Arc<WsHub>,
    devices: Arc<HomepageDevices>,
    shutdown: CancellationToken,
    interval_secs: u64,
) {
    let mut interval = tokio::time::interval(Duration::from_secs(interval_secs));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => break,
            _ = interval.tick() => push_homepage_data(&hub, &devices).await,
        }
    }
}

async fn push_homepage_data(hub: &WsHub, devices: &HomepageDevices) {
    let client_ids: Vec<_> = hub
        .clients
        .iter()
        .filter_map(|client| {
            let sub = client.sub.read().ok()?;
            (sub.source == "homepage").then(|| client.key().clone())
        })
        .collect();
    if client_ids.is_empty() {
        return;
    }

    let now = Utc::now();
    let inventory = devices.inventory().await.ok();
    let (updates, statuses) = tokio::join!(
        homepage_updates(&hub.db, hub.rtdb.as_ref(), inventory.as_deref()),
        devices.statuses(hub.rtdb.as_ref(), now.timestamp_millis()),
    );
    let statuses = statuses
        .inspect_err(|error| debug!(%error, "Homepage device status unavailable"))
        .ok();
    let message = json!({
        "type": "homepage_batch",
        "id": format!("homepage_batch_{}", now.timestamp()),
        "timestamp": now.timestamp(),
        "data": { "updates": updates, "devices": statuses },
    })
    .to_string();
    for id in client_ids {
        if let Some(client) = hub.clients.get(&id)
            && let Ok(sub) = client.sub.read()
            && sub.source == "homepage"
        {
            let _ = client.tx.send(message.clone());
        }
    }
}

async fn homepage_updates(
    db: &SqlitePool,
    rtdb: &impl Rtdb,
    inventory: Option<&Inventory>,
) -> Vec<Value> {
    let points = load_homepage_points(db).await;
    futures::stream::iter(points)
        .map(|point| async move {
            let (value, ts) = match (point.id, point.name.as_str()) {
                (5, "PV Power") => homepage_power(rtdb, inventory, 0).await,
                (6, "Diesel Power") => homepage_power(rtdb, inventory, 1).await,
                (7, "BESS Power") => homepage_power(rtdb, inventory, 3).await,
                (19, "SOC") => homepage_soc(rtdb, inventory, &point.formula).await,
                _ => homepage_reading(rtdb, &point.formula).await,
            };
            json!({
                "id": point.id,
                "name": point.name,
                "values": value,
                "ts": value.and(ts),
                "unit": point.unit,
                "imgurl": point.imgurl,
            })
        })
        .buffered(6)
        .collect()
        .await
}

async fn homepage_reading(rtdb: &impl Rtdb, formula: &str) -> (Option<f64>, Option<i64>) {
    match formula.rsplit_once(':') {
        Some((key, field)) if !key.is_empty() && !field.is_empty() => {
            let timestamp_key = KeySpaceConfig::point_timestamp_key(key);
            let (value, ts) = tokio::join!(
                rtdb.hash_get(key, field),
                rtdb.hash_get(&timestamp_key, field)
            );
            (
                value.ok().flatten().as_deref().and_then(finite_number),
                ts.ok().flatten().as_deref().and_then(sample_timestamp),
            )
        },
        _ => (None, None),
    }
}

async fn model_reading(rtdb: &impl Rtdb, point: &Measurement) -> Option<(f64, i64)> {
    let key = &point.key.redis_key;
    let field = &point.key.point_id;
    let timestamp_key = KeySpaceConfig::point_timestamp_key(key);
    let (value, ts) = tokio::join!(
        rtdb.hash_get(key, field),
        rtdb.hash_get(&timestamp_key, field)
    );
    let value = point.value(finite_number(value.ok().flatten()?.as_ref())?)?;
    let ts = sample_timestamp(ts.ok().flatten()?.as_ref())?;
    let now = Utc::now().timestamp_millis();
    (ts <= now + 5_000 && now - ts <= STALE_AFTER_MS).then_some((value, ts))
}

async fn homepage_power(
    rtdb: &impl Rtdb,
    inventory: Option<&Inventory>,
    channel: usize,
) -> (Option<f64>, Option<i64>) {
    let Some(inventory) = inventory else {
        return (None, None);
    };
    let points: Option<Vec<_>> = inventory
        .devices
        .iter()
        .filter(|device| power_channel(device, inventory) == Some(channel))
        .map(|device| power_point(device, channel))
        .collect();
    let Some(points) = points else {
        return (None, None);
    };
    let readings = futures::stream::iter(points)
        .map(|point| async move { model_reading(rtdb, &point).await })
        .buffered(6)
        .collect::<Vec<_>>()
        .await;
    let Some(readings) = readings.into_iter().collect::<Option<Vec<_>>>() else {
        return (None, None);
    };
    let sum = readings.iter().map(|(value, _)| value).sum::<f64>();
    (
        sum.is_finite()
            .then_some(sum)
            .filter(|_| !readings.is_empty()),
        readings.iter().map(|(_, ts)| *ts).min(),
    )
}

async fn homepage_soc(
    rtdb: &impl Rtdb,
    inventory: Option<&Inventory>,
    formula: &str,
) -> (Option<f64>, Option<i64>) {
    let Some(inventory) = inventory else {
        return (None, None);
    };
    let Some(point) = homepage_soc_point(inventory, formula) else {
        return (None, None);
    };
    model_reading(rtdb, &point)
        .await
        .filter(|(value, _)| (0.0..=100.0).contains(value))
        .map_or((None, None), |(value, ts)| (Some(value), Some(ts)))
}

fn homepage_soc_point(inventory: &Inventory, formula: &str) -> Option<Measurement> {
    let mut points = inventory
        .devices
        .iter()
        .filter(|device| power_channel(device, inventory) == Some(3))
        .filter_map(|device| Measurement::find(device, &["SOC"], "%"));
    let first = points.next()?;
    if let Some((key, field)) = formula.rsplit_once(':') {
        if first.key.redis_key == key && first.key.point_id == field {
            return Some(first);
        }
        if let Some(point) =
            points.find(|point| point.key.redis_key == key && point.key.point_id == field)
        {
            return Some(point);
        }
    }
    Some(first)
}

async fn push_rule_data(hub: &Arc<WsHub>, client_id: &str, rule_id: i64) {
    let key = format!("rule:{}:exec", rule_id);
    match hub.rtdb.hash_get_all(&key).await {
        Ok(data) if !data.is_empty() => {
            let to_str = |b: &Bytes| String::from_utf8_lossy(b).to_string();

            let rule_name = data.get("rule_name").map(to_str).unwrap_or_default();

            let exec_timestamp: i64 = data
                .get("timestamp")
                .and_then(|v| String::from_utf8_lossy(v).parse().ok())
                .unwrap_or(0);

            let success = data
                .get("success")
                .map(|v| String::from_utf8_lossy(v).eq_ignore_ascii_case("true"))
                .unwrap_or(false);

            let error_val = data.get("error").map(to_str).filter(|s| !s.is_empty());

            let execution_path: Value = data
                .get("execution_path")
                .and_then(|v| serde_json::from_str(&String::from_utf8_lossy(v)).ok())
                .unwrap_or(Value::Array(vec![]));

            let execution_graph: Value = data
                .get("execution_graph")
                .and_then(|v| serde_json::from_str(&String::from_utf8_lossy(v)).ok())
                .unwrap_or_else(|| json!({ "nodes": [], "edges": [] }));

            let variable_values: Value = data
                .get("variable_values")
                .and_then(|v| serde_json::from_str(&String::from_utf8_lossy(v)).ok())
                .unwrap_or(json!({}));

            let node_details: Value = data
                .get("node_details")
                .and_then(|v| serde_json::from_str(&String::from_utf8_lossy(v)).ok())
                .unwrap_or(json!({}));

            let msg = json!({
                "type": "data_batch",
                "timestamp": Utc::now().timestamp(),
                "data": {
                    "rule_id": rule_id,
                    "rule_name": rule_name,
                    "variables": {},
                    "last_execution": {
                        "success": success,
                        "timestamp": exec_timestamp,
                        "error": error_val,
                        "execution_path": execution_path,
                        "execution_graph": execution_graph,
                        "variable_values": variable_values,
                        "node_details": node_details,
                    }
                }
            })
            .to_string();

            hub.send_to(client_id, msg);
        },
        Err(e) => debug!("Rule data HGETALL error rule={}: {}", rule_id, e),
        _ => {},
    }
}

// ── WebSocket Connection Handler ──────────────────────────────────────────────

pub async fn handle_socket(
    socket: WebSocket,
    client_id: String,
    data_type_ws: String,
    hub: Arc<WsHub>,
) {
    let (mut ws_sender, mut ws_receiver) = socket.split();
    let mut rx = hub.register(client_id.clone(), data_type_ws);

    // Send welcome message
    let welcome = json!({
        "type": "connection_established",
        "id": format!("welcome_{}", client_id),
        "timestamp": Utc::now().timestamp(),
        "data": {
            "client_id": client_id,
            "message": "Connected. Subscribe to a data channel to receive real-time data"
        }
    })
    .to_string();

    if ws_sender.send(Message::Text(welcome.into())).await.is_err() {
        hub.deregister(&client_id);
        return;
    }

    info!("WS client connected: {}", client_id);

    // Forward from channel to WebSocket.
    // WS_PING_SENTINEL is converted to a protocol-level Ping frame so the
    // browser handles it transparently without triggering application logic.
    let client_id_send = client_id.clone();
    let mut send_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let frame = if msg == WS_PING_SENTINEL {
                Message::Ping(bytes::Bytes::new())
            } else {
                Message::Text(msg.into())
            };
            if ws_sender.send(frame).await.is_err() {
                break;
            }
        }
        let _ = ws_sender.close().await;
        client_id_send
    });

    // Handle incoming messages
    let hub_recv = hub.clone();
    let client_id_recv = client_id.clone();
    let mut recv_task = tokio::spawn(async move {
        while let Some(Ok(msg)) = ws_receiver.next().await {
            match msg {
                Message::Text(text) => {
                    hub_recv.update_activity(&client_id_recv);
                    handle_client_message(&hub_recv, &client_id_recv, &text).await;
                },
                Message::Ping(data) => {
                    // Axum handles pong automatically, just update activity
                    hub_recv.update_activity(&client_id_recv);
                    let _ = data;
                },
                Message::Close(_) => break,
                _ => {},
            }
        }
        client_id_recv
    });

    tokio::select! {
        _ = &mut send_task => { recv_task.abort(); }
        _ = &mut recv_task => { send_task.abort(); }
    }

    hub.deregister(&client_id);
}

async fn handle_client_message(hub: &WsHub, client_id: &str, text: &str) {
    let data: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => {
            let err = error_msg("INVALID_JSON", "Invalid JSON format", None);
            hub.send_to(client_id, err);
            return;
        },
    };

    let msg_type = data["type"].as_str().unwrap_or("");

    match msg_type {
        "ping" => {
            let pong = json!({
                "type": "pong",
                "id": data["id"],
                "timestamp": Utc::now().timestamp(),
                "data": { "latency_ms": 0 }
            })
            .to_string();
            hub.send_to(client_id, pong);
        },

        "subscribe" => {
            let source = data["data"]["source"]
                .as_str()
                .unwrap_or("inst")
                .to_string();
            let channels: Vec<i64> = data["data"]["channels"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_i64()).collect())
                .unwrap_or_default();
            let data_types: Vec<String> = data["data"]["data_types"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_else(|| vec!["T".to_string()]);
            let interval_ms: u64 = data["data"]["interval"].as_u64().unwrap_or(1000);
            let is_homepage = source == "homepage";

            let ack = if is_homepage {
                json!({
                    "type": "subscribe_ack",
                    "id": format!("{}_ack", data["id"].as_str().unwrap_or("sub")),
                    "timestamp": Utc::now().timestamp(),
                    "data": { "source": "homepage", "message": "Homepage data subscription active" }
                })
            } else {
                json!({
                    "type": "subscribe_ack",
                    "id": format!("{}_ack", data["id"].as_str().unwrap_or("sub")),
                    "timestamp": Utc::now().timestamp(),
                    "data": { "subscribed": &channels, "failed": [] }
                })
            };
            hub.update_subscription(client_id, source, channels, data_types, interval_ms);
            hub.send_to(client_id, ack.to_string());
        },

        "unsubscribe" => {
            let source = data["data"]["source"].as_str().unwrap_or("inst");
            hub.clear_subscription(client_id, source);
            let ack = json!({
                "type": "unsubscribe_ack",
                "id": format!("{}_ack", data["id"].as_str().unwrap_or("unsub")),
                "timestamp": Utc::now().timestamp(),
                "data": { "unsubscribed": [], "failed": [] }
            })
            .to_string();
            hub.send_to(client_id, ack);
        },

        "control" => {
            handle_control(hub, client_id, &data).await;
        },

        _ => {
            debug!("Unknown WS message type '{}' from {}", msg_type, client_id);
        },
    }
}

async fn handle_control(hub: &WsHub, client_id: &str, data: &Value) {
    let control = &data["data"];
    let channel_id = control["channel_id"].as_i64();
    let point_id = control["point_id"].as_i64();
    let command_type = control["command_type"].as_str();
    let value = &control["value"];

    let (Some(channel_id), Some(point_id), Some(_command_type)) =
        (channel_id, point_id, command_type)
    else {
        let err = error_msg(
            "CONTROL_ERROR",
            "Missing required control parameters",
            data["id"].as_str(),
        );
        hub.send_to(client_id, err);
        return;
    };

    if value.is_null() {
        let err = error_msg(
            "CONTROL_ERROR",
            "Missing required control parameters",
            data["id"].as_str(),
        );
        hub.send_to(client_id, err);
        return;
    }

    warn!(
        "Rejected legacy WS control request from {} for ch{} pt{} command_type={}",
        client_id,
        channel_id,
        point_id,
        command_type.unwrap_or("<missing>")
    );
    hub.send_to(client_id, control_unsupported_msg(data["id"].as_str()));
}

const CONTROL_UNSUPPORTED_MESSAGE: &str =
    "WebSocket control is disabled; use modsrv execute_action or comsrv channel control API";

fn control_unsupported_msg(request_id: Option<&str>) -> String {
    error_msg(
        "CONTROL_UNSUPPORTED",
        CONTROL_UNSUPPORTED_MESSAGE,
        request_id,
    )
}

fn error_msg(code: &str, message: &str, request_id: Option<&str>) -> String {
    json!({
        "type": "error",
        "timestamp": Utc::now().timestamp(),
        "data": {
            "code": code,
            "message": message,
            "request_id": request_id,
        }
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn homepage_unsubscribe_stops_push_and_retains_other_sources() -> anyhow::Result<()> {
        let db = SqlitePool::connect("sqlite::memory:").await?;
        let redis =
            common::redis::RedisClient::with_config_no_ping(common::redis::RedisPoolConfig {
                url: "redis://127.0.0.1:1".into(),
                min_idle: Some(0),
                ..Default::default()
            })
            .await?;
        let hub = WsHub::new(
            Arc::new(voltage_rtdb::RedisRtdb::from_client(Arc::new(redis))),
            db,
        );
        let devices = HomepageDevices::new()?;
        let id = "homepage-test";
        let mut messages = hub.register(id.into(), String::new());
        let unsubscribe = r#"{"id":"stop-home","type":"unsubscribe","data":{"source":"homepage"}}"#;

        handle_client_message(
            &hub,
            id,
            r#"{"id":"start-home","type":"subscribe","data":{"source":"homepage"}}"#,
        )
        .await;
        let ack: Value = serde_json::from_str(&messages.try_recv()?)?;
        assert_eq!(ack["data"]["source"], "homepage");

        handle_client_message(&hub, id, unsubscribe).await;
        let ack: Value = serde_json::from_str(&messages.try_recv()?)?;
        assert_eq!(ack["type"], "unsubscribe_ack");
        {
            let client = hub.clients.get(id).expect("registered client");
            let sub = client.sub.read().expect("subscription lock");
            assert!(sub.source.is_empty());
        }
        push_homepage_data(&hub, &devices).await;
        assert!(matches!(
            messages.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));

        hub.update_subscription(id, "inst".into(), vec![12], vec!["M".into()], 1000);
        handle_client_message(&hub, id, unsubscribe).await;
        let client = hub.clients.get(id).expect("registered client");
        let sub = client.sub.read().expect("subscription lock");
        assert_eq!(sub.source, "inst");
        assert_eq!(sub.channels, [12]);
        Ok(())
    }

    #[tokio::test]
    async fn homepage_updates_use_point_sample_timestamps() -> anyhow::Result<()> {
        let db = SqlitePool::connect("sqlite::memory:").await?;
        crate::db::create_tables(&db).await?;
        let rtdb = voltage_rtdb::MemoryRtdb::new();
        let keys = KeySpaceConfig::production_cached();
        let key = keys.instance_measurement_key(1);
        sqlx::query(
            "INSERT INTO calculated_points (id, name, formula) VALUES (1, 'PV', ?), (2, 'DG', ?)",
        )
        .bind(format!("{key}:1"))
        .bind(format!("{key}:2"))
        .execute(&db)
        .await?;
        rtdb.hash_set(&key, "1", Bytes::from_static(b"0")).await?;
        rtdb.hash_set(&key, "2", Bytes::from_static(b"32")).await?;
        rtdb.hash_set(
            &keys.instance_measurement_ts_key(1),
            "1",
            Bytes::from_static(b"1800000000000"),
        )
        .await?;

        let updates = homepage_updates(&db, &rtdb, None).await;
        assert_eq!(updates[0]["values"], json!(0.0));
        assert_eq!(updates[0]["ts"], json!(1_800_000_000_000i64));
        assert_eq!(updates[1]["ts"], Value::Null);
        Ok(())
    }

    #[tokio::test]
    async fn subscription_masks_enum_points_without_a_snapshot_and_keeps_raw_values()
    -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let db_file = tmp.path().join("voltage.db");
        let db = SqlitePool::connect_with(common::bootstrap_database::sqlite_connect_options(
            db_file.to_str().expect("UTF-8 temp path"),
        ))
        .await?;
        common::test_utils::schema::init_modsrv_schema(&db).await?;
        sqlx::query(
            "INSERT INTO instances(instance_id, instance_name, product_name)
                     VALUES (200, 'custom', 'CustomEnumMeter')",
        )
        .execute(&db)
        .await?;
        sqlx::query("INSERT INTO service_config(service_name, key, value, type)
                     VALUES ('modsrv', 'products_path', 'config/modsrv/ws-enum-test-products', 'string')")
            .execute(&db).await?;
        let dir = tmp.path().join("config/modsrv/ws-enum-test-products");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join("CustomEnumMeter.json"),
            r#"{
            "name": "CustomEnumMeter", "type": "Meter",
            "M": [
                {"id": 3, "name": "Mode", "type": "enum",
                 "enumData": [{"key": "1", "label": "Run", "value": "22"}]},
                {"id": 4, "name": "Unmapped Status", "type": "enum",
                 "enumData": [{"key": "1", "label": "Start"}]},
                {"id": 101, "name": "Power", "type": "number"}
            ]
        }"#,
        )?;
        let mut view = voltage_rtdb::MeasurementEnumView::default();
        let points = view.points_for(&db, 200).await;
        let values_raw = HashMap::from([
            ("3".to_string(), Bytes::from("22")),
            ("101".to_string(), Bytes::from("12.5")),
        ]);
        let ts_raw = HashMap::from([
            ("3".to_string(), Bytes::from("1000")),
            ("101".to_string(), Bytes::from("1000")),
        ]);
        let (values, ts) = subscription_values(&values_raw, &ts_raw, points);
        assert_eq!(values["3"], Value::Null);
        assert_eq!(values["4"], Value::Null);
        assert_eq!(values["101"], json!(12.5));
        assert_eq!(ts["3"], Value::Null);
        assert_eq!(ts["101"], json!(1000));
        Ok(())
    }

    #[test]
    fn control_unsupported_msg_returns_error_frame() {
        let msg = control_unsupported_msg(Some("cmd-1"));
        let parsed: Value = serde_json::from_str(&msg).expect("valid json");

        assert_eq!(parsed["type"], "error");
        assert_eq!(parsed["data"]["code"], "CONTROL_UNSUPPORTED");
        assert_eq!(parsed["data"]["message"], CONTROL_UNSUPPORTED_MESSAGE);
        assert_eq!(parsed["data"]["request_id"], "cmd-1");
    }
}
