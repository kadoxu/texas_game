//! User wallet APIs backed by the account ledger.

use axum::{extract::State, http::HeaderMap, Json};
use std::collections::HashMap;

use crate::{
    api::auth::{self, User},
    db,
    money::format_chips,
    state::AppState,
};

pub async fn summary(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let (user, sums) = if let Some(pool) = state.db.as_ref() {
        let user = db::get_user_by_id(pool, &user_id)
            .await
            .map_err(|_| internal_error("failed to load wallet user"))?
            .ok_or_else(|| unauthorized("invalid token"))?;
        let sums = db::sum_ledger_by_user_kind(pool, &user_id)
            .await
            .map_err(|_| internal_error("failed to load wallet summary"))?;
        (user, sums)
    } else {
        let user = state
            .users_by_id
            .read()
            .await
            .get(&user_id)
            .cloned()
            .ok_or_else(|| unauthorized("invalid token"))?;
        let sums = state.ledger.read().await.sum_by_user_kind(&user_id);
        (user, sums)
    };

    sync_user_cache(&state, &user).await;
    Ok(Json(serde_json::json!({
        "user": public_user(&user),
        "summary": wallet_summary_value(&sums),
    })))
}

async fn sync_user_cache(state: &AppState, user: &User) {
    state
        .users_by_id
        .write()
        .await
        .insert(user.user_id.clone(), user.clone());
    state
        .users_by_username
        .write()
        .await
        .insert(user.username.clone(), user.clone());
}

fn public_user(user: &User) -> serde_json::Value {
    serde_json::json!({
        "user_id": user.user_id,
        "username": user.username,
        "nickname": user.nickname,
        "avatar_url": user.avatar_url,
        "chips": user.chips,
        "chips_display": format_chips(user.chips),
        "wallet_address": user.wallet_address,
        "wallet_provider": user.wallet_provider
    })
}

fn wallet_summary_value(sums: &HashMap<String, i64>) -> serde_json::Value {
    let initial_grant = ledger_sum(sums, "initial_grant");
    let daily_checkin = ledger_sum(sums, "daily_checkin");
    let table_buy_in = ledger_sum(sums, "table_buy_in");
    let table_rebuy = ledger_sum(sums, "table_rebuy");
    let table_cash_out = ledger_sum(sums, "table_cash_out");
    let table_spend = table_buy_in + table_rebuy;
    let table_net = table_cash_out + table_spend;

    serde_json::json!({
        "initial_grant": initial_grant,
        "initial_grant_display": format_chips(initial_grant),
        "daily_checkin": daily_checkin,
        "daily_checkin_display": format_chips(daily_checkin),
        "table_buy_in": table_buy_in,
        "table_buy_in_display": format_chips(table_buy_in),
        "table_rebuy": table_rebuy,
        "table_rebuy_display": format_chips(table_rebuy),
        "table_cash_out": table_cash_out,
        "table_cash_out_display": format_chips(table_cash_out),
        "table_spend": table_spend,
        "table_spend_display": format_chips(table_spend),
        "table_net": table_net,
        "table_net_display": format_chips(table_net),
    })
}

fn ledger_sum(sums: &HashMap<String, i64>, kind: &str) -> i64 {
    sums.get(kind).copied().unwrap_or(0)
}

fn unauthorized(message: &str) -> (axum::http::StatusCode, Json<serde_json::Value>) {
    (
        axum::http::StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "detail": message })),
    )
}

fn internal_error(message: &str) -> (axum::http::StatusCode, Json<serde_json::Value>) {
    (
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::json!({ "detail": message })),
    )
}
