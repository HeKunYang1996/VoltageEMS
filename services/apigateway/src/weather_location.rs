use serde_json::Value;
use sqlx::SqlitePool;

// Property identifiers from the built-in Station product template.
const STATION_PRODUCT: &str = "Station";
const STATION_LATITUDE_ID: u32 = 2;
const STATION_LONGITUDE_ID: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StationCoordinates {
    pub latitude: f64,
    pub longitude: f64,
}

pub(crate) async fn station_coordinates(
    db: &SqlitePool,
) -> Result<Option<StationCoordinates>, sqlx::Error> {
    let rows = sqlx::query_as::<_, (Option<String>, Option<String>)>(
        r#"
        SELECT lat.value_json, lon.value_json
        FROM instances AS station
        LEFT JOIN instance_properties AS lat
            ON lat.instance_id = station.instance_id AND lat.property_id = ?
        LEFT JOIN instance_properties AS lon
            ON lon.instance_id = station.instance_id AND lon.property_id = ?
        WHERE station.product_name = ?
        LIMIT 2
        "#,
    )
    .bind(STATION_LATITUDE_ID)
    .bind(STATION_LONGITUDE_ID)
    .bind(STATION_PRODUCT)
    .fetch_all(db)
    .await?;

    // If imported configuration contains multiple stations, the location is ambiguous.
    let [(latitude, longitude)] = rows.as_slice() else {
        return Ok(None);
    };
    Ok(coordinates(latitude.as_deref(), longitude.as_deref()))
}

fn coordinates(latitude: Option<&str>, longitude: Option<&str>) -> Option<StationCoordinates> {
    Some(StationCoordinates {
        latitude: degrees(latitude?, 90.0)?,
        longitude: degrees(longitude?, 180.0)?,
    })
}

fn degrees(value_json: &str, max: f64) -> Option<f64> {
    let value: Value = serde_json::from_str(value_json).ok()?;
    let degrees = match value {
        Value::String(value) => value.trim().parse::<f64>().ok()?,
        Value::Number(value) => value.as_f64()?,
        _ => return None,
    };
    (-max..=max).contains(&degrees).then_some(degrees)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_only_the_local_station_coordinates() -> anyhow::Result<()> {
        let db = SqlitePool::connect("sqlite::memory:").await?;
        common::test_utils::schema::init_modsrv_schema(&db).await?;
        sqlx::query(
            "INSERT INTO instances (instance_id, instance_name, product_name)
             VALUES (12, 'inverter', 'Three_Phase_AC_Inverter'), (7, 'site', 'Station')",
        )
        .execute(&db)
        .await?;
        assert_eq!(station_coordinates(&db).await?, None);

        sqlx::query(
            r#"INSERT INTO instance_properties (instance_id, property_id, value_json)
               VALUES (12, 1, '22'), (12, 2, '22'), (7, 1, '" -97.0892 "'), (7, 2, '0')"#,
        )
        .execute(&db)
        .await?;
        assert_eq!(
            station_coordinates(&db).await?,
            Some(StationCoordinates {
                latitude: 0.0,
                longitude: -97.0892,
            })
        );

        sqlx::query(
            "INSERT INTO instances (instance_id, instance_name, product_name)
             VALUES (8, 'second-site', 'Station')",
        )
        .execute(&db)
        .await?;
        assert_eq!(station_coordinates(&db).await?, None);
        Ok(())
    }

    #[test]
    fn rejects_invalid_coordinates_and_accepts_limits() {
        for invalid in [
            "null", r#""""#, r#"" ""#, r#""NaN""#, r#""inf""#, "false", "91",
        ] {
            assert!(coordinates(Some(invalid), Some("0")).is_none(), "{invalid}");
        }
        assert_eq!(coordinates(Some("90"), Some("181")), None);
        assert_eq!(
            coordinates(Some(r#""-90""#), Some("180")),
            Some(StationCoordinates {
                latitude: -90.0,
                longitude: 180.0,
            })
        );
    }
}
