//! Documentation comment.

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    response::IntoResponse,
};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use rand::{seq::SliceRandom, Rng};
use serde::Deserialize;
use std::{collections::HashMap, time::Duration};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    api::auth::{self, User},
    db,
    money::format_chips,
    poker::{
        cards::Card,
        engine::{PlayerState, PokerEngine},
        hand_evaluator::{evaluate_hand, rank_value},
    },
    state::{AppState, BotTableConfig},
};

const RESTART_HAND_VISIBLE_COUNTDOWN_SECONDS: f64 = 5.0;
const REBUY_DECISION_TIMEOUT_SECONDS: u64 = 10;
const SETTLEMENT_SHOWDOWN_CARD_FLIP_SECONDS: f64 = 0.850;
const SETTLEMENT_SHOWDOWN_HIGHLIGHT_WAIT_SECONDS: f64 = 1.000;
const SETTLEMENT_SHOWDOWN_HIGHLIGHT_SECONDS: f64 = 0.720;
const SETTLEMENT_SHOWDOWN_POT_WAIT_SECONDS: f64 = 1.000;
const SETTLEMENT_BOARD_RUNOUT_DELAY_SECONDS: f64 = 1.350;
const SETTLEMENT_BOARD_REVEAL_SECONDS: f64 = 1.500;
const SETTLEMENT_AWARD_INITIAL_DELAY_SECONDS: f64 = 0.160;
const SETTLEMENT_POT_DISPLAY_LEAD_SECONDS: f64 = 0.240;
const SETTLEMENT_STACK_BOOST_DELAY_SECONDS: f64 = 1.640;
const SETTLEMENT_STACK_BOOST_SECONDS: f64 = 1.240;
const SETTLEMENT_AWARD_STEP_SECONDS: f64 = 3.470;
const SETTLEMENT_RESULT_WAIT_SECONDS: f64 = 1.000;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMessage {
    JoinTable {
        #[serde(default)]
        player_id: Option<String>,
        buy_in: i64,
        display_name: Option<String>,
    },
    Act {
        #[serde(default)]
        player_id: Option<String>,
        action: String,
        amount: Option<i64>,
    },
    LeaveTable {
        #[serde(default)]
        player_id: Option<String>,
    },
    Reconnect {
        #[serde(default)]
        player_id: Option<String>,
    },
    StateSync {
        #[serde(default)]
        player_id: Option<String>,
    },
    Rebuy {
        #[serde(default)]
        player_id: Option<String>,
        #[serde(default)]
        buy_in: Option<i64>,
    },
    TimeoutAction,
    StartNextHand,
}

pub async fn table_socket(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<impl IntoResponse, (axum::http::StatusCode, axum::Json<serde_json::Value>)> {
    let token = query
        .get("token")
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| socket_unauthorized("missing WebSocket token"))?;
    let user_id = auth::resolve_token(&state, token)
        .await
        .ok_or_else(|| socket_unauthorized("invalid or expired WebSocket token"))?;
    tracing::info!(
        event = "websocket_upgrade_requested",
        table_id = %table_id,
        user_id = %user_id,
        "websocket upgrade requested"
    );
    Ok(ws.on_upgrade(move |socket| handle_socket(state, table_id, user_id, socket)))
}

async fn handle_socket(
    state: AppState,
    table_id: String,
    authenticated_user_id: String,
    socket: WebSocket,
) {
    let (mut sender, mut receiver) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let mut bound_player_id: Option<String> = None;

    {
        let mut connections = state.connections.write().await;
        connections.entry(table_id.clone()).or_default();
    }

    let forward = tokio::spawn(async move {
        while let Some(message) = rx.recv().await {
            if sender.send(Message::Text(message)).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(message)) = receiver.next().await {
        let Message::Text(text) = message else {
            continue;
        };
        let parsed = serde_json::from_str::<ClientMessage>(text.as_str());
        match parsed {
            Ok(ClientMessage::JoinTable {
                player_id: _client_player_id,
                buy_in,
                display_name,
            }) => {
                let player_id = authenticated_user_id.clone();
                let mut engine = ensure_table(&state, &table_id).await;
                ensure_bot_player(&state, &table_id, &mut engine).await;
                let already_seated = engine.get_player(&player_id).is_some();
                if !already_seated && buy_in <= 0 {
                    send_socket_error(&tx, &table_id, "buy_in must be greater than 0");
                    continue;
                }
                let minimum_buy_in = table_min_buy_in_amount(&engine);
                let maximum_buy_in = table_max_buy_in_amount(&engine);
                if !already_seated && (buy_in < minimum_buy_in || buy_in > maximum_buy_in) {
                    send_socket_error(
                        &tx,
                        &table_id,
                        &format!(
                            "buy_in must be between {} and {}",
                            format_chips(minimum_buy_in),
                            format_chips(maximum_buy_in)
                        ),
                    );
                    continue;
                }
                if !already_seated && engine.players.len() >= engine.max_players {
                    send_socket_error(&tx, &table_id, "table is full");
                    continue;
                }
                let account_user = if already_seated {
                    get_user_by_id(&state, &player_id).await
                } else {
                    match debit_user_chips_with_ledger(
                        &state,
                        &player_id,
                        buy_in,
                        "table_buy_in",
                        Some(table_id.clone()),
                        engine.hand_id.clone(),
                        Some("buy in to poker table".to_string()),
                    )
                    .await
                    {
                        Ok(user) => Some(user),
                        Err(message) => {
                            send_socket_error(&tx, &table_id, &message);
                            continue;
                        }
                    }
                };
                let safe_display_name = get_user_by_id(&state, &player_id)
                    .await
                    .map(|user| user.nickname)
                    .filter(|name| !name.trim().is_empty())
                    .or(display_name);
                engine.join_table(player_id.clone(), safe_display_name, buy_in);
                tracing::info!(
                    event = "table_joined",
                    table_id = %table_id,
                    user_id = %player_id,
                    buy_in,
                    "player joined table"
                );
                let scheduled = sync_initial_hand_start(&mut engine);
                let restart_scheduled = sync_restart_hand_start_after(&mut engine, 5.0);
                bind_connection(&state, &table_id, &player_id, tx.clone()).await;
                bound_player_id = Some(player_id.clone());
                let joined_player = engine.get_player(&player_id).cloned();
                let joined_name = joined_player
                    .as_ref()
                    .map(|player| player.display_name.clone())
                    .unwrap_or_else(|| player_id.clone());
                send_personal_message(
                    &state,
                    &table_id,
                    &player_id,
                    serde_json::json!({
                        "type": "table_joined",
                        "table_id": table_id.clone(),
                        "player_id": player_id,
                        "display_name": joined_name,
                        "account": account_user.as_ref().map(public_account),
                        "state": engine.get_private_state_snapshot(&player_id)
                    }),
                )
                .await;
                broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                    serde_json::json!({
                        "type": "state_sync",
                        "table_id": table_id.clone(),
                        "player_id": viewer_id,
                        "state": engine.get_private_state_snapshot(viewer_id)
                    })
                })
                .await;
                if let Some(generation) = scheduled {
                    spawn_initial_hand_start_task(state.clone(), table_id.clone(), generation);
                }
                if let Some((generation, delay_seconds)) = restart_scheduled {
                    spawn_restart_hand_start_task_after(
                        state.clone(),
                        table_id.clone(),
                        generation,
                        delay_seconds,
                    );
                }
                save_engine(&state, &table_id, engine).await;
                schedule_expert_fallback(state.clone(), table_id.clone());
                schedule_bot_lifecycle(state.clone(), table_id.clone());
            }
            Ok(ClientMessage::Act {
                player_id: _client_player_id,
                action,
                amount,
            }) => {
                let Some(player_id) = bound_player_id.clone() else {
                    send_socket_error(&tx, &table_id, "join the table before acting");
                    continue;
                };
                let mut engine = ensure_table(&state, &table_id).await;
                let result = engine.apply_action(player_id, action, amount);
                tracing::info!(
                    event = "table_action_applied",
                    table_id = %table_id,
                    user_id = %result.actor,
                    action = %result.action,
                    amount = result.amount,
                    hand_complete = result.hand_complete,
                    "table action applied"
                );
                if let Some(record) = engine.take_finished_hand_record() {
                    persist_finished_hand(&state, record).await;
                }
                auto_rebuy_bot(&state, &table_id, &mut engine).await;
                let scheduled = sync_initial_hand_start(&mut engine);
                let restart_scheduled = sync_restart_hand_start(&mut engine);
                let should_schedule_timeout = engine.hand_active && engine.acting_seat.is_some();
                let timeout_generation = engine.action_timeout_generation;
                broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                    serde_json::json!({
                        "type": "action_applied",
                        "table_id": table_id.clone(),
                        "result": {
                            "action": result.action,
                            "amount": result.amount,
                            "actor": result.actor,
                            "actor_display_name": result.actor_display_name,
                            "street": result.street,
                            "next_to_act": result.next_to_act,
                            "hand_complete": result.hand_complete,
                            "is_timeout": false
                        },
                        "state": engine.get_private_state_snapshot(viewer_id)
                    })
                })
                .await;
                if let Some(generation) = scheduled {
                    spawn_initial_hand_start_task(state.clone(), table_id.clone(), generation);
                }
                if let Some((generation, delay_seconds)) = restart_scheduled {
                    spawn_restart_hand_start_task_after(
                        state.clone(),
                        table_id.clone(),
                        generation,
                        delay_seconds,
                    );
                }
                if should_schedule_timeout {
                    schedule_action_timeout_task(
                        state.clone(),
                        table_id.clone(),
                        timeout_generation,
                    );
                }
                schedule_bot_action_if_needed(state.clone(), table_id.clone(), &engine);
                schedule_rebuy_decision_timeout_if_needed(state.clone(), table_id.clone(), &engine);
                save_engine(&state, &table_id, engine).await;
            }
            Ok(ClientMessage::LeaveTable {
                player_id: _client_player_id,
            }) => {
                let Some(player_id) = bound_player_id.clone() else {
                    send_socket_error(&tx, &table_id, "join the table before leaving");
                    continue;
                };
                let mut engine = ensure_table(&state, &table_id).await;
                let Some(leaving_player) = engine.get_player(&player_id).cloned() else {
                    send_socket_error(&tx, &table_id, "player is not seated at this table");
                    continue;
                };
                let previous_acting_seat = engine.acting_seat;
                let returned_player = engine.leave_table(&player_id);
                refund_table_stack(
                    &state,
                    &table_id,
                    engine.hand_id.clone(),
                    &returned_player,
                    "cash out from poker table",
                )
                .await;
                unbind_connection(&state, &table_id, &player_id).await;
                if bound_player_id.as_deref() == Some(player_id.as_str()) {
                    bound_player_id = None;
                }
                let empty_table = engine.players.is_empty();
                let bot_table = state.bot_tables.read().await.contains_key(&table_id);
                if bot_table
                    && !player_id.starts_with("bot:")
                    && !engine.players.iter().any(|player| !player.player_id.starts_with("bot:"))
                {
                    remove_table(&state, &table_id).await;
                    continue;
                }
                let scheduled = sync_initial_hand_start(&mut engine);
                if let Some(record) = engine.take_finished_hand_record() {
                    persist_finished_hand(&state, record).await;
                }
                if empty_table {
                    remove_table(&state, &table_id).await;
                } else {
                    let restart_scheduled = sync_restart_hand_start(&mut engine);
                    broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                        serde_json::json!({
                            "type": "player_left",
                            "table_id": table_id.clone(),
                            "player_id": player_id,
                            "display_name": leaving_player.display_name,
                            "state": engine.get_private_state_snapshot(viewer_id)
                        })
                    })
                    .await;
                    if let Some(generation) = scheduled {
                        spawn_initial_hand_start_task(state.clone(), table_id.clone(), generation);
                    }
                    if let Some((generation, delay_seconds)) = restart_scheduled {
                        spawn_restart_hand_start_task_after(
                            state.clone(),
                            table_id.clone(),
                            generation,
                            delay_seconds,
                        );
                    }
                    if engine.hand_active
                        && engine.acting_seat.is_some()
                        && engine.acting_seat != previous_acting_seat
                    {
                        schedule_action_timeout_task(
                            state.clone(),
                            table_id.clone(),
                            engine.action_timeout_generation,
                        );
                    }
                    save_engine(&state, &table_id, engine).await;
                }
                if !empty_table {
                    let engine = ensure_table(&state, &table_id).await;
                    schedule_rebuy_decision_timeout_if_needed(
                        state.clone(),
                        table_id.clone(),
                        &engine,
                    );
                }
            }
            Ok(ClientMessage::Reconnect {
                player_id: _client_player_id,
            }) => {
                let player_id = authenticated_user_id.clone();
                let mut engine = ensure_table(&state, &table_id).await;
                if engine.get_player(&player_id).is_none() {
                    send_socket_error(&tx, &table_id, "player is not seated at this table");
                    continue;
                }
                engine.reconnect_player(player_id.clone());
                bind_connection(&state, &table_id, &player_id, tx.clone()).await;
                bound_player_id = Some(player_id.clone());
                send_personal_message(
                    &state,
                    &table_id,
                    &player_id,
                    serde_json::json!({
                        "type": "state_sync",
                        "table_id": table_id.clone(),
                        "player_id": player_id,
                        "state": engine.get_private_state_snapshot(&player_id)
                    }),
                )
                .await;
                save_engine(&state, &table_id, engine).await;
            }
            Ok(ClientMessage::Rebuy {
                player_id: _client_player_id,
                buy_in: requested_buy_in,
            }) => {
                let Some(player_id) = bound_player_id.clone() else {
                    send_socket_error(&tx, &table_id, "join the table before rebuying");
                    continue;
                };
                let mut engine = ensure_table(&state, &table_id).await;
                let Some(player) = engine.get_player(&player_id).cloned() else {
                    send_socket_error(&tx, &table_id, "player is not seated at this table");
                    continue;
                };
                if !engine.players_awaiting_rebuy().contains(&player_id) {
                    send_socket_error(&tx, &table_id, "player does not need rebuy");
                    continue;
                }
                let minimum_buy_in = table_min_buy_in_amount(&engine);
                let maximum_buy_in = table_max_buy_in_amount(&engine);
                let buy_in = requested_buy_in.unwrap_or(minimum_buy_in);
                if buy_in < minimum_buy_in
                    || buy_in > maximum_buy_in
                    || buy_in % engine.big_blind != 0
                {
                    send_socket_error(
                        &tx,
                        &table_id,
                        "rebuy must be between 20BB and 100BB in big-blind increments",
                    );
                    continue;
                }
                let debit_result = debit_user_chips_with_ledger(
                    &state,
                    &player_id,
                    buy_in,
                    "table_rebuy",
                    Some(table_id.clone()),
                    engine.hand_id.clone(),
                    Some("rebuy after busting from poker table".to_string()),
                )
                .await;
                match debit_result {
                    Ok(user) => {
                        engine.rebuy_player(&player_id, buy_in);
                        let restart_scheduled = sync_restart_hand_start_after(
                            &mut engine,
                            RESTART_HAND_VISIBLE_COUNTDOWN_SECONDS,
                        );
                        send_personal_message(
                            &state,
                            &table_id,
                            &player_id,
                            serde_json::json!({
                                "type": "rebuy_succeeded",
                                "table_id": table_id.clone(),
                                "player_id": player_id,
                                "buy_in": buy_in,
                                "account": public_account(&user),
                                "state": engine.get_private_state_snapshot(&player_id)
                            }),
                        )
                        .await;
                        broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                            serde_json::json!({
                                "type": "state_sync",
                                "table_id": table_id.clone(),
                                "player_id": viewer_id,
                                "state": engine.get_private_state_snapshot(viewer_id)
                            })
                        })
                        .await;
                        if let Some((generation, delay_seconds)) = restart_scheduled {
                            spawn_restart_hand_start_task_after(
                                state.clone(),
                                table_id.clone(),
                                generation,
                                delay_seconds,
                            );
                        }
                        save_engine(&state, &table_id, engine).await;
                    }
                    Err(message) => {
                        send_rebuy_failed(
                            &tx,
                            &table_id,
                            &player_id,
                            &message,
                            get_user_by_id(&state, &player_id).await,
                        );
                        let previous_acting_seat = engine.acting_seat;
                        let _ = engine.leave_table(&player_id);
                        unbind_connection(&state, &table_id, &player_id).await;
                        if bound_player_id.as_deref() == Some(player_id.as_str()) {
                            bound_player_id = None;
                        }
                        let empty_table = engine.players.is_empty();
                        if empty_table {
                            remove_table(&state, &table_id).await;
                        } else {
                            let restart_scheduled = sync_restart_hand_start_after(
                                &mut engine,
                                RESTART_HAND_VISIBLE_COUNTDOWN_SECONDS,
                            );
                            broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                                serde_json::json!({
                                    "type": "player_left",
                                    "table_id": table_id.clone(),
                                    "player_id": player_id,
                                    "display_name": player.display_name,
                                    "state": engine.get_private_state_snapshot(viewer_id)
                                })
                            })
                            .await;
                            if let Some((generation, delay_seconds)) = restart_scheduled {
                                spawn_restart_hand_start_task_after(
                                    state.clone(),
                                    table_id.clone(),
                                    generation,
                                    delay_seconds,
                                );
                            }
                            if engine.hand_active
                                && engine.acting_seat.is_some()
                                && engine.acting_seat != previous_acting_seat
                            {
                                schedule_action_timeout_task(
                                    state.clone(),
                                    table_id.clone(),
                                    engine.action_timeout_generation,
                                );
                            }
                            save_engine(&state, &table_id, engine).await;
                        }
                    }
                }
            }
            Ok(ClientMessage::StateSync {
                player_id: _client_player_id,
            }) => {
                let Some(player_id) = bound_player_id.clone() else {
                    send_socket_error(&tx, &table_id, "join the table before syncing state");
                    continue;
                };
                let engine = ensure_table(&state, &table_id).await;
                send_personal_message(
                    &state,
                    &table_id,
                    &player_id,
                    serde_json::json!({
                        "type": "state_sync",
                        "table_id": table_id.clone(),
                        "player_id": player_id,
                        "state": engine.get_private_state_snapshot(&player_id)
                    }),
                )
                .await;
            }
            Ok(ClientMessage::TimeoutAction) => {
                if bound_player_id.is_none() {
                    send_socket_error(&tx, &table_id, "join the table before acting");
                    continue;
                }
                let mut engine = ensure_table(&state, &table_id).await;
                let result = engine.apply_timeout_action();
                if let Some(record) = engine.take_finished_hand_record() {
                    persist_finished_hand(&state, record).await;
                }
                auto_rebuy_bot(&state, &table_id, &mut engine).await;
                let scheduled = sync_initial_hand_start(&mut engine);
                let restart_scheduled = sync_restart_hand_start(&mut engine);
                let should_schedule_timeout = engine.hand_active && engine.acting_seat.is_some();
                let timeout_generation = engine.action_timeout_generation;
                broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                    serde_json::json!({
                        "type": "action_applied",
                        "table_id": table_id.clone(),
                        "result": {
                            "action": result.action,
                            "amount": result.amount,
                            "actor": result.actor,
                            "actor_display_name": result.actor_display_name,
                            "street": result.street,
                            "next_to_act": result.next_to_act,
                            "hand_complete": result.hand_complete,
                            "is_timeout": true
                        },
                        "state": engine.get_private_state_snapshot(viewer_id)
                    })
                })
                .await;
                save_engine(&state, &table_id, engine).await;
                if let Some(generation) = scheduled {
                    spawn_initial_hand_start_task(state.clone(), table_id.clone(), generation);
                }
                if let Some((generation, delay_seconds)) = restart_scheduled {
                    spawn_restart_hand_start_task_after(
                        state.clone(),
                        table_id.clone(),
                        generation,
                        delay_seconds,
                    );
                }
                let engine = ensure_table(&state, &table_id).await;
                if should_schedule_timeout {
                    schedule_action_timeout_task(
                        state.clone(),
                        table_id.clone(),
                        timeout_generation,
                    );
                }
                schedule_rebuy_decision_timeout_if_needed(state.clone(), table_id.clone(), &engine);
            }
            Ok(ClientMessage::StartNextHand) => {
                if bound_player_id.is_none() {
                    send_socket_error(&tx, &table_id, "join the table before starting a hand");
                    continue;
                }
                let mut engine = ensure_table(&state, &table_id).await;
                if !engine.hand_active && !engine.has_players_awaiting_rebuy() {
                    engine.start_hand();
                    broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                        serde_json::json!({
                            "type": "hand_started",
                            "table_id": table_id.clone(),
                            "state": engine.get_private_state_snapshot(viewer_id)
                        })
                    })
                    .await;
                    schedule_action_timeout_task(
                        state.clone(),
                        table_id.clone(),
                        engine.action_timeout_generation,
                    );
                }
                save_engine(&state, &table_id, engine).await;
            }
            Err(err) => {
                let _ = tx.send(
                    serde_json::to_string(&serde_json::json!({
                        "type": "error",
                        "table_id": table_id.clone(),
                        "message": err.to_string()
                    }))
                    .unwrap(),
                );
            }
        }
    }

    if let Some(player_id) = bound_player_id {
        handle_player_socket_closed(state.clone(), table_id.clone(), player_id).await;
    }

    forward.abort();
}

fn socket_unauthorized(message: &str) -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    (
        axum::http::StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({ "detail": message })),
    )
}

async fn ensure_bot_player(state: &AppState, table_id: &str, engine: &mut PokerEngine) {
    let config = state.bot_tables.read().await.get(table_id).cloned();
    let Some(config) = config else {
        return;
    };
    for (index, bot_id) in config.bot_ids.iter().enumerate() {
        if engine.get_player(bot_id).is_none() {
            let bot_buy_in = engine.big_blind.saturating_mul(100);
            let display_name = random_english_bot_name(index);
            engine.join_table(bot_id.clone(), Some(display_name), bot_buy_in);
            let now = std::time::Instant::now();
            let mut bot_tables = state.bot_tables.write().await;
            if let Some(config) = bot_tables.get_mut(table_id) {
                config.bot_joined_at.insert(bot_id.clone(), now);
                config
                    .bot_exit_at
                    .insert(bot_id.clone(), now + random_bot_exit_delay());
                config.bot_exit_checked.remove(bot_id);
                if config.next_bot_join_at.is_none() {
                    config.next_bot_join_at = Some(now + random_bot_join_delay());
                }
            }
        }
    }
}

fn random_english_bot_name(index: usize) -> String {
    const NAMES: &[&str] = &[
        "Alex", "Blake", "Casey", "Dylan", "Ethan", "Finn", "Jack", "Logan", "Mason", "Noah",
        "Owen", "Ryan", "Sam", "Theo", "Wyatt", "Avery", "Charlie", "Jordan", "Taylor", "Morgan",
    ];
    let mut rng = rand::thread_rng();
    let name = NAMES.choose(&mut rng).copied().unwrap_or("Alex");
    format!("{}{}", name, index.saturating_add(1))
}

fn random_bot_join_delay() -> Duration {
    let mut rng = rand::thread_rng();
    Duration::from_secs(rng.gen_range(180..=300))
}

fn random_bot_exit_delay() -> Duration {
    let mut rng = rand::thread_rng();
    Duration::from_secs(rng.gen_range(240..=600))
}

fn schedule_bot_lifecycle(state: AppState, table_id: String) {
    tokio::spawn(async move {
        let should_start = {
            let mut configs = state.bot_tables.write().await;
            let Some(config) = configs.get_mut(&table_id) else {
                return;
            };
            if config.lifecycle_started {
                false
            } else {
                config.lifecycle_started = true;
                true
            }
        };
        if !should_start {
            return;
        }
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if !run_bot_lifecycle_tick(&state, &table_id).await {
                break;
            }
        }
    });
}

async fn run_bot_lifecycle_tick(state: &AppState, table_id: &str) -> bool {
    let now = std::time::Instant::now();
    let config_snapshot = {
        let configs = state.bot_tables.read().await;
        let Some(config) = configs.get(table_id) else {
            return false;
        };
        config.clone()
    };

    let mut bot_left: Option<PlayerState> = None;
    let mut joined_bot_id: Option<String> = None;
    let mut bot_exit_checked: Option<(String, bool)> = None;
    let snapshot = {
        let mut tables = state.tables.write().await;
        let Some(engine) = tables.get_mut(table_id) else {
            return false;
        };

        let real_count = engine
            .players
            .iter()
            .filter(|player| !player.player_id.starts_with("bot:"))
            .count();
        let bot_count = engine
            .players
            .iter()
            .filter(|player| player.player_id.starts_with("bot:"))
            .count();

        if let Some(bot_id) = engine
            .players
            .iter()
            .filter(|player| player.player_id.starts_with("bot:"))
            .find(|player| {
                config_snapshot
                    .bot_exit_at
                    .get(&player.player_id)
                    .is_some_and(|deadline| *deadline <= now)
                    && !config_snapshot.bot_exit_checked.contains(&player.player_id)
            })
            .map(|player| player.player_id.clone())
        {
            let should_leave = !engine.hand_active
                && rand::thread_rng().gen_bool(0.5)
                && !(real_count == 1 && bot_count <= 1);
            bot_exit_checked = Some((bot_id.clone(), should_leave));
            if should_leave {
                bot_left = Some(engine.leave_table(&bot_id));
            }
        }

        let has_open_seat = engine.players.len() < engine.max_players;
        let join_due = config_snapshot
            .next_bot_join_at
            .is_some_and(|deadline| deadline <= now);
        let must_keep_companion = real_count == 1 && bot_count == 0;
        if has_open_seat && (join_due || must_keep_companion) {
            let bot_id = format!("bot:{}", Uuid::new_v4().simple());
            let buy_in = engine.big_blind.saturating_mul(100);
            engine.join_table(
                bot_id.clone(),
                Some(random_english_bot_name(bot_count)),
                buy_in,
            );
            joined_bot_id = Some(bot_id);
        }
        engine.clone()
    };

    {
        let mut configs = state.bot_tables.write().await;
        let Some(config) = configs.get_mut(table_id) else {
            return false;
        };
        if let Some(player) = bot_left.as_ref() {
            config.bot_ids.retain(|id| id != &player.player_id);
            config.bot_joined_at.remove(&player.player_id);
            config.bot_exit_at.remove(&player.player_id);
            config.bot_exit_checked.remove(&player.player_id);
        }
        if let Some((bot_id, should_leave)) = bot_exit_checked.as_ref() {
            if !should_leave {
                config.bot_exit_checked.insert(bot_id.clone());
                config
                    .bot_exit_at
                    .insert(bot_id.clone(), now + random_bot_exit_delay());
            }
        }
        if let Some(bot_id) = joined_bot_id.as_ref() {
            config.bot_ids.push(bot_id.clone());
            config.bot_joined_at.insert(bot_id.clone(), now);
            config
                .bot_exit_at
                .insert(bot_id.clone(), now + random_bot_exit_delay());
            config.bot_exit_checked.remove(bot_id);
        }
        if config.next_bot_join_at.is_none()
            || config
                .next_bot_join_at
                .is_some_and(|deadline| deadline <= now)
        {
            config.next_bot_join_at = Some(now + random_bot_join_delay());
        }
    }

    if let Some(player) = bot_left {
        broadcast_personalized(state, table_id, &snapshot, |viewer_id| {
            serde_json::json!({
                "type": "player_left",
                "table_id": table_id,
                "player_id": player.player_id,
                "display_name": player.display_name,
                "state": snapshot.get_private_state_snapshot(viewer_id)
            })
        })
        .await;
    }
    if joined_bot_id.is_some() {
        broadcast_personalized(state, table_id, &snapshot, |viewer_id| {
            serde_json::json!({
                "type": "state_sync",
                "table_id": table_id,
                "player_id": viewer_id,
                "state": snapshot.get_private_state_snapshot(viewer_id)
            })
        })
        .await;
    }
    schedule_bot_action_if_needed(state.clone(), table_id.to_string(), &snapshot);
    save_engine(state, table_id, snapshot).await;
    true
}

fn schedule_expert_fallback(state: AppState, table_id: String) {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;

        let bot_id = format!("bot:{}", Uuid::new_v4().simple());
        let bot_started_at = std::time::Instant::now();
        {
            let mut bot_tables = state.bot_tables.write().await;
            if bot_tables.contains_key(&table_id) {
                return;
            }
            bot_tables.insert(
                table_id.clone(),
                BotTableConfig {
                    bot_ids: vec![bot_id.clone()],
                    difficulty: "expert".to_string(),
                    bot_exit_checked: std::collections::HashSet::new(),
                    bot_joined_at: std::collections::HashMap::from([(
                        bot_id.clone(),
                        bot_started_at,
                    )]),
                    bot_exit_at: std::collections::HashMap::from([(
                        bot_id.clone(),
                        bot_started_at + random_bot_exit_delay(),
                    )]),
                    next_bot_join_at: Some(bot_started_at + random_bot_join_delay()),
                    lifecycle_started: false,
                },
            );
        }

        let fallback_result = {
            let mut tables = state.tables.write().await;
            if let Some(engine) = tables.get_mut(&table_id) {
                let real_players = engine
                    .players
                    .iter()
                    .filter(|player| !player.player_id.starts_with("bot:"))
                    .count();
                if real_players != 1 || engine.players.len() >= engine.max_players {
                    None
                } else {
                    let bot_buy_in = engine.big_blind.saturating_mul(100);
                    engine.join_table(bot_id, Some(random_english_bot_name(0)), bot_buy_in);
                    let scheduled = sync_initial_hand_start(engine);
                    let restart_scheduled = sync_restart_hand_start(engine);
                    Some((engine.clone(), scheduled, restart_scheduled))
                }
            } else {
                None
            }
        };

        let Some((engine, scheduled, restart_scheduled)) = fallback_result else {
            state.bot_tables.write().await.remove(&table_id);
            return;
        };

        broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
            serde_json::json!({
                "type": "state_sync",
                "table_id": table_id.clone(),
                "player_id": viewer_id,
                "state": engine.get_private_state_snapshot(viewer_id)
            })
        })
        .await;
        if let Some(generation) = scheduled {
            spawn_initial_hand_start_task(state.clone(), table_id.clone(), generation);
        }
        if let Some((generation, delay_seconds)) = restart_scheduled {
            spawn_restart_hand_start_task_after(
                state.clone(),
                table_id.clone(),
                generation,
                delay_seconds,
            );
        }
        schedule_bot_action_if_needed(state.clone(), table_id.clone(), &engine);
        save_engine(&state, &table_id, engine).await;
        schedule_bot_lifecycle(state.clone(), table_id.clone());
    });
}

async fn auto_rebuy_bot(state: &AppState, table_id: &str, engine: &mut PokerEngine) {
    let config = state.bot_tables.read().await.get(table_id).cloned();
    let Some(config) = config else {
        return;
    };
    for bot_id in config.bot_ids {
        let should_rebuy = engine
            .get_player(&bot_id)
            .map(|player| player.stack <= 0 && engine.settlement.is_some())
            .unwrap_or(false);
        if should_rebuy {
            // Bots wait briefly like real players before choosing a fresh stack.
            let wait_seconds = rand::thread_rng().gen_range(1..=3);
            let buy_in_blinds = rand::thread_rng().gen_range(20..=100);
            tokio::time::sleep(Duration::from_secs(wait_seconds)).await;
            let buy_in = engine.big_blind.saturating_mul(buy_in_blinds);
            let _ = engine.rebuy_player(&bot_id, buy_in);
        }
    }
}

fn choose_bot_action(
    engine: &PokerEngine,
    actor: &PlayerState,
    difficulty: &str,
) -> (String, Option<i64>) {
    let mut rng = rand::thread_rng();
    let facing_bet = actor.current_bet < engine.current_bet;
    let profile = bot_profile(difficulty, &actor.player_id);
    let strength = estimate_bot_hand_strength(engine, actor, profile.rollouts, &mut rng);
    let to_call = (engine.current_bet - actor.current_bet).max(0);
    let pot_after_call = (engine.calculate_total_pot_amount() + to_call).max(1);
    let pot_odds = if to_call > 0 {
        to_call as f64 / pot_after_call as f64
    } else {
        0.0
    };
    let position_pressure = active_opponent_count(engine, actor).saturating_sub(1) as f64 * 0.035;
    let in_late_position = engine.button_seat == Some(actor.seat_no);
    let opponent_pressure = engine
        .action_history
        .iter()
        .rev()
        .take(12)
        .filter(|item| item.player_id.as_deref() != Some(actor.player_id.as_str())
            && matches!(item.action.as_str(), "raise" | "bet"))
        .count() as f64
        * 0.012;
    let adjusted_strength = (strength + profile.bluff_bias - position_pressure
        + if in_late_position { 0.035 } else { -0.02 }
        - opponent_pressure.min(0.06))
        .clamp(0.0, 1.0);
    let raise_threshold = if facing_bet {
        profile.raise_vs_bet_threshold
    } else {
        profile.open_raise_threshold
    };
    let call_threshold = (pot_odds + profile.call_margin).clamp(0.06, 0.82);

    if facing_bet {
        let random_mistake = rng.gen_bool(profile.mistake_rate);
        if adjusted_strength < call_threshold && !random_mistake {
            return ("fold".to_string(), None);
        }
        if actor.stack > engine.min_raise && adjusted_strength >= raise_threshold {
            if let Some(target) = bot_raise_target(
                engine,
                actor,
                adjusted_strength,
                profile.aggression,
                &mut rng,
            ) {
                return ("raise".to_string(), Some(target));
            }
        }
        return ("call".to_string(), None);
    }

    if actor.stack > engine.min_raise
        && (adjusted_strength >= raise_threshold || rng.gen_bool(profile.steal_rate))
    {
        if let Some(target) = bot_raise_target(
            engine,
            actor,
            adjusted_strength,
            profile.aggression,
            &mut rng,
        ) {
            return ("bet".to_string(), Some(target));
        }
    }
    ("check".to_string(), None)
}

struct BotProfile {
    rollouts: usize,
    call_margin: f64,
    open_raise_threshold: f64,
    raise_vs_bet_threshold: f64,
    aggression: f64,
    bluff_bias: f64,
    steal_rate: f64,
    mistake_rate: f64,
}

fn bot_profile(difficulty: &str, bot_id: &str) -> BotProfile {
    let mut profile = match difficulty {
        "easy" => BotProfile {
            rollouts: 0,
            call_margin: 0.18,
            open_raise_threshold: 0.72,
            raise_vs_bet_threshold: 0.82,
            aggression: 0.55,
            bluff_bias: -0.08,
            steal_rate: 0.04,
            mistake_rate: 0.18,
        },
        "hard" => BotProfile {
            rollouts: 72,
            call_margin: 0.03,
            open_raise_threshold: 0.55,
            raise_vs_bet_threshold: 0.66,
            aggression: 1.15,
            bluff_bias: 0.04,
            steal_rate: 0.16,
            mistake_rate: 0.03,
        },
        "expert" => BotProfile {
            rollouts: 160,
            call_margin: -0.015,
            open_raise_threshold: 0.49,
            raise_vs_bet_threshold: 0.59,
            aggression: 1.36,
            bluff_bias: 0.07,
            steal_rate: 0.22,
            mistake_rate: 0.01,
        },
        _ => BotProfile {
            rollouts: 28,
            call_margin: 0.09,
            open_raise_threshold: 0.63,
            raise_vs_bet_threshold: 0.74,
            aggression: 0.86,
            bluff_bias: 0.0,
            steal_rate: 0.09,
            mistake_rate: 0.08,
        },
    };
    // Stable per-player style: tight, calling, aggressive, passive or balanced.
    let style = bot_id.bytes().fold(0u64, |hash, byte| hash.wrapping_mul(31).wrapping_add(byte as u64)) % 5;
    match style {
        0 => { profile.open_raise_threshold += 0.07; profile.call_margin += 0.06; }
        1 => { profile.call_margin -= 0.05; profile.raise_vs_bet_threshold += 0.06; }
        2 => { profile.open_raise_threshold -= 0.05; profile.aggression *= 1.15; }
        3 => { profile.raise_vs_bet_threshold += 0.08; profile.aggression *= 0.8; }
        _ => {}
    }
    profile
}

fn estimate_bot_hand_strength(
    engine: &PokerEngine,
    actor: &PlayerState,
    rollouts: usize,
    rng: &mut impl Rng,
) -> f64 {
    if actor.hole_cards.len() < 2 {
        return 0.0;
    }
    if engine.board.len() >= 3 {
        let made_hand_score = made_hand_strength(&actor.hole_cards, &engine.board);
        if rollouts == 0 {
            return made_hand_score;
        }
        return (made_hand_score * 0.45 + rollout_strength(engine, actor, rollouts, rng) * 0.55)
            .clamp(0.0, 1.0);
    }
    preflop_strength(&actor.hole_cards)
}

fn preflop_strength(hole_cards: &[Card]) -> f64 {
    let first = rank_value(&hole_cards[0].rank) as f64;
    let second = rank_value(&hole_cards[1].rank) as f64;
    let high = first.max(second);
    let low = first.min(second);
    let pair_bonus = if first == second { 0.32 } else { 0.0 };
    let suited_bonus = if hole_cards[0].suit == hole_cards[1].suit {
        0.06
    } else {
        0.0
    };
    let gap = (high - low - 1.0).max(0.0);
    let connector_bonus = if gap <= 1.0 {
        0.06
    } else if gap <= 3.0 {
        0.025
    } else {
        0.0
    };
    ((high / 14.0) * 0.48 + (low / 14.0) * 0.22 + pair_bonus + suited_bonus + connector_bonus
        - gap * 0.018)
        .clamp(0.05, 0.98)
}

fn made_hand_strength(hole_cards: &[Card], board: &[Card]) -> f64 {
    let mut cards = hole_cards.to_vec();
    cards.extend_from_slice(board);
    evaluate_hand(&cards)
        .map(|value| {
            let category_score = value.category as f64 / 8.0;
            let kicker_score = value.tiebreakers.first().copied().unwrap_or(2) as f64 / 14.0;
            (category_score * 0.78 + kicker_score * 0.22).clamp(0.0, 1.0)
        })
        .unwrap_or_else(|_| preflop_strength(hole_cards) * 0.72)
}

fn rollout_strength(
    engine: &PokerEngine,
    actor: &PlayerState,
    rollouts: usize,
    rng: &mut impl Rng,
) -> f64 {
    let opponents = active_opponent_count(engine, actor).max(1);
    let mut known = actor.hole_cards.clone();
    known.extend_from_slice(&engine.board);
    let mut available = engine
        .deck
        .iter()
        .filter(|card| !known.contains(card))
        .cloned()
        .collect::<Vec<_>>();
    if available.len() < (5usize.saturating_sub(engine.board.len())) + opponents * 2 {
        return made_hand_strength(&actor.hole_cards, &engine.board);
    }
    let mut wins = 0.0;
    for _ in 0..rollouts {
        available.shuffle(rng);
        let mut index = 0;
        let mut board = engine.board.clone();
        while board.len() < 5 {
            board.push(available[index].clone());
            index += 1;
        }
        let mut hero_cards = actor.hole_cards.clone();
        hero_cards.extend(board.clone());
        let Ok(hero) = evaluate_hand(&hero_cards) else {
            continue;
        };
        let mut best_result: f64 = 1.0;
        for _ in 0..opponents {
            let mut villain_cards = vec![available[index].clone(), available[index + 1].clone()];
            index += 2;
            villain_cards.extend(board.clone());
            let Ok(villain) = evaluate_hand(&villain_cards) else {
                continue;
            };
            if hero < villain {
                best_result = 0.0;
                break;
            }
            if hero == villain {
                best_result = best_result.min(0.5);
            }
        }
        wins += best_result;
    }
    (wins / rollouts.max(1) as f64).clamp(0.0, 1.0)
}

fn active_opponent_count(engine: &PokerEngine, actor: &PlayerState) -> usize {
    engine
        .players
        .iter()
        .filter(|player| {
            player.player_id != actor.player_id
                && player.status != "folded"
                && player.status != "waiting"
                && (player.stack > 0 || player.current_bet > 0)
        })
        .count()
}

fn bot_raise_target(
    engine: &PokerEngine,
    actor: &PlayerState,
    strength: f64,
    aggression: f64,
    rng: &mut impl Rng,
) -> Option<i64> {
    let pot = engine.calculate_total_pot_amount().max(engine.big_blind);
    let to_call = (engine.current_bet - actor.current_bet).max(0);
    let pressure = if strength > 0.82 {
        0.82
    } else if strength > 0.68 {
        0.58
    } else {
        0.38
    };
    let jitter = rng.gen_range(0.72..=1.32);
    let desired_total = engine.current_bet
        + engine.min_raise.max(
            ((pot as f64 * pressure * aggression * jitter).round() as i64).max(engine.big_blind),
        );
    let max_total = actor.current_bet + actor.stack;
    let min_total = engine.current_bet + engine.min_raise;
    let target = desired_total.max(min_total).min(max_total);
    if target > engine.current_bet && target > actor.current_bet + to_call {
        Some(target)
    } else {
        None
    }
}

fn bot_thinking_delay_ms(engine: &PokerEngine, actor: &PlayerState) -> u64 {
    let mut rng = rand::thread_rng();
    let to_call = (engine.current_bet - actor.current_bet).max(0);
    let base = if to_call > actor.stack / 3 {
        rng.gen_range(4_000..=8_000)
    } else if to_call > 0 {
        rng.gen_range(2_000..=5_000)
    } else {
        rng.gen_range(1_000..=3_500)
    };
    let seconds_available = engine.action_time_config().0 + actor.time_bank_remaining;
    base.min(((seconds_available - 2.0).max(1.0) * 1_000.0) as u64)
}

fn schedule_bot_action_if_needed(state: AppState, table_id: String, engine: &PokerEngine) {
    let Some(acting_seat) = engine.acting_seat else {
        return;
    };
    let Some(actor) = engine
        .players
        .iter()
        .find(|player| player.seat_no == acting_seat)
    else {
        return;
    };
    if !actor.player_id.starts_with("bot:") || !engine.hand_active {
        return;
    }
    let generation = engine.action_timeout_generation;
    // action_start_at 已经包含发牌动画的等待时间。机器人必须等到这个时刻之后再行动，
    // 否则开局或翻牌时会在玩家看到完整牌面前抢先下注。
    let action_delay_ms = engine
        .action_start_at
        .map(|start_at| ((start_at - chrono::Utc::now().timestamp_millis() as f64 / 1000.0)
            .max(0.0)
            * 1000.0) as u64)
        .unwrap_or(0)
        .saturating_add(bot_thinking_delay_ms(engine, actor));
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(action_delay_ms)).await;
        let maybe_result = {
            let mut tables = state.tables.write().await;
            let Some(engine) = tables.get_mut(&table_id) else {
                return;
            };
            if !engine.hand_active
                || engine.action_timeout_generation != generation
                || engine
                    .acting_seat
                    .and_then(|seat| engine.players.iter().find(|player| player.seat_no == seat))
                    .map(|player| !player.player_id.starts_with("bot:"))
                    .unwrap_or(true)
            {
                return;
            }
            let bot_id = engine
                .acting_seat
                .and_then(|seat| engine.players.iter().find(|player| player.seat_no == seat))
                .map(|player| player.player_id.clone())
                .unwrap_or_default();
            let difficulty = state
                .bot_tables
                .try_read()
                .ok()
                .and_then(|configs| {
                    configs
                        .get(&table_id)
                        .map(|config| config.difficulty.clone())
                })
                .unwrap_or_else(|| "normal".to_string());
            match engine.get_player(&bot_id).cloned() {
                Some(actor) => {
                    let (action, amount) = choose_bot_action(engine, &actor, &difficulty);
                    let result = engine.apply_action(bot_id, action, amount);
                    let record = engine.take_finished_hand_record();
                    let snapshot = engine.clone();
                    tables.insert(table_id.clone(), snapshot.clone());
                    Some((snapshot, result, record))
                }
                None => None,
            }
        };

        let Some((mut engine, result, record)) = maybe_result else {
            return;
        };
        if let Some(record) = record {
            persist_finished_hand(&state, record).await;
        }
        auto_rebuy_bot(&state, &table_id, &mut engine).await;
        let scheduled = sync_initial_hand_start(&mut engine);
        let restart_scheduled = sync_restart_hand_start(&mut engine);
        save_engine(&state, &table_id, engine.clone()).await;
        broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
            serde_json::json!({
                "type": "action_applied",
                "table_id": table_id.clone(),
                "result": {
                    "action": result.action,
                    "amount": result.amount,
                    "actor": result.actor,
                    "actor_display_name": result.actor_display_name,
                    "street": result.street,
                    "next_to_act": result.next_to_act,
                    "hand_complete": result.hand_complete,
                    "is_timeout": false
                },
                "state": engine.get_private_state_snapshot(viewer_id)
            })
        })
        .await;
        if let Some(generation) = scheduled {
            spawn_initial_hand_start_task(state.clone(), table_id.clone(), generation);
        }
        if let Some((generation, delay_seconds)) = restart_scheduled {
            spawn_restart_hand_start_task_after(
                state.clone(),
                table_id.clone(),
                generation,
                delay_seconds,
            );
        }
        if engine.hand_active && engine.acting_seat.is_some() {
            // Bot 行动会使 action_timeout_generation 递增，旧的超时任务随之失效。
            // 重新安排下一位玩家的超时任务，确保电脑房间的时间银行耗尽后
            // 由服务端自动执行过牌或弃牌。
            schedule_action_timeout_task(
                state.clone(),
                table_id.clone(),
                engine.action_timeout_generation,
            );
        }
        if engine.hand_active {
            schedule_bot_action_if_needed(state.clone(), table_id.clone(), &engine);
        }
    });
}

async fn ensure_table(state: &AppState, table_id: &str) -> PokerEngine {
    let mut tables = state.tables.write().await;
    let mut engine = tables
        .entry(table_id.to_string())
        .or_insert_with(|| PokerEngine::new(table_id.to_string(), 6, 10, 20))
        .clone();
    drop(tables);
    if let Some(pool) = state.db.as_ref() {
        let tier = match engine.big_blind {
            100 => "advanced",
            200 => "expert",
            _ => "beginner",
        };
        if let Ok((enabled, rate_bps, min_amount, max_amount)) =
            crate::db::get_rake_settings_for_tier(pool, tier).await
        {
            engine.set_rake_config(crate::poker::settlement::RakeConfig {
                enabled,
                rate_bps,
                min_amount,
                max_amount,
            });
        }
    }
    engine
}

fn sync_initial_hand_start(engine: &mut PokerEngine) -> Option<u64> {
    if engine.hand_active || engine.hand_id.is_some() {
        engine.clear_initial_hand_start();
        return None;
    }
    if engine.should_wait_for_initial_start() {
        return engine
            .begin_initial_hand_start()
            .map(|(generation, _deadline)| generation);
    }
    engine.clear_initial_hand_start();
    None
}

fn sync_restart_hand_start(engine: &mut PokerEngine) -> Option<(u64, f64)> {
    sync_restart_hand_start_after(
        engine,
        settlement_award_animation_delay_seconds(engine) + RESTART_HAND_VISIBLE_COUNTDOWN_SECONDS,
    )
}

fn sync_restart_hand_start_after(
    engine: &mut PokerEngine,
    delay_seconds: f64,
) -> Option<(u64, f64)> {
    if engine.hand_active {
        engine.clear_restart_hand_start();
        return None;
    }
    if engine.should_wait_for_restart_hand_start() {
        return engine
            .begin_restart_hand_start_with_delay(delay_seconds)
            .map(|(generation, _deadline)| (generation, delay_seconds));
    }
    engine.clear_restart_hand_start();
    None
}

fn settlement_award_animation_delay_seconds(engine: &PokerEngine) -> f64 {
    let award_count = engine
        .settlement
        .as_ref()
        .map(|settlement| {
            settlement
                .awards
                .iter()
                .filter(|award| {
                    award.amount > 0 && award.payouts.values().any(|amount| *amount > 0)
                })
                .count()
        })
        .unwrap_or(0);
    if award_count == 0 {
        0.0
    } else {
        let reveal_seconds = engine
            .settlement
            .as_ref()
            .filter(|settlement| !settlement.winners.is_empty())
            .map(|_| {
                let winner_reveal_seconds = SETTLEMENT_SHOWDOWN_CARD_FLIP_SECONDS
                    + SETTLEMENT_SHOWDOWN_HIGHLIGHT_WAIT_SECONDS
                    + SETTLEMENT_SHOWDOWN_HIGHLIGHT_SECONDS
                    + SETTLEMENT_SHOWDOWN_POT_WAIT_SECONDS;
                let board_runout_seconds = SETTLEMENT_BOARD_RUNOUT_DELAY_SECONDS
                    + SETTLEMENT_BOARD_REVEAL_SECONDS
                    + SETTLEMENT_SHOWDOWN_HIGHLIGHT_WAIT_SECONDS
                    + SETTLEMENT_SHOWDOWN_HIGHLIGHT_SECONDS
                    + SETTLEMENT_SHOWDOWN_POT_WAIT_SECONDS;
                winner_reveal_seconds.max(board_runout_seconds)
            })
            .unwrap_or(0.0);
        reveal_seconds
            + SETTLEMENT_AWARD_INITIAL_DELAY_SECONDS
            + (award_count.saturating_sub(1)) as f64 * SETTLEMENT_AWARD_STEP_SECONDS
            + SETTLEMENT_POT_DISPLAY_LEAD_SECONDS
            + SETTLEMENT_STACK_BOOST_DELAY_SECONDS
            + SETTLEMENT_STACK_BOOST_SECONDS
            + SETTLEMENT_RESULT_WAIT_SECONDS
    }
}

fn spawn_initial_hand_start_task(state: AppState, table_id: String, generation: u64) {
    tokio::spawn(async move {
        let delay = {
            let tables = state.tables.read().await;
            let Some(engine) = tables.get(&table_id) else {
                return;
            };
            if engine.pending_initial_hand_start_generation != generation {
                return;
            }
            let Some(deadline_at) = engine.pending_initial_hand_start_at else {
                return;
            };
            Duration::from_secs_f64((deadline_at - now_epoch_seconds()).max(0.0))
        };
        tokio::time::sleep(delay).await;
        let maybe_engine = {
            let mut tables = state.tables.write().await;
            let Some(engine) = tables.get_mut(&table_id) else {
                return;
            };
            if engine.pending_initial_hand_start_generation != generation {
                return;
            }
            if engine.hand_active || engine.hand_id.is_some() {
                engine.clear_initial_hand_start();
                return;
            }
            if !engine.should_wait_for_initial_start() {
                engine.clear_initial_hand_start();
                return;
            }
            engine.clear_initial_hand_start();
            engine.start_hand();
            Some(engine.clone())
        };

        if let Some(engine) = maybe_engine {
            schedule_action_timeout_task(
                state.clone(),
                table_id.clone(),
                engine.action_timeout_generation,
            );
            broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                serde_json::json!({
                    "type": "hand_started",
                    "table_id": table_id.clone(),
                    "state": engine.get_private_state_snapshot(viewer_id)
                })
            })
            .await;
            schedule_bot_action_if_needed(state.clone(), table_id.clone(), &engine);
        }
    });
}

fn spawn_restart_hand_start_task_after(
    state: AppState,
    table_id: String,
    generation: u64,
    delay_seconds: f64,
) {
    tokio::spawn(async move {
        let delay = {
            let tables = state.tables.read().await;
            let Some(engine) = tables.get(&table_id) else {
                return;
            };
            if engine.pending_restart_hand_start_generation != generation {
                return;
            }
            engine
                .pending_restart_hand_start_at
                .map(|deadline_at| {
                    Duration::from_secs_f64((deadline_at - now_epoch_seconds()).max(0.0))
                })
                .unwrap_or_else(|| Duration::from_secs_f64(delay_seconds.max(0.0)))
        };
        tokio::time::sleep(delay).await;
        let maybe_engine = {
            let mut tables = state.tables.write().await;
            let Some(engine) = tables.get_mut(&table_id) else {
                return;
            };
            if engine.pending_restart_hand_start_generation != generation {
                return;
            }
            if engine.hand_active || engine.settlement.is_none() {
                engine.clear_restart_hand_start();
                return;
            }
            if !engine.should_wait_for_restart_hand_start() {
                engine.clear_restart_hand_start();
                return;
            }
            engine.clear_restart_hand_start();
            engine.start_hand();
            Some(engine.clone())
        };

        if let Some(engine) = maybe_engine {
            schedule_action_timeout_task(
                state.clone(),
                table_id.clone(),
                engine.action_timeout_generation,
            );
            broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                serde_json::json!({
                    "type": "hand_started",
                    "table_id": table_id.clone(),
                    "state": engine.get_private_state_snapshot(viewer_id)
                })
            })
            .await;
            schedule_bot_action_if_needed(state.clone(), table_id.clone(), &engine);
        }
    });
}

fn schedule_rebuy_decision_timeout_if_needed(
    state: AppState,
    table_id: String,
    engine: &PokerEngine,
) {
    let Some(hand_id) = engine.hand_id.clone() else {
        return;
    };
    if engine.players_awaiting_rebuy().is_empty() {
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(REBUY_DECISION_TIMEOUT_SECONDS)).await;
        let maybe_result = {
            let mut tables = state.tables.write().await;
            let Some(engine) = tables.get_mut(&table_id) else {
                return;
            };
            if engine.hand_active || engine.hand_id.as_deref() != Some(hand_id.as_str()) {
                return;
            }
            let leaving_players = engine
                .players_awaiting_rebuy()
                .into_iter()
                .filter_map(|player_id| engine.get_player(&player_id).cloned())
                .collect::<Vec<_>>();
            if leaving_players.is_empty() {
                return;
            }
            for player in &leaving_players {
                let _ = engine.leave_table(&player.player_id);
            }
            let restart_scheduled =
                sync_restart_hand_start_after(engine, RESTART_HAND_VISIBLE_COUNTDOWN_SECONDS);
            let snapshot = if engine.players.is_empty() {
                None
            } else {
                Some(engine.clone())
            };
            Some((leaving_players, snapshot, restart_scheduled))
        };

        let Some((leaving_players, maybe_engine, restart_scheduled)) = maybe_result else {
            return;
        };
        for player in &leaving_players {
            send_personal_message(
                &state,
                &table_id,
                &player.player_id,
                serde_json::json!({
                    "type": "rebuy_failed",
                    "table_id": table_id.clone(),
                    "player_id": player.player_id,
                    "message": "rebuy timeout"
                }),
            )
            .await;
            unbind_connection(&state, &table_id, &player.player_id).await;
        }
        if let Some(engine) = maybe_engine {
            for player in leaving_players {
                broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                    serde_json::json!({
                        "type": "player_left",
                        "table_id": table_id.clone(),
                        "player_id": player.player_id,
                        "display_name": player.display_name,
                        "state": engine.get_private_state_snapshot(viewer_id)
                    })
                })
                .await;
            }
            save_engine(&state, &table_id, engine).await;
            if let Some((generation, delay_seconds)) = restart_scheduled {
                spawn_restart_hand_start_task_after(
                    state.clone(),
                    table_id.clone(),
                    generation,
                    delay_seconds,
                );
            }
        } else {
            remove_table(&state, &table_id).await;
        }
    });
}

fn schedule_action_timeout_task(state: AppState, table_id: String, generation: u64) {
    tokio::spawn(async move {
        let delay = {
            let tables = state.tables.read().await;
            let Some(engine) = tables.get(&table_id) else {
                return;
            };
            if !engine.hand_active
                || engine.acting_seat.is_none()
                || engine.action_timeout_generation != generation
            {
                return;
            }
            let Some(deadline_at) = engine.action_deadline_at() else {
                return;
            };
            Duration::from_secs_f64((deadline_at - now_epoch_seconds()).max(0.0))
        };
        tokio::time::sleep(delay).await;
        let maybe_result = {
            let mut tables = state.tables.write().await;
            let Some(engine) = tables.get_mut(&table_id) else {
                return;
            };
            if !engine.hand_active || engine.acting_seat.is_none() {
                return;
            }
            if engine.action_timeout_generation != generation {
                return;
            }
            let result = engine.apply_timeout_action();
            let record = engine.take_finished_hand_record();
            let snapshot = engine.clone();
            tables.insert(table_id.clone(), snapshot.clone());
            Some((snapshot, result, record))
        };

        if let Some((engine, result, record)) = maybe_result {
            if let Some(record) = record {
                persist_finished_hand(&state, record).await;
            }
            let mut engine_for_resync = engine.clone();
            auto_rebuy_bot(&state, &table_id, &mut engine_for_resync).await;
            let scheduled = sync_initial_hand_start(&mut engine_for_resync);
            let restart_scheduled = sync_restart_hand_start(&mut engine_for_resync);
            save_engine(&state, &table_id, engine_for_resync.clone()).await;
            if let Some(generation) = scheduled {
                spawn_initial_hand_start_task(state.clone(), table_id.clone(), generation);
            }
            if let Some((generation, delay_seconds)) = restart_scheduled {
                spawn_restart_hand_start_task_after(
                    state.clone(),
                    table_id.clone(),
                    generation,
                    delay_seconds,
                );
            }
            if engine_for_resync.hand_active && engine_for_resync.acting_seat.is_some() {
                schedule_action_timeout_task(
                    state.clone(),
                    table_id.clone(),
                    engine_for_resync.action_timeout_generation,
                );
            }
            schedule_bot_action_if_needed(state.clone(), table_id.clone(), &engine_for_resync);
            schedule_rebuy_decision_timeout_if_needed(
                state.clone(),
                table_id.clone(),
                &engine_for_resync,
            );
            broadcast_personalized(&state, &table_id, &engine_for_resync, |viewer_id| {
                serde_json::json!({
                    "type": "action_applied",
                    "table_id": table_id.clone(),
                    "result": {
                        "action": result.action,
                        "amount": result.amount,
                        "actor": result.actor,
                        "actor_display_name": result.actor_display_name,
                        "street": result.street,
                        "next_to_act": result.next_to_act,
                        "hand_complete": result.hand_complete,
                        "is_timeout": true
                    },
                    "state": engine_for_resync.get_private_state_snapshot(viewer_id)
                })
            })
            .await;
        }
    });
}

fn schedule_disconnect_cleanup(
    state: AppState,
    table_id: String,
    player_id: String,
    delay_seconds: u64,
) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(delay_seconds)).await;
        let maybe_result = {
            let mut tables = state.tables.write().await;
            let Some(engine) = tables.get_mut(&table_id) else {
                return;
            };
            let Some(player) = engine
                .players
                .iter()
                .find(|player| player.player_id == player_id)
                .cloned()
            else {
                return;
            };
            if player.connected {
                return;
            }
            let previous_acting_seat = engine.acting_seat;
            let returned_player = engine.leave_table(&player_id);
            let record = engine.take_finished_hand_record();
            let scheduled = sync_initial_hand_start(engine);
            let restart_scheduled = sync_restart_hand_start(engine);
            let snapshot = if engine.players.is_empty() {
                None
            } else {
                Some(engine.clone())
            };
            Some((
                snapshot,
                record,
                previous_acting_seat,
                engine.action_timeout_generation,
                scheduled,
                restart_scheduled,
                returned_player,
            ))
        };

        if let Some((
            maybe_engine,
            record,
            previous_acting_seat,
            generation,
            scheduled,
            restart_scheduled,
            returned_player,
        )) = maybe_result
        {
            refund_table_stack(
                &state,
                &table_id,
                record.as_ref().map(|item| item.hand_id.clone()),
                &returned_player,
                "cash out after disconnect cleanup",
            )
            .await;
            if let Some(record) = record {
                persist_finished_hand(&state, record).await;
            }
            if let Some(engine) = maybe_engine {
                let _ = broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
                    serde_json::json!({
                        "type": "player_left",
                        "table_id": table_id.clone(),
                        "player_id": player_id,
                        "display_name": returned_player.display_name,
                        "state": engine.get_private_state_snapshot(viewer_id)
                    })
                })
                .await;
                save_engine(&state, &table_id, engine.clone()).await;
                if let Some(generation) = scheduled {
                    spawn_initial_hand_start_task(state.clone(), table_id.clone(), generation);
                }
                if let Some((generation, delay_seconds)) = restart_scheduled {
                    spawn_restart_hand_start_task_after(
                        state.clone(),
                        table_id.clone(),
                        generation,
                        delay_seconds,
                    );
                }
                if engine.hand_active
                    && engine.acting_seat.is_some()
                    && engine.acting_seat != previous_acting_seat
                {
                    schedule_action_timeout_task(state.clone(), table_id.clone(), generation);
                }
            } else {
                remove_table(&state, &table_id).await;
            }
        } else {
            remove_table(&state, &table_id).await;
        }
    });
}

fn should_cleanup_busted_disconnected_player(engine: &PokerEngine, player_id: &str) -> bool {
    !engine.hand_active
        && engine.settlement.is_some()
        && engine
            .get_player(player_id)
            .is_some_and(|player| !player.connected && player.stack <= 0)
}

async fn remove_table(state: &AppState, table_id: &str) {
    {
        let mut tables = state.tables.write().await;
        tables.remove(table_id);
    }
    {
        let mut connections = state.connections.write().await;
        connections.remove(table_id);
    }
    state.bot_tables.write().await.remove(table_id);
}

async fn get_user_by_id(state: &AppState, user_id: &str) -> Option<User> {
    if let Some(pool) = state.db.as_ref() {
        match db::get_user_by_id(pool, user_id).await {
            Ok(Some(user)) => {
                sync_username_user(state, &user).await;
                return Some(user);
            }
            Ok(None) => return None,
            Err(error) => {
                tracing::warn!("failed to load user from PostgreSQL: {error}");
                return None;
            }
        }
    }
    state.users_by_id.read().await.get(user_id).cloned()
}

async fn debit_user_chips(state: &AppState, user_id: &str, amount: i64) -> Result<User, String> {
    if let Some(pool) = state.db.as_ref() {
        let updated_user = db::debit_user_chips(pool, user_id, amount)
            .await
            .map_err(|error| {
                tracing::warn!("failed to debit user chips in PostgreSQL: {error}");
                "failed to debit account chips".to_string()
            })?;

        if let Some(user) = updated_user {
            sync_username_user(state, &user).await;
            return Ok(user);
        }

        let current_user = db::get_user_by_id(pool, user_id).await.map_err(|error| {
            tracing::warn!("failed to inspect user chips after debit miss: {error}");
            "failed to debit account chips".to_string()
        })?;
        return match current_user {
            Some(user) => Err(format!(
                "insufficient chips: need {}, available {}",
                format_chips(amount),
                format_chips(user.chips)
            )),
            None => Err("user account not found".to_string()),
        };
    }

    let updated_user = {
        let mut users = state.users_by_id.write().await;
        let Some(user) = users.get_mut(user_id) else {
            return Err("user account not found".to_string());
        };
        if user.chips < amount {
            return Err(format!(
                "insufficient chips: need {}, available {}",
                format_chips(amount),
                format_chips(user.chips)
            ));
        }
        user.chips -= amount;
        user.clone()
    };
    sync_username_user(state, &updated_user).await;
    Ok(updated_user)
}

async fn debit_user_chips_with_ledger(
    state: &AppState,
    user_id: &str,
    amount: i64,
    kind: &str,
    table_id: Option<String>,
    hand_id: Option<String>,
    note: Option<String>,
) -> Result<User, String> {
    if let Some(pool) = state.db.as_ref() {
        let updated_user =
            db::debit_user_chips_with_ledger(pool, user_id, amount, kind, table_id, hand_id, note)
                .await
                .map_err(|error| {
                    tracing::warn!("failed to debit user chips and ledger in PostgreSQL: {error}");
                    "failed to debit account chips".to_string()
                })?;

        if let Some((user, _ledger_entry)) = updated_user {
            sync_username_user(state, &user).await;
            return Ok(user);
        }

        let current_user = db::get_user_by_id(pool, user_id).await.map_err(|error| {
            tracing::warn!("failed to inspect user chips after debit ledger miss: {error}");
            "failed to debit account chips".to_string()
        })?;
        return match current_user {
            Some(user) => Err(format!(
                "insufficient chips: need {}, available {}",
                format_chips(amount),
                format_chips(user.chips)
            )),
            None => Err("user account not found".to_string()),
        };
    }

    let user = debit_user_chips(state, user_id, amount).await?;
    record_ledger(
        state, user_id, kind, -amount, user.chips, table_id, hand_id, note,
    )
    .await;
    Ok(user)
}

async fn credit_user_chips(state: &AppState, user_id: &str, amount: i64) -> Option<User> {
    if amount <= 0 {
        return get_user_by_id(state, user_id).await;
    }
    if let Some(pool) = state.db.as_ref() {
        return match db::credit_user_chips(pool, user_id, amount).await {
            Ok(Some(user)) => {
                sync_username_user(state, &user).await;
                Some(user)
            }
            Ok(None) => None,
            Err(error) => {
                tracing::warn!("failed to credit user chips in PostgreSQL: {error}");
                None
            }
        };
    }

    let updated_user = {
        let mut users = state.users_by_id.write().await;
        let user = users.get_mut(user_id)?;
        user.chips += amount;
        user.clone()
    };
    sync_username_user(state, &updated_user).await;
    Some(updated_user)
}

async fn credit_user_chips_with_ledger(
    state: &AppState,
    user_id: &str,
    amount: i64,
    kind: &str,
    table_id: Option<String>,
    hand_id: Option<String>,
    note: Option<String>,
) -> Option<User> {
    if amount <= 0 {
        return get_user_by_id(state, user_id).await;
    }
    if let Some(pool) = state.db.as_ref() {
        return match db::credit_user_chips_with_ledger(
            pool, user_id, amount, kind, table_id, hand_id, note,
        )
        .await
        {
            Ok(Some((user, _ledger_entry))) => {
                sync_username_user(state, &user).await;
                Some(user)
            }
            Ok(None) => None,
            Err(error) => {
                tracing::warn!("failed to credit user chips and ledger in PostgreSQL: {error}");
                None
            }
        };
    }

    let user = credit_user_chips(state, user_id, amount).await?;
    record_ledger(
        state, user_id, kind, amount, user.chips, table_id, hand_id, note,
    )
    .await;
    Some(user)
}

async fn sync_username_user(state: &AppState, updated_user: &User) {
    let mut users_by_id = state.users_by_id.write().await;
    users_by_id.insert(updated_user.user_id.clone(), updated_user.clone());
    drop(users_by_id);

    let mut users_by_username = state.users_by_username.write().await;
    users_by_username.insert(updated_user.username.clone(), updated_user.clone());
}

#[allow(clippy::too_many_arguments)]
async fn record_ledger(
    state: &AppState,
    user_id: &str,
    kind: &str,
    amount: i64,
    balance_after: i64,
    table_id: Option<String>,
    hand_id: Option<String>,
    note: Option<String>,
) {
    if let Some(pool) = state.db.as_ref() {
        if let Err(error) = db::record_ledger(
            pool,
            user_id,
            kind,
            amount,
            balance_after,
            table_id,
            hand_id,
            note,
        )
        .await
        {
            tracing::warn!("failed to record ledger in PostgreSQL: {error}");
        }
        return;
    }

    state.ledger.write().await.record(
        user_id.to_string(),
        kind.to_string(),
        amount,
        balance_after,
        table_id,
        hand_id,
        note,
    );
}

async fn refund_table_stack(
    state: &AppState,
    table_id: &str,
    hand_id: Option<String>,
    player: &PlayerState,
    note: &str,
) {
    if player.stack <= 0 {
        return;
    }
    let _ = credit_user_chips_with_ledger(
        state,
        &player.player_id,
        player.stack,
        "table_cash_out",
        Some(table_id.to_string()),
        hand_id,
        Some(note.to_string()),
    )
    .await;
}

fn public_account(user: &User) -> serde_json::Value {
    serde_json::json!({
        "user_id": user.user_id,
        "username": user.username,
        "nickname": user.nickname,
        "avatar_url": user.avatar_url,
        "chips": user.chips,
        "chips_display": format_chips(user.chips),
    })
}

fn table_min_buy_in_amount(engine: &PokerEngine) -> i64 {
    engine.big_blind.saturating_mul(20).max(engine.big_blind)
}

fn table_max_buy_in_amount(engine: &PokerEngine) -> i64 {
    engine
        .big_blind
        .saturating_mul(100)
        .max(table_min_buy_in_amount(engine))
}

fn send_rebuy_failed(
    sender: &mpsc::UnboundedSender<String>,
    table_id: &str,
    player_id: &str,
    message: &str,
    account: Option<User>,
) {
    let _ = sender.send(
        serde_json::to_string(&serde_json::json!({
            "type": "rebuy_failed",
            "table_id": table_id,
            "player_id": player_id,
            "message": message,
            "account": account.as_ref().map(public_account),
        }))
        .unwrap(),
    );
}

fn send_socket_error(sender: &mpsc::UnboundedSender<String>, table_id: &str, message: &str) {
    let _ = sender.send(
        serde_json::to_string(&serde_json::json!({
            "type": "error",
            "table_id": table_id,
            "message": message,
        }))
        .unwrap(),
    );
}

async fn persist_finished_hand(state: &AppState, record: crate::poker::history::HandRecord) {
    tracing::info!(
        event = "hand_finished",
        table_id = %record.table_id,
        hand_id = %record.hand_id,
        "hand finished"
    );
    if let (Some(pool), Some(settlement)) = (state.db.as_ref(), record.settlement.as_ref()) {
        if let Some(awards) = settlement
            .get("awards")
            .and_then(serde_json::Value::as_array)
        {
            let pot_total: i64 = awards
                .iter()
                .filter_map(|award| award.get("amount").and_then(serde_json::Value::as_i64))
                .sum();
            let payout_total: i64 = settlement
                .get("payouts")
                .and_then(serde_json::Value::as_object)
                .map(|payouts| payouts.values().filter_map(serde_json::Value::as_i64).sum())
                .unwrap_or(0);
            let total_rake = settlement
                .get("total_rake")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            if pot_total != payout_total.saturating_add(total_rake) {
                tracing::error!(
                    hand_id = %record.hand_id,
                    pot_total,
                    payout_total,
                    total_rake,
                    "settlement amount conservation failed; rake entry not persisted"
                );
                state.hand_history.write().await.record(record);
                return;
            }
            if let Err(error) =
                crate::db::record_rake_entries(pool, &record.hand_id, &record.table_id, awards)
                    .await
            {
                tracing::warn!(?error, hand_id = %record.hand_id, "failed to persist rake entries");
            }
        }
    }
    state.hand_history.write().await.record(record);
}

async fn save_engine(state: &AppState, table_id: &str, engine: PokerEngine) {
    let mut tables = state.tables.write().await;
    tables.insert(table_id.to_string(), engine);
}

fn now_epoch_seconds() -> f64 {
    Utc::now().timestamp_millis() as f64 / 1000.0
}

async fn unbind_connection(state: &AppState, table_id: &str, player_id: &str) {
    let mut connections = state.connections.write().await;
    if let Some(table_connections) = connections.get_mut(table_id) {
        table_connections.remove(player_id);
        if table_connections.is_empty() {
            connections.remove(table_id);
        }
    }
}

async fn bind_connection(
    state: &AppState,
    table_id: &str,
    player_id: &str,
    sender: mpsc::UnboundedSender<String>,
) {
    let mut connections = state.connections.write().await;
    connections
        .entry(table_id.to_string())
        .or_default()
        .insert(player_id.to_string(), sender);
}

async fn handle_player_socket_closed(state: AppState, table_id: String, player_id: String) {
    let maybe_engine = {
        let mut tables = state.tables.write().await;
        let Some(engine) = tables.get_mut(&table_id) else {
            return;
        };
        if let Some(player) = engine
            .players
            .iter_mut()
            .find(|player| player.player_id == player_id)
        {
            player.connected = false;
            engine.clear_initial_hand_start();
            Some(engine.clone())
        } else {
            None
        }
    };

    let Some(engine) = maybe_engine else {
        return;
    };

    unbind_connection(&state, &table_id, &player_id).await;
    let cleanup_delay_seconds = if should_cleanup_busted_disconnected_player(&engine, &player_id) {
        0
    } else {
        20
    };
    schedule_disconnect_cleanup(
        state.clone(),
        table_id.clone(),
        player_id.clone(),
        cleanup_delay_seconds,
    );
    schedule_rebuy_decision_timeout_if_needed(state.clone(), table_id.clone(), &engine);
    broadcast_personalized(&state, &table_id, &engine, |viewer_id| {
        serde_json::json!({
            "type": "presence_update",
            "table_id": table_id.clone(),
            "player_id": player_id,
            "display_name": engine.get_player(&player_id).map(|player| player.display_name.clone()),
            "connected": false,
            "state": engine.get_private_state_snapshot(viewer_id)
        })
    })
    .await;
    save_engine(&state, &table_id, engine).await;
}

async fn send_personal_message(
    state: &AppState,
    table_id: &str,
    player_id: &str,
    payload: serde_json::Value,
) {
    let message = match serde_json::to_string(&payload) {
        Ok(message) => message,
        Err(_) => return,
    };
    let connections = state.connections.read().await;
    if let Some(table_connections) = connections.get(table_id) {
        if let Some(sender) = table_connections.get(player_id) {
            let _ = sender.send(message);
        }
    }
}

async fn broadcast_personalized<F>(
    state: &AppState,
    table_id: &str,
    _engine: &PokerEngine,
    payload_builder: F,
) where
    F: Fn(&str) -> serde_json::Value,
{
    let connections = state.connections.read().await;
    if let Some(table_connections) = connections.get(table_id) {
        for player_id in table_connections.keys() {
            let payload = payload_builder(player_id);
            if let Ok(message) = serde_json::to_string(&payload) {
                if let Some(sender) = table_connections.get(player_id) {
                    let _ = sender.send(message);
                }
            }
        }
    }
}
