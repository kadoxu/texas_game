//! Documentation comment.

pub mod admin;
pub mod auth;
pub mod exchange;
pub mod email_auth;
pub mod lobby;
pub mod operations;
pub mod support;
pub mod support_ai;                               // 注册智能客服联调模块。
pub mod support_tools;                            // 注册客服只读业务查询模块。
pub mod wallet;

use crate::state::AppState;
use axum::http::header;
use axum::{
    extract::DefaultBodyLimit,
    extract::State,
    response::IntoResponse,
    routing::{get, post},
    Router,
};

pub fn router() -> Router<AppState> {
    let router = Router::new()
        .route("/health", get(health))
        .route("/health/live", get(live))
        .route("/health/ready", get(ready))
        .route("/metrics", get(metrics))
        .route("/meta", get(meta))
        // 仅管理员可调用，用于验证Rust到Python的客服链路。
        .route(
            "/admin/support/ai-preview",
            post(support_ai::preview),
        )
        .route("/auth/register", post(email_auth::register))
        .route("/auth/email-code", post(email_auth::send_code))
        .route("/auth/password-reset-code", post(email_auth::send_reset_code))
        .route("/auth/password-reset", post(email_auth::reset_password))
        .route("/admin/email-settings", get(email_auth::admin_settings).put(email_auth::update_admin_settings))
        .route("/auth/login", post(auth::login))
        .route("/me", get(auth::me))
        .route("/operations/summary", get(operations::summary))
        .route("/operations/checkin", post(operations::checkin))
        .route("/operations/checkins", get(operations::checkins))
        .route("/operations/rewards", get(operations::rewards))
        .route("/operations/invites", get(operations::invites))
        .route("/operations/invites/claim", post(operations::claim_invite_rebate))
        .route("/me/wallet/summary", get(wallet::summary))
        .route(
            "/exchange/recharge",
            post(exchange::create_recharge_order).layer(DefaultBodyLimit::max(20 * 1024 * 1024)),
        )
        .route(
            "/exchange/withdraw",
            post(exchange::create_withdraw_order).layer(DefaultBodyLimit::max(20 * 1024 * 1024)),
        )
        .route(
            "/recharge/payment-image/:channel",
            get(exchange::payment_image),
        )
        .route("/admin/stats", get(admin::stats))
        .route("/admin/users", get(admin::list_users))
        .route("/admin/users/:user_id/ledger", get(admin::user_ledger))
        .route("/admin/users/:user_id/invites", get(admin::user_invites))
        .route("/admin/users/:user_id/adjust", post(admin::adjust_user))
        .route("/admin/recharge/orders", get(admin::list_recharge_orders))
        .route("/admin/coupon-orders", get(admin::list_coupon_orders))
        .route(
            "/admin/coupon-orders/:order_id/redeem-points",
            post(admin::update_coupon_redeem_points),
        )
        .route(
            "/admin/exchange/orders/:order_id/status",
            post(admin::update_exchange_order_status),
        )
        .route(
            "/admin/rake/settings",
            get(admin::rake_settings).put(admin::update_rake_settings),
        )
        .route("/admin/rake/stats", get(admin::rake_stats))
        .route("/admin/audit-logs", get(admin::audit_logs))
        .route("/admin/operations/rewards", get(operations::admin_rewards))
        .route("/admin/operations/invites", get(operations::admin_invites))
        .route("/admin/operations/settings", get(operations::admin_settings).put(operations::update_admin_settings))
        .route("/admin/cleanup-data", post(admin::cleanup_data))
        .route("/tables", get(lobby::list_tables).post(lobby::create_table))
        .route("/matchmaking/quick-join", post(lobby::quick_join))
        .route("/matchmaking/bot", post(lobby::bot_match))
        .route("/tables/:table_id", get(lobby::get_table))
        .route("/tables/:table_id/hands", get(lobby::get_table_hands))
        .route("/hands/recent", get(lobby::recent_hands))
        .route("/hands/:hand_id", get(lobby::get_hand_detail))
        .route("/me/hands", get(lobby::get_my_hands))
        .route("/me/ledger", get(lobby::get_my_ledger))
        .route("/me/recharge/orders", get(lobby::get_my_recharge_orders))
        // 当前登录用户只能查询自己的充值申请。
        .route("/support/me/recharges", get(support_tools::my_recharges))
        // 登录用户只能查询自己的账户可用积分。
        .route("/support/me/balance", get(support_tools::my_balance))
        // 仅查询当前登录玩家的已结束牌局摘要。
        .route("/support/me/games", get(support_tools::my_games))
        .route(
            "/support/conversations",
            get(support::list_user_conversations).post(support::create_user_conversation),
        )
        .route(
            "/support/conversations/:conversation_id",
            get(support::get_user_conversation),
        )
        .route(
            "/support/conversations/:conversation_id/messages",
            post(support::create_user_message),
        )
        .route(
            "/admin/support/conversations",
            get(support::list_admin_conversations),
        )
        .route(
            "/admin/support/ws-ticket",
            post(support::create_admin_ws_ticket),
        )
        .route(
            "/admin/support/conversations/:conversation_id",
            get(support::get_admin_conversation).delete(support::delete_admin_conversation),
        )
        .route(
            "/admin/support/conversations/:conversation_id/messages",
            post(support::create_admin_message),
        )
        .route(
            "/admin/support/conversations/:conversation_id/status",
            post(support::update_admin_status),
        );

    #[cfg(feature = "odin-exchange")]
    let router = router
        .route("/auth/odin", post(auth::odin_login))
        .route("/exchange/settings", get(exchange::public_settings))
        .route("/exchange/quote", post(exchange::quote))
        .route(
            "/exchange/orders",
            post(exchange::create_order).get(exchange::list_orders),
        )
        .route("/exchange/orders/:order_id", get(exchange::get_order))
        .route("/admin/exchange/orders", get(admin::list_exchange_orders))
        .route(
            "/admin/exchange/settings",
            get(admin::exchange_settings).put(admin::update_exchange_settings),
        );

    router
}

async fn health(State(state): State<AppState>) -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({
        "status": "healthy",
        "database_configured": state.db.is_some()
    }))
}

async fn live() -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({"status": "alive"}))
}

async fn ready(State(state): State<AppState>) -> impl IntoResponse {
    let database_ok = match state.db.as_ref() {
        Some(pool) => sqlx::query("SELECT 1").execute(pool).await.is_ok(),
        None => false,
    };
    let status = if database_ok {
        axum::http::StatusCode::OK
    } else {
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    };
    (
        status,
        axum::Json(serde_json::json!({
            "status": if database_ok { "ready" } else { "not_ready" },
            "database": database_ok
        })),
    )
}

async fn metrics(State(state): State<AppState>) -> impl IntoResponse {
    let tables = state.tables.read().await.len();
    let websocket_connections = state
        .connections
        .read()
        .await
        .values()
        .map(std::collections::HashMap::len)
        .sum::<usize>();
    let mut response = state
        .metrics
        .prometheus(tables, websocket_connections)
        .into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("text/plain; version=0.0.4"),
    );
    response
}

async fn meta() -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({
        "app_name": "风月德州后端",
        "environment": "rust"
    }))
}
