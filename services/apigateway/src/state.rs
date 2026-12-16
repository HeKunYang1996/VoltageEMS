use std::sync::Arc;

use dashmap::DashMap;
use sqlx::SqlitePool;

use crate::config::GatewayConfig;
use crate::models::RefreshTokenInfo;
use crate::ws::WsHub;

pub struct AppState {
    pub cloud_link: Arc<crate::cloud_link::CloudLink>,
    pub(crate) homepage_devices: Arc<crate::homepage_devices::HomepageDevices>,
    pub(crate) weather: crate::routes_weather::WeatherService,
    pub db: SqlitePool,
    #[allow(dead_code)]
    pub rtdb: Arc<voltage_rtdb::RedisRtdb>,
    pub config: Arc<GatewayConfig>,
    pub ws_hub: Arc<WsHub>,
    /// In-memory refresh token store: token_id -> RefreshTokenInfo
    pub refresh_tokens: DashMap<String, RefreshTokenInfo>,
}
