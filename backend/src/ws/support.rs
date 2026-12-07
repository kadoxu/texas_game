use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    response::IntoResponse,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::collections::HashMap;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{api::auth, db, state::AppState};

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMessage {
    SendMessage {
        content: String,
        client_message_id: Option<String>,
    },
    MarkRead,
}

pub async fn user_socket(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<impl IntoResponse, (axum::http::StatusCode, axum::Json<serde_json::Value>)> {
    let token = query
        .get("token")
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| unauthorized("missing user token"))?;
    let user_id = auth::resolve_token(&state, token)
        .await
        .ok_or_else(|| unauthorized("invalid or expired user token"))?;
    let pool = state
        .db
        .as_ref()
        .ok_or_else(|| internal("客服系统需要 PostgreSQL"))?;
    let conversation = db::get_support_conversation(pool, &conversation_id)
        .await
        .map_err(|_| not_found("客服会话不存在"))?;
    if conversation["user_id"] != user_id {
        return Err(unauthorized("无权访问该客服会话"));
    }
    Ok(ws.on_upgrade(move |socket| {
        handle_socket(state, conversation_id, user_id, "user".to_string(), socket)
    }))
}

pub async fn admin_socket(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<impl IntoResponse, (axum::http::StatusCode, axum::Json<serde_json::Value>)> {
    let ticket = query
        .get("ticket")
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| unauthorized("missing support ticket"))?;
    let valid = state
        .admin_support_tickets
        .write()
        .await
        .remove(ticket)
        .is_some_and(|expires_at| expires_at > std::time::Instant::now());
    if !valid {
        return Err(unauthorized("invalid or expired support ticket"));
    }
    let pool = state
        .db
        .as_ref()
        .ok_or_else(|| internal("客服系统需要 PostgreSQL"))?;
    db::get_support_conversation(pool, &conversation_id)
        .await
        .map_err(|_| not_found("客服会话不存在"))?;
    Ok(ws.on_upgrade(move |socket| {
        handle_socket(
            state,
            conversation_id,
            "system-admin".to_string(),
            "admin".to_string(),
            socket,
        )
    }))
}

async fn handle_socket(
    state: AppState,
    conversation_id: String,
    sender_id: String,
    sender_type: String,
    socket: WebSocket,
) {
    let (mut sender, mut receiver) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let connection_id = Uuid::new_v4().to_string();
    state
        .support_connections
        .write()
        .await
        .entry(conversation_id.clone())
        .or_default()
        .insert(connection_id.clone(), tx.clone());

    let forward = tokio::spawn(async move {
        while let Some(message) = rx.recv().await {
            if sender.send(Message::Text(message)).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(Message::Text(text))) = receiver.next().await {
        let Ok(message) = serde_json::from_str::<ClientMessage>(&text) else {
            send_error(&tx, "消息格式不正确");
            continue;
        };
        let Some(pool) = state.db.as_ref() else {
            send_error(&tx, "客服系统需要 PostgreSQL");
            continue;
        };
        match message {
            ClientMessage::SendMessage {
                content,
                client_message_id,
            } => {
                let content = content.trim();
                if content.is_empty() || content.chars().count() > 2000 {
                    send_error(&tx, "消息不能为空且最多 2000 个字符");
                    continue;
                }
                match db::create_support_message(
                    pool,
                    &conversation_id,
                    &sender_type,
                    &sender_id,
                    content,
                    client_message_id.as_deref(),
                )
                .await
                {
                    Ok(message) => {
                        // 用户消息先显示，随后再等待AI回复。
                        broadcast_message(
                            &state,
                            &conversation_id,
                            message.clone(),
                        )
                        .await;

                        // 与HTTP入口使用相同的领取、保存和人工接管逻辑。
                        if crate::api::support_ai::reply_to_saved_message(
                            &state,
                            &conversation_id,
                            &message,
                        )
                        .await
                        .is_err()
                        {
                            send_error(
                                &tx,
                                "消息已保存，但AI回复未完成。请勿重复提交，可联系人工客服。",
                            );
                        }
                    }

                    Err(_) => send_error(&tx, "消息发送失败"),
                }
            }
            ClientMessage::MarkRead => {
                let _ = db::mark_support_read(pool, &conversation_id, &sender_type).await;
            }
        }
    }

    let mut connections = state.support_connections.write().await;
    if let Some(table_connections) = connections.get_mut(&conversation_id) {
        table_connections.remove(&connection_id);
        if table_connections.is_empty() {
            connections.remove(&conversation_id);
        }
    }
    forward.abort();
}

pub async fn broadcast_message(
    state: &AppState,
    conversation_id: &str,
    message: serde_json::Value,
) {
    let payload = serde_json::json!({ "type": "message_created", "message": message }).to_string();
    {
        let connections = state.support_connections.read().await;
        if let Some(connections) = connections.get(conversation_id) {
            for sender in connections.values() {
                let _ = sender.send(payload.clone());
            }
        }
    }

    // 消息导致转人工、人工接管或恢复AI时，顺带推送当前状态，不使用定时轮询。
    broadcast_conversation(state, conversation_id).await;
}

// 仅向已经通过会话权限校验的连接推送状态，不包含管理员专用字段。
pub async fn broadcast_conversation(state: &AppState, conversation_id: &str) {
    let Some(pool) = state.db.as_ref() else { return };
    match db::get_support_conversation(pool, conversation_id).await {
        Ok(mut conversation) => {
            if let Some(fields) = conversation.as_object_mut() {
                fields.remove("username");
                fields.remove("nickname");
                fields.remove("chips");
            }
            let payload = serde_json::json!({
                "type": "conversation_updated",
                "conversation": conversation,
            }).to_string();
            let connections = state.support_connections.read().await;
            if let Some(connections) = connections.get(conversation_id) {
                for sender in connections.values() {
                    let _ = sender.send(payload.clone());
                }
            }
        }
        Err(_) => tracing::warn!(%conversation_id, "Support status push unavailable"),
    }
}

fn send_error(sender: &mpsc::UnboundedSender<String>, message: &str) {
    let _ = sender.send(serde_json::json!({ "type": "error", "message": message }).to_string());
}

fn unauthorized(message: &str) -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    (
        axum::http::StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({ "detail": message })),
    )
}
fn not_found(message: &str) -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    (
        axum::http::StatusCode::NOT_FOUND,
        axum::Json(serde_json::json!({ "detail": message })),
    )
}
fn internal(message: &str) -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    (
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        axum::Json(serde_json::json!({ "detail": message })),
    )
}
