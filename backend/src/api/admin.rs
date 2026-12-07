//! Minimal admin APIs for account and ledger operations.

use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use sqlx::Row;
use std::collections::HashSet;

use crate::{
    api::auth::User, db, ledger::LedgerEntry, money::format_chips, request_context, state::AppState,
};

#[derive(Debug, Default, Deserialize)]
pub struct PageQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct AdminAdjustRequest {
    pub amount: i64,
    pub note: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ExchangeOrderQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub status: Option<String>,
    pub user: Option<String>,
    pub date: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AdminExchangeStatusRequest {
    pub status: String,
    pub tx_id: Option<String>,
    pub failure_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CouponRedeemPointsRequest {
    pub redeem_points: Option<i64>,
}

#[cfg(feature = "odin-exchange")]
#[derive(Debug, Deserialize)]
pub struct ExchangeSettingsRequest {
    pub points_per_token: i64,
    pub daily_points_limit: i64,
    pub external_site_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RakeSettingsRequest {
    pub tier: Option<String>,
    pub enabled: bool,
    pub rate_bps: i64,
    pub min_amount: i64,
    pub max_amount: i64,
}

#[derive(Debug, Default, Deserialize)]
pub struct RakeSettingsQuery {
    pub tier: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct RakeStatsQuery {
    pub table_id: Option<String>,
    pub hand_id: Option<String>,
    pub date: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct AuditQuery {
    pub action: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct CleanupDataRequest {
    pub date: String,
}

pub async fn cleanup_data(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<CleanupDataRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let date = chrono::NaiveDate::parse_from_str(payload.date.trim(), "%Y-%m-%d")
        .map_err(|_| bad_request("请选择正确的清理日期"))?;
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("cleanup requires PostgreSQL"));
    };
    let result = db::admin_cleanup_data_by_date(pool, date)
        .await
        .map_err(|error| {
            tracing::error!(?error, date = %date, "failed to cleanup admin data");
            internal_error("清理数据失败")
        })?;
    let memory_hands = state
        .hand_history
        .write()
        .await
        .remove_by_date(payload.date.trim());
    let admin_subject = admin_subject(&headers);
    let after_value = serde_json::json!({
        "date": payload.date.trim(),
        "memory_hands": memory_hands,
        "game_ledger_entries": result.game_ledger_entries,
        "rake_entries": result.rake_entries,
        "hand_settlements": result.hand_settlements,
        "exchange_ledger_entries": result.exchange_ledger_entries,
        "exchange_orders": result.exchange_orders,
    });
    db::record_admin_audit(
        pool,
        &admin_subject,
        "cleanup_data",
        payload.date.trim(),
        None,
        Some(&after_value),
        true,
        None,
        request_context::from_headers(&headers),
    )
    .await
    .map_err(|_| internal_error("清理成功，但记录操作日志失败"))?;
    Ok(Json(serde_json::json!({
        "date": payload.date.trim(),
        "deleted": after_value
    })))
}

pub async fn audit_logs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<AuditQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("audit logs require PostgreSQL"));
    };
    let logs = db::list_admin_audit_logs(
        pool,
        params
            .action
            .as_deref()
            .filter(|value| !value.trim().is_empty()),
        clamp_limit(params.limit.unwrap_or(50)),
    )
    .await
    .map_err(|_| internal_error("failed to load admin audit logs"))?;
    Ok(Json(serde_json::json!({ "logs": logs })))
}

pub async fn rake_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<RakeStatsQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("rake stats require PostgreSQL"));
    };
    let (total, today, hands, entries) = db::rake_stats(
        pool,
        params.table_id.as_deref().filter(|v| !v.trim().is_empty()),
        params.hand_id.as_deref().filter(|v| !v.trim().is_empty()),
        params.date.as_deref().filter(|v| !v.trim().is_empty()),
    )
    .await
    .map_err(|_| internal_error("failed to load rake stats"))?;
    Ok(Json(serde_json::json!({
        "total_rake": total, "today_rake": today, "hand_count": hands, "entries": entries
    })))
}

pub async fn rake_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<RakeSettingsQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("rake settings require PostgreSQL"));
    };
    let tier = params.tier.as_deref().unwrap_or("beginner");
    let (enabled, rate_bps, min_amount, max_amount) = db::get_rake_settings_for_tier(pool, tier)
        .await
        .map_err(|_| internal_error("failed to load rake settings"))?;
    Ok(Json(serde_json::json!({
        "enabled": enabled, "rate_bps": rate_bps,
        "min_amount": min_amount, "max_amount": max_amount,
        "tier": tier,
    })))
}

pub async fn update_rake_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<RakeSettingsRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let tier = payload.tier.as_deref().unwrap_or("beginner");
    if !(0..=10_000).contains(&payload.rate_bps)
        || payload.min_amount < 0
        || payload.max_amount < 0
        || payload.min_amount > payload.max_amount
    {
        return Err(bad_request("抽水配置必须满足：当前比例为 0% 到 100%，最小积分和最大积分不小于 0，且最小积分不能大于最大积分"));
    }
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("rake settings require PostgreSQL"));
    };
    let before = db::get_rake_settings_for_tier(pool, tier)
        .await
        .map_err(|_| internal_error("failed to load current rake settings"))?;
    db::update_rake_settings_for_tier(
        pool,
        tier,
        payload.enabled,
        payload.rate_bps,
        payload.min_amount,
        payload.max_amount,
    )
    .await
    .map_err(|_| internal_error("failed to update rake settings"))?;
    let admin_subject = admin_subject(&headers);
    let before_value = serde_json::json!({
        "enabled": before.0,
        "rate_bps": before.1,
        "min_amount": before.2,
        "max_amount": before.3,
    });
    let after_value = serde_json::json!({
        "enabled": payload.enabled,
        "rate_bps": payload.rate_bps,
        "min_amount": payload.min_amount,
        "max_amount": payload.max_amount,
    });
    db::record_admin_audit(
        pool,
        &admin_subject,
        "update_rake_settings",
        &format!("rake_settings_{tier}"),
        Some(&before_value),
        Some(&after_value),
        true,
        None,
        request_context::from_headers(&headers),
    )
    .await
    .map_err(|_| internal_error("failed to record admin audit log"))?;
    Ok(Json(serde_json::json!({
        "enabled": payload.enabled, "rate_bps": payload.rate_bps,
        "min_amount": payload.min_amount, "max_amount": payload.max_amount,
        "tier": tier,
    })))
}

#[cfg(feature = "odin-exchange")]
pub async fn exchange_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("exchange settings require PostgreSQL"));
    };
    let (points_per_token, daily_points_limit) = db::get_exchange_settings(pool)
        .await
        .map_err(|_| internal_error("failed to load exchange settings"))?;
    let external_site_url = db::get_external_site_url(pool)
        .await
        .map_err(|_| internal_error("failed to load external site setting"))?;
    Ok(Json(serde_json::json!({
        "points_per_token": points_per_token,
        "daily_points_limit": daily_points_limit,
        "external_site_url": external_site_url,
        "token_ticker": "ODIN",
    })))
}

#[cfg(feature = "odin-exchange")]
pub async fn update_exchange_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<ExchangeSettingsRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    if payload.points_per_token <= 0 || payload.daily_points_limit <= 0 {
        return Err(bad_request("兑换比例和每日限额必须大于 0"));
    }
    let external_site_url = payload
        .external_site_url
        .unwrap_or_default()
        .trim()
        .to_string();
    if !external_site_url.is_empty()
        && !(external_site_url.starts_with("https://") || external_site_url.starts_with("http://"))
    {
        return Err(bad_request("外部网站地址必须以 http:// 或 https:// 开头"));
    }
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("exchange settings require PostgreSQL"));
    };
    db::update_exchange_settings(pool, payload.points_per_token, payload.daily_points_limit)
        .await
        .map_err(|_| internal_error("failed to update exchange settings"))?;
    db::update_external_site_url(pool, &external_site_url)
        .await
        .map_err(|_| internal_error("failed to update external site setting"))?;
    Ok(Json(serde_json::json!({
        "points_per_token": payload.points_per_token,
        "daily_points_limit": payload.daily_points_limit,
        "external_site_url": external_site_url,
        "token_ticker": "ODIN",
    })))
}

pub async fn stats(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let total = if let Some(pool) = state.db.as_ref() {
        db::count_users(pool)
            .await
            .map_err(|_| internal_error("failed to count admin users"))?
    } else {
        state.users_by_id.read().await.len()
    };
    let playing_users = count_connected_table_users(&state).await;

    Ok(Json(serde_json::json!({
        "total": total,
        "playing_users": playing_users,
    })))
}

pub async fn list_users(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<PageQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let limit = clamp_limit(params.limit.unwrap_or(30));
    let offset = params.offset.unwrap_or(0);

    let (users, total) = if let Some(pool) = state.db.as_ref() {
        let users = db::list_admin_users(pool, limit, offset)
            .await
            .map_err(|_| internal_error("failed to load admin users"))?;
        let total = db::count_users(pool)
            .await
            .map_err(|_| internal_error("failed to count admin users"))?;
        (users, total)
    } else {
        let users = state.users_by_id.read().await;
        let total = users.len();
        let mut items = users.values().cloned().collect::<Vec<_>>();
        items.sort_by(|left, right| left.username.cmp(&right.username));
        (items.into_iter().skip(offset).take(limit).map(|user| public_user(&user)).collect(), total)
    };
    let next_offset = offset + users.len();
    let playing_users = count_connected_table_users(&state).await;

    Ok(Json(serde_json::json!({
        "users": users,
        "total": total,
        "playing_users": playing_users,
        "limit": limit,
        "offset": offset,
        "next_offset": if next_offset < total { Some(next_offset) } else { None::<usize> },
        "has_more": next_offset < total,
    })))
}

async fn count_connected_table_users(state: &AppState) -> usize {
    let tables = state.tables.read().await;
    tables
        .values()
        .flat_map(|engine| engine.players.iter())
        .filter(|player| player.connected)
        .map(|player| player.player_id.clone())
        .collect::<HashSet<_>>()
        .len()
}

pub async fn user_ledger(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    Query(params): Query<PageQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let limit = clamp_limit(params.limit.unwrap_or(30));
    let offset = params.offset.unwrap_or(0);

    let (entries, total, (credit_total, debit_total)) = if let Some(pool) = state.db.as_ref() {
        let entries = db::list_ledger_by_user(pool, &user_id, limit, offset)
            .await
            .map_err(|_| internal_error("failed to load admin user ledger"))?;
        let total = db::count_ledger_by_user(pool, &user_id)
            .await
            .map_err(|_| internal_error("failed to count admin user ledger"))?;
        let totals = sqlx::query("SELECT COALESCE(SUM(amount) FILTER (WHERE kind='exchange_credit' AND amount > 0),0)::BIGINT AS credit_total, COALESCE(SUM(ABS(amount)) FILTER (WHERE kind='exchange_debit'),0)::BIGINT AS debit_total FROM ledger_entries WHERE user_id=$1")
            .bind(&user_id).fetch_one(pool).await.map_err(|_| internal_error("failed to summarize admin user ledger"))?;
        (entries, total, (totals.get::<i64, _>("credit_total"), totals.get::<i64, _>("debit_total")))
    } else {
        let ledger = state.ledger.read().await;
        (
            ledger.list_by_user(&user_id, limit, offset),
            ledger.count_by_user(&user_id),
            (0, 0),
        )
    };
    let next_offset = offset + entries.len();

    Ok(Json(serde_json::json!({
        "entries": entries.iter().map(ledger_entry_value).collect::<Vec<_>>(),
        "total": total,
        "limit": limit,
        "offset": offset,
        "next_offset": if next_offset < total { Some(next_offset) } else { None::<usize> },
        "has_more": next_offset < total,
        "credit_total": credit_total,
        "debit_total": debit_total,
    })))
}

pub async fn user_invites(
    State(state): State<AppState>, headers: HeaderMap, Path(user_id): Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else { return Err(internal_error("database required")); };
    let user = sqlx::query("SELECT invite_code, inviter_user_id FROM users WHERE user_id=$1")
        .bind(&user_id).fetch_optional(pool).await.map_err(|_| internal_error("failed to load user invite data"))?
        .ok_or_else(|| bad_request("user not found"))?;
    let inviter = if let Some(inviter_id) = user.get::<Option<String>, _>("inviter_user_id") {
        sqlx::query_scalar::<_, String>("SELECT nickname FROM users WHERE user_id=$1").bind(inviter_id).fetch_optional(pool).await.ok().flatten()
    } else { None };
    let rate_bps = crate::api::operations::setting(pool, "ops_invite_rate_bps", 200).await;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE inviter_user_id=$1").bind(&user_id).fetch_one(pool).await.map_err(|_| internal_error("failed to count invites"))?;
    let totals = sqlx::query("SELECT COALESCE(SUM(amount) FILTER (WHERE status='completed'),0)::BIGINT AS completed, COALESCE(SUM(amount) FILTER (WHERE status='pending'),0)::BIGINT AS pending FROM operation_rewards WHERE user_id=$1 AND reward_type='invite_rebate'").bind(&user_id).fetch_one(pool).await.map_err(|_| internal_error("failed to summarize invites"))?;
    let rows = sqlx::query("SELECT u.username,u.nickname,u.created_at,COALESCE(SUM(r.amount) FILTER (WHERE r.status='completed'),0)::BIGINT AS rebate,COALESCE(SUM(r.amount) FILTER (WHERE r.status='pending'),0)::BIGINT AS pending_rebate FROM users u LEFT JOIN operation_rewards r ON r.source_user_id=u.user_id AND r.user_id=$1 AND r.reward_type='invite_rebate' WHERE u.inviter_user_id=$1 GROUP BY u.user_id,u.username,u.nickname,u.created_at ORDER BY u.created_at DESC LIMIT 100").bind(&user_id).fetch_all(pool).await.map_err(|_| internal_error("failed to load invites"))?;
    Ok(Json(serde_json::json!({"inviter_name": inviter, "invite_code": user.get::<Option<String>, _>("invite_code"), "rate_bps": rate_bps, "count": count, "total_rebate": totals.get::<i64,_>("completed"), "pending_rebate": totals.get::<i64,_>("pending"), "invites": rows.iter().map(|r| serde_json::json!({"username":r.get::<String,_>("username"),"nickname":r.get::<String,_>("nickname"),"created_at":r.get::<chrono::DateTime<chrono::Utc>,_>("created_at"),"rebate":r.get::<i64,_>("rebate"),"pending_rebate":r.get::<i64,_>("pending_rebate")})).collect::<Vec<_>>()})))
}

pub async fn adjust_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    Json(payload): Json<AdminAdjustRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    if payload.amount == 0 {
        return Err(bad_request("adjust amount cannot be 0"));
    }

    let note = payload.note.clone();
    let (user, ledger_entry) = if let Some(pool) = state.db.as_ref() {
        let result = db::adjust_user_chips_with_ledger(pool, &user_id, payload.amount, note)
            .await
            .map_err(|_| internal_error("failed to adjust user chips"))?
            .ok_or_else(|| bad_request("user not found or insufficient chips"))?;
        let before_chips = user_chips_after_adjustment(result.0.chips, payload.amount);
        let before_value = serde_json::json!({
            "user_id": user_id,
            "chips": before_chips,
        });
        let after_value = serde_json::json!({
            "user_id": user_id,
            "chips": result.0.chips,
            "amount": payload.amount,
            "note": result.1.note.clone(),
        });
        db::record_admin_audit(
            pool,
            &admin_subject(&headers),
            "adjust_user_chips",
            &user_id,
            Some(&before_value),
            Some(&after_value),
            true,
            None,
            request_context::from_headers(&headers),
        )
        .await
        .map_err(|_| internal_error("adjusted balance, but failed to record admin audit log"))?;
        result
    } else {
        adjust_user_in_memory(&state, &user_id, payload.amount, note)
            .await
            .ok_or_else(|| bad_request("user not found or insufficient chips"))?
    };
    sync_user_cache(&state, &user).await;
    tracing::info!(
        event = "admin_balance_adjusted",
        user_id = %user_id,
        amount = payload.amount,
        balance_after = user.chips,
        request_id = ?request_context::from_headers(&headers),
        "admin balance adjustment completed"
    );

    Ok(Json(serde_json::json!({
        "user": public_user(&user),
        "ledger_entry": ledger_entry_value(&ledger_entry),
    })))
}

fn user_chips_after_adjustment(after_chips: i64, amount: i64) -> i64 {
    after_chips - amount
}

#[cfg(feature = "odin-exchange")]
pub async fn list_exchange_orders(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<ExchangeOrderQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("exchange admin requires PostgreSQL"));
    };
    let limit = clamp_limit(params.limit.unwrap_or(30));
    let offset = params.offset.unwrap_or(0);
    let status = params
        .status
        .as_deref()
        .filter(|value| !value.trim().is_empty());
    let orders = db::admin_list_exchange_orders(pool, limit, offset, status)
        .await
        .map_err(|_| internal_error("failed to load exchange orders"))?;
    let total = db::admin_count_exchange_orders(pool, status)
        .await
        .map_err(|_| internal_error("failed to count exchange orders"))?;
    let next_offset = offset + orders.len();
    Ok(Json(serde_json::json!({
        "orders": orders.into_iter().map(exchange_order_value).collect::<Vec<_>>(),
        "total": total,
        "limit": limit,
        "offset": offset,
        "next_offset": if next_offset < total { Some(next_offset) } else { None::<usize> },
        "has_more": next_offset < total,
    })))
}

pub async fn list_recharge_orders(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<ExchangeOrderQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("recharge admin requires PostgreSQL"));
    };
    let limit = clamp_limit(params.limit.unwrap_or(30));
    let offset = params.offset.unwrap_or(0);
    let status = params
        .status
        .as_deref()
        .filter(|value| !value.trim().is_empty());
    let user = params
        .user
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let date = params
        .date
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let orders = db::admin_list_recharge_orders(pool, limit, offset, status, user, date)
        .await
        .map_err(|_| internal_error("failed to load recharge orders"))?;
    let total = db::admin_count_recharge_orders(pool, status, user, date)
        .await
        .map_err(|_| internal_error("failed to count recharge orders"))?;
    let next_offset = offset + orders.len();
    Ok(Json(serde_json::json!({
        "orders": orders.into_iter().map(exchange_order_value).collect::<Vec<_>>(),
        "total": total,
        "limit": limit,
        "offset": offset,
        "next_offset": if next_offset < total { Some(next_offset) } else { None::<usize> },
        "has_more": next_offset < total,
    })))
}

pub async fn list_coupon_orders(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<PageQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("优惠码管理需要启用 PostgreSQL"));
    };
    let limit = clamp_limit(params.limit.unwrap_or(30));
    let offset = params.offset.unwrap_or(0);
    let orders = db::admin_list_coupon_orders(pool, limit, offset)
        .await
        .map_err(|_| internal_error("failed to load coupon orders"))?;
    let total = db::admin_count_coupon_orders(pool)
        .await
        .map_err(|_| internal_error("failed to count coupon orders"))?;
    let next_offset = offset + orders.len();
    Ok(Json(serde_json::json!({
        "orders": orders.into_iter().map(exchange_order_value).collect::<Vec<_>>(),
        "total": total,
        "limit": limit,
        "offset": offset,
        "next_offset": if next_offset < total { Some(next_offset) } else { None::<usize> },
        "has_more": next_offset < total,
    })))
}

pub async fn update_coupon_redeem_points(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(order_id): Path<String>,
    Json(payload): Json<CouponRedeemPointsRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    if payload.redeem_points.is_some_and(|value| value < 0) {
        return Err(bad_request("核销积分不能小于 0"));
    }
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("优惠码管理需要启用 PostgreSQL"));
    };
    let row = db::admin_update_coupon_redeem_points(pool, &order_id, payload.redeem_points)
        .await
        .map_err(|_| internal_error("failed to update coupon redeem points"))?
        .ok_or_else(|| bad_request("优惠码订单不存在"))?;
    Ok(Json(serde_json::json!({
        "order": exchange_order_value(row)
    })))
}

pub async fn update_exchange_order_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(order_id): Path<String>,
    Json(payload): Json<AdminExchangeStatusRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else {
        return Err(bad_request("exchange admin requires PostgreSQL"));
    };
    let next_status = payload.status.trim();
    if !matches!(
        next_status,
        "processing" | "completed" | "failed" | "cancelled"
    ) {
        return Err(bad_request("invalid exchange status"));
    }
    if next_status == "completed" {
        let direction = sqlx::query_scalar::<_, String>(
            "SELECT direction FROM exchange_orders WHERE order_id = $1",
        )
        .bind(&order_id)
        .fetch_optional(pool)
        .await
        .map_err(|_| internal_error("failed to load order type"))?;
        if !matches!(direction.as_deref(), Some("recharge" | "withdraw"))
            && payload.tx_id.as_deref().unwrap_or("").trim().is_empty()
        {
            return Err(bad_request("completed order requires tx_id"));
        }
    }
    let result = db::admin_update_exchange_order_status(
        pool,
        &order_id,
        next_status,
        payload
            .tx_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty()),
        payload
            .failure_reason
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty()),
    )
    .await
    .map_err(|error| {
        tracing::error!(?error, "failed to update exchange order status");
        internal_error("failed to update exchange order")
    })?
    .ok_or_else(|| bad_request("order not found or already finished"))?;

    if let Some((user, _ledger)) = &result.refund {
        sync_user_cache(&state, user).await;
    }
    if next_status == "completed" && result.order.get::<String, _>("direction") == "recharge" {
        if let Err(error) = crate::api::operations::process_recharge_rebate(
            pool,
            &order_id,
            &result.order.get::<String, _>("user_id"),
            result.order.get::<i64, _>("points_amount"),
        ).await {
            tracing::error!(?error, order_id = %order_id, "failed to process invite rebate");
        }
    }
    tracing::info!(
        event = "exchange_order_status_updated",
        order_id = %order_id,
        status = %next_status,
        refunded = result.refund.is_some(),
        request_id = ?request_context::from_headers(&headers),
        "exchange order status updated"
    );
    Ok(Json(serde_json::json!({
        "order": exchange_order_value(result.order),
        "refunded": result.refund.is_some(),
    })))
}

async fn adjust_user_in_memory(
    state: &AppState,
    user_id: &str,
    amount: i64,
    note: Option<String>,
) -> Option<(User, LedgerEntry)> {
    let user = {
        let mut users = state.users_by_id.write().await;
        let user = users.get_mut(user_id)?;
        if user.chips + amount < 0 {
            return None;
        }
        user.chips += amount;
        user.clone()
    };
    let entry = state.ledger.write().await.record(
        user_id.to_string(),
        "admin_adjust",
        amount,
        user.chips,
        None,
        None,
        note,
    );
    Some((user, entry))
}

pub fn require_admin(
    headers: &HeaderMap,
) -> Result<(), (axum::http::StatusCode, Json<serde_json::Value>)> {
    let expected = std::env::var("ADMIN_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| unauthorized("admin token is not configured"))?;
    let provided = headers
        .get("x-admin-token")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .or_else(|| {
            headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.strip_prefix("Bearer "))
                .map(str::trim)
        })
        .ok_or_else(|| unauthorized("missing admin token"))?;
    if provided != expected {
        return Err(unauthorized("invalid admin token"));
    }
    Ok(())
}

fn admin_subject(headers: &HeaderMap) -> String {
    headers
        .get("x-admin-token")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .or_else(|| {
            headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.strip_prefix("Bearer "))
                .map(str::trim)
        })
        .map(|value| {
            if value.len() > 12 {
                format!("{}***", &value[..8])
            } else {
                value.to_string()
            }
        })
        .unwrap_or_else(|| "unknown".to_string())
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
        "chips_display": format_chips(user.chips)
    })
}

fn ledger_entry_value(entry: &LedgerEntry) -> serde_json::Value {
    serde_json::json!({
        "ledger_id": entry.ledger_id,
        "user_id": entry.user_id,
        "kind": entry.kind,
        "amount": entry.amount,
        "amount_display": format_chips(entry.amount),
        "balance_after": entry.balance_after,
        "balance_after_display": format_chips(entry.balance_after),
        "table_id": entry.table_id,
        "hand_id": entry.hand_id,
        "note": entry.note,
        "created_at": entry.created_at,
    })
}

fn exchange_order_value(row: sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "order_id": row.get::<String, _>("order_id"),
        "user_id": row.get::<String, _>("user_id"),
        "username": row.get::<Option<String>, _>("username"),
        "nickname": row.get::<Option<String>, _>("nickname"),
        "wallet_address": row.get::<String, _>("wallet_address"),
        "direction": row.get::<String, _>("direction"),
        "points_amount": row.get::<i64, _>("points_amount"),
        "points_amount_display": format_chips(row.get::<i64, _>("points_amount")),
        "token_amount": row.get::<String, _>("token_amount"),
        "token_ticker": "ODIN",
        "points_per_token": row.get::<i64, _>("points_per_token"),
        "status": row.get::<String, _>("status"),
        "tx_id": row.get::<Option<String>, _>("tx_id"),
        "failure_reason": row.get::<Option<String>, _>("failure_reason"),
        "payment_note": row.get::<Option<String>, _>("payment_note"),
        "coupon_code": row.get::<Option<String>, _>("coupon_code"),
        "coupon_redeem_points": row.try_get::<Option<i64>, _>("coupon_redeem_points").ok().flatten(),
        "payment_images": serde_json::from_str::<Vec<String>>(
            &row.get::<String, _>("payment_images"),
        ).unwrap_or_default(),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at"),
        "updated_at": row.get::<chrono::DateTime<chrono::Utc>, _>("updated_at"),
    })
}

fn clamp_limit(limit: usize) -> usize {
    limit.clamp(1, 100)
}

fn bad_request(message: &str) -> (axum::http::StatusCode, Json<serde_json::Value>) {
    (
        axum::http::StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "detail": message })),
    )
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
