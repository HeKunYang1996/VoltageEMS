use common::api_types::{ConfigReference, ReferencedConfig};
use common::config_references::{instance_exists, point_consumers, table_exists};
use serde_json::Value;
use sqlx::SqliteConnection;
use voltage_rules::{RuleFlow, RuleNode, TriggerConfig};

use crate::error::ModSrvError;

pub(crate) async fn check_instance_references(
    db: &mut SqliteConnection,
    instance_id: u32,
) -> Result<(), ModSrvError> {
    let target = ReferencedConfig::Instance { instance_id };
    let children: Vec<(u32, String)> = sqlx::query_as(
        "SELECT instance_id, instance_name FROM instances WHERE parent_id = ? ORDER BY instance_id",
    )
    .bind(instance_id)
    .fetch_all(&mut *db)
    .await?;
    let mut references: Vec<_> = children
        .into_iter()
        .map(|(id, name)| {
            ConfigReference::new("instance", id, Some(name), "parent_id", target.clone())
        })
        .collect();

    if table_exists(db, "station_topology").await? {
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT station_id, station_name, flow_json FROM station_topology ORDER BY station_id",
        )
        .fetch_all(&mut *db)
        .await?;
        for (id, name, json) in rows {
            // Read just the stored bindings; legacy editor documents may have extra fields.
            let flow: Value = serde_json::from_str(&json).map_err(|e| {
                ModSrvError::SerializationError(format!("Station topology {id}: {e}"))
            })?;
            for node in flow["nodes"].as_array().into_iter().flatten() {
                if node["data"]["instanceId"].as_u64() == Some(u64::from(instance_id)) {
                    let node_id = node["id"].as_str().unwrap_or_default();
                    references.push(ConfigReference::new(
                        "station_topology",
                        &id,
                        Some(name.clone()),
                        format!("nodes.{node_id}.data.instanceId"),
                        target.clone(),
                    ));
                }
            }
            for field in ["stationInstanceId", "environmentInstanceId"] {
                if flow["fixedBindings"][field].as_u64() == Some(u64::from(instance_id)) {
                    references.push(ConfigReference::new(
                        "station_topology",
                        &id,
                        Some(name.clone()),
                        format!("fixedBindings.{field}"),
                        target.clone(),
                    ));
                }
            }
        }
    }

    if table_exists(db, "rules").await? {
        let rows: Vec<(i64, String, String, Option<String>)> =
            sqlx::query_as("SELECT id, name, nodes_json, trigger_config FROM rules ORDER BY id")
                .fetch_all(&mut *db)
                .await?;
        for (id, name, nodes, trigger) in rows {
            let mut locations = Vec::new();
            let nodes: Value = serde_json::from_str(&nodes)
                .map_err(|e| ModSrvError::SerializationError(format!("Rule {id}: {e}")))?;
            // Metadata-only rules are saved with an empty object until the first edit.
            if !nodes.as_object().is_some_and(serde_json::Map::is_empty) {
                let flow: RuleFlow = serde_json::from_value(nodes)
                    .map_err(|e| ModSrvError::SerializationError(format!("Rule {id}: {e}")))?;
                locations.extend(flow_instances(&flow).into_iter().filter_map(
                    |(target_id, location)| (target_id == instance_id).then_some(location),
                ));
            }
            if let Some(trigger) = trigger {
                let trigger: TriggerConfig = serde_json::from_str(&trigger).map_err(|e| {
                    ModSrvError::SerializationError(format!("Rule {id} trigger: {e}"))
                })?;
                locations.extend(trigger_instances(&trigger).into_iter().filter_map(
                    |(target_id, location)| (target_id == instance_id).then_some(location),
                ));
            }
            locations.sort_unstable();
            for location in locations {
                references.push(ConfigReference::new(
                    "control_rule",
                    id,
                    Some(name.clone()),
                    location,
                    target.clone(),
                ));
            }
        }
    }

    references.extend(point_consumers(db, "inst", instance_id, |_, _| Some(target.clone())).await?);
    if references.is_empty() {
        Ok(())
    } else {
        Err(ModSrvError::InstanceReferenced(references))
    }
}

pub(crate) fn flow_instances(flow: &RuleFlow) -> Vec<(u32, String)> {
    let mut references = Vec::new();
    for (node_id, node) in &flow.nodes {
        match node {
            RuleNode::Switch { variables, .. }
            | RuleNode::ChangeValue { variables, .. }
            | RuleNode::Calculation { variables, .. } => {
                for (idx, variable) in variables.iter().enumerate() {
                    if let Some(id) = variable.instance {
                        references.push((id, format!("nodes.{node_id}.variables[{idx}]")));
                    }
                }
            },
            RuleNode::PeriodDelta { input, output, .. } => {
                for (slot, variable) in [("input", input), ("output", output)] {
                    if let Some(id) = variable.instance {
                        references.push((id, format!("nodes.{node_id}.{slot}")));
                    }
                }
            },
            RuleNode::Start { .. } | RuleNode::End => {},
        }
    }
    references
}

pub(crate) fn trigger_instances(trigger: &TriggerConfig) -> Vec<(u32, String)> {
    match trigger {
        TriggerConfig::OnChange { point_refs, .. } => point_refs
            .iter()
            .enumerate()
            .map(|(idx, point)| (point.instance, format!("trigger_config.point_refs[{idx}]")))
            .collect(),
        TriggerConfig::Interval { .. } => Vec::new(),
    }
}

pub(crate) async fn validate_rule_instances(
    db: &mut SqliteConnection,
    references: Vec<(u32, String)>,
) -> Result<(), ModSrvError> {
    for (id, location) in references {
        if !instance_exists(db, i64::from(id)).await? {
            return Err(ModSrvError::InvalidRule(format!(
                "{location} references missing instance {id}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::sync::Arc;

    use axum::response::IntoResponse;
    use http_body_util::BodyExt;
    use sqlx::SqlitePool;
    use voltage_routing::RoutingCache;
    use voltage_rtdb::MemoryRtdb;

    use crate::{
        infra::shm_dispatch::NoopDispatch, instance_manager::InstanceManager,
        product_loader::ProductLoader,
    };

    #[tokio::test]
    async fn instance_deletion_reports_all_bindings_and_only_deletes_requested_instance() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        common::test_utils::schema::init_modsrv_schema(&pool)
            .await
            .unwrap();
        common::test_utils::schema::init_rules_schema(&pool)
            .await
            .unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO instances (instance_id, instance_name, product_name, parent_id)
                  VALUES (1, 'Parent', 'Station', NULL), (2, 'Child', 'Battery', 1);
               INSERT INTO station_topology (station_id, station_name, flow_json)
                   VALUES ('station','Station','{"nodes":[],"fixedBindings":{"stationInstanceId":1}}');
               INSERT INTO rules (name, enabled, nodes_json, trigger_config) VALUES (
                   'Disabled rule', 0,
                   '{"start_node":"start","nodes":{"start":{"type":"start","wires":{}},
                     "disconnected":{"type":"action-periodDelta",
                       "input":{"name":"input","instance":1},"output":{"name":"output"},
                       "period":"daily","wires":{}}}}',
                   '{"type":"on_change","point_refs":[{"instance":1,"point_type":"measurement","point":0}]}'
               );"#,
        ).execute(&pool).await.unwrap();

        let manager = InstanceManager::new(
            pool.clone(),
            Arc::new(MemoryRtdb::new()),
            Arc::new(RoutingCache::new()),
            Arc::new(ProductLoader::new(pool.clone())),
            Arc::new(NoopDispatch),
        );
        let response = manager
            .delete_instance(1)
            .await
            .unwrap_err()
            .into_response();
        assert_eq!(response.status(), axum::http::StatusCode::CONFLICT);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let response: common::ErrorResponse = serde_json::from_slice(&body).unwrap();
        let locations: Vec<_> = response
            .error
            .references
            .iter()
            .map(|r| r.location.as_str())
            .collect();
        assert_eq!(
            locations,
            [
                "parent_id",
                "fixedBindings.stationInstanceId",
                "nodes.disconnected.input",
                "trigger_config.point_refs[0]",
            ]
        );
        let ids: Vec<u32> =
            sqlx::query_scalar("SELECT instance_id FROM instances ORDER BY instance_id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(ids, [1, 2]);

        sqlx::raw_sql(
            "UPDATE instances SET parent_id = NULL WHERE instance_id = 2;
             DELETE FROM station_topology;
             DELETE FROM rules;",
        )
        .execute(&pool)
        .await
        .unwrap();
        manager.delete_instance(1).await.unwrap();
        let ids: Vec<u32> = sqlx::query_scalar("SELECT instance_id FROM instances")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(ids, [2]);
    }
}
