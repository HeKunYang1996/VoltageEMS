//! Instance Lifecycle Integration Tests
//!
//! Tests the complete instance lifecycle: create → query → update → delete
//!
//! Note: Products are now compile-time built-in constants from voltage-model crate.
//! Use creatable built-in product names like "Battery", "PCS", and "Station".

#![allow(clippy::disallowed_methods)] // Integration test - unwrap is acceptable

mod common;

use anyhow::Result;
use common::{TestEnv, fixtures, helpers};
use modsrv::instance_manager::InstanceManager;
use modsrv::product_loader::{CreateInstanceRequest, ProductLoader};
use std::collections::HashMap;
use std::sync::Arc;
use voltage_model::KeySpaceConfig;
use voltage_routing::RoutingCache;

fn noop_dispatch() -> Arc<dyn modsrv::infra::shm_dispatch::ActionDispatch> {
    Arc::new(modsrv::infra::shm_dispatch::NoopDispatch)
}

#[tokio::test]
#[ignore] // requires Redis
async fn test_create_instance_full_flow() -> Result<()> {
    // 1. Create test environment
    let env = TestEnv::create().await?;

    // 2. Use built-in product "Battery" instead of creating test product
    let product_name = "Battery";

    // 3. Create ProductLoader and InstanceManager
    let product_loader = Arc::new(ProductLoader::new(env.pool().clone()));

    let redis_client = env.redis().clone();
    let rtdb = Arc::new(voltage_rtdb::RedisRtdb::from_client(redis_client.clone()));
    let routing_cache = Arc::new(RoutingCache::new());
    let instance_manager = InstanceManager::new(
        env.pool().clone(),
        rtdb.clone(),
        routing_cache,
        product_loader,
        noop_dispatch(),
    );

    // 4. Create the real Station parent; ESS is a logical catalog node.
    let station_req = CreateInstanceRequest {
        instance_id: Some(9901),
        instance_name: "test_station_root".to_string(),
        product_name: "Station".to_string(),
        parent_id: None,
        properties: HashMap::new(),
    };
    instance_manager.create_instance(station_req).await?;

    // 5. Create Battery instance under Station
    let req = CreateInstanceRequest {
        instance_id: Some(1001),
        instance_name: "battery_001".to_string(),
        product_name: product_name.to_string(),
        parent_id: Some(9901),
        properties: HashMap::new(),
    };

    let instance = instance_manager.create_instance(req).await?;

    // 6. Verify instance created successfully
    assert_eq!(instance.instance_id(), 1001);
    assert_eq!(instance.instance_name(), "battery_001");
    assert_eq!(instance.product_name(), product_name);

    // 7. Verify database record
    assert!(helpers::assert_instance_exists(env.pool(), 1001).await?);

    // 8. Cleanup
    env.cleanup().await?;

    Ok(())
}

#[tokio::test]
#[ignore] // requires Redis
async fn test_create_instance_duplicate_error() -> Result<()> {
    let env = TestEnv::create().await?;

    // Use built-in product "Battery"
    let product_name = "Battery";

    let product_loader = Arc::new(ProductLoader::new(env.pool().clone()));

    let redis_client = env.redis().clone();
    let rtdb = Arc::new(voltage_rtdb::RedisRtdb::from_client(redis_client.clone()));
    let routing_cache = Arc::new(RoutingCache::new());
    let instance_manager = InstanceManager::new(
        env.pool().clone(),
        rtdb.clone(),
        routing_cache,
        product_loader,
        noop_dispatch(),
    );

    // Create the real Station parent; ESS is a logical catalog node.
    let station_req = CreateInstanceRequest {
        instance_id: Some(9901),
        instance_name: "test_station_root".to_string(),
        product_name: "Station".to_string(),
        parent_id: None,
        properties: HashMap::new(),
    };
    instance_manager.create_instance(station_req).await?;

    // Create first Battery instance under Station
    let req = CreateInstanceRequest {
        instance_id: Some(1001),
        instance_name: "battery_001".to_string(),
        product_name: product_name.to_string(),
        parent_id: Some(9901),
        properties: HashMap::new(),
    };
    instance_manager.create_instance(req.clone()).await?;

    // Try to create instance with the same name, should fail (UNIQUE constraint)
    let result = instance_manager.create_instance(req).await;
    assert!(result.is_err());
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("UNIQUE constraint") || err_msg.contains("already exists"),
        "Expected UNIQUE constraint or already exists error, got: {}",
        err_msg
    );

    env.cleanup().await?;
    Ok(())
}

#[tokio::test]
#[ignore] // requires Redis
async fn test_get_instance_data() -> Result<()> {
    let env = TestEnv::create().await?;

    let product = fixtures::product_with_measurements(2);

    let product_loader = Arc::new(ProductLoader::new(env.pool().clone()));

    let redis_client = env.redis().clone();
    let rtdb = Arc::new(voltage_rtdb::RedisRtdb::from_client(redis_client.clone()));
    let routing_cache = Arc::new(RoutingCache::new());
    let instance_manager = InstanceManager::new(
        env.pool().clone(),
        rtdb.clone(),
        routing_cache,
        product_loader,
        noop_dispatch(),
    );

    // Create the real Station parent; ESS is a logical catalog node.
    let station_req = CreateInstanceRequest {
        instance_id: Some(9901),
        instance_name: "test_station_root".to_string(),
        product_name: "Station".to_string(),
        parent_id: None,
        properties: HashMap::new(),
    };
    instance_manager.create_instance(station_req).await?;

    // Create an instance under Station
    let req = CreateInstanceRequest {
        instance_id: Some(1001),
        instance_name: "device_001".to_string(),
        product_name: product.name.clone(),
        parent_id: Some(9901),
        properties: HashMap::new(),
    };
    let instance = instance_manager.create_instance(req).await?;

    // Simulate writing measurement data to Redis
    let key = KeySpaceConfig::production().instance_measurement_key(instance.instance_id());
    let samples = ["100.5", "50.2"];
    for (point, value) in product.measurements.iter().zip(samples) {
        env.redis()
            .hset(&key, &point.id.to_string(), value.to_string())
            .await?;
    }

    // Get instance data by ID
    let data = instance_manager
        .get_instance_data(instance.instance_id(), None)
        .await?;

    assert!(data["actions"].is_object());
    for (point, value) in product.measurements.iter().zip(samples) {
        assert_eq!(data["measurements"][point.id.to_string().as_str()], value);
    }

    env.cleanup().await?;
    Ok(())
}
