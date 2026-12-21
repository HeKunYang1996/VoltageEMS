//! CAN Protocol Client Implementation
//!
//! Receives mapped classic CAN data frames over SocketCAN.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::Duration;

use arc_swap::{ArcSwap, ArcSwapOption};
use socketcan::id::{CAN_EFF_FLAG, CAN_EFF_MASK, CAN_RTR_FLAG, CAN_SFF_MASK};
use socketcan::{CanFilter, CanFrame, CanSocket, EmbeddedFrame, Frame, Socket, SocketOptions};
use tokio::sync::RwLock;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::protocols::core::data::DataBatch;
use crate::protocols::core::error::{GatewayError, Result};

use async_trait::async_trait;

use crate::protocols::core::traits::{
    AdjustmentCommand, CommunicationMode, ConnectionState, ControlCommand, DataEvent,
    DataEventHandler, DataEventReceiver, DataEventSender, Diagnostics, EventDrivenProtocol,
    PollResult, Protocol, ProtocolCapabilities, ProtocolClient, WriteResult,
};
use crate::protocols::gateway::ChannelRuntime;

use super::config::{CanConfig, CanFrameCache};
use super::decoder::PointManager;

// ============================================================================
// CanClient
// ============================================================================

/// CAN protocol client.
///
/// Receives standard or extended data frames according to the channel's point mappings.
pub struct CanClient {
    /// Channel unique identifier.
    channel_id: u32,
    /// Channel instance name.
    name: String,
    config: CanConfig,

    // Connection state (lock-free)
    connection_state: AtomicU8,
    is_connected: Arc<AtomicBool>,

    // Statistics (lock-free)
    read_count: Arc<AtomicU64>,
    error_count: Arc<AtomicU64>,
    last_error: Arc<ArcSwapOption<String>>,

    // Tasks
    receive_handle: Option<JoinHandle<()>>,
    read_handle: Option<JoinHandle<()>>,

    // Event channel (broadcast for multiple subscribers)
    event_tx: DataEventSender,
    event_handler: Option<Arc<dyn DataEventHandler>>,

    // CAN frame cache
    frame_cache: Arc<RwLock<CanFrameCache>>,

    // Point manager
    point_manager: Arc<PointManager>,

    // The latest decoded batch feeds both event subscribers and channel polling.
    snapshot: Arc<ArcSwap<DataBatch>>,
}

impl CanClient {
    /// Create a new CAN client with the given configuration.
    pub fn new(config: CanConfig, channel_id: u32, name: String) -> Self {
        let point_manager = PointManager::new();
        // Use broadcast channel for multiple subscribers
        let (event_tx, _) = broadcast::channel(1024);

        Self {
            channel_id,
            name,
            config,
            connection_state: AtomicU8::new(ConnectionState::Disconnected.into()),
            is_connected: Arc::new(AtomicBool::new(false)),
            read_count: Arc::new(AtomicU64::new(0)),
            error_count: Arc::new(AtomicU64::new(0)),
            last_error: Arc::new(ArcSwapOption::empty()),
            receive_handle: None,
            read_handle: None,
            event_tx,
            event_handler: None,
            frame_cache: Arc::new(RwLock::new(CanFrameCache::new())),
            point_manager: Arc::new(point_manager),
            snapshot: Arc::new(ArcSwap::from_pointee(DataBatch::new())),
        }
    }

    /// Add CAN points to the client.
    /// This should be called after `new()` and before `connect()`.
    pub fn add_points(&mut self, points: Vec<super::config::CanPoint>) -> Result<()> {
        #[cfg(feature = "tracing-support")]
        tracing::info!("Adding {} CAN points to client", points.len());

        if let Some(point) = points.iter().find(|point| point.can_id > CAN_EFF_MASK) {
            return Err(GatewayError::Config(format!(
                "CAN point {} has an invalid frame ID: {:#X}",
                point.point_id, point.can_id
            )));
        }

        let point_manager = Arc::get_mut(&mut self.point_manager)
            .ok_or_else(|| GatewayError::Config("PointManager has multiple owners".into()))?;

        for point in points {
            #[cfg(feature = "tracing-support")]
            tracing::debug!(
                "Adding point {}: CAN_ID=0x{:03X}, byte_offset={}, bit_pos={}, bit_len={}",
                point.point_id,
                point.can_id,
                point.byte_offset,
                point.bit_position,
                point.bit_length
            );

            point_manager.add_point(point);
        }

        #[cfg(feature = "tracing-support")]
        tracing::info!("CAN points added successfully");

        Ok(())
    }

    /// Start the CAN frame receive task with the configured socket.
    fn start_receive_task(&mut self, socket: CanSocket, accepted_ids: HashSet<u32>) {
        // Bound the drain so even a busy bus yields to other Tokio tasks each tick.
        const MAX_FRAMES_PER_TICK: usize = 64;

        let is_connected = Arc::clone(&self.is_connected);
        let frame_cache = Arc::clone(&self.frame_cache);
        let error_count = Arc::clone(&self.error_count);
        let last_error = Arc::clone(&self.last_error);
        let rx_poll_interval = self.config.rx_poll_interval_ms;

        self.receive_handle = Some(tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(rx_poll_interval));
            loop {
                interval.tick().await;
                if !is_connected.load(Ordering::SeqCst) {
                    break;
                }

                for _ in 0..MAX_FRAMES_PER_TICK {
                    match socket.read_frame() {
                        Ok(CanFrame::Data(frame)) if accepted_ids.contains(&frame.id_word()) => {
                            frame_cache
                                .write()
                                .await
                                .update(frame.raw_id(), frame.data());
                        },
                        Ok(_) => (),
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) => {
                            last_error.store(Some(Arc::new(format!("CAN read error: {e}"))));
                            error_count.fetch_add(1, Ordering::Relaxed);
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            break;
                        },
                    }
                }
            }
        }));
    }

    /// Start the data reading task.
    fn start_read_task(&mut self) {
        let is_connected = Arc::clone(&self.is_connected);
        let frame_cache = Arc::clone(&self.frame_cache);
        let point_manager = Arc::clone(&self.point_manager);
        let snapshot = Arc::clone(&self.snapshot);
        let read_count = Arc::clone(&self.read_count);
        let event_tx = self.event_tx.clone();
        let event_handler = self.event_handler.clone();
        let read_interval = self.config.data_read_interval_ms;
        let frame_timeout = self.config.frame_timeout_ms.map(Duration::from_millis);

        let handle = tokio::spawn(async move {
            #[cfg(feature = "tracing-support")]
            tracing::info!("CAN data reading task started");

            let mut interval =
                tokio::time::interval(tokio::time::Duration::from_millis(read_interval));

            loop {
                interval.tick().await;

                if !is_connected.load(Ordering::SeqCst) {
                    break;
                }

                // Apply mappings to decode cached frames.
                // Scope the read lock so it's dropped before any .await calls below,
                // preventing potential deadlocks if the handler tries to acquire a write lock.
                let batch = {
                    let cache = frame_cache.read().await;

                    #[cfg(feature = "tracing-support")]
                    {
                        tracing::info!("Frame cache has {} CAN IDs", cache.len());
                        for (can_id, frame_data) in cache.iter() {
                            tracing::debug!(
                                "  CAN ID 0x{:03X}: {} bytes",
                                can_id,
                                frame_data.len()
                            );
                        }
                    }

                    point_manager.apply_mappings(&cache, frame_timeout)
                    // cache (RwLockReadGuard) is dropped here
                };

                let batch = Arc::new(batch);
                snapshot.store(Arc::clone(&batch));
                if batch.is_empty() {
                    continue;
                }

                read_count.fetch_add(1, Ordering::Relaxed);
                let _ = event_tx.send(DataEvent::DataUpdate(Arc::clone(&batch)));

                if let Some(ref handler) = event_handler {
                    handler.on_data_update(batch).await;
                }
            }

            #[cfg(feature = "tracing-support")]
            tracing::info!("CAN data reading task stopped");
        });

        self.read_handle = Some(handle);
    }
}

// ============================================================================
// Trait Implementations
// ============================================================================

impl ProtocolCapabilities for CanClient {
    fn name(&self) -> &'static str {
        "CAN"
    }

    fn supported_modes(&self) -> &[CommunicationMode] {
        &[CommunicationMode::EventDriven]
    }

    fn supports_client(&self) -> bool {
        true
    }

    fn supports_server(&self) -> bool {
        false
    }

    fn version(&self) -> &'static str {
        "Classic CAN"
    }
}

impl Protocol for CanClient {
    fn connection_state(&self) -> ConnectionState {
        ConnectionState::from(self.connection_state.load(Ordering::Acquire))
    }

    async fn diagnostics(&self) -> Result<Diagnostics> {
        Ok(Diagnostics {
            protocol: "CAN".to_string(),
            connection_state: ConnectionState::from(self.connection_state.load(Ordering::Acquire)),
            read_count: self.read_count.load(Ordering::Relaxed),
            write_count: 0,
            error_count: self.error_count.load(Ordering::Relaxed),
            last_error: self.last_error.load().as_ref().map(|s| (**s).clone()),
            extra: serde_json::json!({
                "device": self.config.can_interface,
                "bitrate": self.config.bitrate,
                "connect_timeout_ms": self.config.connect_timeout_ms,
                "retry_interval_ms": self.config.retry_interval_ms,
                "frame_timeout_ms": self.config.frame_timeout_ms,
            }),
        })
    }
}

/// Match the full identifier, exclude remote requests, and distinguish IDE formats.
fn data_frame_filter(can_id: u32) -> CanFilter {
    let (id, mask) = if can_id <= CAN_SFF_MASK {
        (can_id, CAN_SFF_MASK)
    } else {
        (can_id | CAN_EFF_FLAG, CAN_EFF_MASK)
    };
    CanFilter::new(id, mask | CAN_EFF_FLAG | CAN_RTR_FLAG)
}

impl ProtocolClient for CanClient {
    async fn connect(&mut self) -> Result<()> {
        if self.is_connected.load(Ordering::SeqCst) {
            return Ok(());
        }

        let filters: HashSet<_> = self
            .point_manager
            .can_ids()
            .map(data_frame_filter)
            .collect();
        let filters: Vec<_> = filters.into_iter().collect();
        let socket = CanSocket::open(&self.config.can_interface)
            .and_then(|socket| {
                socket.set_nonblocking(true)?;
                socket.set_filters(&filters)?;
                Ok(socket)
            })
            .map_err(|e| {
                GatewayError::Connection(format!(
                    "Failed to configure CAN socket on {}: {e}",
                    self.config.can_interface
                ))
            })?;
        // Also check the ID in userspace. Frames queued before set_filters can still be read.
        let accepted_ids = filters
            .iter()
            .map(|filter| filter.as_ref().can_id)
            .collect();

        self.frame_cache = Arc::new(RwLock::new(CanFrameCache::new()));
        self.snapshot = Arc::new(ArcSwap::from_pointee(DataBatch::new()));
        self.is_connected.store(true, Ordering::SeqCst);
        self.connection_state
            .store(ConnectionState::Connected.into(), Ordering::Release);

        self.start_receive_task(socket, accepted_ids);
        self.start_read_task();

        Ok(())
    }

    async fn disconnect(&mut self) -> Result<()> {
        self.is_connected.store(false, Ordering::SeqCst);

        // Stop receive task
        if let Some(handle) = self.receive_handle.take() {
            handle.abort();
        }

        // Stop read task
        if let Some(handle) = self.read_handle.take() {
            handle.abort();
        }

        self.connection_state
            .store(ConnectionState::Disconnected.into(), Ordering::Release);

        #[cfg(feature = "tracing-support")]
        tracing::info!("CAN client disconnected");

        Ok(())
    }

    async fn poll_once(&mut self) -> PollResult {
        PollResult::success(self.snapshot.load().as_ref().clone())
    }

    async fn write_control(&mut self, _commands: &[ControlCommand]) -> Result<WriteResult> {
        Err(GatewayError::Unsupported(
            "Write control not supported for CAN protocol".to_string(),
        ))
    }

    async fn write_adjustment(
        &mut self,
        _adjustments: &[AdjustmentCommand],
    ) -> Result<WriteResult> {
        Err(GatewayError::Unsupported(
            "Write adjustment not supported for CAN protocol".to_string(),
        ))
    }
}

impl EventDrivenProtocol for CanClient {
    fn subscribe(&self) -> DataEventReceiver {
        // Broadcast channel supports multiple subscribers
        self.event_tx.subscribe()
    }

    fn set_event_handler(&mut self, handler: Arc<dyn DataEventHandler>) {
        self.event_handler = Some(handler);
    }

    async fn start(&mut self) -> Result<()> {
        // CAN client starts automatically on connect
        Ok(())
    }

    async fn stop(&mut self) -> Result<()> {
        // Stop receive and read tasks
        if let Some(handle) = self.receive_handle.take() {
            handle.abort();
        }
        if let Some(handle) = self.read_handle.take() {
            handle.abort();
        }
        Ok(())
    }
}

// ============================================================================
// HasMetadata Implementation
// ============================================================================

use crate::protocols::core::metadata::{
    DriverMetadata, HasMetadata, ParameterMetadata, ParameterType,
};

impl HasMetadata for CanClient {
    fn metadata() -> DriverMetadata {
        DriverMetadata {
            name: "can",
            display_name: "CAN Bus",
            description: "Read mapped standard and extended CAN data frames via SocketCAN.",
            is_recommended: true,
            example_config: serde_json::json!({
                "device": "can0",
                "bitrate": 250000,
                "connect_timeout_ms": 3000,
                "read_timeout_ms": 3000,
                "retry_interval_ms": 2000,
                "rx_poll_interval_ms": 50
            }),
            parameters: vec![
                ParameterMetadata::optional(
                    "device",
                    "CAN Device",
                    "SocketCAN device name (e.g., can0, vcan0). Legacy key 'interface' is also accepted.",
                    ParameterType::String,
                    serde_json::json!("can0"),
                ),
                ParameterMetadata::optional(
                    "bitrate",
                    "Bitrate",
                    "CAN bus bitrate in bits per second",
                    ParameterType::Integer,
                    serde_json::json!(250000),
                ),
                ParameterMetadata::optional(
                    "connect_timeout_ms",
                    "Connect Timeout (ms)",
                    "Timeout for opening the CAN socket",
                    ParameterType::Integer,
                    serde_json::json!(3000),
                ),
                ParameterMetadata::optional(
                    "read_timeout_ms",
                    "Read Timeout (ms)",
                    "Timeout for receiving a CAN frame",
                    ParameterType::Integer,
                    serde_json::json!(3000),
                ),
                ParameterMetadata::optional(
                    "retry_interval_ms",
                    "Retry Interval (ms)",
                    "Reconnect interval after a connection failure",
                    ParameterType::Integer,
                    serde_json::json!(2000),
                ),
                ParameterMetadata::optional(
                    "rx_poll_interval_ms",
                    "RX Poll Interval (ms)",
                    "Interval for polling received CAN frames",
                    ParameterType::Integer,
                    serde_json::json!(50),
                ),
                ParameterMetadata::optional(
                    "frame_timeout_ms",
                    "Frame Age Limit (ms)",
                    "Stop publishing a point when its CAN frame reaches this age.",
                    ParameterType::Integer,
                    serde_json::Value::Null,
                ),
            ],
        }
    }
}

// ============================================================================
// ChannelRuntime implementation (direct, no wrapper needed)
// ============================================================================

#[async_trait]
impl ChannelRuntime for CanClient {
    fn id(&self) -> u32 {
        self.channel_id
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn protocol(&self) -> &str {
        "can"
    }

    fn is_event_driven(&self) -> bool {
        true
    }

    async fn connect(&mut self) -> Result<()> {
        <Self as ProtocolClient>::connect(self).await
    }

    async fn disconnect(&mut self) -> Result<()> {
        <Self as ProtocolClient>::disconnect(self).await
    }

    async fn poll_once(&mut self) -> PollResult {
        <Self as ProtocolClient>::poll_once(self).await
    }

    async fn write_control(&mut self, _commands: &[(u32, f64)]) -> Result<usize> {
        // CAN write not supported
        Ok(0)
    }

    async fn write_adjustment(&mut self, _adjustments: &[(u32, f64)]) -> Result<usize> {
        // CAN write not supported
        Ok(0)
    }

    fn subscribe(&self) -> Option<DataEventReceiver> {
        Some(<Self as EventDrivenProtocol>::subscribe(self))
    }

    async fn start_events(&mut self) -> Result<()> {
        <Self as EventDrivenProtocol>::start(self).await
    }

    async fn stop_events(&mut self) -> Result<()> {
        <Self as EventDrivenProtocol>::stop(self).await
    }

    async fn diagnostics(&self) -> Result<Diagnostics> {
        <Self as Protocol>::diagnostics(self).await
    }

    fn connection_state(&self) -> ConnectionState {
        <Self as Protocol>::connection_state(self)
    }
}

#[cfg(test)]
mod tests {
    use super::super::config::{CanDataType, CanPoint};
    use super::*;
    use voltage_model::PointType;

    #[test]
    fn filters_match_standard_and_extended_data_frames() {
        let matches = |filter: CanFilter, id_word| {
            let filter = filter.as_ref();
            id_word & filter.can_mask == filter.can_id & filter.can_mask
        };
        let battery = data_frame_filter(0x355);
        assert!(matches(battery, 0x355));
        assert!(!matches(battery, CAN_EFF_FLAG | 0x355));
        assert!(!matches(battery, CAN_RTR_FLAG | 0x355));

        let engine = data_frame_filter(0x0CF00400);
        assert!(matches(engine, CAN_EFF_FLAG | 0x0CF00400));
        assert!(!matches(engine, CAN_EFF_FLAG | 0x0CF00401));
        assert!(!matches(engine, CAN_EFF_FLAG | CAN_RTR_FLAG | 0x0CF00400));
    }

    #[test]
    fn j1939_mapping_ignores_invalid_or_expired_samples() {
        let can_id = 0x0CF00400;
        let mut points = PointManager::new();
        points.add_point(CanPoint {
            point_id: 1,
            point_type: PointType::Telemetry,
            can_id,
            byte_offset: 3,
            bit_position: 0,
            bit_length: 16,
            data_type: CanDataType::UInt16,
            scale: 0.125,
            offset: 0.0,
            raw_max: Some(0xFAFF),
        });

        let mut frames = CanFrameCache::new();
        frames.update(can_id + 1, &[0xFF, 0xFF, 0xFF, 0x40, 0x38]);
        assert!(points.apply_mappings(&frames, None).is_empty());

        frames.update(can_id, &[0xFF, 0xFF, 0xFF, 0x40, 0x38]);
        let batch = points.apply_mappings(&frames, None);
        assert_eq!(
            batch.iter().next().and_then(|p| p.value.as_f64()),
            Some(1800.0)
        );
        assert!(
            points
                .apply_mappings(&frames, Some(Duration::ZERO))
                .is_empty()
        );

        frames.update(can_id, &[0xFF; 8]);
        assert!(points.apply_mappings(&frames, None).is_empty());
    }

    #[tokio::test]
    async fn same_id_telemetry_and_signal_keep_their_types() -> anyhow::Result<()> {
        let mut client = CanClient::new(CanConfig::default(), 2, "lynk".into());
        client.add_points(vec![
            CanPoint {
                point_id: 7,
                point_type: PointType::Telemetry,
                can_id: 0x355,
                byte_offset: 0,
                bit_position: 0,
                bit_length: 16,
                data_type: CanDataType::UInt16,
                scale: 1.0,
                offset: 0.0,
                raw_max: None,
            },
            CanPoint {
                point_id: 7,
                point_type: PointType::Signal,
                can_id: 0x35A,
                byte_offset: 1,
                bit_position: 4,
                bit_length: 2,
                data_type: CanDataType::UInt8,
                scale: 1.0,
                offset: 0.0,
                raw_max: None,
            },
        ])?;
        {
            let mut cache = client.frame_cache.write().await;
            cache.update(0x355, &[75, 0]);
            cache.update(0x35A, &[0, 0x20]);
        }
        let mut events = EventDrivenProtocol::subscribe(&client);
        client.is_connected.store(true, Ordering::SeqCst);
        client.start_read_task();

        let event =
            tokio::time::timeout(std::time::Duration::from_secs(2), events.recv()).await??;
        let poll = ProtocolClient::poll_once(&mut client).await;
        ProtocolClient::disconnect(&mut client).await?;
        let DataEvent::DataUpdate(batch) = event else {
            anyhow::bail!("expected a CAN data event");
        };

        for batch in [batch.as_ref(), &poll.data] {
            assert_eq!(batch.len(), 2);
            assert!(batch.iter().any(|point| point.id == 7
                && point.point_type == PointType::Telemetry
                && point.value.as_f64() == Some(75.0)));
            assert!(batch.iter().any(|point| point.id == 7
                && point.point_type == PointType::Signal
                && point.value.as_f64() == Some(2.0)));
        }
        Ok(())
    }
}
