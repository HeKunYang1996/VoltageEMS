use anyhow::Result;
use sqlx::{Row, SqlitePool};

use crate::models::{CalculatedPoint, Role, RoleInfo, UserRow, UserWithRole};

// ── Schema ────────────────────────────────────────────────────────────────────

pub async fn create_tables(pool: &SqlitePool) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS roles (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name_en VARCHAR(50) NOT NULL UNIQUE,
            name_zh VARCHAR(50) NOT NULL UNIQUE,
            description TEXT,
            created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
            updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
        )",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            username VARCHAR(50) NOT NULL UNIQUE,
            password_hash VARCHAR(255) NOT NULL,
            role_id INTEGER NOT NULL DEFAULT 3,
            is_active BOOLEAN DEFAULT 1,
            auth_version INTEGER NOT NULL DEFAULT 0,
            last_login TIMESTAMP NULL,
            created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
            updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (role_id) REFERENCES roles (id)
        )",
    )
    .execute(pool)
    .await?;

    // Existing installations predate auth_version. Keep this runtime migration
    // next to table creation so upgrades do not require a separate SQL step.
    let user_columns = sqlx::query("PRAGMA table_info(users)")
        .fetch_all(pool)
        .await?;
    if !user_columns
        .iter()
        .any(|column| column.get::<String, _>("name") == "auth_version")
    {
        sqlx::query("ALTER TABLE users ADD COLUMN auth_version INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await?;
    }

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_users_username ON users(username)")
        .execute(pool)
        .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS calculated_points (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name VARCHAR(100) NOT NULL,
            formula TEXT,
            unit VARCHAR(50),
            imgurl VARCHAR(500),
            description TEXT,
            created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
            updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
        )",
    )
    .execute(pool)
    .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_calculated_points_name ON calculated_points(name)")
        .execute(pool)
        .await?;

    Ok(())
}

pub async fn init_roles(pool: &SqlitePool) -> Result<()> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM roles")
        .fetch_one(pool)
        .await?;

    if count == 0 {
        sqlx::query(
            "INSERT INTO roles (id, name_en, name_zh, description) VALUES
             (1, 'Admin', '管理员', '系统管理员，拥有所有权限'),
             (2, 'Engineer', '工程师', '工程师，可以进行设备操作和配置'),
             (3, 'Viewer', '查看者', '只读用户，只能查看数据')",
        )
        .execute(pool)
        .await?;
    }

    Ok(())
}

pub async fn init_calculated_points(pool: &SqlitePool) -> Result<()> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM calculated_points")
        .fetch_one(pool)
        .await?;

    if count == 0 {
        const DEFAULT_SQL: &str = include_str!("../assets/calculated_points.sql");
        sqlx::query(DEFAULT_SQL).execute(pool).await?;
    }

    Ok(())
}

// ── User Queries ──────────────────────────────────────────────────────────────

pub async fn get_user_by_username(pool: &SqlitePool, username: &str) -> Result<Option<UserRow>> {
    Ok(
        sqlx::query_as::<_, UserRow>("SELECT * FROM users WHERE username = ?")
            .bind(username)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn get_user_by_id(pool: &SqlitePool, user_id: i64) -> Result<Option<UserRow>> {
    Ok(
        sqlx::query_as::<_, UserRow>("SELECT * FROM users WHERE id = ?")
            .bind(user_id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn get_user_auth_state(pool: &SqlitePool, user_id: i64) -> Result<Option<(bool, i64)>> {
    let row = sqlx::query("SELECT is_active, auth_version FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(pool)
        .await?;

    Ok(row.map(|row| (row.get("is_active"), row.get("auth_version"))))
}

fn row_to_user_with_role(r: sqlx::sqlite::SqliteRow) -> UserWithRole {
    UserWithRole {
        id: r.get("id"),
        username: r.get("username"),
        is_active: r.get("is_active"),
        last_login: r.get("last_login"),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
        role: RoleInfo {
            id: r.get("role_id"),
            name_en: r.get("role_name_en"),
            name_zh: r.get("role_name_zh"),
            description: r.get("role_description"),
        },
    }
}

pub async fn get_user_with_role(pool: &SqlitePool, user_id: i64) -> Result<Option<UserWithRole>> {
    let row = sqlx::query(
        "SELECT u.id, u.username, u.is_active, u.last_login, u.created_at, u.updated_at,
                r.id AS role_id, r.name_en AS role_name_en, r.name_zh AS role_name_zh,
                r.description AS role_description
         FROM users u JOIN roles r ON u.role_id = r.id
         WHERE u.id = ?",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(row_to_user_with_role))
}

pub async fn get_user_with_role_by_username(
    pool: &SqlitePool,
    username: &str,
) -> Result<Option<UserWithRole>> {
    let row = sqlx::query(
        "SELECT u.id, u.username, u.is_active, u.last_login, u.created_at, u.updated_at,
                r.id AS role_id, r.name_en AS role_name_en, r.name_zh AS role_name_zh,
                r.description AS role_description
         FROM users u JOIN roles r ON u.role_id = r.id
         WHERE u.username = ?",
    )
    .bind(username)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(row_to_user_with_role))
}

pub async fn create_user(
    pool: &SqlitePool,
    username: &str,
    password_hash: &str,
    role_id: i64,
) -> Result<i64> {
    let result =
        sqlx::query("INSERT INTO users (username, password_hash, role_id) VALUES (?, ?, ?)")
            .bind(username)
            .bind(password_hash)
            .bind(role_id)
            .execute(pool)
            .await?;

    Ok(result.last_insert_rowid())
}

pub async fn update_user_last_login(pool: &SqlitePool, user_id: i64) -> Result<()> {
    sqlx::query(
        "UPDATE users SET last_login = CURRENT_TIMESTAMP, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_user_role(pool: &SqlitePool, user_id: i64, role_id: i64) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE users SET role_id = ?, auth_version = auth_version + 1, updated_at = CURRENT_TIMESTAMP WHERE id = ? AND role_id <> ?",
    )
        .bind(role_id)
        .bind(user_id)
        .bind(role_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn update_user_active(pool: &SqlitePool, user_id: i64, is_active: bool) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE users SET is_active = ?, auth_version = auth_version + 1, updated_at = CURRENT_TIMESTAMP WHERE id = ? AND is_active <> ?",
    )
        .bind(is_active)
        .bind(user_id)
        .bind(is_active)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn update_user_password(
    pool: &SqlitePool,
    user_id: i64,
    password_hash: &str,
) -> Result<()> {
    sqlx::query(
        "UPDATE users SET password_hash = ?, auth_version = auth_version + 1, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
        .bind(password_hash)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_user(pool: &SqlitePool, user_id: i64) -> Result<bool> {
    let result = sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn get_all_roles(pool: &SqlitePool) -> Result<Vec<Role>> {
    Ok(sqlx::query_as::<_, Role>("SELECT * FROM roles ORDER BY id")
        .fetch_all(pool)
        .await?)
}

pub async fn list_users_with_roles(
    pool: &SqlitePool,
    limit: i64,
    offset: i64,
) -> Result<(Vec<UserWithRole>, i64)> {
    let mut tx = pool.begin().await?;
    let total = sqlx::query_scalar("SELECT COUNT(*) FROM users u JOIN roles r ON u.role_id = r.id")
        .fetch_one(&mut *tx)
        .await?;
    let rows = sqlx::query(
        "SELECT u.id, u.username, u.is_active, u.last_login, u.created_at, u.updated_at,
                r.id AS role_id, r.name_en AS role_name_en, r.name_zh AS role_name_zh,
                r.description AS role_description
         FROM users u JOIN roles r ON u.role_id = r.id
         ORDER BY u.id
         LIMIT ? OFFSET ?",
    )
    .bind(limit)
    .bind(offset)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok((rows.into_iter().map(row_to_user_with_role).collect(), total))
}

// ── Calculated Points ─────────────────────────────────────────────────────────

pub async fn get_all_calculated_points(
    pool: &SqlitePool,
    offset: i64,
    limit: i64,
    name_filter: Option<&str>,
) -> Result<(Vec<CalculatedPoint>, i64)> {
    if let Some(filter) = name_filter {
        let like = format!("%{}%", filter);
        let total: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM calculated_points WHERE name LIKE ?")
                .bind(&like)
                .fetch_one(pool)
                .await?;

        let items = sqlx::query_as::<_, CalculatedPoint>(
            "SELECT * FROM calculated_points WHERE name LIKE ? ORDER BY id LIMIT ? OFFSET ?",
        )
        .bind(&like)
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?;

        Ok((items, total))
    } else {
        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM calculated_points")
            .fetch_one(pool)
            .await?;

        let items = sqlx::query_as::<_, CalculatedPoint>(
            "SELECT * FROM calculated_points ORDER BY id LIMIT ? OFFSET ?",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?;

        Ok((items, total))
    }
}

pub async fn get_calculated_point_by_id(
    db: impl sqlx::SqliteExecutor<'_>,
    point_id: i64,
) -> Result<Option<CalculatedPoint>> {
    Ok(
        sqlx::query_as::<_, CalculatedPoint>("SELECT * FROM calculated_points WHERE id = ?")
            .bind(point_id)
            .fetch_optional(db)
            .await?,
    )
}

pub async fn update_calculated_point(
    db: impl sqlx::SqliteExecutor<'_>,
    point_id: i64,
    name: Option<&str>,
    formula: Option<&str>,
    unit: Option<&str>,
    imgurl: Option<&str>,
    description: Option<&str>,
) -> Result<u64> {
    let mut fields: Vec<&str> = Vec::new();

    if name.is_some() {
        fields.push("name = ?");
    }
    if formula.is_some() {
        fields.push("formula = ?");
    }
    if unit.is_some() {
        fields.push("unit = ?");
    }
    if imgurl.is_some() {
        fields.push("imgurl = ?");
    }
    if description.is_some() {
        fields.push("description = ?");
    }

    if fields.is_empty() {
        return Ok(0);
    }

    fields.push("updated_at = CURRENT_TIMESTAMP");
    let sql = format!(
        "UPDATE calculated_points SET {} WHERE id = ?",
        fields.join(", ")
    );

    let mut q = sqlx::query(&sql);
    if let Some(v) = name {
        q = q.bind(v);
    }
    if let Some(v) = formula {
        q = q.bind(v);
    }
    if let Some(v) = unit {
        q = q.bind(v);
    }
    if let Some(v) = imgurl {
        q = q.bind(v);
    }
    if let Some(v) = description {
        q = q.bind(v);
    }
    q = q.bind(point_id);

    let result = q.execute(db).await?;
    Ok(result.rows_affected())
}

pub async fn reset_calculated_points(pool: &SqlitePool) -> Result<i64> {
    sqlx::query("DELETE FROM calculated_points")
        .execute(pool)
        .await?;

    const DEFAULT_SQL: &str = include_str!("../assets/calculated_points.sql");
    sqlx::query(DEFAULT_SQL).execute(pool).await?;

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM calculated_points")
        .fetch_one(pool)
        .await?;

    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn user_list_paginates_in_id_order_with_unpaged_total() -> Result<()> {
        let pool = SqlitePool::connect("sqlite::memory:").await?;
        create_tables(&pool).await?;
        init_roles(&pool).await?;
        let first_id = create_user(&pool, "z-user", "unused", 1).await?;
        let second_id = create_user(&pool, "a-user", "unused", 3).await?;

        let (first, total) = list_users_with_roles(&pool, 1, 0).await?;
        let (second, second_total) = list_users_with_roles(&pool, 1, 1).await?;
        assert_eq!((total, second_total), (2, 2));
        assert_eq!(
            first.iter().map(|user| user.id).collect::<Vec<_>>(),
            [first_id]
        );
        assert_eq!(
            second.iter().map(|user| user.id).collect::<Vec<_>>(),
            [second_id]
        );
        assert_eq!(second[0].role.name_en, "Viewer");
        let (past_end, total) = list_users_with_roles(&pool, 1, 2).await?;
        assert!(past_end.is_empty());
        assert_eq!(total, 2);

        let (unpaged, total) = list_users_with_roles(&pool, -1, 0).await?;
        assert_eq!(total, 2);
        assert_eq!(unpaged.len(), 2);
        Ok(())
    }
}
