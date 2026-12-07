//! 游戏积分兑换 Odin 代币的接口。
//!
//! 第一阶段只负责报价、扣除积分和创建待审核订单，不直接执行链上转账。
//! 这样可以先把余额一致性、重复提交和审计链路做稳，再接入真实托管钱包。

#[cfg(feature = "odin-exchange")]
use axum::extract::Path;
use axum::{
    body::Body,
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderMap, HeaderValue, Response, StatusCode},
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use sqlx::Row;
use std::{fs, path::PathBuf};
use uuid::Uuid;

use crate::{api::auth, db, request_context, state::AppState};

const TOKEN_TICKER: &str = "ODIN";

#[cfg(feature = "odin-exchange")]
const DEFAULT_POINTS_PER_TOKEN: i64 = 100_000;
#[cfg(feature = "odin-exchange")]
const DEFAULT_DAILY_LIMIT: i64 = 1_000_000;

#[cfg(feature = "odin-exchange")]
#[derive(Debug, Deserialize)]
pub struct QuoteRequest {
    pub direction: Option<String>,
    pub points_amount: i64,
}

#[cfg(feature = "odin-exchange")]
#[derive(Debug, Deserialize)]
pub struct CreateOrderRequest {
    pub direction: Option<String>,
    pub points_amount: i64,
    pub token_amount: Option<String>,
    pub tx_id: Option<String>,
    pub payment_note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateRechargeRequest {
    pub points_amount: i64,
    pub payment_note: String,
    pub coupon_code: Option<String>,
    #[serde(default)]
    pub payment_images: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateWithdrawRequest {
    pub points_amount: i64,
    pub payment_channel: String,
    pub payment_note: String,
    #[serde(default)]
    pub payment_images: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct PaymentImageQuery {
    pub download: Option<bool>,
}

/// 从对应的充值码目录随机返回一张图片。
pub async fn payment_image(
    AxumPath(channel): AxumPath<String>,
    Query(query): Query<PaymentImageQuery>,
) -> Result<Response<Body>, (StatusCode, Json<serde_json::Value>)> {
    let folder = match channel.as_str() {
        "wechat" | "alipay" | "usdt" => channel,
        _ => return Err(not_found("支付方式不存在")),
    };
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("recharge_images")
        .join(folder);
    let mut images = fs::read_dir(&directory)
        .map_err(|_| not_found("该支付方式暂未配置收款图片"))?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
        })
        .filter(|entry| {
            entry
                .path()
                .extension()
                .and_then(|value| value.to_str())
                .map(|value| {
                    matches!(
                        value.to_ascii_lowercase().as_str(),
                        "png" | "jpg" | "jpeg" | "webp" | "gif"
                    )
                })
                .unwrap_or(false)
        })
        .collect::<Vec<_>>();
    if images.is_empty() {
        return Err(not_found("该支付方式暂未配置收款图片"));
    }
    let index = (Uuid::new_v4().as_u128() as usize) % images.len();
    let path = images.swap_remove(index).path();
    let bytes = fs::read(&path).map_err(|_| internal_error("读取收款图片失败"))?;
    let content_type = match path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "application/octet-stream",
    };
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("payment-image");
    let disposition = if query.download.unwrap_or(false) {
        format!("attachment; filename=\"{file_name}\"")
    } else {
        format!("inline; filename=\"{file_name}\"")
    };
    let mut response = Response::new(Body::from(bytes));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).map_err(|_| internal_error("收款图片文件名无效"))?,
    );
    Ok(response)
}

pub async fn create_recharge_order(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateRechargeRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    if request.points_amount <= 0 {
        return Err(bad_request("充值积分必须大于 0"));
    }
    if request.payment_images.len() > 3 {
        return Err(bad_request("付款凭证最多上传 3 张图片"));
    }
    if request
        .payment_images
        .iter()
        .any(|image| !valid_payment_image(image))
    {
        return Err(bad_request("付款凭证图片格式或大小不正确"));
    }
    let payment_note = request.payment_note.trim();
    if payment_note.is_empty() && request.payment_images.is_empty() {
        return Err(bad_request("请填写付款说明或上传付款凭证"));
    }
    if payment_note.len() > 1000 {
        return Err(bad_request("付款说明不能超过 1000 个字符"));
    }
    let coupon_code = request
        .coupon_code
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.chars().take(100).collect::<String>());
    let Some(pool) = state.db.as_ref() else {
        return Err(service_unavailable("充值审核需要启用 PostgreSQL"));
    };
    let idempotency_key = idempotency_key(&headers)?;
    let row = db::create_recharge_order(
        pool,
        &Uuid::new_v4().to_string(),
        &user_id,
        payment_note,
        coupon_code.as_deref(),
        request.points_amount,
        &serde_json::to_string(&request.payment_images)
            .map_err(|_| internal_error("付款凭证保存失败"))?,
        idempotency_key,
    )
    .await
    .map_err(|_| internal_error("创建充值申请失败"))?
    .ok_or_else(|| conflict("创建充值申请失败"))?;
    tracing::info!(
        event = "recharge_order_created",
        user_id = %user_id,
        points_amount = request.points_amount,
        request_id = ?request_context::from_headers(&headers),
        "recharge order created"
    );
    Ok(Json(serde_json::json!({
        "order": exchange_row_value(row)
    })))
}

pub async fn create_withdraw_order(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateWithdrawRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    if request.points_amount <= 0 {
        return Err(bad_request("下分积分必须大于 0"));
    }
    let payment_channel = request.payment_channel.trim();
    if !matches!(payment_channel, "wechat" | "alipay" | "usdt") {
        return Err(bad_request("请选择正确的下分方式"));
    }
    if request.payment_images.len() > 3 {
        return Err(bad_request("下分凭证最多上传 3 张图片"));
    }
    if request
        .payment_images
        .iter()
        .any(|image| !valid_payment_image(image))
    {
        return Err(bad_request("下分凭证图片格式或大小不正确"));
    }
    let payment_note = request.payment_note.trim();
    if payment_note.is_empty() && request.payment_images.is_empty() {
        return Err(bad_request("请填写下分说明或上传凭证"));
    }
    if payment_note.len() > 1000 {
        return Err(bad_request("下分说明不能超过 1000 个字符"));
    }
    let Some(pool) = state.db.as_ref() else {
        return Err(service_unavailable("下分审核需要启用 PostgreSQL"));
    };
    let idempotency_key = idempotency_key(&headers)?;
    let order_id = Uuid::new_v4().to_string();
    let created = db::create_withdraw_order(
        pool,
        &order_id,
        &user_id,
        payment_channel,
        payment_note,
        request.points_amount,
        &serde_json::to_string(&request.payment_images)
            .map_err(|_| internal_error("下分凭证保存失败"))?,
        idempotency_key,
    )
    .await
    .map_err(|error| {
        tracing::error!(?error, "failed to create withdraw order");
        internal_error("创建下分申请失败")
    })?;
    let Some((row, user, ledger)) = created else {
        return Err(conflict("积分余额不足"));
    };
    sync_user_cache(&state, &user).await;
    tracing::info!(
        event = "withdraw_order_created",
        user_id = %user_id,
        order_id = %order_id,
        points_amount = request.points_amount,
        request_id = ?request_context::from_headers(&headers),
        "withdraw order created"
    );
    Ok(Json(serde_json::json!({
        "order": exchange_row_value(row),
        "user": public_user(&user),
        "ledger_entry": {
            "ledger_id": ledger.ledger_id,
            "amount": ledger.amount,
            "balance_after": ledger.balance_after,
            "kind": ledger.kind,
        }
    })))
}

fn idempotency_key(
    headers: &HeaderMap,
) -> Result<Option<&str>, (StatusCode, Json<serde_json::Value>)> {
    let Some(value) = headers.get("idempotency-key") else {
        return Ok(None);
    };
    let value = value
        .to_str()
        .map_err(|_| bad_request("Idempotency-Key 格式不正确"))?
        .trim();
    if value.is_empty() || value.len() > 128 {
        return Err(bad_request("Idempotency-Key 长度必须为 1 到 128 个字符"));
    }
    Ok(Some(value))
}

fn valid_payment_image(value: &str) -> bool {
    let Some((header, encoded)) = value.split_once(",") else {
        return false;
    };
    let valid_type = matches!(
        header,
        "data:image/png;base64"
            | "data:image/jpeg;base64"
            | "data:image/jpg;base64"
            | "data:image/webp;base64"
            | "data:image/gif;base64"
    );
    valid_type && !encoded.is_empty() && encoded.len() <= 7_000_000
}

#[cfg(feature = "odin-exchange")]
fn env_settings() -> (i64, i64) {
    let rate = std::env::var("EXCHANGE_POINTS_PER_TOKEN")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|value: &i64| *value > 0)
        .unwrap_or(DEFAULT_POINTS_PER_TOKEN);
    let daily_limit = std::env::var("EXCHANGE_DAILY_POINTS_LIMIT")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|value: &i64| *value > 0)
        .unwrap_or(DEFAULT_DAILY_LIMIT);
    (rate, daily_limit)
}

#[cfg(feature = "odin-exchange")]
async fn settings(state: &AppState) -> Result<(i64, i64), (StatusCode, Json<serde_json::Value>)> {
    if let Some(pool) = state.db.as_ref() {
        db::get_exchange_settings(pool)
            .await
            .map_err(|_| internal_error("读取兑换配置失败"))
    } else {
        Ok(env_settings())
    }
}

/// 返回前端展示所需的当前兑换配置，不包含用户余额和个人订单信息。
#[cfg(feature = "odin-exchange")]
pub async fn public_settings(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let (points_per_token, daily_points_limit) = settings(&state).await?;
    let external_site_url = if let Some(pool) = state.db.as_ref() {
        db::get_external_site_url(pool)
            .await
            .map_err(|_| internal_error("读取外部网站配置失败"))?
    } else {
        String::new()
    };
    Ok(Json(serde_json::json!({
        "points_per_token": points_per_token,
        "daily_points_limit": daily_points_limit,
        "external_site_url": external_site_url,
        "token_ticker": TOKEN_TICKER,
    })))
}

#[cfg(feature = "odin-exchange")]
pub async fn quote(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<QuoteRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let direction = normalized_direction(request.direction.as_deref());
    if request.points_amount <= 0 && direction == "points_to_odin" {
        return Err(bad_request("兑换积分必须大于 0"));
    }
    let user = load_user(&state, &user_id).await?;
    let (points_per_token, daily_limit) = settings(&state).await?;
    let used_today = match state.db.as_ref() {
        Some(pool) => db::exchange_points_today(pool, &user_id)
            .await
            .map_err(|_| internal_error("读取今日兑换额度失败"))?,
        None => 0,
    };
    let token_amount = if direction == "odin_to_points" {
        "请填写转入 ODIN 数量".to_string()
    } else {
        token_amount_text(request.points_amount, points_per_token)
    };
    Ok(Json(serde_json::json!({
        "direction": direction,
        "points_amount": request.points_amount,
        "token_amount": token_amount,
        "token_ticker": TOKEN_TICKER,
        "points_per_token": points_per_token,
        "daily_limit": daily_limit,
        "used_today": used_today,
        "remaining_today": (daily_limit - used_today).max(0),
        "chips": user.chips,
        "wallet_address": user.wallet_address,
    })))
}

#[cfg(feature = "odin-exchange")]
pub async fn create_order(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateOrderRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let direction = normalized_direction(request.direction.as_deref());
    if request.points_amount <= 0 && direction == "points_to_odin" {
        return Err(bad_request("兑换积分必须大于 0"));
    }
    let Some(pool) = state.db.as_ref() else {
        return Err(service_unavailable("兑换功能需要启用 PostgreSQL"));
    };
    let user = db::get_user_by_id(pool, &user_id)
        .await
        .map_err(|_| internal_error("读取用户资产失败"))?
        .ok_or_else(|| unauthorized("用户不存在"))?;
    let wallet_address = user
        .wallet_address
        .clone()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| bad_request("请先绑定 Odin 钱包"))?;
    let (points_per_token, daily_limit) = settings(&state).await?;
    if direction == "odin_to_points" {
        let token_amount = request.token_amount.as_deref().unwrap_or("").trim();
        let tx_id = request.tx_id.as_deref().unwrap_or("").trim();
        if token_amount.is_empty() || tx_id.is_empty() {
            return Err(bad_request("ODIN 入账需要填写数量和链上交易 ID"));
        }
        let points_amount = points_from_token_amount(token_amount, points_per_token)
            .ok_or_else(|| bad_request("ODIN 数量格式不正确或数量过小"))?;
        let row = db::create_token_deposit_order(
            pool,
            &Uuid::new_v4().to_string(),
            &user_id,
            &wallet_address,
            points_amount,
            token_amount,
            points_per_token,
            tx_id,
        )
        .await
        .map_err(|_| internal_error("创建 ODIN 入账订单失败"))?
        .ok_or_else(|| conflict("创建订单失败"))?;
        sync_user_cache(&state, &user).await;
        return Ok(Json(serde_json::json!({
            "order": exchange_row_value(row),
            "user": public_user(&user),
        })));
    }
    if request.points_amount > user.chips {
        return Err(conflict("积分余额不足"));
    }
    let used_today = db::exchange_points_today(pool, &user_id)
        .await
        .map_err(|_| internal_error("读取今日兑换额度失败"))?;
    if used_today.saturating_add(request.points_amount) > daily_limit {
        return Err(conflict("超过今日兑换额度"));
    }
    let order_id = Uuid::new_v4().to_string();
    let token_amount = token_amount_text(request.points_amount, points_per_token);
    let created = db::create_exchange_order(
        pool,
        &order_id,
        &user_id,
        &wallet_address,
        request.points_amount,
        &token_amount,
        points_per_token,
        daily_limit,
    )
    .await
    .map_err(|error| {
        tracing::error!(?error, "failed to create exchange order");
        if error.to_string().contains("exchange_daily") {
            conflict("兑换额度或余额校验失败")
        } else {
            internal_error("创建兑换订单失败")
        }
    })?;
    let (updated_user, ledger) =
        created.ok_or_else(|| conflict("积分余额不足或兑换额度已变化，请重试"))?;
    sync_user_cache(&state, &updated_user).await;
    Ok(Json(serde_json::json!({
        "order": order_value(&order_id, &user_id, &wallet_address, request.points_amount, &token_amount, points_per_token, "pending", None),
        "user": public_user(&updated_user),
        "ledger_entry": serde_json::json!({
            "ledger_id": ledger.ledger_id,
            "amount": ledger.amount,
            "balance_after": ledger.balance_after,
            "kind": ledger.kind,
        }),
    })))
}

#[cfg(feature = "odin-exchange")]
pub async fn list_orders(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let Some(pool) = state.db.as_ref() else {
        return Ok(Json(serde_json::json!({"orders": []})));
    };
    let rows = db::list_exchange_orders(pool, &user_id)
        .await
        .map_err(|_| internal_error("读取兑换订单失败"))?;
    Ok(Json(
        serde_json::json!({"orders": rows.into_iter().map(exchange_row_value).collect::<Vec<_>>()}),
    ))
}

#[cfg(feature = "odin-exchange")]
pub async fn get_order(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(order_id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let Some(pool) = state.db.as_ref() else {
        return Err(service_unavailable("兑换功能需要启用 PostgreSQL"));
    };
    let row = db::get_exchange_order(pool, &order_id, &user_id)
        .await
        .map_err(|_| internal_error("读取兑换订单失败"))?
        .ok_or_else(|| not_found("兑换订单不存在"))?;
    Ok(Json(serde_json::json!({"order": exchange_row_value(row)})))
}

#[cfg(feature = "odin-exchange")]
async fn load_user(
    state: &AppState,
    user_id: &str,
) -> Result<auth::User, (StatusCode, Json<serde_json::Value>)> {
    if let Some(pool) = state.db.as_ref() {
        return db::get_user_by_id(pool, user_id)
            .await
            .map_err(|_| internal_error("读取用户失败"))?
            .ok_or_else(|| unauthorized("用户不存在"));
    }
    state
        .users_by_id
        .read()
        .await
        .get(user_id)
        .cloned()
        .ok_or_else(|| unauthorized("用户不存在"))
}

async fn sync_user_cache(state: &AppState, user: &auth::User) {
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

fn public_user(user: &auth::User) -> serde_json::Value {
    serde_json::json!({"user_id": user.user_id, "username": user.username, "nickname": user.nickname, "chips": user.chips, "chips_display": crate::money::format_chips(user.chips), "wallet_address": user.wallet_address, "wallet_provider": user.wallet_provider})
}

#[cfg(feature = "odin-exchange")]
#[allow(clippy::too_many_arguments)]
fn order_value(
    order_id: &str,
    user_id: &str,
    wallet: &str,
    points: i64,
    tokens: &str,
    rate: i64,
    status: &str,
    tx_id: Option<&str>,
) -> serde_json::Value {
    serde_json::json!({"order_id": order_id, "user_id": user_id, "wallet_address": wallet, "points_amount": points, "token_amount": tokens, "points_per_token": rate, "token_ticker": TOKEN_TICKER, "status": status, "tx_id": tx_id, "created_at": Utc::now()})
}

/// 用整数计算 18 位小数，避免使用浮点数造成代币数量误差。
#[cfg(feature = "odin-exchange")]
fn token_amount_text(points: i64, points_per_token: i64) -> String {
    let whole = points / points_per_token;
    let remainder = points % points_per_token;
    let fractional =
        ((remainder as i128) * 1_000_000_000_000_000_000i128 / points_per_token as i128) as u128;
    format!("{whole}.{fractional:018}")
}

#[cfg(feature = "odin-exchange")]
fn normalized_direction(value: Option<&str>) -> &'static str {
    if value == Some("odin_to_points") {
        "odin_to_points"
    } else {
        "points_to_odin"
    }
}

/// 将最多 18 位小数的 ODIN 数量换算为积分，使用整数避免浮点误差。
#[cfg(feature = "odin-exchange")]
fn points_from_token_amount(value: &str, points_per_token: i64) -> Option<i64> {
    let mut parts = value.trim().split('.');
    let whole: i128 = parts.next()?.parse().ok()?;
    let fraction = parts.next().unwrap_or("");
    if parts.next().is_some()
        || whole < 0
        || fraction.len() > 18
        || !fraction.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let fractional = format!("{fraction:0<18}").parse::<i128>().ok()?;
    let units = whole
        .checked_mul(1_000_000_000_000_000_000i128)?
        .checked_add(fractional)?;
    let points = units.checked_mul(points_per_token as i128)? / 1_000_000_000_000_000_000i128;
    i64::try_from(points).ok().filter(|value| *value > 0)
}

pub(crate) fn exchange_row_value(row: sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "order_id": row.get::<String, _>("order_id"),
        "user_id": row.get::<String, _>("user_id"),
        "wallet_address": row.get::<String, _>("wallet_address"),
        "direction": row.get::<String, _>("direction"),
        "points_amount": row.get::<i64, _>("points_amount"),
        "token_amount": row.get::<String, _>("token_amount"),
        "points_per_token": row.get::<i64, _>("points_per_token"),
        "token_ticker": TOKEN_TICKER,
        "status": row.get::<String, _>("status"),
        "tx_id": row.get::<Option<String>, _>("tx_id"),
        "failure_reason": row.get::<Option<String>, _>("failure_reason"),
        "payment_note": row.get::<Option<String>, _>("payment_note"),
        "coupon_code": row.get::<Option<String>, _>("coupon_code"),
        "payment_images": serde_json::from_str::<Vec<String>>(
            &row.get::<String, _>("payment_images"),
        ).unwrap_or_default(),
        "created_at": row.get::<chrono::DateTime<Utc>, _>("created_at"),
        "updated_at": row.get::<chrono::DateTime<Utc>, _>("updated_at"),
    })
}

fn bad_request(message: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({"detail": message})),
    )
}
fn unauthorized(message: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({"detail": message})),
    )
}
fn conflict(message: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::CONFLICT,
        Json(serde_json::json!({"detail": message})),
    )
}
fn not_found(message: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({"detail": message})),
    )
}
fn internal_error(message: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::json!({"detail": message})),
    )
}
fn service_unavailable(message: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(serde_json::json!({"detail": message})),
    )
}
