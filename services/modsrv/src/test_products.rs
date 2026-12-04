use std::sync::{Arc, LazyLock};

use sqlx::SqlitePool;
use voltage_model::product_lib::ProductLibrary;

use crate::product_loader::ProductLoader;

pub(crate) const TEST_PRODUCT: &str = "TestDevice";

const PRODUCT_JSON: &str = r#"{
    "name": "TestDevice",
    "type": "Test",
    "displayName": "Test Device",
    "P": [
        {"id": 1, "name": "Capacity", "type": "number"},
        {"id": 2, "name": "Voltage Rating", "type": "number"},
        {"id": 3, "name": "Serial Number", "type": "string"}
    ],
    "M": [
        {"id": 1, "name": "Power", "type": "number", "attr": {"monitorVisible": "false"}},
        {"id": 2, "name": "Voltage", "type": "number"},
        {"id": 3, "name": "Status", "type": "enum", "enumData": [
            {"key": "1", "label": "Idle"}, {"key": "2", "label": "Running"}
        ]}
    ],
    "A": [
        {"id": 1, "name": "Run Command", "type": "enum", "enumData": [
            {"key": "1", "label": "Start"}, {"key": "2", "label": "Stop"}
        ]},
        {"id": 2, "name": "Switch Command", "type": "enum", "enumData": [
            {"key": "1", "label": "Open"}, {"key": "2", "label": "Close"}
        ]},
        {"id": 3, "name": "Setpoint", "type": "number"}
    ]
}"#;

static TEST_LIBRARY: LazyLock<Arc<ProductLibrary>> = LazyLock::new(|| {
    let directory = tempfile::tempdir().expect("create test product directory");
    std::fs::write(directory.path().join("device.json"), PRODUCT_JSON).expect("write test product");
    Arc::new(ProductLibrary::load(Some(directory.path())).expect("load test product"))
});

pub(crate) fn product_loader_with_fixture(pool: SqlitePool) -> Arc<ProductLoader> {
    Arc::new(ProductLoader::with_library(pool, Arc::clone(&TEST_LIBRARY)))
}
