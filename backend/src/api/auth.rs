//! Documentation comment.

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{extract::State, http::HeaderMap, Json};
use chrono::{Duration, Utc};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{db, money::format_chips, request_context, state::AppState};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct User {
    /// Documentation comment.
    pub user_id: String,
    /// Documentation comment.
    pub username: String,
    /// Documentation comment.
    pub nickname: String,
    /// Documentation comment.
    pub avatar_url: String,
    /// Documentation comment.
    pub chips: i64,
    /// Documentation comment.
    pub wallet_address: Option<String>,
    /// Documentation comment.
    pub wallet_provider: Option<String>,
    #[serde(skip)]
    pub password_hash: String,
}

#[derive(Debug, Deserialize)]
pub struct AuthRequest {
    /// Documentation comment.
    pub username: String,
    /// Documentation comment.
    pub password: String,
    /// Documentation comment.
    pub nickname: Option<String>,
    pub invite_code: Option<String>,
}

#[cfg(feature = "odin-exchange")]
#[derive(Debug, Deserialize)]
pub struct OdinAuthRequest {
    pub address: String,
    pub public_key: String,
    pub principal: String,
    pub odin_token: String,
    pub delegation: Option<serde_json::Value>,
}

pub async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<AuthRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let username = payload.username.trim().to_string();
    let nickname = payload.nickname.unwrap_or_default().trim().to_string();
    if username.len() < 2 {
        return Err(bad_request("username must be at least 2 characters"));
    }
    if nickname.is_empty() {
        return Err(bad_request("nickname cannot be empty"));
    }
    if payload.password.len() < 8 {
        return Err(bad_request("password must be at least 8 characters"));
    }
    let password_hash =
        hash_password(&payload.password).map_err(|_| internal_error("failed to hash password"))?;

    if let Some(pool) = state.db.as_ref() {
        let invite_code = payload.invite_code.as_deref().map(str::trim).filter(|value| !value.is_empty());
        if let Some(code) = invite_code {
            let valid: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE invite_code=$1)")
                .bind(code).fetch_one(pool).await.map_err(|_| internal_error("failed to validate invite code"))?;
            if !valid { return Err(bad_request("invalid invite code")); }
        }
        let exists = db::get_user_by_username(pool, &username)
            .await
            .map_err(|_| internal_error("failed to check username"))?
            .is_some();
        if exists {
            return Err(bad_request("username already exists"));
        }

        let user = User {
            user_id: Uuid::new_v4().to_string(),
            username: username.clone(),
            nickname,
            avatar_url: String::new(),
            chips: 0,
            wallet_address: None,
            wallet_provider: None,
            password_hash: password_hash.clone(),
        };
        db::create_user(pool, &user)
            .await
            .map_err(|_| internal_error("failed to create user"))?;
        db::ensure_invite_code(pool, &user.user_id)
            .await
            .map_err(|_| internal_error("failed to initialize invite code"))?;
        if let Some(code) = invite_code {
            db::bind_inviter(pool, &user.user_id, code).await.map_err(|_| internal_error("failed to bind invite code"))?;
        }

        let token = issue_session(&state, &user.user_id).await?;
        sync_user_cache(&state, &user).await;
        tracing::info!(
            event = "user_registered",
            user_id = %user.user_id,
            request_id = ?request_context::from_headers(&headers),
            "user registration completed"
        );

        return Ok(Json(serde_json::json!({
            "token": token,
            "user": public_user(&user)
        })));
    }

    if payload.invite_code.as_deref().is_some_and(|code| !code.trim().is_empty()) {
        return Err(bad_request("invite code requires PostgreSQL"));
    }
    let mut users_by_username = state.users_by_username.write().await;
    if users_by_username.contains_key(&username) {
        return Err(bad_request("username already exists"));
    }

    let user = User {
        user_id: Uuid::new_v4().to_string(),
        username: username.clone(),
        nickname,
        avatar_url: String::new(),
        chips: 0,
        wallet_address: None,
        wallet_provider: None,
        password_hash,
    };

    let token = issue_session(&state, &user.user_id).await?;
    users_by_username.insert(username, user.clone());
    state
        .users_by_id
        .write()
        .await
        .insert(user.user_id.clone(), user.clone());
    tracing::info!(
        event = "user_registered",
        user_id = %user.user_id,
        request_id = ?request_context::from_headers(&headers),
        "user registration completed"
    );
    Ok(Json(serde_json::json!({
        "token": token,
        "user": public_user(&user)
    })))
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<AuthRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let username = payload.username.trim().to_ascii_lowercase();
    if !username.contains('@') {
        return Err((axum::http::StatusCode::UNAUTHORIZED, Json(serde_json::json!({"detail": "invalid username or password"}))));
    }
    if let Some(pool) = state.db.as_ref() {
        let user = db::get_user_by_username(pool, &username)
            .await
            .map_err(|_| internal_error("failed to load user"))?;
        return match user {
            Some(mut found) if verify_password(&found.password_hash, &payload.password) => {
                upgrade_legacy_password(&state, &mut found, &payload.password).await?;
                let token = issue_session(&state, &found.user_id).await?;
                sync_user_cache(&state, &found).await;
                tracing::info!(
                    event = "user_login_succeeded",
                    user_id = %found.user_id,
                    request_id = ?request_context::from_headers(&headers),
                    "user login succeeded"
                );
                Ok(Json(serde_json::json!({
                    "token": token,
                    "user": public_user(&found)
                })))
            }
            _ => {
                tracing::warn!(
                    event = "user_login_failed",
                    username = %username,
                    request_id = ?request_context::from_headers(&headers),
                    "user login failed"
                );
                Err((
                    axum::http::StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({
                        "detail": "invalid username or password"
                    })),
                ))
            }
        };
    }

    let users_by_username = state.users_by_username.read().await;
    let user = users_by_username.get(&username).cloned();
    match user {
        Some(mut found) if verify_password(&found.password_hash, &payload.password) => {
            upgrade_legacy_password(&state, &mut found, &payload.password).await?;
            let token = issue_session(&state, &found.user_id).await?;
            tracing::info!(
                event = "user_login_succeeded",
                user_id = %found.user_id,
                request_id = ?request_context::from_headers(&headers),
                "user login succeeded"
            );
            Ok(Json(serde_json::json!({
                "token": token,
                "user": public_user(&found)
            })))
        }
        _ => {
            tracing::warn!(
                event = "user_login_failed",
                username = %username,
                request_id = ?request_context::from_headers(&headers),
                "user login failed"
            );
            Err((
                axum::http::StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "detail": "invalid username or password"
                })),
            ))
        }
    }
}

#[cfg(feature = "odin-exchange")]
pub async fn odin_login(
    State(state): State<AppState>,
    Json(payload): Json<OdinAuthRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let address = payload.address.trim().to_string();
    let public_key = payload.public_key.trim().to_string();
    let principal = payload.principal.trim().to_string();
    let odin_token = payload.odin_token.trim();
    if address.len() < 8 {
        return Err(bad_request("invalid Odin wallet address"));
    }
    if public_key.len() < 16 {
        return Err(bad_request("invalid Odin wallet public key"));
    }
    if principal.len() < 8 {
        return Err(bad_request("invalid Odin principal"));
    }
    if odin_token.is_empty() {
        return Err(bad_request("missing Odin auth token"));
    }

    let username = format!("odin:{principal}");
    let nickname = format!("Odin {}", short_address(&address));
    let user = if let Some(pool) = state.db.as_ref() {
        let existing = db::get_user_by_username(pool, &username)
            .await
            .map_err(|_| internal_error("failed to load Odin wallet user"))?;
        match existing {
            Some(found) => found,
            None => {
                let user = User {
                    user_id: Uuid::new_v4().to_string(),
                    username: username.clone(),
                    nickname,
                    avatar_url: String::new(),
                    chips: 0,
                    wallet_address: Some(address.clone()),
                    wallet_provider: Some("odin".to_string()),
                    password_hash: format!("odin:{principal}"),
                };
                db::create_user(pool, &user)
                    .await
                    .map_err(|_| internal_error("failed to create Odin wallet user"))?;
                user
            }
        }
    } else {
        let mut users_by_username = state.users_by_username.write().await;
        match users_by_username.get(&username).cloned() {
            Some(found) => found,
            None => {
                let user = User {
                    user_id: Uuid::new_v4().to_string(),
                    username: username.clone(),
                    nickname,
                    avatar_url: String::new(),
                    chips: 0,
                    wallet_address: Some(address.clone()),
                    wallet_provider: Some("odin".to_string()),
                    password_hash: format!("odin:{principal}"),
                };
                users_by_username.insert(username, user.clone());
                state
                    .users_by_id
                    .write()
                    .await
                    .insert(user.user_id.clone(), user.clone());
                user
            }
        }
    };

    sync_user_cache(&state, &user).await;
    let token = issue_session(&state, &user.user_id).await?;
    Ok(Json(serde_json::json!({
        "token": token,
        "user": public_user(&user)
    })))
}

pub async fn me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = current_user_id(&state, &headers).await?;
    if let Some(pool) = state.db.as_ref() {
        let user = db::get_user_by_id(pool, &user_id)
            .await
            .map_err(|_| internal_error("failed to load user"))?
            .ok_or_else(|| unauthorized("invalid token"))?;
        sync_user_cache(&state, &user).await;
        return Ok(Json(serde_json::json!({ "user": public_user(&user) })));
    }

    let users = state.users_by_id.read().await;
    let user = users
        .get(&user_id)
        .cloned()
        .ok_or_else(|| unauthorized("invalid token"))?;
    Ok(Json(serde_json::json!({ "user": public_user(&user) })))
}

pub(crate) async fn sync_user_cache(state: &AppState, user: &User) {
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

pub(crate) fn public_user(user: &User) -> serde_json::Value {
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

#[cfg(feature = "odin-exchange")]
fn short_address(address: &str) -> String {
    let chars: Vec<char> = address.chars().collect();
    if chars.len() <= 12 {
        return address.to_string();
    }
    let start: String = chars.iter().take(6).collect();
    let end: String = chars
        .iter()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{start}...{end}")
}

pub fn extract_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(|s| s.trim().to_string())
}

pub async fn current_user_id(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<String, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let token = extract_token(headers).ok_or_else(|| unauthorized("missing bearer token"))?;
    resolve_token(state, &token)
        .await
        .ok_or_else(|| unauthorized("invalid or expired token"))
}

pub async fn resolve_token(state: &AppState, token: &str) -> Option<String> {
    if let Some(pool) = state.db.as_ref() {
        return db::get_user_id_by_session(pool, &hash_token(token))
            .await
            .ok()
            .flatten();
    }
    state.tokens.read().await.get(token).cloned()
}

pub(crate) async fn issue_session(
    state: &AppState,
    user_id: &str,
) -> Result<String, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let token = Uuid::new_v4().to_string();
    if let Some(pool) = state.db.as_ref() {
        db::create_auth_session(
            pool,
            &Uuid::new_v4().to_string(),
            user_id,
            &hash_token(&token),
            Utc::now() + Duration::days(30),
        )
        .await
        .map_err(|_| internal_error("failed to create session"))?;
    } else {
        state
            .tokens
            .write()
            .await
            .insert(token.clone(), user_id.to_string());
    }
    Ok(token)
}

pub(crate) fn hash_password(password: &str) -> Result<String, argon2::password_hash::Error> {
    let salt = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)?
        .to_string())
}

fn verify_password(stored: &str, password: &str) -> bool {
    if let Ok(parsed) = PasswordHash::new(stored) {
        return Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok();
    }
    stored
        .strip_prefix("plain:")
        .and_then(|value| value.split_once(':'))
        .is_some_and(|(_, legacy_password)| legacy_password == password)
}

async fn upgrade_legacy_password(
    state: &AppState,
    user: &mut User,
    password: &str,
) -> Result<(), (axum::http::StatusCode, Json<serde_json::Value>)> {
    if !user.password_hash.starts_with("plain:") {
        return Ok(());
    }
    let password_hash =
        hash_password(password).map_err(|_| internal_error("failed to hash password"))?;
    if let Some(pool) = state.db.as_ref() {
        db::update_password_hash(pool, &user.user_id, &password_hash)
            .await
            .map_err(|_| internal_error("failed to upgrade password hash"))?;
    }
    user.password_hash = password_hash;
    Ok(())
}

fn hash_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    format!("{:x}", hasher.finalize())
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
