//! Routing Integration Tests
//!
//! Tests the complete data flow from channels to instances
//!
//! Note: Products are now compile-time built-in constants from voltage-model crate.
//! Use creatable built-in product names like "Battery", "PCS", and "Station".

#![allow(clippy::disallowed_methods)] // Integration test - unwrap is acceptable

mod common;

use anyhow::{Context, Result};
use common::{TestEnv, fixtures};
use modsrv::instance_manager::InstanceManager;
use modsrv::product_loader::{CreateInstanceRequest, ProductLoader};
use std::sync::Arc;
use voltage_model::product_lib::get_builtin_products;
use voltage_routing::RoutingCache;

fn noop_dispatch() -> Arc<dyn modsrv::infra::shm_dispatch::ActionDispatch> {
    Arc::new(modsrv::infra::shm_dispatch::NoopDispatch)
}

#[tokio::test]
#[ignore] // requires Redis
async fn test_measurement_routing_load_from_db() -> Result<()> {
    // 1. Create test environment
    let env = TestEnv::create().await?;

    let product = fixtures::product_with_measurements(1);
    let measurement_id = product.measurements[0].id;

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
        properties: std::collections::HashMap::new(),
    };
    instance_manager.create_instance(station_req).await?;

    // 5. Create a device instance under Station
    let req = CreateInstanceRequest {
        instance_id: Some(1001),
        instance_name: "device_001".to_string(),
        product_name: product.name.clone(),
        parent_id: Some(9901),
        properties: std::collections::HashMap::new(),
    };
    instance_manager.create_instance(req).await?;

    // 6. Create test channel (required by FK constraint in unified database architecture)
    sqlx::query(
        r#"
        INSERT INTO channels (channel_id, name, protocol, enabled)
        VALUES (?, ?, ?, ?)
        "#,
    )
    .bind(3001)
    .bind("test_channel_3001")
    .bind("Virtual")
    .bind(true)
    .execute(env.pool())
    .await?;

    // 6. Create a measurement routing record
    sqlx::query(
        r#"
        INSERT INTO measurement_routing
        (instance_id, instance_name, channel_id, channel_type, channel_point_id, measurement_id)
        VALUES (?, ?, ?, ?, ?, ?)
        "#,
    )
    .bind(1001)
    .bind("device_001")
    .bind(3001) // channel_id
    .bind("T")  // telemetry
    .bind(1)    // channel point 1
    .bind(measurement_id)
    .execute(env.pool())
    .await?;

    let routes = instance_manager.get_measurement_routing(1001).await?;
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].measurement_id, measurement_id);
    assert_eq!(routes[0].channel_id, Some(3001));
    assert_eq!(routes[0].channel_type.as_deref(), Some("T"));
    assert_eq!(routes[0].channel_point_id, Some(1));

    env.cleanup().await?;
    Ok(())
}

#[tokio::test]
#[ignore] // requires Redis
async fn test_action_routing_load_from_db() -> Result<()> {
    let env = TestEnv::create().await?;

    let product = get_builtin_products()
        .iter()
        .find(|product| product.product_type != "Station" && !product.actions.is_empty())
        .context("catalog must contain a device product with an action for the test")?;
    let action_id = product.actions[0].id;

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
        properties: std::collections::HashMap::new(),
    };
    instance_manager.create_instance(station_req).await?;

    let req = CreateInstanceRequest {
        instance_id: Some(1001),
        instance_name: "device_001".to_string(),
        product_name: product.name.clone(),
        parent_id: Some(9901),
        properties: std::collections::HashMap::new(),
    };
    instance_manager.create_instance(req).await?;

    // Create test channel (required by FK constraint in unified database architecture)
    sqlx::query(
        r#"
        INSERT INTO channels (channel_id, name, protocol, enabled)
        VALUES (?, ?, ?, ?)
        "#,
    )
    .bind(3001)
    .bind("test_channel_3001")
    .bind("Virtual")
    .bind(true)
    .execute(env.pool())
    .await?;

    // Create an action routing record
    sqlx::query(
        r#"
        INSERT INTO action_routing
        (instance_id, instance_name, action_id, channel_id, channel_type, channel_point_id)
        VALUES (?, ?, ?, ?, ?, ?)
        "#,
    )
    .bind(1001)
    .bind("device_001")
    .bind(action_id)
    .bind(3001) // channel_id
    .bind("C")  // control
    .bind(1)    // channel point 1
    .execute(env.pool())
    .await?;

    let routes = instance_manager.get_action_routing(1001).await?;
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].action_id, action_id);
    assert_eq!(routes[0].channel_id, Some(3001));
    assert_eq!(routes[0].channel_type.as_deref(), Some("C"));
    assert_eq!(routes[0].channel_point_id, Some(1));

    env.cleanup().await?;
    Ok(())
}

#[tokio::test]
#[ignore] // requires Redis
async fn test_multiple_routing_for_instance() -> Result<()> {
    let env = TestEnv::create().await?;

    let product = fixtures::product_with_measurements(3);
    let routes_to_insert: Vec<_> = (1u32..)
        .zip(product.measurements.iter().take(3).map(|point| point.id))
        .map(|(channel_point_id, measurement_id)| (Some(channel_point_id), measurement_id))
        .collect();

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
        properties: std::collections::HashMap::new(),
    };
    instance_manager.create_instance(station_req).await?;

    let req = CreateInstanceRequest {
        instance_id: Some(1001),
        instance_name: "device_001".to_string(),
        product_name: product.name.clone(),
        parent_id: Some(9901),
        properties: std::collections::HashMap::new(),
    };
    instance_manager.create_instance(req).await?;

    // Create test channel (required by FK constraint in unified database architecture)
    sqlx::query(
        r#"
        INSERT INTO channels (channel_id, name, protocol, enabled)
        VALUES (?, ?, ?, ?)
        "#,
    )
    .bind(3001)
    .bind("test_channel_3001")
    .bind("Virtual")
    .bind(true)
    .execute(env.pool())
    .await?;

    // Create multiple measurement routings
    for &(channel_point_id, measurement_id) in &routes_to_insert {
        sqlx::query(
            r#"
            INSERT INTO measurement_routing
            (instance_id, instance_name, channel_id, channel_type, channel_point_id, measurement_id)
            VALUES (?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(1001)
        .bind("device_001")
        .bind(3001)
        .bind("T")
        .bind(channel_point_id)
        .bind(measurement_id)
        .execute(env.pool())
        .await?;
    }

    let routes = instance_manager.get_measurement_routing(1001).await?;
    let loaded_routes: Vec<_> = routes
        .iter()
        .map(|route| (route.channel_point_id, route.measurement_id))
        .collect();
    assert_eq!(loaded_routes, routes_to_insert);

    env.cleanup().await?;
    Ok(())
}
