use axum::{extract::State, http::{HeaderMap, StatusCode}, Json};
use chrono::{Duration, Utc};
use rand::{rngs::OsRng, RngCore};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::time::Duration as StdDuration;
use uuid::Uuid;

use crate::{api::{admin::require_admin, auth::{self, User}}, state::AppState};

type ApiError = (StatusCode, Json<serde_json::Value>);

fn error(status: StatusCode, detail: &str) -> ApiError {
    (status, Json(serde_json::json!({ "detail": detail })))
}

fn normalize_email(raw: &str) -> Result<String, ApiError> {
    let email = raw.trim().to_ascii_lowercase();
    let parts: Vec<_> = email.split('@').collect();
    if email.len() > 254 || parts.len() != 2 || parts[0].is_empty() || !parts[1].contains('.') || email.bytes().any(|c| c <= 32 || c == 127) {
        return Err(error(StatusCode::BAD_REQUEST, "邮箱格式不正确"));
    }
    Ok(email)
}

fn code_hash(email: &str, code: &str, secret: &str) -> String {
    format!("{:x}", Sha256::digest(format!("{secret}:{email}:{code}").as_bytes()))
}

async fn setting(pool: &sqlx::PgPool, key: &str) -> Result<String, ApiError> {
    sqlx::query_scalar::<_, String>("SELECT setting_value FROM app_settings WHERE setting_key=$1")
        .bind(key).fetch_optional(pool).await
        .map(|value| value.unwrap_or_default())
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "读取邮件配置失败"))
}

#[derive(Deserialize)]
pub struct SendCodeRequest { email: String }

pub async fn send_code(State(state): State<AppState>, Json(payload): Json<SendCodeRequest>) -> Result<Json<serde_json::Value>, ApiError> {
    let email = normalize_email(&payload.email)?;
    let Some(pool) = state.db.as_ref() else { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "邮箱注册需要 PostgreSQL")); };
    let api_key = std::env::var("RESEND_API_KEY").map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "邮件服务尚未配置"))?;
    let secret = std::env::var("EMAIL_CODE_SECRET").map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "验证码密钥尚未配置"))?;
    if api_key.is_empty() || secret.len() < 32 { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "邮件服务尚未配置")); }
    let from_email = setting(pool, "email_from_address").await?;
    let from_name = setting(pool, "email_from_name").await?;
    if from_email.is_empty() { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "请先在后台配置发件邮箱")); }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE lower(username)=$1)")
        .bind(&email).fetch_one(pool).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "检查邮箱失败"))?;
    if exists { return Err(error(StatusCode::CONFLICT, "该邮箱已注册")); }
    let code = format!("{:06}", OsRng.next_u32() % 1_000_000);
    let now = Utc::now();
    let mut tx = pool.begin().await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "发送验证码失败"))?;
    let row = sqlx::query("SELECT last_sent_at, sends_in_window, window_started_at FROM email_verification_codes WHERE email=$1 FOR UPDATE")
        .bind(&email).fetch_optional(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "发送验证码失败"))?;
    let sends = if let Some(row) = row {
        let last: chrono::DateTime<Utc> = row.get("last_sent_at");
        let window: chrono::DateTime<Utc> = row.get("window_started_at");
        let count: i32 = row.get("sends_in_window");
        if now - last < Duration::seconds(60) { return Err(error(StatusCode::TOO_MANY_REQUESTS, "请 60 秒后再获取验证码")); }
        if now - window < Duration::hours(1) && count >= 5 { return Err(error(StatusCode::TOO_MANY_REQUESTS, "验证码发送过于频繁，请稍后再试")); }
        if now - window < Duration::hours(1) { count + 1 } else { 1 }
    } else { 1 };
    sqlx::query("INSERT INTO email_verification_codes(email,code_hash,expires_at,last_sent_at,attempts,sends_in_window,window_started_at) VALUES($1,$2,$3,$4,0,$5,$4) ON CONFLICT(email) DO UPDATE SET code_hash=$2,expires_at=$3,last_sent_at=$4,attempts=0,sends_in_window=$5,window_started_at=CASE WHEN $5=1 THEN $4 ELSE email_verification_codes.window_started_at END")
        .bind(&email).bind(code_hash(&email, &code, &secret)).bind(now + Duration::minutes(10)).bind(now).bind(sends)
        .execute(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "发送验证码失败"))?;
    tx.commit().await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "发送验证码失败"))?;
    let from = if from_name.trim().is_empty() { from_email.clone() } else { format!("{} <{}>", from_name.trim(), from_email) };
    let client = reqwest::Client::builder().timeout(StdDuration::from_secs(10)).build()
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "邮件服务初始化失败"))?;
    let result = client.post("https://api.resend.com/emails")
        .bearer_auth(api_key).json(&serde_json::json!({"from": from, "to": [email], "subject": "风月德州注册验证码", "text": format!("你的注册验证码是 {code}，10 分钟内有效。若非本人操作，请忽略此邮件。") }))
        .send().await;
    match result {
        Ok(response) if response.status().is_success() => Ok(Json(serde_json::json!({"sent": true}))),
        _ => {
            sqlx::query("UPDATE email_verification_codes SET expires_at=now() WHERE email=$1 AND code_hash=$2")
                .bind(&email).bind(code_hash(&email, &code, &secret)).execute(pool).await.ok();
            Err(error(StatusCode::BAD_GATEWAY, "邮件发送失败，请检查后台发件地址和 Resend 配置"))
        }
    }
}

pub async fn send_reset_code(State(state): State<AppState>, Json(payload): Json<SendCodeRequest>) -> Result<Json<serde_json::Value>, ApiError> {
    let email = normalize_email(&payload.email)?;
    let Some(pool) = state.db.as_ref() else { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "找回密码需要 PostgreSQL")); };
    let api_key = std::env::var("RESEND_API_KEY").map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "邮件服务尚未配置"))?;
    let secret = std::env::var("EMAIL_CODE_SECRET").map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "验证码密钥尚未配置"))?;
    if api_key.is_empty() || secret.len() < 32 { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "邮件服务尚未配置")); }
    let from_email = setting(pool, "email_from_address").await?;
    let from_name = setting(pool, "email_from_name").await?;
    if from_email.is_empty() { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "请先在后台配置发件邮箱")); }
    let now = Utc::now();
    let mut tx = pool.begin().await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "发送验证码失败"))?;
    let row = sqlx::query("SELECT last_sent_at,sends_in_window,window_started_at FROM password_reset_codes WHERE email=$1 FOR UPDATE")
        .bind(&email).fetch_optional(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "发送验证码失败"))?;
    let sends = if let Some(row) = row {
        let last: chrono::DateTime<Utc> = row.get("last_sent_at");
        let window: chrono::DateTime<Utc> = row.get("window_started_at");
        let count: i32 = row.get("sends_in_window");
        if now - last < Duration::seconds(60) { return Err(error(StatusCode::TOO_MANY_REQUESTS, "请 60 秒后再获取验证码")); }
        if now - window < Duration::hours(1) && count >= 5 { return Err(error(StatusCode::TOO_MANY_REQUESTS, "验证码发送过于频繁，请稍后再试")); }
        if now - window < Duration::hours(1) { count + 1 } else { 1 }
    } else { 1 };
    let user_exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE lower(username)=$1)")
        .bind(&email).fetch_one(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "发送验证码失败"))?;
    let code = format!("{:06}", OsRng.next_u32() % 1_000_000);
    let hash = code_hash(&email, &code, &secret);
    sqlx::query("INSERT INTO password_reset_codes(email,code_hash,expires_at,last_sent_at,attempts,sends_in_window,window_started_at) VALUES($1,$2,$3,$4,0,$5,$4) ON CONFLICT(email) DO UPDATE SET code_hash=$2,expires_at=$3,last_sent_at=$4,attempts=0,sends_in_window=$5,window_started_at=CASE WHEN $5=1 THEN $4 ELSE password_reset_codes.window_started_at END")
        .bind(&email).bind(&hash).bind(now + Duration::minutes(10)).bind(now).bind(sends)
        .execute(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "发送验证码失败"))?;
    tx.commit().await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "发送验证码失败"))?;
    if user_exists {
        let from = if from_name.trim().is_empty() { from_email } else { format!("{} <{}>", from_name.trim(), from_email) };
        let client = reqwest::Client::builder().timeout(StdDuration::from_secs(10)).build()
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "邮件服务初始化失败"))?;
        let sent = client.post("https://api.resend.com/emails").bearer_auth(api_key)
            .json(&serde_json::json!({"from": from, "to": [email], "subject": "风月德州找回密码验证码", "text": format!("你的找回密码验证码是 {code}，10 分钟内有效。若非本人操作，请忽略此邮件。") }))
            .send().await;
        if !sent.is_ok_and(|response| response.status().is_success()) {
            sqlx::query("UPDATE password_reset_codes SET expires_at=now() WHERE email=$1 AND code_hash=$2")
                .bind(&email).bind(&hash).execute(pool).await.ok();
            return Err(error(StatusCode::BAD_GATEWAY, "邮件发送失败，请稍后重试"));
        }
    }
    Ok(Json(serde_json::json!({"sent": true})))
}

#[derive(Deserialize)]
pub struct ResetPasswordRequest { email: String, email_code: String, new_password: String }

pub async fn reset_password(State(state): State<AppState>, Json(payload): Json<ResetPasswordRequest>) -> Result<Json<serde_json::Value>, ApiError> {
    let email = normalize_email(&payload.email)?;
    if payload.new_password.len() < 8 { return Err(error(StatusCode::BAD_REQUEST, "新密码至少需要 8 个字符")); }
    if payload.email_code.len() != 6 || !payload.email_code.bytes().all(|c| c.is_ascii_digit()) {
        return Err(error(StatusCode::BAD_REQUEST, "请输入 6 位邮箱验证码"));
    }
    let Some(pool) = state.db.as_ref() else { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "找回密码需要 PostgreSQL")); };
    let secret = std::env::var("EMAIL_CODE_SECRET").map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "验证码密钥尚未配置"))?;
    if secret.len() < 32 { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "验证码密钥尚未配置")); }
    let password_hash = auth::hash_password(&payload.new_password).map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "密码重置失败"))?;
    let mut tx = pool.begin().await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "密码重置失败"))?;
    let row = sqlx::query("SELECT code_hash,expires_at,attempts FROM password_reset_codes WHERE email=$1 FOR UPDATE")
        .bind(&email).fetch_optional(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "验证码校验失败"))?
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "验证码无效或已失效"))?;
    let expires: chrono::DateTime<Utc> = row.get("expires_at");
    if expires <= Utc::now() || row.get::<i32, _>("attempts") >= 5 { return Err(error(StatusCode::BAD_REQUEST, "验证码无效或已失效")); }
    if row.get::<String, _>("code_hash") != code_hash(&email, &payload.email_code, &secret) {
        sqlx::query("UPDATE password_reset_codes SET attempts=attempts+1 WHERE email=$1").bind(&email).execute(&mut *tx).await.ok();
        tx.commit().await.ok();
        return Err(error(StatusCode::BAD_REQUEST, "验证码错误"));
    }
    let user_id: String = sqlx::query_scalar("UPDATE users SET password_hash=$2,updated_at=now() WHERE lower(username)=$1 RETURNING user_id")
        .bind(&email).bind(&password_hash).fetch_optional(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "密码重置失败"))?
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "验证码无效或已失效"))?;
    sqlx::query("UPDATE auth_sessions SET revoked_at=now() WHERE user_id=$1 AND revoked_at IS NULL")
        .bind(&user_id).execute(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "密码重置失败"))?;
    sqlx::query("DELETE FROM password_reset_codes WHERE email=$1").bind(&email).execute(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "密码重置失败"))?;
    tx.commit().await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "密码重置失败"))?;
    state.users_by_id.write().await.remove(&user_id);
    state.users_by_username.write().await.remove(&email);
    Ok(Json(serde_json::json!({"reset": true})))
}

#[derive(Deserialize)]
pub struct RegisterRequest { email: String, password: String, nickname: String, invite_code: Option<String>, email_code: String }

pub async fn register(State(state): State<AppState>, Json(payload): Json<RegisterRequest>) -> Result<Json<serde_json::Value>, ApiError> {
    let email = normalize_email(&payload.email)?;
    let nickname = payload.nickname.trim();
    if nickname.is_empty() || nickname.len() > 40 { return Err(error(StatusCode::BAD_REQUEST, "昵称长度应为 1-40 个字符")); }
    if payload.password.len() < 8 { return Err(error(StatusCode::BAD_REQUEST, "密码至少需要 8 个字符")); }
    if payload.email_code.len() != 6 || !payload.email_code.bytes().all(|c| c.is_ascii_digit()) { return Err(error(StatusCode::BAD_REQUEST, "请输入 6 位邮箱验证码")); }
    let Some(pool) = state.db.as_ref() else { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "邮箱注册需要 PostgreSQL")); };
    let secret = std::env::var("EMAIL_CODE_SECRET").map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "验证码服务尚未配置"))?;
    if secret.len() < 32 { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "验证码密钥尚未配置")); }
    let password_hash = auth::hash_password(&payload.password).map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "注册失败"))?;
    let mut tx = pool.begin().await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "注册失败"))?;
    let row = sqlx::query("SELECT code_hash,expires_at,attempts FROM email_verification_codes WHERE email=$1 FOR UPDATE")
        .bind(&email).fetch_optional(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "验证码校验失败"))?
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "请先获取邮箱验证码"))?;
    let attempts: i32 = row.get("attempts");
    let expires: chrono::DateTime<Utc> = row.get("expires_at");
    if expires <= Utc::now() || attempts >= 5 { return Err(error(StatusCode::BAD_REQUEST, "验证码已失效，请重新获取")); }
    if row.get::<String, _>("code_hash") != code_hash(&email, &payload.email_code, &secret) {
        sqlx::query("UPDATE email_verification_codes SET attempts=attempts+1 WHERE email=$1").bind(&email).execute(&mut *tx).await.ok();
        tx.commit().await.ok();
        return Err(error(StatusCode::BAD_REQUEST, "邮箱验证码错误"));
    }
    let inviter = if let Some(code) = payload.invite_code.as_deref().map(str::trim).filter(|code| !code.is_empty()) {
        Some(sqlx::query_scalar::<_, String>("SELECT user_id FROM users WHERE invite_code=$1")
            .bind(code).fetch_optional(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "邀请码校验失败"))?
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "邀请码无效"))?)
    } else { None };
    let user = User { user_id: Uuid::new_v4().to_string(), username: email.clone(), nickname: nickname.to_string(), avatar_url: String::new(), chips: 0, wallet_address: None, wallet_provider: None, password_hash };
    let invite_code = format!("FY{}", user.user_id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect::<String>().to_uppercase());
    sqlx::query("INSERT INTO users(user_id,username,nickname,avatar_url,chips,password_hash,invite_code,inviter_user_id) VALUES($1,$2,$3,'',0,$4,$5,$6)")
        .bind(&user.user_id).bind(&user.username).bind(&user.nickname).bind(&user.password_hash).bind(invite_code).bind(inviter)
        .execute(&mut *tx).await.map_err(|e| if e.as_database_error().is_some_and(|db| db.is_unique_violation()) { error(StatusCode::CONFLICT, "该邮箱已注册") } else { error(StatusCode::INTERNAL_SERVER_ERROR, "注册失败") })?;
    sqlx::query("DELETE FROM email_verification_codes WHERE email=$1").bind(&email).execute(&mut *tx).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "注册失败"))?;
    tx.commit().await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "注册失败"))?;
    let token = auth::issue_session(&state, &user.user_id).await?;
    auth::sync_user_cache(&state, &user).await;
    Ok(Json(serde_json::json!({"token": token, "user": auth::public_user(&user)})))
}

#[derive(Deserialize)]
pub struct EmailSettings { from_address: String, from_name: String }

pub async fn admin_settings(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<serde_json::Value>, ApiError> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "需要 PostgreSQL")); };
    Ok(Json(serde_json::json!({"from_address": setting(pool, "email_from_address").await?, "from_name": setting(pool, "email_from_name").await?, "api_key_configured": std::env::var("RESEND_API_KEY").is_ok(), "code_secret_configured": std::env::var("EMAIL_CODE_SECRET").is_ok()})))
}

pub async fn update_admin_settings(State(state): State<AppState>, headers: HeaderMap, Json(payload): Json<EmailSettings>) -> Result<Json<serde_json::Value>, ApiError> {
    require_admin(&headers)?;
    let Some(pool) = state.db.as_ref() else { return Err(error(StatusCode::SERVICE_UNAVAILABLE, "需要 PostgreSQL")); };
    let from_address = normalize_email(&payload.from_address)?;
    if payload.from_name.len() > 60 || payload.from_name.chars().any(|c| matches!(c, '\r' | '\n' | '<' | '>')) { return Err(error(StatusCode::BAD_REQUEST, "发件人名称无效")); }
    for (key, value) in [("email_from_address", from_address), ("email_from_name", payload.from_name.trim().to_string())] {
        sqlx::query("INSERT INTO app_settings(setting_key,setting_value,updated_at) VALUES($1,$2,now()) ON CONFLICT(setting_key) DO UPDATE SET setting_value=EXCLUDED.setting_value,updated_at=now()")
            .bind(key).bind(value).execute(pool).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "保存发件配置失败"))?;
    }
    Ok(Json(serde_json::json!({"saved": true})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_is_normalized_and_malformed_addresses_are_rejected() {
        assert_eq!(normalize_email("  Player@Example.com ").unwrap(), "player@example.com");
        assert!(normalize_email("not-an-email").is_err());
        assert!(normalize_email("two@@example.com").is_err());
    }

    #[test]
    fn code_hash_depends_on_email_and_secret() {
        let hash = code_hash("a@example.com", "123456", "secret");
        assert_ne!(hash, code_hash("b@example.com", "123456", "secret"));
        assert_ne!(hash, code_hash("a@example.com", "123456", "another"));
    }
}
