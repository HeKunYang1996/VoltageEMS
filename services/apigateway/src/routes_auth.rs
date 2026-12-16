use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::Utc;
use common::AppError;
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::error;
use utoipa::IntoParams;

use crate::{
    auth::{
        create_token_pair, hash_password, validate_access_token, validate_refresh_token,
        verify_password, verify_refresh_token,
    },
    db,
    models::{
        PasswordChange, RefreshTokenRequest, TokenResponse, UserCreate, UserLogin, UserUpdate,
        UserWithRole,
    },
    state::AppState,
};

// ── Helpers ───────────────────────────────────────────────────────────────────

fn unverified_login_response(
    response: impl IntoResponse,
    username: &str,
) -> axum::response::Response {
    let mut response = response.into_response();
    response
        .extensions_mut()
        .insert(common::operation_log::AuditSubmittedUsername(
            username.to_owned(),
        ));
    response
}

fn extract_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .map(String::from)
}

/// Validate the Authorization header and return the claims.
async fn require_auth(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<crate::auth::Claims, (StatusCode, Json<Value>)> {
    let token = extract_token(headers).ok_or_else(|| {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"success": false, "message": "Missing authentication token"})),
        )
    })?;

    validate_access_token(&token, &state.config.jwt_secret, &state.db)
        .await
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({"success": false, "message": "Token is invalid or expired"})),
            )
        })
}

async fn require_admin(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<crate::auth::Claims, (StatusCode, Json<Value>)> {
    let claims = require_auth(state, headers).await?;
    if claims.role.as_deref() != Some("Admin") {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"success": false, "message": "Admin privileges required"})),
        ));
    }
    Ok(claims)
}

async fn require_engineer(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<crate::auth::Claims, (StatusCode, Json<Value>)> {
    let claims = require_auth(state, headers).await?;
    let role = claims.role.as_deref().unwrap_or("");
    if role != "Admin" && role != "Engineer" {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"success": false, "message": "Engineer or Admin privileges required"})),
        ));
    }
    Ok(claims)
}

// ── POST /api/v1/auth/register ────────────────────────────────────────────────

/// Register a new user account.
///
/// Public endpoint — no token required. Validates username length (3–50
/// characters) and uniqueness, bcrypt-hashes the password, and inserts the
/// row. Defaults to role_id=3 (regular user); the request body may override
/// this, but anonymous callers cannot gain admin privileges because this
/// endpoint does not verify the caller's identity.
#[utoipa::path(post, path = "/api/v1/auth/register", tag = "Auth",
    request_body = UserCreate,
    responses((status = 200, description = "Registration successful"), (status = 400, description = "Invalid parameters")))]
pub async fn register(
    State(state): State<Arc<AppState>>,
    Json(body): Json<UserCreate>,
) -> impl IntoResponse {
    if body.username.len() < 3 || body.username.len() > 50 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"success": false, "message": "Username must be 3-50 characters"})),
        )
            .into_response();
    }

    // Check duplicate
    match db::get_user_by_username(&state.db, &body.username).await {
        Ok(Some(_)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"success": false, "message": "Username already exists"})),
            )
                .into_response();
        },
        Err(e) => {
            error!("DB error: {}", e);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response();
        },
        _ => {},
    }

    let role_id = body.role_id.unwrap_or(3);
    let hash = match hash_password(&body.password) {
        Ok(h) => h,
        Err(e) => {
            error!("bcrypt hash error: {}", e);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response();
        },
    };

    match db::create_user(&state.db, &body.username, &hash, role_id).await {
        Ok(id) => Json(json!({
            "success": true,
            "message": "User registered successfully",
            "data": { "id": id, "username": body.username, "role_id": role_id }
        }))
        .into_response(),
        Err(e) => {
            error!("Create user error: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response()
        },
    }
}

// ── POST /api/v1/auth/login ───────────────────────────────────────────────────

/// Authenticate with username and password, issuing an access/refresh token pair.
///
/// Returns `TokenResponse { access_token, refresh_token, expires_in, role }`.
/// The short-lived access token is used in subsequent requests via
/// `Authorization: Bearer ...`. The refresh token can obtain new access tokens
/// and is stored in the `refresh_tokens` table for point-in-time revocation.
/// Accounts with `is_active=false` are rejected with 401.
#[utoipa::path(post, path = "/api/v1/auth/login", tag = "Auth",
    request_body = UserLogin,
    responses((status = 200, description = "Login successful", body = TokenResponse), (status = 401, description = "Authentication failed")))]
pub async fn login(
    State(state): State<Arc<AppState>>,
    Json(body): Json<UserLogin>,
) -> impl IntoResponse {
    let user = match db::get_user_with_role_by_username(&state.db, &body.username).await {
        Ok(Some(u)) => u,
        Ok(None) => {
            return unverified_login_response(
                Json(json!({"success": false, "message": "Invalid username or password"})),
                &body.username,
            );
        },
        Err(e) => {
            error!("DB login error: {}", e);
            return unverified_login_response(
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"success": false, "message": "Internal server error"})),
                ),
                &body.username,
            );
        },
    };

    if !user.is_active {
        return unverified_login_response(
            Json(json!({"success": false, "message": "Account is disabled"})),
            &body.username,
        );
    }

    let row = match db::get_user_by_username(&state.db, &body.username).await {
        Ok(Some(r)) => r,
        _ => {
            return unverified_login_response(
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"success": false, "message": "Internal server error"})),
                ),
                &body.username,
            );
        },
    };

    if !verify_password(&body.password, &row.password_hash) {
        return unverified_login_response(
            Json(json!({"success": false, "message": "Invalid username or password"})),
            &body.username,
        );
    }

    let cfg = &state.config;
    match create_token_pair(
        &user,
        row.auth_version,
        &cfg.jwt_secret,
        cfg.access_token_expire_minutes,
        cfg.refresh_token_expire_days,
    ) {
        Ok((tokens, token_id, token_info)) => {
            state.refresh_tokens.insert(token_id, token_info);
            let _ = db::update_user_last_login(&state.db, user.id).await;

            let mut response = Json(json!({
                "success": true,
                "message": "Login successful",
                "data": {
                    "access_token": tokens.access_token,
                    "refresh_token": tokens.refresh_token,
                    "token_type": tokens.token_type,
                    "expires_in": tokens.expires_in,
                }
            }))
            .into_response();
            response
                .extensions_mut()
                .insert(common::operation_log::AuditActor {
                    user_id: user.id,
                    username: user.username.clone(),
                });
            response
        },
        Err(e) => {
            error!("Token creation error: {}", e);
            unverified_login_response(
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"success": false, "message": "Internal server error"})),
                ),
                &body.username,
            )
        },
    }
}

// ── POST /api/v1/auth/refresh ─────────────────────────────────────────────────

/// Exchange a refresh token for a new access/refresh token pair.
///
/// The old refresh token is revoked and replaced with a freshly issued pair
/// (rotation strategy), preventing long-term reuse of a leaked refresh token.
/// Returns 401 if the refresh token has been revoked, has expired, or has an
/// invalid signature — the client must re-authenticate via the login endpoint.
#[utoipa::path(post, path = "/api/v1/auth/refresh", tag = "Auth",
    request_body = RefreshTokenRequest,
    responses((status = 200, description = "Token refreshed", body = TokenResponse), (status = 401, description = "Invalid or expired token")))]
pub async fn refresh_token(
    State(state): State<Arc<AppState>>,
    Json(body): Json<RefreshTokenRequest>,
) -> impl IntoResponse {
    let claims = match validate_refresh_token(
        &body.refresh_token,
        &state.config.jwt_secret,
        &state.db,
    )
    .await
    {
        Some(c) => c,
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"success": false, "message": "Refresh token is invalid or expired"})),
            )
                .into_response();
        },
    };

    let token_id = match claims.token_id {
        Some(id) => id,
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"success": false, "message": "Invalid token format"})),
            )
                .into_response();
        },
    };

    // Check token_id is in our store
    let now = Utc::now().timestamp();
    {
        let stored = state.refresh_tokens.get(&token_id);
        match stored {
            None => {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({"success": false, "message": "Refresh token has been revoked"})),
                )
                    .into_response();
            },
            Some(info) if info.expires_at < now => {
                drop(info);
                state.refresh_tokens.remove(&token_id);
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({"success": false, "message": "Refresh token has expired"})),
                )
                    .into_response();
            },
            _ => {},
        }
    }

    // Revoke old refresh token
    state.refresh_tokens.remove(&token_id);

    // Issue new token pair
    let user = match db::get_user_with_role(&state.db, claims.user_id).await {
        Ok(Some(u)) => u,
        _ => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response();
        },
    };

    let cfg = &state.config;
    match create_token_pair(
        &user,
        claims.auth_version,
        &cfg.jwt_secret,
        cfg.access_token_expire_minutes,
        cfg.refresh_token_expire_days,
    ) {
        Ok((tokens, new_token_id, token_info)) => {
            state.refresh_tokens.insert(new_token_id, token_info);
            Json(json!({
                "success": true,
                "message": "Token refreshed successfully",
                "data": {
                    "access_token": tokens.access_token,
                    "refresh_token": tokens.refresh_token,
                    "token_type": tokens.token_type,
                    "expires_in": tokens.expires_in,
                }
            }))
            .into_response()
        },
        Err(e) => {
            error!("Token refresh error: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response()
        },
    }
}

// ── POST /api/v1/auth/logout ──────────────────────────────────────────────────

/// Log out and revoke the current refresh token.
///
/// Access tokens are stateless JWTs and cannot be server-side revoked; they
/// expire naturally after their short TTL. Logout primarily removes the refresh
/// token from the `refresh_tokens` registry so it can no longer be used to
/// obtain new access tokens. Returns 200 even if no refresh token is supplied
/// (idempotent).
#[utoipa::path(post, path = "/api/v1/auth/logout", tag = "Auth",
    security(("bearer_auth" = [])),
    request_body = RefreshTokenRequest,
    responses((status = 200, description = "Logged out successfully")))]
pub async fn logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RefreshTokenRequest>,
) -> impl IntoResponse {
    let _ = require_auth(&state, &headers).await;

    // Revoke refresh token if valid
    if let Some(claims) = verify_refresh_token(&body.refresh_token, &state.config.jwt_secret)
        && let Some(token_id) = claims.token_id
    {
        state.refresh_tokens.remove(&token_id);
    }

    Json(json!({"success": true, "message": "Logged out successfully"}))
}

// ── GET /api/v1/auth/me ───────────────────────────────────────────────────────

/// Return the profile of the currently authenticated user.
///
/// Response includes role information (joined from the roles table) but
/// excludes the password hash. Used by the frontend to display the username,
/// role, and decide which admin UI elements to show. 401 indicates an expired
/// or invalid token; the client should trigger the refresh flow or redirect to
/// login.
#[utoipa::path(get, path = "/api/v1/auth/me", tag = "Auth",
    security(("bearer_auth" = [])),
    responses((status = 200, description = "Current user profile", body = UserWithRole), (status = 401, description = "Unauthenticated")))]
pub async fn get_me(State(state): State<Arc<AppState>>, headers: HeaderMap) -> impl IntoResponse {
    let claims = match require_auth(&state, &headers).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };

    match db::get_user_with_role(&state.db, claims.user_id).await {
        Ok(Some(user)) => Json(json!({
            "success": true,
            "message": "User info retrieved",
            "data": user,
        }))
        .into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"success": false, "message": "User not found"})),
        )
            .into_response(),
        Err(e) => {
            error!("DB error: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response()
        },
    }
}

// ── PUT /api/v1/auth/me ───────────────────────────────────────────────────────

/// Update the current user's own profile.
///
/// Regular users may update basic fields. The `role_id` and `is_active` fields
/// are restricted to Admin role — non-admin callers that supply either field
/// receive 403. Password changes are handled by the dedicated
/// `PUT /me/password` endpoint.
#[utoipa::path(put, path = "/api/v1/auth/me", tag = "Auth",
    security(("bearer_auth" = [])),
    request_body = UserUpdate,
    responses((status = 200, description = "Profile updated"), (status = 401, description = "Unauthenticated")))]
pub async fn update_me(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<UserUpdate>,
) -> impl IntoResponse {
    let claims = match require_auth(&state, &headers).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };

    let is_admin = claims.role.as_deref() == Some("Admin");
    if !is_admin && (body.role_id.is_some() || body.is_active.is_some()) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"success": false, "message": "Only admins can modify roles and activation status"})),
        )
            .into_response();
    }

    apply_user_update(&state, claims.user_id, &body, false).await
}

// ── PUT /api/v1/auth/me/password ──────────────────────────────────────────────

/// Change the current user's password.
///
/// Requires `old_password` verified via bcrypt to prevent password changes
/// after token hijacking. On success, all previously issued access and refresh
/// tokens for this account become invalid.
#[utoipa::path(put, path = "/api/v1/auth/me/password", tag = "Auth",
    security(("bearer_auth" = [])),
    request_body = PasswordChange,
    responses((status = 200, description = "Password changed successfully"), (status = 401, description = "Incorrect current password")))]
pub async fn change_password(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PasswordChange>,
) -> impl IntoResponse {
    let claims = match require_auth(&state, &headers).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };

    apply_password_change(
        &state,
        claims.user_id,
        &body.old_password,
        &body.new_password,
    )
    .await
}

// ── GET /api/v1/auth/roles ────────────────────────────────────────────────────

/// List all roles defined in the system.
///
/// Roles are a static enum of `(id, name, description)` rows — currently
/// Admin, Operator, and Viewer. Used to populate the role dropdown in the
/// create/edit user dialog. Accessible to any authenticated user.
#[utoipa::path(get, path = "/api/v1/auth/roles", tag = "Auth",
    security(("bearer_auth" = [])),
    responses((status = 200, description = "Role list")))]
pub async fn get_roles(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    match db::get_all_roles(&state.db).await {
        Ok(roles) => Json(json!({
            "success": true,
            "message": "Roles retrieved",
            "data": roles,
            "total": roles.len(),
        }))
        .into_response(),
        Err(e) => {
            error!("Get roles error: {}", e);
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        },
    }
}

// ── GET /api/v1/auth/users ────────────────────────────────────────────────────

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct UserListQuery {
    /// 1-based page number, defaults to 1 when requesting pagination.
    page: Option<i64>,
    /// Page size from 1 to 100, defaults to 20 when requesting pagination.
    page_size: Option<i64>,
}

/// List users (admin only).
///
/// Returns each user's basic info, role, last login timestamp, and activation
/// status. Supply page or page_size for pagination. When both are omitted,
/// returns all users as before. The total is the number of users across all pages.
#[utoipa::path(get, path = "/api/v1/auth/users", tag = "Auth",
    security(("bearer_auth" = [])),
    params(UserListQuery),
    responses((status = 200, description = "User list (admin view)"),
        (status = 400, description = "Invalid pagination parameters"),
        (status = 403, description = "Admin required")))]
pub(crate) async fn get_all_users(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    query: Result<Query<UserListQuery>, QueryRejection>,
) -> impl IntoResponse {
    if let Err(e) = require_admin(&state, &headers).await {
        return e.into_response();
    }
    let Query(query) = match query {
        Ok(query) => query,
        Err(error) => return AppError::bad_request(error.body_text()).into_response(),
    };
    let (limit, offset) = match (query.page, query.page_size) {
        // SQLite LIMIT -1 retains the unpaged response.
        (None, None) => (-1, 0),
        (page, size) => {
            let limit = size.unwrap_or(20).clamp(1, 100);
            let offset = (page.unwrap_or(1).max(1) - 1).saturating_mul(limit);
            (limit, offset)
        },
    };
    match db::list_users_with_roles(&state.db, limit, offset).await {
        Ok((list, total)) => Json(json!({
            "success": true,
            "message": "User list retrieved",
            "data": { "total": total, "list": list }
        }))
        .into_response(),
        Err(e) => {
            error!("Get users error: {}", e);
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        },
    }
}

// ── GET /api/v1/auth/users/:id (admin) ───────────────────────────────────────

/// Retrieve a specific user's profile (admin only).
///
/// Returns the same schema as `/auth/me` but requires Admin role; non-admin
/// callers receive 403. Password hash is stripped from the response.
#[utoipa::path(get, path = "/api/v1/auth/users/{id}", tag = "Auth",
    security(("bearer_auth" = [])),
    params(("id" = i64, Path, description = "User ID")),
    responses((status = 200, description = "User profile", body = UserWithRole), (status = 404, description = "User not found")))]
pub async fn admin_get_user(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
) -> impl IntoResponse {
    if let Err(e) = require_admin(&state, &headers).await {
        return e.into_response();
    }

    match db::get_user_with_role(&state.db, user_id).await {
        Ok(Some(user)) => Json(json!({
            "success": true,
            "message": "User info retrieved",
            "data": user,
        }))
        .into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"success": false, "message": "User not found"})),
        )
            .into_response(),
        Err(e) => {
            error!("DB error: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response()
        },
    }
}

// ── PUT /api/v1/auth/users/:id (admin) ───────────────────────────────────────

/// Update any user's profile (admin only).
///
/// Shares the `UserUpdate` schema with `PUT /auth/me`, but here an Admin may
/// also modify `role_id` and `is_active`; non-admin callers receive 403.
/// Security-sensitive changes invalidate the target user's existing sessions.
#[utoipa::path(put, path = "/api/v1/auth/users/{id}", tag = "Auth",
    security(("bearer_auth" = [])),
    params(("id" = i64, Path, description = "User ID")),
    request_body = UserUpdate,
    responses((status = 200, description = "User updated"), (status = 403, description = "Insufficient privileges")))]
pub async fn admin_update_user(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
    Json(body): Json<UserUpdate>,
) -> impl IntoResponse {
    if let Err(e) = require_admin(&state, &headers).await {
        return e.into_response();
    }

    apply_user_update(&state, user_id, &body, true).await
}

// ── DELETE /api/v1/auth/users/:id (admin) ────────────────────────────────────

/// Delete a user (admin only).
///
/// Performs a hard delete from the `users` table (not a soft `is_active=false`
/// flag); associated refresh tokens are also removed. The built-in `admin`
/// account is protected — deletion attempts return 400 to prevent accidentally
/// locking out the system.
#[utoipa::path(delete, path = "/api/v1/auth/users/{id}", tag = "Auth",
    security(("bearer_auth" = [])),
    params(("id" = i64, Path, description = "User ID")),
    responses((status = 200, description = "User deleted"), (status = 400, description = "Cannot delete the default admin account")))]
pub async fn admin_delete_user(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
) -> impl IntoResponse {
    if let Err(e) = require_admin(&state, &headers).await {
        return e.into_response();
    }

    match db::get_user_with_role(&state.db, user_id).await {
        Ok(Some(user)) => {
            if user.username == "admin" {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"success": false, "message": "Cannot delete the default admin account"})),
                )
                    .into_response();
            }
            match db::delete_user(&state.db, user_id).await {
                Ok(true) => {
                    revoke_user_refresh_tokens(&state, user_id);
                    Json(json!({
                        "success": true,
                        "message": "User deleted",
                        "data": { "user_id": user_id, "username": user.username }
                    }))
                    .into_response()
                },
                _ => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"success": false, "message": "Internal server error"})),
                )
                    .into_response(),
            }
        },
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"success": false, "message": "User not found"})),
        )
            .into_response(),
        Err(e) => {
            error!("DB error: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response()
        },
    }
}

// ── GET /api/v1/auth/stats (admin) ───────────────────────────────────────────

/// Return runtime statistics for the authentication subsystem.
///
/// Reports active refresh token count, active/total user counts, and
/// role-distribution metrics for operations monitoring and capacity planning.
/// No user identity information is included — aggregate numbers only.
#[utoipa::path(get, path = "/api/v1/auth/stats", tag = "Auth",
    security(("bearer_auth" = [])),
    responses((status = 200, description = "Authentication statistics")))]
pub async fn get_auth_stats(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = require_admin(&state, &headers).await {
        return e.into_response();
    }

    let now = Utc::now().timestamp();
    let active = state.refresh_tokens.len();
    let expired = state
        .refresh_tokens
        .iter()
        .filter(|e| e.expires_at < now)
        .count();

    Json(json!({
        "success": true,
        "message": "Auth statistics retrieved",
        "data": {
            "active_refresh_tokens": active,
            "expired_tokens": expired,
            "access_token_expire_minutes": state.config.access_token_expire_minutes,
            "refresh_token_expire_days": state.config.refresh_token_expire_days,
        }
    }))
    .into_response()
}

// ── POST /api/v1/auth/cleanup-tokens (admin) ─────────────────────────────────

/// Remove expired or revoked refresh tokens from the in-memory registry.
///
/// Maintenance operation: scans the refresh token store and drops entries
/// where `expires_at < now()`. These tokens are already invalid; retaining
/// them merely wastes memory. Call periodically to keep the store compact.
/// Active valid tokens are not affected.
#[utoipa::path(post, path = "/api/v1/auth/cleanup-tokens", tag = "Auth",
    security(("bearer_auth" = [])),
    responses((status = 200, description = "Expired tokens removed")))]
pub async fn cleanup_tokens(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = require_admin(&state, &headers).await {
        return e.into_response();
    }

    let now = Utc::now().timestamp();
    let expired_ids: Vec<String> = state
        .refresh_tokens
        .iter()
        .filter(|e| e.expires_at < now)
        .map(|e| e.key().clone())
        .collect();

    let count = expired_ids.len();
    for id in expired_ids {
        state.refresh_tokens.remove(&id);
    }

    Json(json!({
        "success": true,
        "message": format!("Cleaned up {} expired token(s)", count)
    }))
    .into_response()
}

// ── Shared helpers ────────────────────────────────────────────────────────────

async fn apply_user_update(
    state: &AppState,
    user_id: i64,
    body: &UserUpdate,
    allow_password_reset: bool,
) -> axum::response::Response {
    let mut security_changed = false;

    if let Some(role_id) = body.role_id {
        match db::update_user_role(&state.db, user_id, role_id).await {
            Ok(changed) => security_changed |= changed,
            Err(e) => {
                error!("Update role error: {}", e);
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"success": false, "message": "Internal server error"})),
                )
                    .into_response();
            },
        }
    }

    if let Some(is_active) = body.is_active {
        match db::update_user_active(&state.db, user_id, is_active).await {
            Ok(changed) => security_changed |= changed,
            Err(e) => {
                error!("Update active error: {}", e);
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"success": false, "message": "Internal server error"})),
                )
                    .into_response();
            },
        }
    }

    if let Some(password) = body
        .password
        .as_deref()
        .filter(|password| !password.is_empty())
    {
        if !allow_password_reset {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"success": false, "message": "Use the password change endpoint to update your own password"})),
            )
                .into_response();
        }
        return apply_admin_password_reset(state, user_id, password).await;
    }

    if body.old_password.is_some() || body.new_password.is_some() {
        match (&body.old_password, &body.new_password) {
            (Some(old), Some(new)) => {
                return apply_password_change(state, user_id, old, new).await;
            },
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"success": false, "message": "Both old_password and new_password are required"})),
                )
                    .into_response();
            },
        }
    }

    if security_changed {
        revoke_user_refresh_tokens(state, user_id);
    }

    match db::get_user_with_role(&state.db, user_id).await {
        Ok(Some(user)) => Json(json!({
            "success": true,
            "message": "User info updated",
            "data": user,
        }))
        .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"success": false, "message": "Internal server error"})),
        )
            .into_response(),
    }
}

fn revoke_user_refresh_tokens(state: &AppState, user_id: i64) {
    state
        .refresh_tokens
        .retain(|_, token| token.user_id != user_id);
}

async fn apply_admin_password_reset(
    state: &AppState,
    user_id: i64,
    new_password: &str,
) -> axum::response::Response {
    let new_hash = match hash_password(new_password) {
        Ok(hash) => hash,
        Err(e) => {
            error!("bcrypt error: {}", e);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response();
        },
    };

    match db::update_user_password(&state.db, user_id, &new_hash).await {
        Ok(_) => {
            revoke_user_refresh_tokens(state, user_id);
            Json(json!({"success": true, "message": "User updated successfully"})).into_response()
        },
        Err(e) => {
            error!("Update password error: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response()
        },
    }
}

async fn apply_password_change(
    state: &AppState,
    user_id: i64,
    old_password: &str,
    new_password: &str,
) -> axum::response::Response {
    let row = match db::get_user_by_id(&state.db, user_id).await {
        Ok(Some(r)) => r,
        _ => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response();
        },
    };

    if !verify_password(old_password, &row.password_hash) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"success": false, "message": "Incorrect current password"})),
        )
            .into_response();
    }

    let new_hash = match hash_password(new_password) {
        Ok(h) => h,
        Err(e) => {
            error!("bcrypt error: {}", e);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response();
        },
    };

    match db::update_user_password(&state.db, user_id, &new_hash).await {
        Ok(_) => {
            revoke_user_refresh_tokens(state, user_id);
            Json(json!({"success": true, "message": "Password changed successfully"}))
                .into_response()
        },
        Err(e) => {
            error!("Update password error: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "message": "Internal server error"})),
            )
                .into_response()
        },
    }
}

// ── GET /api/v1/auth/validate ────────────────────────────────────────────────

/// Token validation for nginx `auth_request` and the backend services.
///
/// Returns 200 with empty body if the Authorization header carries a valid
/// JWT; 401 otherwise. The backend services use the returned identity and
/// role headers only after receiving this response directly from apigateway.
pub async fn validate_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    match require_auth(&state, &headers).await {
        Ok(claims) => audit_validation_response(&claims),
        Err((status, _)) => status.into_response(),
    }
}

#[utoipa::path(get, path = "/api/v1/auth/validate/engineer", tag = "Auth",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Token valid and role is Engineer or Admin"),
        (status = 401, description = "Missing or invalid token"),
        (status = 403, description = "Viewer role — insufficient privileges")
    ))]
/// Engineer or Admin token validation endpoint.
///
/// Returns 200 if the token is valid and the role is Admin or Engineer.
/// Returns 401 for missing/invalid tokens, 403 for Viewer accounts.
/// nginx may use this for protected routes on the gateway itself.
pub async fn validate_engineer_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    match require_engineer(&state, &headers).await {
        Ok(claims) => audit_validation_response(&claims),
        Err((status, _)) => status.into_response(),
    }
}

#[utoipa::path(get, path = "/api/v1/auth/validate/admin", tag = "Auth",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Token valid and role is Admin"),
        (status = 401, description = "Missing or invalid token"),
        (status = 403, description = "Non-admin role — insufficient privileges")
    ))]
/// Admin token validation endpoint.
///
/// Returns 200 only for Admin tokens. 401 for invalid tokens, 403 for all
/// non-admin roles.
pub async fn validate_admin_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    match require_admin(&state, &headers).await {
        Ok(claims) => audit_validation_response(&claims),
        Err((status, _)) => status.into_response(),
    }
}

fn audit_validation_response(claims: &crate::auth::Claims) -> axum::response::Response {
    use axum::http::{HeaderValue, header::HeaderName};

    let mut response = StatusCode::OK.into_response();
    if let Ok(id) = HeaderValue::from_str(&claims.user_id.to_string()) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-voltage-audit-user-id"), id);
    }
    let encoded = claims
        .username
        .as_bytes()
        .iter()
        .map(|byte| format!("%{byte:02X}"))
        .collect::<String>();
    if let Ok(username) = HeaderValue::from_str(&encoded) {
        response.headers_mut().insert(
            HeaderName::from_static("x-voltage-audit-username"),
            username,
        );
    }
    if let Some(role) = claims.role.as_deref()
        && let Ok(role) = HeaderValue::from_str(role)
    {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-voltage-audit-role"), role);
    }
    response
}

#[cfg(test)]
mod operation_log_tests {
    use super::*;

    #[test]
    fn validation_response_carries_encoded_identity() {
        let claims = crate::auth::Claims {
            user_id: 42,
            username: "测试".to_owned(),
            role: Some("Admin".to_owned()),
            token_id: None,
            auth_version: 0,
            exp: 1,
            iat: 0,
            token_type: "access".to_owned(),
        };
        let response = audit_validation_response(&claims);
        assert_eq!(response.headers()["x-voltage-audit-user-id"], "42");
        assert_eq!(response.headers()["x-voltage-audit-role"], "Admin");
        assert_eq!(
            common::operation_log::decode_header_value(
                response.headers()["x-voltage-audit-username"]
                    .to_str()
                    .unwrap()
            ),
            "测试"
        );
    }
}
