//! Documentation comment.

use axum::{extract::State, http::HeaderMap, Json};
use rand::{distributions::Alphanumeric, Rng};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::{
    api::{auth, exchange},
    db,
    ledger::LedgerEntry,
    money::{format_chip_map, format_chips},
    poker::{
        engine::PokerEngine,
        history::{HandHistoryStore, HandRecord},
        settlement::RakeConfig,
    },
    request_context,
    state::{AppState, BotTableConfig},
};

#[derive(Debug, Deserialize)]
pub struct MatchmakingRequest {
    /// Documentation comment.
    pub small_blind: i64,
    /// Documentation comment.
    pub big_blind: i64,
    /// Documentation comment.
    pub max_players: usize,
}

#[derive(Debug, Deserialize)]
pub struct BotMatchmakingRequest {
    pub small_blind: i64,
    pub big_blind: i64,
    pub difficulty: Option<String>,
    pub bot_count: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct CreateTableRequest {
    /// Documentation comment.
    pub table_id: Option<String>,
    pub small_blind: i64,
    pub big_blind: i64,
    pub max_players: usize,
}

#[derive(Debug, Serialize)]
struct TableSummary {
    table_id: String,
    hand_active: bool,
    street: String,
    players: usize,
    max_players: usize,
    small_blind: i64,
    big_blind: i64,
    small_blind_display: String,
    big_blind_display: String,
    empty_seats: usize,
    connected_players: Vec<String>,
}

pub async fn list_tables(State(state): State<AppState>) -> Json<serde_json::Value> {
    let tables = state.tables.read().await;
    let connections = state.connections.read().await;
    let items = tables
        .iter()
        .map(|(table_id, engine)| build_table_summary(table_id, engine, connections.get(table_id)))
        .collect::<Vec<_>>();
    Json(serde_json::json!({ "tables": items }))
}

pub async fn create_table(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<CreateTableRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    validate_blinds(payload.small_blind, payload.big_blind, payload.max_players)?;
    let mut tables = state.tables.write().await;
    let table_id = payload.table_id.unwrap_or_else(|| random_table_id(&tables));
    if tables.contains_key(&table_id) {
        return Err(bad_request("table already exists"));
    }
    let mut engine = PokerEngine::new(
        table_id.clone(),
        payload.max_players,
        payload.small_blind,
        payload.big_blind,
    );
    configure_rake(&state, &mut engine).await;
    let summary = build_table_summary(&table_id, &engine, None);
    tables.insert(table_id, engine);
    tracing::info!(
        event = "table_created",
        table_id = %summary.table_id,
        small_blind = payload.small_blind,
        big_blind = payload.big_blind,
        request_id = ?request_context::from_headers(&headers),
        "table created"
    );
    Ok(Json(serde_json::json!({ "table": summary })))
}

pub async fn quick_join(
    State(state): State<AppState>,
    Json(payload): Json<MatchmakingRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    validate_blinds(payload.small_blind, payload.big_blind, payload.max_players)?;
    let mut tables = state.tables.write().await;
    tables.retain(|_, engine| !engine.players.is_empty());
    for (table_id, engine) in tables.iter() {
        if engine.small_blind == payload.small_blind
            && engine.big_blind == payload.big_blind
            && engine.players.len() < engine.max_players
        {
            let summary = build_table_summary(table_id, engine, None);
            return Ok(Json(
                serde_json::json!({ "table": summary, "created": false }),
            ));
        }
    }
    let table_id = random_table_id(&tables);
    let mut engine = PokerEngine::new(
        table_id.clone(),
        payload.max_players,
        payload.small_blind,
        payload.big_blind,
    );
    configure_rake(&state, &mut engine).await;
    let summary = build_table_summary(&table_id, &engine, None);
    tables.insert(table_id, engine);
    Ok(Json(
        serde_json::json!({ "table": summary, "created": true }),
    ))
}

pub async fn bot_match(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(payload): Json<BotMatchmakingRequest>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let player_id = auth::current_user_id(&state, &headers).await?;
    let bot_count = payload.bot_count.unwrap_or(1);
    if !matches!(bot_count, 1 | 3 | 5) {
        return Err(bad_request("bot_count must be 1, 3 or 5"));
    }
    let max_players = bot_count + 1;
    validate_blinds(payload.small_blind, payload.big_blind, max_players)?;
    let difficulty = payload.difficulty.unwrap_or_else(|| "normal".to_string());
    if !matches!(difficulty.as_str(), "easy" | "normal" | "hard" | "expert") {
        return Err(bad_request("invalid bot difficulty"));
    }

    let bot_ids = (0..bot_count)
        .map(|_| format!("bot:{}", Uuid::new_v4().simple()))
        .collect::<Vec<_>>();
    let mut tables = state.tables.write().await;
    let table_id = random_table_id(&tables);
    let mut engine = PokerEngine::new(
        table_id.clone(),
        max_players,
        payload.small_blind,
        payload.big_blind,
    );
    configure_rake(&state, &mut engine).await;
    let summary = build_table_summary(&table_id, &engine, None);
    tables.insert(table_id.clone(), engine);
    drop(tables);
    state.bot_tables.write().await.insert(
        table_id.clone(),
        BotTableConfig {
            bot_ids,
            difficulty,
            bot_joined_at: HashMap::new(),
            bot_exit_at: HashMap::new(),
            bot_exit_checked: HashSet::new(),
            next_bot_join_at: None,
            lifecycle_started: false,
        },
    );

    Ok(Json(serde_json::json!({
        "table": summary,
        "created": true,
        "player_id": player_id,
    })))
}

pub async fn get_table(
    State(state): State<AppState>,
    axum::extract::Path(table_id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let tables = state.tables.read().await;
    let engine = tables
        .get(&table_id)
        .cloned()
        .ok_or_else(|| not_found("table not found"))?;
    Ok(Json(
        serde_json::json!({ "table": engine.get_state_snapshot() }),
    ))
}

pub async fn recent_hands(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<HistoryQuery>,
) -> Json<serde_json::Value> {
    let history = state.hand_history.read().await;
    Json(build_hand_list_response(
        history.list_recent(
            clamp_limit(params.limit.unwrap_or(20)),
            params.offset.unwrap_or(0),
            params.small_blind,
            params.big_blind,
            params.end_reason.as_deref(),
        ),
        history.count_recent(
            params.small_blind,
            params.big_blind,
            params.end_reason.as_deref(),
        ),
        clamp_limit(params.limit.unwrap_or(20)),
        params.offset.unwrap_or(0),
    ))
}

pub async fn get_hand_detail(
    State(state): State<AppState>,
    axum::extract::Path(hand_id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let history = state.hand_history.read().await;
    let record = history
        .get(&hand_id)
        .ok_or_else(|| not_found("hand not found"))?;
    Ok(Json(serde_json::json!({ "hand": hand_detail(&record) })))
}

pub async fn get_table_hands(
    State(state): State<AppState>,
    axum::extract::Path(table_id): axum::extract::Path<String>,
    axum::extract::Query(params): axum::extract::Query<HistoryQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let history = state.hand_history.read().await;
    if !history_has_table(&history, &table_id) && !state.tables.read().await.contains_key(&table_id)
    {
        return Err(not_found("table not found"));
    }
    let limit = clamp_limit(params.limit.unwrap_or(20));
    let offset = params.offset.unwrap_or(0);
    let hands = history.list_by_table(
        &table_id,
        limit,
        offset,
        params.small_blind,
        params.big_blind,
        params.end_reason.as_deref(),
    );
    let total = history.count_by_table(
        &table_id,
        params.small_blind,
        params.big_blind,
        params.end_reason.as_deref(),
    );
    let mut response = build_hand_list_response(hands, total, limit, offset);
    response["table_id"] = serde_json::json!(table_id);
    Ok(Json(response))
}

pub async fn get_my_hands(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    axum::extract::Query(params): axum::extract::Query<HistoryQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let history = state.hand_history.read().await;
    let limit = clamp_limit(params.limit.unwrap_or(20));
    let offset = params.offset.unwrap_or(0);
    let hands = history.list_by_player(
        &user_id,
        limit,
        offset,
        params.small_blind,
        params.big_blind,
        params.end_reason.as_deref(),
    );
    let total = history.count_by_player(
        &user_id,
        params.small_blind,
        params.big_blind,
        params.end_reason.as_deref(),
    );
    Ok(Json(build_hand_list_response(hands, total, limit, offset)))
}

async fn configure_rake(state: &AppState, engine: &mut PokerEngine) {
    if let Some(pool) = state.db.as_ref() {
        let tier = match engine.big_blind {
            100 => "advanced",
            200 => "expert",
            _ => "beginner",
        };
        if let Ok((enabled, rate_bps, min_amount, max_amount)) =
            db::get_rake_settings_for_tier(pool, tier).await
        {
            engine.set_rake_config(RakeConfig {
                enabled,
                rate_bps,
                min_amount,
                max_amount,
            });
        }
    }
}

pub async fn get_my_ledger(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    axum::extract::Query(params): axum::extract::Query<LedgerQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let limit = clamp_limit(params.limit.unwrap_or(20));
    let offset = params.offset.unwrap_or(0);

    let (entries, total) = if let Some(pool) = state.db.as_ref() {
        let entries = db::list_ledger_by_user(pool, &user_id, limit, offset)
            .await
            .map_err(|_| internal_error("failed to load ledger"))?
            .iter()
            .map(ledger_entry_value)
            .collect::<Vec<_>>();
        let total = db::count_ledger_by_user(pool, &user_id)
            .await
            .map_err(|_| internal_error("failed to count ledger"))?;
        (entries, total)
    } else {
        let ledger = state.ledger.read().await;
        let entries = ledger
            .list_by_user(&user_id, limit, offset)
            .iter()
            .map(ledger_entry_value)
            .collect::<Vec<_>>();
        let total = ledger.count_by_user(&user_id);
        (entries, total)
    };

    let next_offset = offset + entries.len();
    Ok(Json(serde_json::json!({
        "entries": entries,
        "total": total,
        "limit": limit,
        "offset": offset,
        "next_offset": if next_offset < total { Some(next_offset) } else { None::<usize> },
        "has_more": next_offset < total,
    })))
}

pub async fn get_my_recharge_orders(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    axum::extract::Query(params): axum::extract::Query<LedgerQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let limit = clamp_limit(params.limit.unwrap_or(100));
    let offset = params.offset.unwrap_or(0);

    let (orders, total) = if let Some(pool) = state.db.as_ref() {
        let orders = db::list_recharge_orders_by_user(pool, &user_id, limit, offset)
            .await
            .map_err(|_| internal_error("failed to load recharge orders"))?
            .into_iter()
            .map(exchange::exchange_row_value)
            .collect::<Vec<_>>();
        let total = db::count_recharge_orders_by_user(pool, &user_id)
            .await
            .map_err(|_| internal_error("failed to count recharge orders"))?;
        (orders, total)
    } else {
        return Err(service_unavailable("充值申请需要启用 PostgreSQL"));
    };

    let next_offset = offset + orders.len();
    Ok(Json(serde_json::json!({
        "orders": orders,
        "total": total,
        "limit": limit,
        "offset": offset,
        "next_offset": if next_offset < total { Some(next_offset) } else { None::<usize> },
        "has_more": next_offset < total,
    })))
}

fn build_table_summary(
    table_id: &str,
    engine: &PokerEngine,
    connected_players: Option<
        &std::collections::HashMap<String, tokio::sync::mpsc::UnboundedSender<String>>,
    >,
) -> TableSummary {
    TableSummary {
        table_id: table_id.to_string(),
        hand_active: engine.hand_active,
        street: engine.street.clone(),
        players: engine.players.len(),
        max_players: engine.max_players,
        small_blind: engine.small_blind,
        big_blind: engine.big_blind,
        small_blind_display: format_chips(engine.small_blind),
        big_blind_display: format_chips(engine.big_blind),
        empty_seats: engine.max_players.saturating_sub(engine.players.len()),
        connected_players: connected_players
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default(),
    }
}

fn random_table_id(tables: &HashMap<String, PokerEngine>) -> String {
    loop {
        let id: String = rand::thread_rng()
            .sample_iter(&Alphanumeric)
            .take(8)
            .map(char::from)
            .map(|ch| ch.to_ascii_uppercase())
            .collect();
        if !tables.contains_key(&id) {
            return id;
        }
    }
}

fn validate_blinds(
    small_blind: i64,
    big_blind: i64,
    max_players: usize,
) -> Result<(), (axum::http::StatusCode, Json<serde_json::Value>)> {
    if small_blind <= 0 || big_blind <= small_blind {
        return Err(bad_request("blind values are invalid"));
    }
    if !(2..=9).contains(&max_players) {
        return Err(bad_request("max_players must be between 2 and 9"));
    }
    Ok(())
}

fn bad_request(message: &str) -> (axum::http::StatusCode, Json<serde_json::Value>) {
    (
        axum::http::StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "detail": message })),
    )
}

fn not_found(message: &str) -> (axum::http::StatusCode, Json<serde_json::Value>) {
    (
        axum::http::StatusCode::NOT_FOUND,
        Json(serde_json::json!({ "detail": message })),
    )
}

#[cfg(test)]
mod matchmaking_tests {
    use super::*;

    #[tokio::test]
    async fn newly_created_rooms_have_distinct_eight_character_ids() {
        let state = AppState::new();
        let request = || Json(MatchmakingRequest { small_blind: 10, big_blind: 20, max_players: 6 });
        let first = quick_join(State(state.clone()), request()).await.unwrap().0;
        let first_id = first["table"]["table_id"].as_str().unwrap();
        assert_eq!(first_id.len(), 8);
        assert!(first_id.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit()));

        let second = quick_join(State(state.clone()), request()).await.unwrap().0;
        let second_id = second["table"]["table_id"].as_str().unwrap();
        assert_ne!(first_id, second_id);
        assert_eq!(second_id.len(), 8);
    }

    #[tokio::test]
    async fn quick_join_reuses_table_with_bot_and_free_seats() {
        let state = AppState::new();
        let table_id = "auto-10-20-with-bot".to_string();
        let bot_id = "bot:test".to_string();
        let mut engine = PokerEngine::new(table_id.clone(), 6, 10, 20);
        engine.join_table("human:first".to_string(), Some("First".to_string()), 2000);
        engine.join_table(bot_id.clone(), Some("Expert".to_string()), 2000);
        state.tables.write().await.insert(table_id.clone(), engine);
        state.bot_tables.write().await.insert(table_id.clone(), BotTableConfig {
            bot_ids: vec![bot_id], difficulty: "expert".to_string(),
            bot_joined_at: HashMap::new(), bot_exit_at: HashMap::new(),
            bot_exit_checked: HashSet::new(), next_bot_join_at: None,
            lifecycle_started: false,
        });

        let response = quick_join(State(state.clone()), Json(MatchmakingRequest {
            small_blind: 10, big_blind: 20, max_players: 6,
        })).await.unwrap().0;
        assert_eq!(response["table"]["table_id"], table_id);
        assert_eq!(response["created"], false);
        assert_eq!(state.tables.read().await.len(), 1);
    }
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

fn service_unavailable(message: &str) -> (axum::http::StatusCode, Json<serde_json::Value>) {
    (
        axum::http::StatusCode::SERVICE_UNAVAILABLE,
        Json(serde_json::json!({ "detail": message })),
    )
}

#[derive(Debug, Default, Deserialize)]
pub struct HistoryQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub small_blind: Option<i64>,
    pub big_blind: Option<i64>,
    pub end_reason: Option<String>,
}

fn clamp_limit(limit: usize) -> usize {
    limit.clamp(1, 100)
}

fn hand_summary(record: &HandRecord) -> serde_json::Value {
    let (main_winner_ids, side_winner_ids) = summary_winner_groups(record);
    serde_json::json!({
        "hand_id": record.hand_id,
        "table_id": record.table_id,
        "started_at": record.started_at,
        "ended_at": record.ended_at,
        "end_reason": record.end_reason,
        "small_blind": record.small_blind,
        "big_blind": record.big_blind,
        "small_blind_display": format_chips(record.small_blind),
        "big_blind_display": format_chips(record.big_blind),
        "button_seat": record.button_seat,
        "winner_ids": record.winner_ids,
        "main_winner_ids": main_winner_ids,
        "side_winner_ids": side_winner_ids,
    })
}

#[derive(Debug, Default, Deserialize)]
pub struct LedgerQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

fn summary_winner_groups(record: &HandRecord) -> (Vec<String>, Vec<String>) {
    let Some(awards) = record
        .settlement
        .as_ref()
        .and_then(|settlement| settlement.get("awards"))
        .and_then(|awards| awards.as_array())
    else {
        return (record.winner_ids.clone(), Vec::new());
    };

    let payout_awards = awards
        .iter()
        .enumerate()
        .filter(|(_, award)| {
            award
                .get("amount")
                .and_then(|amount| amount.as_i64())
                .unwrap_or(0)
                > 0
                && award
                    .get("payouts")
                    .and_then(|payouts| payouts.as_object())
                    .is_some_and(|payouts| {
                        payouts
                            .values()
                            .any(|amount| amount.as_i64().unwrap_or(0) > 0)
                    })
        })
        .collect::<Vec<_>>();
    let main_award_index = payout_awards
        .iter()
        .find(|(_, award)| {
            !award
                .get("is_return")
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        })
        .map(|(index, _)| *index);

    let mut main_winner_ids = Vec::new();
    let mut side_winner_ids = Vec::new();
    for (index, award) in payout_awards {
        if award
            .get("is_return")
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
        {
            continue;
        }
        let target = if Some(index) == main_award_index {
            &mut main_winner_ids
        } else {
            &mut side_winner_ids
        };
        if let Some(payouts) = award.get("payouts").and_then(|payouts| payouts.as_object()) {
            for (player_id, amount) in payouts {
                if amount.as_i64().unwrap_or(0) > 0 && !target.contains(player_id) {
                    target.push(player_id.clone());
                }
            }
        }
    }

    if main_winner_ids.is_empty() {
        main_winner_ids = record.winner_ids.clone();
    }
    (main_winner_ids, side_winner_ids)
}

fn hand_detail(record: &HandRecord) -> serde_json::Value {
    let mut payload = hand_summary(record);
    if let Some(map) = payload.as_object_mut() {
        map.insert("board".to_string(), serde_json::json!(record.board));
        map.insert(
            "players".to_string(),
            serde_json::json!(record
                .players
                .iter()
                .map(hand_player_value)
                .collect::<Vec<_>>()),
        );
        map.insert(
            "actions".to_string(),
            serde_json::json!(record.actions.iter().map(action_value).collect::<Vec<_>>()),
        );
        map.insert(
            "settlement".to_string(),
            record
                .settlement
                .as_ref()
                .map(settlement_value)
                .unwrap_or(serde_json::Value::Null),
        );
    }
    payload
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

fn hand_player_value(player: &crate::poker::history::HandPlayerRecord) -> serde_json::Value {
    serde_json::json!({
        "player_id": player.player_id,
        "display_name": player.display_name,
        "seat_no": player.seat_no,
        "starting_stack": player.starting_stack,
        "starting_stack_display": format_chips(player.starting_stack),
        "ending_stack": player.ending_stack,
        "ending_stack_display": format_chips(player.ending_stack),
        "total_committed": player.total_committed,
        "total_committed_display": format_chips(player.total_committed),
        "status": player.status,
        "connected": player.connected,
        "hole_cards": player.hole_cards,
        "best_cards": player.best_cards,
        "hand_name": player.hand_name,
    })
}

fn action_value(action: &serde_json::Value) -> serde_json::Value {
    let mut value = action.clone();
    if let Some(map) = value.as_object_mut() {
        if let Some(amount) = map.get("amount").and_then(|amount| amount.as_i64()) {
            map.insert(
                "amount_display".to_string(),
                serde_json::json!(format_chips(amount)),
            );
        }
    }
    value
}

fn settlement_value(settlement: &serde_json::Value) -> serde_json::Value {
    let mut value = settlement.clone();
    if let Some(map) = value.as_object_mut() {
        if let Some(payouts) = map.get("payouts").and_then(|payouts| payouts.as_object()) {
            let parsed = payouts
                .iter()
                .filter_map(|(player_id, amount)| {
                    amount.as_i64().map(|amount| (player_id.clone(), amount))
                })
                .collect::<std::collections::HashMap<_, _>>();
            map.insert(
                "payouts_display".to_string(),
                serde_json::json!(format_chip_map(&parsed)),
            );
        }
        if let Some(awards) = map
            .get_mut("awards")
            .and_then(|awards| awards.as_array_mut())
        {
            for award in awards {
                let Some(award_map) = award.as_object_mut() else {
                    continue;
                };
                if let Some(amount) = award_map.get("amount").and_then(|amount| amount.as_i64()) {
                    award_map.insert(
                        "amount_display".to_string(),
                        serde_json::json!(format_chips(amount)),
                    );
                }
                if let Some(payouts) = award_map
                    .get("payouts")
                    .and_then(|payouts| payouts.as_object())
                {
                    let parsed = payouts
                        .iter()
                        .filter_map(|(player_id, amount)| {
                            amount.as_i64().map(|amount| (player_id.clone(), amount))
                        })
                        .collect::<std::collections::HashMap<_, _>>();
                    award_map.insert(
                        "payouts_display".to_string(),
                        serde_json::json!(format_chip_map(&parsed)),
                    );
                }
            }
        }
    }
    value
}

fn build_hand_list_response(
    hands: Vec<HandRecord>,
    total: usize,
    limit: usize,
    offset: usize,
) -> serde_json::Value {
    let next_offset = offset + hands.len();
    serde_json::json!({
        "hands": hands.iter().map(hand_summary).collect::<Vec<_>>(),
        "total": total,
        "limit": limit,
        "offset": offset,
        "next_offset": if next_offset < total { Some(next_offset) } else { None::<usize> },
        "has_more": next_offset < total,
    })
}

fn history_has_table(history: &HandHistoryStore, table_id: &str) -> bool {
    history.count_by_table(table_id, None, None, None) > 0
}
