//! Documentation comment.
//! Documentation comment.
#![allow(dead_code)]

mod api;
mod db;
mod ledger;
mod metrics;
mod money;
mod poker;
mod rate_limit;
mod request_context;
mod state;
mod ws;

use axum::{
    http::{header, HeaderValue, Method},
    middleware,
    routing::get,
    Router,
};
use state::AppState;
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let fmt_layer = tracing_subscriber::fmt::layer();
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "fengyue_texas_backend=info,axum=info,tower_http=info".into()),
        )
        .with(fmt_layer)
        .init();

    let db_pool = db::connect_from_env().await?;
    if db_pool.is_some() {
        tracing::info!("PostgreSQL persistence enabled");
    } else {
        tracing::warn!("DATABASE_URL is not set; using in-memory account storage");
    }
    let state = AppState::with_db(db_pool);
    let rate_limit_state = state.clone();
    let metrics_state = state.clone();

    let cors = cors_layer();
    let app = Router::new()
        .route("/", get(root))
        .route("/ws/tables/:table_id", get(ws::gateway::table_socket))
        .route(
            "/ws/support/:conversation_id",
            get(ws::support::user_socket),
        )
        .route(
            "/ws/admin/support/:conversation_id",
            get(ws::support::admin_socket),
        )
        .nest("/api", api::router())
        .layer(middleware::from_fn_with_state(
            rate_limit_state,
            rate_limit::middleware,
        ))
        .layer(middleware::from_fn_with_state(
            metrics_state,
            metrics::middleware,
        ))
        .layer(middleware::from_fn(request_context::middleware))
        .layer(cors)
        .with_state(state);

    let bind_addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8000".to_string());
    let listener = TcpListener::bind(&bind_addr).await?;
    tracing::info!("Rust backend listening on {}", listener.local_addr()?);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

fn cors_layer() -> CorsLayer {
    let configured = std::env::var("CORS_ORIGINS")
        .unwrap_or_else(|_| "http://127.0.0.1:5173,http://localhost:5173".to_string());
    let origins: Vec<HeaderValue> = configured
        .split(',')
        .filter_map(|origin| {
            let value = origin.trim();
            if value.is_empty() {
                None
            } else {
                value.parse().ok()
            }
        })
        .collect();

    if origins.is_empty() {
        tracing::warn!("CORS_ORIGINS is empty; browser requests will be denied");
    }

    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            header::HeaderName::from_static("x-admin-token"),
        ])
}

async fn root() -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({
        "status": "ok",
        "service": "fengyue-texas-backend"
    }))
}
