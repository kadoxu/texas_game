use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use std::time::{Duration, Instant};
use uuid::Uuid;

use crate::{
    api::{admin::require_admin, auth},
    db,
    state::AppState,
};

#[derive(Debug, Default, Deserialize)]
pub struct SupportListQuery {
    pub status: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SupportMessageRequest {
    pub content: String,
    pub client_message_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SupportStatusRequest {
    pub status: String,
}

pub async fn create_admin_ws_ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let ticket = Uuid::new_v4().to_string();
    let mut tickets = state.admin_support_tickets.write().await;
    tickets.retain(|_, expires_at| *expires_at > Instant::now());
    tickets.insert(ticket.clone(), Instant::now() + Duration::from_secs(60));
    Ok(Json(
        serde_json::json!({ "ticket": ticket, "expires_in": 60 }),
    ))
}

pub async fn list_user_conversations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let pool = state
        .db
        .as_ref()
        .ok_or_else(|| internal_error("客服系统需要 PostgreSQL"))?;
    let conversations = db::list_support_conversations_for_user(pool, &user_id)
        .await
        .map_err(|_| internal_error("failed to load support conversations"))?;
    Ok(Json(serde_json::json!({ "conversations": conversations })))
}

pub async fn create_user_conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let pool = state
        .db
        .as_ref()
        .ok_or_else(|| internal_error("客服系统需要 PostgreSQL"))?;
    let conversation = db::create_support_conversation(pool, &user_id)
        .await
        .map_err(|_| internal_error("failed to create support conversation"))?;
    Ok(Json(serde_json::json!({ "conversation": conversation })))
}

pub async fn get_user_conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let pool = state
        .db
        .as_ref()
        .ok_or_else(|| internal_error("客服系统需要 PostgreSQL"))?;
    let conversation = db::get_support_conversation(pool, &conversation_id)
        .await
        .map_err(|_| not_found("客服会话不存在"))?;
    if conversation["user_id"] != user_id {
        return Err(unauthorized("无权访问该客服会话"));
    }
    let messages = db::list_support_messages(pool, &conversation_id)
        .await
        .map_err(|_| internal_error("failed to load support messages"))?;
    db::mark_support_read(pool, &conversation_id, "user")
        .await
        .map_err(|_| internal_error("failed to mark support messages read"))?;
    Ok(Json(
        serde_json::json!({ "conversation": conversation, "messages": messages }),
    ))
}

pub async fn create_user_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
    Json(payload): Json<SupportMessageRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    create_message(&state, &headers, &conversation_id, "user", payload).await
}

pub async fn list_admin_conversations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SupportListQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let pool = state
        .db
        .as_ref()
        .ok_or_else(|| internal_error("客服系统需要 PostgreSQL"))?;
    let conversations = db::list_support_conversations_for_admin(pool, query.status.as_deref())
        .await
        .map_err(|_| internal_error("failed to load support conversations"))?;
    Ok(Json(serde_json::json!({ "conversations": conversations })))
}

pub async fn get_admin_conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    get_conversation(&state, &conversation_id, "admin").await
}

pub async fn delete_admin_conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    let pool = state
        .db
        .as_ref()
        .ok_or_else(|| internal_error("客服系统需要 PostgreSQL"))?;
    let deleted = db::delete_support_conversation(pool, &conversation_id)
        .await
        .map_err(|_| internal_error("failed to delete support conversation"))?;
    if !deleted {
        return Err(not_found("客服会话不存在"));
    }
    Ok(Json(serde_json::json!({ "deleted": true })))
}

pub async fn create_admin_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
    Json(payload): Json<SupportMessageRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    create_message(&state, &headers, &conversation_id, "admin", payload).await
}

pub async fn update_admin_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
    Json(payload): Json<SupportStatusRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    require_admin(&headers)?;
    if !["open", "pending", "resolved", "closed"].contains(&payload.status.as_str()) {
        return Err(bad_request("无效的客服状态"));
    }
    let pool = state
        .db
        .as_ref()
        .ok_or_else(|| internal_error("客服系统需要 PostgreSQL"))?;
    let (conversation, message) = db::update_support_status(pool, &conversation_id, &payload.status)
        .await
        .map_err(|error| match error {
            sqlx::Error::RowNotFound => not_found("客服会话不存在"),
            _ => internal_error("客服状态更新失败，请刷新确认"),
        })?;

    // 先落库后推送；重试已经恢复的会话不会重复发送结束通知。
    if let Some(saved) = message.as_ref() {
        crate::ws::support::broadcast_message(&state, &conversation_id, saved.clone()).await;
    } else {
        crate::ws::support::broadcast_conversation(&state, &conversation_id).await;
    }
    Ok(Json(serde_json::json!({ "conversation": conversation, "message": message })))
}

async fn get_conversation(
    state: &AppState,
    conversation_id: &str,
    reader_type: &str,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let pool = state
        .db
        .as_ref()
        .ok_or_else(|| internal_error("客服系统需要 PostgreSQL"))?;
    let conversation = db::get_support_conversation(pool, conversation_id)
        .await
        .map_err(|_| not_found("客服会话不存在"))?;
    let messages = db::list_support_messages(pool, conversation_id)
        .await
        .map_err(|_| internal_error("failed to load support messages"))?;
    db::mark_support_read(pool, conversation_id, reader_type)
        .await
        .map_err(|_| internal_error("failed to mark support messages read"))?;
    Ok(Json(
        serde_json::json!({ "conversation": conversation, "messages": messages }),
    ))
}

async fn create_message(
    state: &AppState,
    headers: &HeaderMap,
    conversation_id: &str,
    sender_type: &str,
    payload: SupportMessageRequest,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let sender_id = if sender_type == "user" {
        auth::current_user_id(state, headers).await?
    } else {
        "system-admin".to_string()
    };
    let content = payload.content.trim();
    if content.is_empty() {
        return Err(bad_request("消息不能为空"));
    }
    if content.chars().count() > 2000 {
        return Err(bad_request("消息最多 2000 个字符"));
    }
    let pool = state
        .db
        .as_ref()
        .ok_or_else(|| internal_error("客服系统需要 PostgreSQL"))?;
    let conversation = db::get_support_conversation(pool, conversation_id)
        .await
        .map_err(|_| not_found("客服会话不存在"))?;
    if sender_type == "user" && conversation["user_id"] != sender_id {
        return Err(unauthorized("无权访问该客服会话"));
    }
    let message = db::create_support_message(
        pool,
        conversation_id,
        sender_type,
        &sender_id,
        content,
        payload.client_message_id.as_deref(),
    )
    .await
    .map_err(|_| internal_error("failed to create support message"))?;
        // 用户消息先保存并推送，AI故障不能抹去用户已经发送的内容。
    crate::ws::support::broadcast_message(
        state,
        conversation_id,
        message.clone(),
    )
    .await;

    // 共用函数内部只响应用户消息，不会自动回复管理员。
    let (ai_reply, ai_error) =
        match crate::api::support_ai::reply_to_saved_message(
            state,
            conversation_id,
            &message,
        )
        .await
        {
            Ok(reply) => (reply, None::<String>),
            Err(_) => {
                tracing::warn!(
                    conversation_id = %conversation_id,
                    "Failed to save or prepare support AI reply"
                );

                (
                    None,
                    Some(
                        "消息已保存，但AI回复未完成。请勿重复提交，可联系人工客服。"
                            .to_string(),
                    ),
                )
            }
        };

    // HTTP首次发送时可能还未连接WebSocket，因此同时返回已保存的AI回复。
    Ok(Json(serde_json::json!({
        "message": message,
        "ai_reply": ai_reply,
        "ai_error": ai_error,
    })))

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

fn not_found(message: &str) -> (axum::http::StatusCode, Json<serde_json::Value>) {
    (
        axum::http::StatusCode::NOT_FOUND,
        Json(serde_json::json!({ "detail": message })),
    )
}

fn internal_error(message: &str) -> (axum::http::StatusCode, Json<serde_json::Value>) {
    (
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::json!({ "detail": message })),
    )
}
