//! Internal history query contract shared by the gateway and historical service.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct HistoryBucket {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileKind {
    Power,
    Soc,
    BatteryState,
    DieselState,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct ProfilePoint {
    pub redis_key: String,
    pub point_id: String,
    pub factor: f64,
    /// Identifies the M3 state input of a diesel group.
    pub state: bool,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct ProfileGroup {
    pub kind: ProfileKind,
    pub points: Vec<ProfilePoint>,
}

#[derive(Deserialize, Serialize)]
pub struct ProfileRequest {
    pub buckets: Vec<HistoryBucket>,
    pub groups: Vec<ProfileGroup>,
    pub max_age_seconds: u32,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct HistoryProfile {
    pub bucket: usize,
    pub group: usize,
    pub covered_seconds: f64,
    pub positive_hours: f64,
    pub negative_hours: f64,
    pub bands_seconds: Vec<f64>,
    pub state_seconds: f64,
    pub running_seconds: f64,
    pub conflicting_seconds: f64,
    pub minimum: Option<f64>,
    pub minimum_time: Option<DateTime<Utc>>,
    pub maximum: Option<f64>,
    pub maximum_time: Option<DateTime<Utc>>,
    pub first_seen: Option<DateTime<Utc>>,
    pub last_seen: Option<DateTime<Utc>>,
    pub last_value: Option<f64>,
}

#[derive(Deserialize, Serialize)]
pub struct ProfileResponse {
    pub profiles: Vec<HistoryProfile>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct HistoryCounter {
    pub redis_key: String,
    pub point_id: String,
    pub factor: f64,
    pub daily: bool,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct CounterSource {
    pub primary: HistoryCounter,
    pub backup: Option<HistoryCounter>,
}

#[derive(Deserialize, Serialize)]
pub struct EnergyRequest {
    pub buckets: Vec<HistoryBucket>,
    pub sources: Vec<CounterSource>,
    pub time_zone: String,
    pub query_end: DateTime<Utc>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct HistoryEnergy {
    pub bucket: usize,
    pub source: usize,
    pub value: Option<f64>,
    pub recorded_value: Option<f64>,
    pub covered_seconds: f64,
    pub used_backup: bool,
    pub used_primary: bool,
    pub first_seen: Option<DateTime<Utc>>,
    pub last_seen: Option<DateTime<Utc>>,
}

#[derive(Deserialize, Serialize)]
pub struct EnergyResponse {
    pub energy: Vec<HistoryEnergy>,
}
