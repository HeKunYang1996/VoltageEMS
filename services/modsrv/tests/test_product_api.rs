//! Product loader tests against the catalog used by the product APIs.

use anyhow::Result;
use modsrv::product_loader::ProductLoader;
use sqlx::SqlitePool;
use voltage_model::product_lib;

#[tokio::test]
async fn list_and_detail_use_the_same_product_catalog() -> Result<()> {
    let loader = ProductLoader::new(SqlitePool::connect("sqlite::memory:").await?);
    let catalog = product_lib::get_builtin_products();
    let names = loader.get_all_product_names();
    let hierarchy = loader.get_product_hierarchy();
    let products = loader.get_all_products();

    assert_eq!(names.len(), catalog.len());
    assert_eq!(products.len(), catalog.len());
    assert_eq!(hierarchy, names);

    for builtin in catalog {
        assert!(names.contains(&(builtin.name.clone(), None)));
        let product = loader.get_product(&builtin.name)?;
        assert_eq!(product.product_name, builtin.name);
        assert_eq!(product.product_type, builtin.product_type);
        assert!(loader.product_exists(&builtin.name));
        assert_eq!(product.topology.is_some(), builtin.topology.is_some());
        assert_eq!(
            product
                .measurements
                .iter()
                .map(|point| point.measurement_id)
                .collect::<Vec<_>>(),
            builtin
                .measurements
                .iter()
                .map(|point| point.id)
                .collect::<Vec<_>>()
        );
    }
    Ok(())
}

#[tokio::test]
async fn reports_unknown_products() -> Result<()> {
    let loader = ProductLoader::new(SqlitePool::connect("sqlite::memory:").await?);
    assert!(!loader.product_exists("UnknownProduct"));
    assert!(loader.get_product("UnknownProduct").is_err());
    Ok(())
}
