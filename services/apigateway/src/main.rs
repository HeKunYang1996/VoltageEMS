//! apigateway – API Gateway service (Rust)
//!
//! Unified entry for the VoltageEMS front-end:
//! - JWT auth (users, roles)
//! - WebSocket real-time data push with subscriptions
//! - POST /broadcast – push any JSON to all WebSocket clients
//! - GET /api/v1/homepage – calculated points CRUD
//! - GET/PUT /api/v1/network – systemd-networkd config
//! - GET/POST /api/v1/config – config export/import, restart, upgrade

use std::net::SocketAddr;
use std::sync::Arc;

use axum::{
    Router,
    extract::{DefaultBodyLimit, Query, State, WebSocketUpgrade},
    response::IntoResponse,
    routing::{delete, get, post, put},
};
use dashmap::DashMap;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use tower_http::cors::{Any, CorsLayer};
use tracing::{info, warn};
use utoipa::OpenApi;
#[cfg(feature = "swagger-ui")]
use utoipa_swagger_ui::{Config, SwaggerUi};

mod auth;
mod chart_history;
mod chart_statistics;
mod cloud_link;
mod config;
mod config_services;
mod config_versions;
mod db;
mod homepage_devices;
mod middleware_auth;
mod models;
mod routes_auth;
mod routes_broadcast;
mod routes_charts;
mod routes_cloud_link;
mod routes_config;
mod routes_homepage;
mod routes_network;
mod routes_operation_logs;
mod routes_system;
mod routes_weather;
mod state;
mod statistics_energy;
mod statistics_range;
mod weather_forecast;
mod weather_location;
mod ws;

use crate::config::GatewayConfig;
use crate::middleware_auth::{require_admin_role, require_engineer};
use crate::state::AppState;
use crate::ws::WsHub;

// ── OpenAPI / Swagger UI ──────────────────────────────────────────────────────
// ApiDoc / SecurityAddon are only consumed by the Swagger UI merge in
// `build_router`, which is feature-gated. Silence dead_code when the feature
// is off rather than cfg-gating the struct (avoids a cascade of unused
// imports from the `components(schemas(...))` list).

#[cfg_attr(not(feature = "swagger-ui"), allow(dead_code))]
#[derive(OpenApi)]
#[openapi(
    paths(
        routes_auth::register,
        routes_auth::login,
        routes_auth::refresh_token,
        routes_auth::logout,
        routes_auth::get_me,
        routes_auth::update_me,
        routes_auth::change_password,
        routes_auth::get_roles,
        routes_auth::get_all_users,
        routes_auth::admin_get_user,
        routes_auth::admin_update_user,
        routes_auth::admin_delete_user,
        routes_auth::get_auth_stats,
        routes_auth::cleanup_tokens,
        routes_auth::validate_engineer_token,
        routes_auth::validate_admin_token,
        routes_broadcast::broadcast_message,
        routes_broadcast::broadcast_status,
        routes_cloud_link::get_cloud_link,
        routes_cloud_link::activate_cloud_link,
        routes_weather::get_weather,
        routes_homepage::list_points,
        routes_charts::get_chart,
        routes_homepage::get_point,
        routes_homepage::update_point,
        routes_homepage::reset_points,
        routes_network::get_network_config,
        routes_network::update_network_config,
        routes_network::apply_network_config,
        routes_config::check_config,
        config_versions::export_current,
        config_versions::import_compat,
        config_versions::get_current,
        config_versions::backup_current,
        config_versions::list_versions,
        config_versions::delete_version,
        config_versions::export_version,
        config_versions::validate_import,
        config_versions::apply_import,
        config_versions::restore_version,
        routes_config::restart_services,
        routes_config::start_upgrade,
        routes_config::abort_upgrade,
        routes_config::upgrade_status,
        routes_operation_logs::list_operation_logs,
    ),
    components(schemas(
        models::UserCreate,
        models::UserLogin,
        models::UserUpdate,
        models::PasswordChange,
        models::RefreshTokenRequest,
        models::TokenResponse,
        models::Role,
        models::RoleInfo,
        models::UserWithRole,
        models::CalculatedPoint,
        models::CalculatedPointUpdate,
        models::NetworkConfig,
        models::NetworkUpdateRequest,
        cloud_link::ActivateRequest,
        cloud_link::CloudLinkConfig,
    )),
    tags(
        (name = "Auth", description = "Authentication and user management"),
        (name = "Homepage", description = "Homepage calculated point CRUD"),
        (name = "Charts", description = "Homepage and device history charts"),
        (name = "Network", description = "Network interface configuration"),
        (name = "Config", description = "System configuration export / import / upgrade"),
        (name = "CloudLink", description = "Cloud device activation"),
        (name = "Weather", description = "Weather forecast for the local Station"),
        (name = "WebSocket", description = "WebSocket broadcast and status"),
    ),
    modifiers(&SecurityAddon),
    info(title = "VoltageEMS API Gateway", version = "1.0.0", description = "VoltageEMS unified API gateway")
)]
struct ApiDoc;

#[cfg_attr(not(feature = "swagger-ui"), allow(dead_code))]
struct SecurityAddon;
#[cfg_attr(not(feature = "swagger-ui"), allow(dead_code))]
impl utoipa::Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer_auth",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::HttpBuilder::new()
                        .scheme(utoipa::openapi::security::HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .build(),
                ),
            );
        }
    }
}

// ── WebSocket endpoint ────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct WsParams {
    client_id: Option<String>,
    data_type: Option<String>,
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    Query(params): Query<WsParams>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let client_id = params
        .client_id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let data_type = params.data_type.unwrap_or_else(|| "general".to_string());
    let hub = Arc::clone(&state.ws_hub);

    ws.on_upgrade(move |socket| ws::handle_socket(socket, client_id, data_type, hub))
}

// ── Router ────────────────────────────────────────────────────────────────────

fn build_router(state: Arc<AppState>) -> Router {
    let auth_routes = Router::new()
        .route("/register", post(routes_auth::register))
        .route("/login", post(routes_auth::login))
        .route("/refresh", post(routes_auth::refresh_token))
        .route("/logout", post(routes_auth::logout))
        .route("/me", get(routes_auth::get_me).put(routes_auth::update_me))
        .route("/me/password", put(routes_auth::change_password))
        .route("/roles", get(routes_auth::get_roles))
        .route("/users", get(routes_auth::get_all_users))
        .route("/users/{id}", get(routes_auth::admin_get_user))
        .route("/users/{id}", put(routes_auth::admin_update_user))
        .route("/users/{id}", delete(routes_auth::admin_delete_user))
        .route("/stats", get(routes_auth::get_auth_stats))
        .route("/cleanup-tokens", post(routes_auth::cleanup_tokens))
        // Shared token validation endpoints — one per permission level
        .route("/validate", get(routes_auth::validate_token))
        .route("/validate/engineer", get(routes_auth::validate_engineer_token))
        .route("/validate/admin", get(routes_auth::validate_admin_token))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state),
            middleware_auth::audit_auth_routes,
        ));

    // ── Homepage routes ───────────────────────────────────────────────────────
    // GET (list/get) → Viewer+ (outer require_jwt covers this)
    // PUT (update)   → Engineer+
    // POST (reset)   → Admin (destructive: replaces all points)
    let homepage_viewer = Router::new()
        .route("/", get(routes_homepage::list_points))
        .route("/{id}", get(routes_homepage::get_point));

    let homepage_engineer = Router::new()
        .route("/{id}", put(routes_homepage::update_point))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state),
            require_engineer,
        ));

    let homepage_admin = Router::new()
        .route("/reset", post(routes_homepage::reset_points))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state),
            require_admin_role,
        ));

    let homepage_routes = Router::new()
        .merge(homepage_viewer)
        .merge(homepage_engineer)
        .merge(homepage_admin);

    // ── Network routes ────────────────────────────────────────────────────────
    // GET → Viewer+; PUT/POST (modify system network) → Engineer+
    let network_viewer = Router::new().route("/", get(routes_network::get_network_config));

    let network_admin = Router::new()
        .route("/", put(routes_network::update_network_config))
        .route("/apply", post(routes_network::apply_network_config))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state),
            require_engineer,
        ));

    let network_routes = Router::new().merge(network_viewer).merge(network_admin);

    // ── Config routes ─────────────────────────────────────────────────────────
    // Metadata/status → Viewer+; archives contain credentials, so export and writes → Engineer+
    let config_viewer = Router::new()
        .route("/check", get(routes_config::check_config))
        .route("/current", get(config_versions::get_current))
        .route("/versions", get(config_versions::list_versions))
        .route("/upgrade/status", get(routes_config::upgrade_status));

    let config_admin = Router::new()
        .route("/export", get(config_versions::export_current))
        .route(
            "/versions/{version_id}/export",
            get(config_versions::export_version),
        )
        .route(
            "/import",
            post(config_versions::import_compat).layer(DefaultBodyLimit::max(64 * 1024 * 1024)), // 64 MB for config ZIP
        )
        .route("/backups", post(config_versions::backup_current))
        .route(
            "/versions/{version_id}",
            delete(config_versions::delete_version),
        )
        .route(
            "/imports/validate",
            post(config_versions::validate_import).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route(
            "/imports/{import_id}/apply",
            post(config_versions::apply_import),
        )
        .route(
            "/versions/{version_id}/restore",
            post(config_versions::restore_version),
        )
        .route("/restart-services", post(routes_config::restart_services))
        .route(
            "/upgrade",
            post(routes_config::start_upgrade).layer(DefaultBodyLimit::max(1024 * 1024 * 1024)), // 1024 MB for firmware
        )
        .route("/upgrade/abort", post(routes_config::abort_upgrade))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state),
            require_engineer,
        ));

    let config_routes = Router::new().merge(config_viewer).merge(config_admin);

    // Outer require_jwt gate: every protected route must at minimum be
    // authenticated. Role-specific sub-routers above add a second layer
    // (Engineer / Admin) on top of this baseline check.
    let protected_v1 = Router::new()
        .route("/cloud-link", get(routes_cloud_link::get_cloud_link))
        .route("/weather", get(routes_weather::get_weather))
        .route("/charts/{chart_key}", post(routes_charts::get_chart))
        .route(
            "/cloud-link/activate",
            post(routes_cloud_link::activate_cloud_link),
        )
        .nest("/homepage", homepage_routes)
        .nest("/network", network_routes)
        .nest("/config", config_routes)
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state),
            middleware_auth::require_jwt,
        ));

    let operation_routes = Router::new()
        .route(
            "/operation-logs",
            get(routes_operation_logs::list_operation_logs),
        )
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state),
            require_engineer,
        ));

    // Internal service-to-service routes do not use user JWTs. Guard them with
    // loopback-only access instead — all services share host networking, so
    // external clients cannot reach these handlers through the bound port.
    let internal_v1 = Router::new()
        .route("/broadcast", post(routes_broadcast::broadcast_message))
        .route("/broadcast/status", get(routes_broadcast::broadcast_status))
        .route("/system/reboot", post(routes_system::schedule_reboot))
        .route(
            "/internal/cloud-link/status",
            get(routes_cloud_link::check_registration_status),
        )
        .layer(axum::middleware::from_fn(middleware_auth::require_loopback));

    let api_v1 = Router::new()
        .merge(protected_v1)
        .merge(operation_routes)
        .merge(internal_v1)
        .nest("/auth", auth_routes);

    // /api/admin/* — runtime log control. Must require auth: leaving these
    // open lets an attacker quietly escalate log verbosity or read log
    // files. Grouped into its own Router so the require_jwt layer covers
    // any future admin route added inside.
    let admin_routes = Router::new()
        .route(
            "/logs/level",
            get(common::admin_api::get_log_level).post(common::admin_api::set_log_level),
        )
        .route("/logs/files", get(common::admin_api::list_log_files))
        .route("/logs/view", get(common::admin_api::view_log_file))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state),
            middleware_auth::require_jwt,
        ));

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let app = Router::new()
        .route("/", get(|| async { "VoltageEMS API Gateway" }))
        .route("/health", get(|| async { "ok" }))
        .route(
            "/ws",
            get(ws_handler).route_layer(axum::middleware::from_fn_with_state(
                Arc::clone(&state),
                middleware_auth::require_jwt,
            )),
        )
        .nest("/api/v1", api_v1)
        .nest("/api/admin", admin_routes)
        .with_state(state)
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(axum::middleware::from_fn(
            common::logging::http_request_logger,
        ))
        .layer(cors);

    #[cfg(feature = "swagger-ui")]
    let app = app.merge(
        SwaggerUi::new("/docs")
            .url("/openapi.json", ApiDoc::openapi())
            .config(
                Config::default()
                    .default_model_rendering("model")
                    .default_models_expand_depth(1),
            ),
    );

    app
}

// ── Main ──────────────────────────────────────────────────────────────────────

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = GatewayConfig::default();

    // ── Logging ───────────────────────────────────────────────────────────────
    let service_info = common::service_bootstrap::ServiceInfo::new(
        "apigateway",
        "API Gateway service",
        cfg.api_port,
    );
    common::service_bootstrap::init_logging(&service_info, None)
        .map_err(|e| anyhow::anyhow!("Failed to init logging: {}", e))?;
    common::logging::enable_sighup_log_reopen();
    common::service_bootstrap::print_startup_banner(&service_info);

    info!("apigateway starting on port {}", cfg.api_port);
    info!("Redis: {}", cfg.redis_url);
    info!("DB:    {}", cfg.db_path);

    // Reconcile upgrade status: if a previous upgrade was interrupted by a
    // container restart, fix the stale "running" status in the status file.
    routes_config::reconcile_upgrade_status_on_startup();

    // ── SQLite ────────────────────────────────────────────────────────────────
    let db_dir = std::path::Path::new(&cfg.db_path)
        .parent()
        .unwrap_or(std::path::Path::new("."));
    std::fs::create_dir_all(db_dir)?;

    let db_pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(common::bootstrap_database::sqlite_connect_options(
            &cfg.db_path,
        ))
        .await
        .map_err(|e| anyhow::anyhow!("SQLite connect failed: {} path={}", e, cfg.db_path))?;

    db::create_tables(&db_pool).await?;
    db::init_roles(&db_pool).await?;
    db::init_calculated_points(&db_pool).await?;

    // ── Default admin user ────────────────────────────────────────────────────
    if db::get_user_by_username(&db_pool, "admin").await?.is_none() {
        // Default password is MD5 of "admin123" = "0192023a7bbd73250516f069df18b500"
        let default_md5 = "0192023a7bbd73250516f069df18b500";
        let hash = auth::hash_password(default_md5)?;
        db::create_user(&db_pool, "admin", &hash, 1).await?;
        info!("Created default admin user (password: admin123)");
    }

    if let Err(e) = config_versions::initialize(&db_pool).await {
        warn!(
            "Configuration version repository initialization failed: {}",
            e
        );
    }

    // ── Redis ─────────────────────────────────────────────────────────────────
    let (_, redis_client) =
        common::bootstrap_database::setup_redis_connection(Some(cfg.redis_url.clone()))
            .await
            .map_err(|e| anyhow::anyhow!("Redis connect failed: {}", e))?;

    let rtdb = Arc::new(voltage_rtdb::RedisRtdb::from_client(redis_client));

    // ── App State ─────────────────────────────────────────────────────────────
    let ws_hub = WsHub::new(Arc::clone(&rtdb), db_pool.clone());

    let env_path = std::env::var_os("VOLTAGE_ENV_FILE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/opt/MonarchEdge/.env".into());
    let cloud_link = Arc::new(cloud_link::CloudLink::new(env_path)?);
    if let Err(error) = cloud_link.initialize() {
        warn!(
            "Cloud registration configuration initialization failed: {}",
            error.error.message
        );
    }

    let state = Arc::new(AppState {
        cloud_link,
        weather: routes_weather::WeatherService::new()?,
        homepage_devices: Arc::new(homepage_devices::HomepageDevices::new()?),
        db: db_pool,
        rtdb,
        config: Arc::new(cfg),
        ws_hub: Arc::clone(&ws_hub),
        refresh_tokens: DashMap::new(),
    });

    // ── Background tasks ──────────────────────────────────────────────────────
    let shutdown = CancellationToken::new();

    let hb_hub = Arc::clone(&ws_hub);
    let hb_shutdown = shutdown.clone();
    tokio::spawn(async move {
        ws::run_heartbeat(hb_hub, hb_shutdown).await;
    });

    let push_hub = Arc::clone(&ws_hub);
    let push_shutdown = shutdown.clone();
    let push_interval = state.config.data_fetch_interval_secs;
    tokio::spawn(async move {
        ws::run_data_push(push_hub, push_shutdown, push_interval).await;
    });

    let homepage_hub = Arc::clone(&ws_hub);
    let homepage_devices = Arc::clone(&state.homepage_devices);
    let homepage_shutdown = shutdown.clone();
    tokio::spawn(ws::run_homepage_push(
        homepage_hub,
        homepage_devices,
        homepage_shutdown,
        push_interval,
    ));

    // ── HTTP server ───────────────────────────────────────────────────────────
    let app = build_router(Arc::clone(&state));

    let bind_addr: SocketAddr = format!("{}:{}", state.config.api_host, state.config.api_port)
        .parse()
        .map_err(|e| anyhow::anyhow!("Invalid bind address: {}", e))?;

    let socket = tokio::net::TcpSocket::new_v4()?;
    socket.set_reuseaddr(true)?;
    socket.bind(bind_addr)?;
    let listener = socket.listen(1024)?;

    info!("Listening on {}", bind_addr);

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        common::shutdown::wait_for_shutdown().await;
        info!("Shutdown signal received");
        shutdown.cancel();
    })
    .await?;

    common::logging::shutdown_logging_tasks().await;
    info!("apigateway stopped");
    Ok(())
}
