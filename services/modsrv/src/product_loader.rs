//! Product Configuration - Compile-time Built-in Products
//!
//! Products are loaded from voltage-model crate at compile time.
//! No database queries needed - all data is embedded in the binary.

use anyhow::{Context, Result};
use common::test_utils::schema::{
    INSTANCE_ACTION_ENUMS_TABLE, INSTANCE_MEASUREMENT_ENUMS_TABLE, INSTANCES_TABLE,
};
use sqlx::SqlitePool;
use std::sync::Arc;
use tracing::debug;
use voltage_model::product_lib::{self, BuiltinProduct, PointDef, ProductLibrary};

// Re-export types from local config for other modules
pub use crate::config::{
    ActionPoint, ConnectionRule, CreateInstanceRequest, Instance, MeasurementPoint,
    PointAttributes, Product, ProductHierarchy, PropertyTemplate, TopologyDefinition,
};
pub use voltage_model::PointRole;

/// Product loader that provides access to products
///
/// Supports two modes:
/// - Built-in only: delegates to `voltage_model::product_lib` static functions
/// - Library mode: uses `ProductLibrary` for runtime product overrides
#[derive(Clone)]
pub struct ProductLoader {
    /// SQLite pool for instance schema initialization (not for product queries)
    pool: SqlitePool,
    /// Optional runtime product library (with external overrides)
    library: Option<Arc<ProductLibrary>>,
}

impl ProductLoader {
    /// Create a new ProductLoader (built-in products only)
    ///
    /// The pool is only used for schema initialization, not product queries.
    pub fn new(pool: SqlitePool) -> Self {
        Self {
            pool,
            library: None,
        }
    }

    /// Create a ProductLoader with a runtime product library
    ///
    /// When a library is provided, all product queries use it instead of
    /// the compile-time built-in products. This enables runtime overrides.
    pub fn with_library(pool: SqlitePool, library: Arc<ProductLibrary>) -> Self {
        Self {
            pool,
            library: Some(library),
        }
    }

    /// Initialize database schema for instances and mappings
    ///
    /// Note: Product tables are no longer created - products come from compile-time definitions.
    /// This method only creates instance-related tables.
    pub async fn init_schema(&self) -> Result<()> {
        debug!("Init instance tables");

        // Reuse canonical DDL from common crate (single source of truth)
        sqlx::query(INSTANCES_TABLE).execute(&self.pool).await?;
        sqlx::query(INSTANCE_MEASUREMENT_ENUMS_TABLE)
            .execute(&self.pool)
            .await?;
        sqlx::query(INSTANCE_ACTION_ENUMS_TABLE)
            .execute(&self.pool)
            .await?;

        // Create instance mappings table for point-to-redis-key mappings
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS instance_mappings (
                instance_id INTEGER,
                point_type TEXT,  -- 'M' or 'A'
                point_id INTEGER,
                redis_key TEXT,
                PRIMARY KEY (instance_id, point_type, point_id),
                FOREIGN KEY (instance_id) REFERENCES instances(instance_id) ON DELETE CASCADE
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        // Create point mappings table for channel-instance point routing
        // UNIQUE constraint ensures each instance point has only one data source
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS point_mappings (
                mapping_id INTEGER PRIMARY KEY AUTOINCREMENT,
                instance_id INTEGER NOT NULL,
                channel_id INTEGER NOT NULL,
                channel_type TEXT NOT NULL CHECK(channel_type IN ('T','S','C','A')),
                channel_point_id INTEGER NOT NULL,
                instance_type TEXT NOT NULL CHECK(instance_type IN ('M','A')),
                instance_point_id INTEGER NOT NULL,
                description TEXT,
                enabled BOOLEAN DEFAULT TRUE,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                UNIQUE(instance_id, instance_type, instance_point_id),
                FOREIGN KEY (instance_id) REFERENCES instances(instance_id) ON DELETE CASCADE
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        // Create indexes
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_mapping_channel ON point_mappings(channel_id, channel_type)",
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_mapping_instance ON point_mappings(instance_id)",
        )
        .execute(&self.pool)
        .await?;

        // Calculations table for virtual/computed points
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS calculations (
                calculation_id INTEGER PRIMARY KEY AUTOINCREMENT,
                calculation_name TEXT NOT NULL UNIQUE,
                description TEXT,
                calculation_type TEXT NOT NULL,  -- JSON serialized CalculationType
                output_inst INTEGER NOT NULL,    -- Output instance ID
                output_type TEXT NOT NULL CHECK(output_type IN ('M', 'A')),
                output_id INTEGER NOT NULL,      -- Output point ID
                enabled BOOLEAN DEFAULT TRUE,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        // Index for efficient lookup by output point
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_calc_output ON calculations(output_inst, output_type, output_id)",
        )
        .execute(&self.pool)
        .await?;

        debug!("Instance tables ready");
        Ok(())
    }

    // ============ Product Query Methods (from compile-time data) ============

    /// Get a complete product with nested structure
    pub fn get_product(&self, product_name: &str) -> Result<Product> {
        if let Some(lib) = &self.library {
            let builtin = lib
                .get(product_name)
                .context(format!("Product not found: {}", product_name))?;
            return Ok(convert_builtin_to_product(builtin, lib.all()));
        }

        let builtin = product_lib::get_builtin_product(product_name)
            .context(format!("Product not found: {}", product_name))?;
        Ok(convert_builtin_to_product(
            builtin,
            product_lib::get_builtin_products(),
        ))
    }

    /// Get all products
    pub fn get_all_products(&self) -> Vec<Product> {
        if let Some(lib) = &self.library {
            return lib
                .all()
                .iter()
                .map(|product| convert_builtin_to_product(product, lib.all()))
                .collect();
        }

        let products = product_lib::get_builtin_products();
        products
            .iter()
            .map(|product| convert_builtin_to_product(product, products))
            .collect()
    }

    /// Product hierarchy was removed from the product contract. This legacy
    /// helper now reports every product as a root.
    pub fn get_product_hierarchy(&self) -> ProductHierarchy {
        if let Some(lib) = &self.library {
            return lib.all().iter().map(|p| (p.name.clone(), None)).collect();
        }

        product_lib::get_builtin_products()
            .iter()
            .map(|p| (p.name.clone(), None))
            .collect()
    }

    /// Get all product names without loading point details
    ///
    /// Returns Vec of (product_name, parent_name) tuples.
    /// Ideal for frontend dropdown lists or selection interfaces.
    pub fn get_all_product_names(&self) -> Vec<(String, Option<String>)> {
        if let Some(lib) = &self.library {
            return lib.all().iter().map(|p| (p.name.clone(), None)).collect();
        }

        product_lib::get_builtin_products()
            .iter()
            .map(|p| (p.name.clone(), None))
            .collect()
    }

    /// Check if a product exists
    pub fn product_exists(&self, name: &str) -> bool {
        if let Some(lib) = &self.library {
            return lib.exists(name);
        }
        product_lib::product_exists(name)
    }

    /// Get the number of products
    pub fn product_count(&self) -> usize {
        if let Some(lib) = &self.library {
            return lib.len();
        }
        product_lib::get_builtin_products().len()
    }
}

// ============ Type Conversion Functions ============

/// Convert the embedded source-library shape to the public modsrv DTO.
fn convert_builtin_to_product(builtin: &BuiltinProduct, _products: &[BuiltinProduct]) -> Product {
    Product {
        product_name: builtin.name.clone(),
        display_name: builtin
            .display_name
            .clone()
            .unwrap_or_else(|| builtin.name.replace('_', " ")),
        product_type: builtin.product_type.clone(),
        description: builtin.description.clone(),
        topology: builtin
            .topology
            .as_ref()
            .map(|topology| TopologyDefinition {
                image: topology.image.clone(),
                connections: topology
                    .connections
                    .iter()
                    .map(|rule| ConnectionRule {
                        products: rule.products.clone(),
                        min: rule.min,
                        max: rule.max,
                    })
                    .collect(),
                description: topology.description.clone(),
            }),
        measurements: builtin
            .measurements
            .iter()
            .map(convert_point_to_measurement)
            .collect(),
        actions: builtin
            .actions
            .iter()
            .map(convert_point_to_action)
            .collect(),
        properties: builtin
            .properties
            .iter()
            .map(convert_point_to_property)
            .collect(),
    }
}

fn convert_point_to_measurement(point: &PointDef) -> MeasurementPoint {
    MeasurementPoint {
        measurement_id: point.id,
        name: point.name.clone(),
        unit: if point.unit.is_empty() {
            None
        } else {
            Some(point.unit.clone())
        },
        description: point.description.clone(),
        value_type: point.value_type.clone(),
        options: point.options.clone(),
        enum_data: convert_enum_data(point),
        attr: point.attr.as_ref().map(|attr| PointAttributes {
            is_display: attr.is_display.clone(),
            monitor_visible: attr.monitor_visible.clone(),
            display_group: attr.display_group.clone(),
        }),
    }
}

fn convert_point_to_action(point: &PointDef) -> ActionPoint {
    ActionPoint {
        action_id: point.id,
        name: point.name.clone(),
        unit: if point.unit.is_empty() {
            None
        } else {
            Some(point.unit.clone())
        },
        description: point.description.clone(),
        value_type: point.value_type.clone(),
        options: point.options.clone(),
        enum_data: convert_enum_data(point),
    }
}

fn convert_point_to_property(point: &PointDef) -> PropertyTemplate {
    PropertyTemplate {
        property_id: point.id as i32,
        name: point.name.clone(),
        unit: if point.unit.is_empty() {
            None
        } else {
            Some(point.unit.clone())
        },
        description: point.description.clone(),
        value_type: point.value_type.clone(),
        options: point.options.clone(),
        enum_data: convert_enum_data(point),
    }
}

fn convert_enum_data(point: &PointDef) -> Vec<crate::config::EnumOption> {
    point
        .enum_data
        .iter()
        .map(|option| crate::config::EnumOption {
            key: option.key.clone(),
            label: option.label.clone(),
            value: option.value.clone(),
            description: option.description.clone(),
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)] // Test code - unwrap is acceptable
mod tests {
    use super::*;

    #[test]
    fn test_product_serialization_preserves_catalog_metadata() -> Result<()> {
        let products = product_lib::get_builtin_products();
        for product in products {
            let json = serde_json::to_value(convert_builtin_to_product(product, products))?;
            assert_eq!(json["type"], product.product_type);
            assert_eq!(
                json["displayName"],
                product
                    .display_name
                    .clone()
                    .unwrap_or_else(|| product.name.replace('_', " "))
            );
            assert_eq!(json["topology"], serde_json::to_value(&product.topology)?);
            assert!(json.get("defaultDisplayMeasureIds").is_none());

            let measurements = json["measurements"]
                .as_array()
                .context("measurement array")?;
            assert_eq!(measurements.len(), product.measurements.len());
            for (actual, source) in measurements.iter().zip(&product.measurements) {
                assert_eq!(actual["measurement_id"], source.id);
                assert_eq!(actual["attr"], serde_json::to_value(&source.attr)?);
            }

            let actions = json["actions"].as_array().context("action array")?;
            assert_eq!(actions.len(), product.actions.len());
            for (actual, source) in actions.iter().zip(&product.actions) {
                assert_eq!(actual["action_id"], source.id);
                if source.enum_data.is_empty() {
                    assert!(actual.get("enumData").is_none());
                } else {
                    assert_eq!(actual["enumData"], serde_json::to_value(&source.enum_data)?);
                }
            }
        }
        Ok(())
    }
}
