//! Documentation comment.

use crate::money::format_chips;
use crate::poker::{
    cards::{build_deck, Card},
    hand_evaluator::evaluate_hand,
    history::{HandPlayerRecord, HandRecord},
    pot::{build_side_pots, SidePot},
    settlement::{
        settle_showdown_with_rake, settlement_snapshot_value, validate_settlement_amounts,
        PlayerShowdown, RakeConfig, SettlementResult,
    },
    state_machine::HandStateMachine,
};
use chrono::Utc;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlayerState {
    pub player_id: String,
    pub display_name: String,
    pub seat_no: usize,
    pub stack: i64,
    pub starting_stack: i64,
    pub connected: bool,
    pub status: String,
    pub hole_cards: Vec<Card>,
    pub current_bet: i64,
    pub total_committed: i64,
    pub acted_this_round: bool,
    pub leave_after_hand: bool,
    pub time_bank_remaining: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActionHistoryItem {
    pub hand_id: Option<String>,
    pub player_id: Option<String>,
    pub display_name: Option<String>,
    pub action: String,
    pub amount: i64,
    pub street: String,
    pub next_to_act: Option<usize>,
    pub hand_complete: bool,
    pub is_timeout: bool,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActionResult {
    pub action: String,
    pub amount: i64,
    pub actor: String,
    pub actor_display_name: String,
    pub street: String,
    pub next_to_act: Option<i64>,
    pub hand_complete: bool,
}

#[derive(Clone, Debug)]
pub struct PokerEngine {
    pub table_id: String,
    pub max_players: usize,
    pub small_blind: i64,
    pub big_blind: i64,
    pub hand_id: Option<String>,
    pub hand_started_at: Option<String>,
    pub hand_ended_at: Option<String>,
    pub hand_active: bool,
    pub action_timeout_generation: u64,
    pub pending_initial_hand_start_at: Option<f64>,
    pub pending_initial_hand_start_generation: u64,
    pub pending_restart_hand_start_at: Option<f64>,
    pub pending_restart_hand_start_generation: u64,
    pub action_start_at: Option<f64>,
    pub button_seat: Option<usize>,
    pub acting_seat: Option<usize>,
    pub current_bet: i64,
    pub min_raise: i64,
    pub street: String,
    pub board: Vec<Card>,
    pub deck: Vec<Card>,
    pub players: Vec<PlayerState>,
    pub left_commitments: HashMap<String, i64>,
    pub last_action: Option<Value>,
    pub action_history: Vec<ActionHistoryItem>,
    pub settlement: Option<SettlementResult>,
    pub rake_config: RakeConfig,
    pub hand_rake_config: RakeConfig,
    pub state_machine: HandStateMachine,
    finished_hand_record: Option<HandRecord>,
}

impl PokerEngine {
    pub fn new(table_id: String, max_players: usize, small_blind: i64, big_blind: i64) -> Self {
        Self {
            table_id,
            max_players,
            small_blind,
            big_blind,
            hand_id: None,
            hand_started_at: None,
            hand_ended_at: None,
            hand_active: false,
            action_timeout_generation: 0,
            pending_initial_hand_start_at: None,
            pending_initial_hand_start_generation: 0,
            pending_restart_hand_start_at: None,
            pending_restart_hand_start_generation: 0,
            action_start_at: None,
            button_seat: None,
            acting_seat: None,
            current_bet: 0,
            min_raise: big_blind,
            street: "preflop".to_string(),
            board: Vec::new(),
            deck: Vec::new(),
            players: Vec::new(),
            left_commitments: HashMap::new(),
            last_action: None,
            action_history: Vec::new(),
            settlement: None,
            rake_config: RakeConfig {
                enabled: false,
                rate_bps: 0,
                min_amount: 0,
                max_amount: i64::MAX,
            },
            hand_rake_config: RakeConfig {
                enabled: false,
                rate_bps: 0,
                min_amount: 0,
                max_amount: i64::MAX,
            },
            state_machine: HandStateMachine::new(),
            finished_hand_record: None,
        }
    }

    pub fn join_table(
        &mut self,
        player_id: String,
        display_name: Option<String>,
        buy_in: i64,
    ) -> PlayerState {
        if let Some(existing) = self
            .players
            .iter_mut()
            .find(|player| player.player_id == player_id)
        {
            existing.connected = true;
            if let Some(name) = display_name {
                existing.display_name = name;
            }
            return existing.clone();
        }
        if self.players.len() >= self.max_players {
            let (_, bank_seconds) = self.action_time_config();
            return PlayerState {
                player_id,
                display_name: display_name.unwrap_or_else(|| "玩家".to_string()),
                seat_no: 0,
                stack: buy_in.max(0),
                starting_stack: buy_in.max(0),
                connected: true,
                status: "waiting".to_string(),
                hole_cards: Vec::new(),
                current_bet: 0,
                total_committed: 0,
                acted_this_round: false,
                leave_after_hand: false,
                time_bank_remaining: bank_seconds,
            };
        }
        let (_, bank_seconds) = self.action_time_config();
        let used_seats: HashSet<usize> = self.players.iter().map(|player| player.seat_no).collect();
        let seat_no = (1..=self.max_players)
            .find(|seat| !used_seats.contains(seat))
            .unwrap_or(1);
        let player = PlayerState {
            player_id,
            display_name: display_name.unwrap_or_else(|| "玩家".to_string()),
            seat_no,
            stack: buy_in.max(0),
            starting_stack: buy_in.max(0),
            connected: true,
            status: "waiting".to_string(),
            hole_cards: Vec::new(),
            current_bet: 0,
            total_committed: 0,
            acted_this_round: false,
            leave_after_hand: false,
            time_bank_remaining: bank_seconds,
        };
        self.players.push(player.clone());
        player
    }

    pub fn set_rake_config(&mut self, config: RakeConfig) {
        self.rake_config = config;
    }

    pub fn rebuy_player(&mut self, player_id: &str, amount: i64) -> Option<PlayerState> {
        if self.hand_active || self.settlement.is_none() || amount <= 0 {
            return None;
        }
        let player = self
            .players
            .iter_mut()
            .find(|player| player.player_id == player_id)?;
        if player.stack > 0 {
            return None;
        }
        player.stack = amount;
        player.starting_stack = amount;
        player.status = "waiting".to_string();
        player.current_bet = 0;
        player.acted_this_round = true;
        Some(player.clone())
    }

    pub fn reconnect_player(&mut self, player_id: String) -> PlayerState {
        let player = self.get_player_or_raise(&player_id);
        player.connected = true;
        player.clone()
    }

    pub fn mark_disconnected(&mut self, player_id: String) {
        if let Some(player) = self
            .players
            .iter_mut()
            .find(|player| player.player_id == player_id)
        {
            player.connected = false;
        }
    }

    pub fn leave_table(&mut self, player_id: &str) -> PlayerState {
        let player = self.get_player_or_raise(player_id).clone();
        let leaving_seat = player.seat_no;
        if player.total_committed > 0 {
            self.left_commitments
                .insert(player.player_id.clone(), player.total_committed);
        }
        self.players.retain(|item| item.player_id != player_id);
        if self.hand_active {
            let remaining_active = self.players_still_in_hand();
            if remaining_active.len() == 1 {
                let winner = remaining_active[0].clone();
                self.hand_active = false;
                self.acting_seat = None;
                self.action_timeout_generation = self.action_timeout_generation.saturating_add(1);
                self.settle_fold_win(&winner);
                self.finalize_hand_record("fold_win");
                self.remove_players_waiting_to_leave();
            } else if self.acting_seat == Some(leaving_seat) {
                let active_seats: Vec<usize> = self
                    .ordered_players()
                    .into_iter()
                    .filter(|player| player.status == "active")
                    .map(|player| player.seat_no)
                    .collect();
                if active_seats.is_empty() {
                    self.hand_active = false;
                    self.acting_seat = None;
                    self.action_start_at = None;
                    self.hand_ended_at = Some(now_iso());
                    self.action_timeout_generation =
                        self.action_timeout_generation.saturating_add(1);
                } else {
                    self.acting_seat = Some(self.next_occupied_seat(leaving_seat, &active_seats));
                    self.action_start_at = Some(now_epoch_seconds());
                    self.action_timeout_generation =
                        self.action_timeout_generation.saturating_add(1);
                }
            }
        } else {
            self.reseat_players();
            self.recompute_acting_seat();
        }
        player
    }

    pub fn start_hand(&mut self) {
        self.clear_initial_hand_start();
        self.remove_players_waiting_to_leave();
        let (_, bank_seconds) = self.action_time_config();
        let eligible_players: Vec<PlayerState> = self
            .ordered_players()
            .into_iter()
            .filter(|player| player.stack > 0 && player.connected)
            .collect();
        if eligible_players.len() < 2 {
            return;
        }

        self.hand_id = Some(Uuid::new_v4().to_string());
        self.hand_rake_config = self.rake_config;
        self.hand_started_at = Some(now_iso());
        self.hand_ended_at = None;
        self.hand_active = true;
        self.board.clear();
        self.deck = build_deck();
        let mut rng = rand::thread_rng();
        self.deck.shuffle(&mut rng);
        self.left_commitments.clear();
        self.last_action = None;
        self.settlement = None;
        self.pending_restart_hand_start_at = None;
        self.action_history.clear();
        self.state_machine.reset_for_new_hand();
        self.street = self.state_machine.street.clone();
        self.current_bet = self.big_blind;
        self.min_raise = self.big_blind;
        self.action_start_at = Some(now_epoch_seconds() + 2.7);

        for player in &mut self.players {
            player.current_bet = 0;
            player.total_committed = 0;
            player.hole_cards.clear();
            player.acted_this_round = false;
            player.leave_after_hand = false;
            player.starting_stack = player.stack;
            player.time_bank_remaining = bank_seconds;
            if !player.connected {
                player.status = "waiting".to_string();
                player.acted_this_round = true;
            } else {
                player.status = if player.stack > 0 { "active" } else { "out" }.to_string();
            }
        }

        let active_seats: Vec<usize> = eligible_players
            .iter()
            .map(|player| player.seat_no)
            .collect();
        self.button_seat = Some(self.next_button(&active_seats));
        let (small_blind_seat, big_blind_seat) = if active_seats.len() == 2 {
            let sb = self.button_seat.unwrap();
            let bb = self.next_occupied_seat(sb, &active_seats);
            (sb, bb)
        } else {
            let sb = self.next_occupied_seat(self.button_seat.unwrap(), &active_seats);
            let bb = self.next_occupied_seat(sb, &active_seats);
            (sb, bb)
        };

        self.post_blind(small_blind_seat, self.small_blind, false);
        // 2 人局里大盲位还要在翻牌前拥有最后一次行动权，不能提前算作已行动。
        self.post_blind(big_blind_seat, self.big_blind, false);
        self.deal_hole_cards(&eligible_players);
        self.acting_seat = Some(if active_seats.len() == 2 {
            small_blind_seat
        } else {
            self.next_occupied_seat(big_blind_seat, &active_seats)
        });
        self.action_timeout_generation = self.action_timeout_generation.saturating_add(1);
        self.record_action(
            None,
            "hand_started",
            0,
            false,
            false,
            None,
            self.street.clone(),
        );
    }

    pub fn apply_action(
        &mut self,
        player_id: String,
        action: String,
        amount: Option<i64>,
    ) -> ActionResult {
        self.apply_action_internal(player_id, action, amount, false)
    }

    pub fn apply_timeout_action(&mut self) -> ActionResult {
        self.repair_acting_seat();
        let acting_seat = self
            .acting_seat
            .unwrap_or_else(|| panic!("no player is waiting to act"));
        let actor = self
            .seat_map()
            .get(&acting_seat)
            .cloned()
            .unwrap_or_else(|| panic!("acting player not found"));
        let action = self.default_timeout_action(&actor);
        self.apply_action_internal(actor.player_id, action, None, true)
    }

    pub fn get_state_snapshot(&self) -> Value {
        let server_now = now_epoch_seconds();
        let (base_timeout_seconds, _) = self.action_time_config();
        let action_timeout_seconds = self
            .acting_seat
            .and_then(|seat| self.players.iter().find(|player| player.seat_no == seat))
            .map(|player| base_timeout_seconds + player.time_bank_remaining.max(0.0))
            .unwrap_or(base_timeout_seconds);
        let action_deadline_at = self
            .action_deadline_at()
            .map(Value::from)
            .unwrap_or(Value::Null);
        let players = self
            .ordered_players()
            .into_iter()
            .map(|player| {
                let hole_cards = if self.settlement.is_some() {
                    player
                        .hole_cards
                        .iter()
                        .map(|card| card.to_string())
                        .collect::<Vec<_>>()
                } else {
                    Vec::<String>::new()
                };
                serde_json::json!({
                    "player_id": player.player_id,
                    "display_name": player.display_name,
                    "seat_no": player.seat_no,
                    "stack": player.stack,
                    "stack_display": format_chips(player.stack),
                    "status": player.status,
                    "connected": player.connected,
                    "current_bet": player.current_bet,
                    "current_bet_display": format_chips(player.current_bet),
                    "total_committed": player.total_committed,
                    "total_committed_display": format_chips(player.total_committed),
                    "acted_this_round": player.acted_this_round,
                    "leave_after_hand": player.leave_after_hand,
                    "time_bank_remaining": player.time_bank_remaining,
                    "hole_card_count": player.hole_cards.len(),
                    "hole_cards": hole_cards,
                })
            })
            .collect::<Vec<_>>();

        serde_json::json!({
            "table_id": self.table_id,
            "hand_id": self.hand_id,
            "hand_started_at": self.hand_started_at,
            "hand_ended_at": self.hand_ended_at,
            "hand_active": self.hand_active,
            "pending_initial_hand_start_at": self.pending_initial_hand_start_at,
            "pending_restart_hand_start_at": self.pending_restart_hand_start_at,
            "action_start_at": self.action_start_at,
            "button_seat": self.button_seat,
            "acting_seat": self.acting_seat,
            "current_bet": self.current_bet,
            "current_bet_display": format_chips(self.current_bet),
            "min_raise": self.min_raise,
            "min_raise_display": format_chips(self.min_raise),
            "small_blind": self.small_blind,
            "small_blind_display": format_chips(self.small_blind),
            "big_blind": self.big_blind,
            "big_blind_display": format_chips(self.big_blind),
            "street": self.street,
            "board": self.board.iter().map(|card| card.to_string()).collect::<Vec<_>>(),
            "deck_remaining": self.deck.len(),
            "players": players,
            "pots": self.calculate_side_pots().into_iter().map(|pot| serde_json::json!({
                "amount": pot.amount,
                "amount_display": format_chips(pot.amount),
                "eligible_player_ids": pot.eligible_player_ids,
                "is_return": pot.is_return,
                "return_to_player_id": pot.return_to_player_id,
            })).collect::<Vec<_>>(),
            "pot_amount": self.calculate_total_pot_amount(),
            "pot_amount_display": format_chips(self.calculate_total_pot_amount()),
            "settled_pot_amount": self.calculate_settled_pot_amount(),
            "settled_pot_amount_display": format_chips(self.calculate_settled_pot_amount()),
            "action_timeout_seconds": action_timeout_seconds,
            "action_base_timeout_seconds": base_timeout_seconds,
            "action_deadline_at": action_deadline_at,
            "server_now": server_now,
            "action_history": self.action_history.iter().map(|item| serde_json::to_value(item).unwrap()).collect::<Vec<_>>(),
            "last_action": self.last_action,
            "settlement": self.settlement.as_ref().map(settlement_snapshot_value),
        })
    }

    pub fn get_private_state_snapshot(&self, viewer_player_id: &str) -> Value {
        let mut snapshot = self.get_state_snapshot();
        let settlement_winner_ids = self
            .settlement
            .as_ref()
            .map(|settlement| {
                let mut ids = settlement
                    .winners
                    .iter()
                    .map(|winner| winner.player_id.clone())
                    .collect::<std::collections::HashSet<_>>();
                if ids.is_empty() {
                    for award in &settlement.awards {
                        for winner_id in &award.winner_ids {
                            ids.insert(winner_id.clone());
                        }
                    }
                }
                ids
            })
            .unwrap_or_default();
        let all_in_showdown_live_ids = self
            .settlement
            .as_ref()
            .filter(|settlement| !settlement.winners.is_empty())
            .filter(|_| self.players.iter().any(|player| player.status == "all_in"))
            .map(|_| {
                self.players_still_in_hand()
                    .into_iter()
                    .map(|player| player.player_id)
                    .collect::<std::collections::HashSet<_>>()
            })
            .unwrap_or_default();
        if let Some(players) = snapshot.get_mut("players").and_then(Value::as_array_mut) {
            if let Some(viewer) = self.get_player(viewer_player_id) {
                for player in players.iter_mut() {
                    if let Some(map) = player.as_object_mut() {
                        let player_id = map.get("player_id").and_then(Value::as_str).unwrap_or("");
                        let should_reveal = player_id == viewer_player_id
                            || settlement_winner_ids.contains(player_id)
                            || all_in_showdown_live_ids.contains(player_id);
                        map.insert(
                            "hole_cards".to_string(),
                            serde_json::json!(if should_reveal {
                                if player_id == viewer_player_id {
                                    viewer
                                        .hole_cards
                                        .iter()
                                        .map(|card| card.to_string())
                                        .collect::<Vec<_>>()
                                } else if let Some(other_player) = self.get_player(player_id) {
                                    other_player
                                        .hole_cards
                                        .iter()
                                        .map(|card| card.to_string())
                                        .collect::<Vec<_>>()
                                } else {
                                    Vec::<String>::new()
                                }
                            } else {
                                Vec::<String>::new()
                            }),
                        );
                    }
                }
            }
        }
        snapshot
    }

    pub fn calculate_side_pots(&self) -> Vec<SidePot> {
        let mut commitments = self
            .players
            .iter()
            .map(|player| (player.player_id.clone(), player.total_committed))
            .collect::<HashMap<_, _>>();
        commitments.extend(self.left_commitments.clone());
        let mut folded = self
            .players
            .iter()
            .filter(|player| player.status == "folded")
            .map(|player| player.player_id.clone())
            .collect::<HashSet<_>>();
        folded.extend(self.left_commitments.keys().cloned());
        build_side_pots(&commitments, &folded)
    }

    pub fn calculate_settled_pot_amount(&self) -> i64 {
        let seated_amount: i64 = self
            .players
            .iter()
            .map(|player| (player.total_committed - player.current_bet).max(0))
            .sum();
        seated_amount + self.left_commitments.values().sum::<i64>()
    }

    /// 桌面中央展示使用总待分配底池，包含当前轮仍停留在玩家下注区的筹码。
    pub fn calculate_total_pot_amount(&self) -> i64 {
        self.calculate_side_pots()
            .into_iter()
            .map(|pot| pot.amount)
            .sum()
    }

    pub fn get_player(&self, player_id: &str) -> Option<&PlayerState> {
        self.players
            .iter()
            .find(|player| player.player_id == player_id)
    }

    pub fn get_player_or_raise(&mut self, player_id: &str) -> &mut PlayerState {
        self.players
            .iter_mut()
            .find(|player| player.player_id == player_id)
            .unwrap_or_else(|| panic!("player is not seated at this table"))
    }

    pub fn take_finished_hand_record(&mut self) -> Option<HandRecord> {
        self.finished_hand_record.take()
    }

    pub fn action_time_config(&self) -> (f64, f64) {
        // 所有盲注档位统一使用新手桌规则：25 秒操作时间 + 10 秒时间银行。
        (25.0, 10.0)
    }

    pub fn action_deadline_at(&self) -> Option<f64> {
        if !self.hand_active || self.acting_seat.is_none() {
            return None;
        }
        let action_start_at = self.action_start_at?;
        let (base_seconds, _) = self.action_time_config();
        let actor = self
            .acting_seat
            .and_then(|seat| self.players.iter().find(|player| player.seat_no == seat))?;
        Some(action_start_at + base_seconds + actor.time_bank_remaining.max(0.0))
    }

    pub fn eligible_player_count_for_initial_start(&self) -> usize {
        self.players
            .iter()
            .filter(|player| player.stack > 0 && player.connected)
            .count()
    }

    pub fn should_wait_for_initial_start(&self) -> bool {
        !self.hand_active && self.eligible_player_count_for_initial_start() >= 2
    }

    pub fn begin_initial_hand_start(&mut self) -> Option<(u64, f64)> {
        if !self.should_wait_for_initial_start() || self.pending_initial_hand_start_at.is_some() {
            return None;
        }
        self.pending_initial_hand_start_generation =
            self.pending_initial_hand_start_generation.saturating_add(1);
        let deadline = now_epoch_seconds() + 5.0;
        self.pending_initial_hand_start_at = Some(deadline);
        Some((self.pending_initial_hand_start_generation, deadline))
    }

    pub fn clear_initial_hand_start(&mut self) {
        if self.pending_initial_hand_start_at.is_some() {
            self.pending_initial_hand_start_generation =
                self.pending_initial_hand_start_generation.saturating_add(1);
        }
        self.pending_initial_hand_start_at = None;
    }

    pub fn should_wait_for_restart_hand_start(&self) -> bool {
        !self.hand_active
            && self.settlement.is_some()
            && !self.has_players_awaiting_rebuy()
            && self.eligible_player_count_for_initial_start() >= 2
    }

    pub fn players_awaiting_rebuy(&self) -> Vec<String> {
        if self.hand_active || self.settlement.is_none() {
            return Vec::new();
        }
        self.players
            .iter()
            .filter(|player| player.connected && player.stack <= 0)
            .map(|player| player.player_id.clone())
            .collect()
    }

    pub fn has_players_awaiting_rebuy(&self) -> bool {
        !self.players_awaiting_rebuy().is_empty()
    }

    pub fn begin_restart_hand_start(&mut self) -> Option<(u64, f64)> {
        self.begin_restart_hand_start_with_delay(10.0)
    }

    pub fn begin_restart_hand_start_with_delay(
        &mut self,
        delay_seconds: f64,
    ) -> Option<(u64, f64)> {
        if !self.should_wait_for_restart_hand_start()
            || self.pending_restart_hand_start_at.is_some()
        {
            return None;
        }
        self.pending_restart_hand_start_generation =
            self.pending_restart_hand_start_generation.saturating_add(1);
        let deadline = now_epoch_seconds() + delay_seconds;
        self.pending_restart_hand_start_at = Some(deadline);
        Some((self.pending_restart_hand_start_generation, deadline))
    }

    pub fn clear_restart_hand_start(&mut self) {
        if self.pending_restart_hand_start_at.is_some() {
            self.pending_restart_hand_start_generation =
                self.pending_restart_hand_start_generation.saturating_add(1);
        }
        self.pending_restart_hand_start_at = None;
    }

    fn apply_action_internal(
        &mut self,
        player_id: String,
        action: String,
        amount: Option<i64>,
        is_timeout: bool,
    ) -> ActionResult {
        let action_street = self.street.clone();
        if !self.hand_active {
            panic!("no active hand");
        }
        self.repair_acting_seat();
        let actor_seat = self
            .get_player(&player_id)
            .map(|player| player.seat_no)
            .unwrap_or_else(|| panic!("player is not seated at this table"));
        if self.acting_seat != Some(actor_seat) {
            panic!("not this player's turn");
        }

        let actor = self.get_player_or_raise(&player_id).clone();
        let actor_display_name = actor.display_name.clone();
        if !matches!(actor.status.as_str(), "active" | "all_in") {
            panic!("player cannot act");
        }
        if actor.status == "all_in" {
            panic!("all-in players cannot act again");
        }

        self.update_action_clock_for_actor(&actor.player_id, is_timeout);
        let applied_amount = self.apply_player_chips(actor_seat, &action, amount);
        let remaining_active = self.players_still_in_hand();
        if remaining_active.len() == 1 {
            let winner = remaining_active[0].clone();
            self.hand_active = false;
            self.acting_seat = None;
            self.last_action = Some(serde_json::json!({
                "player_id": actor.player_id,
                "display_name": actor.display_name,
                "action": action,
                "amount": applied_amount,
                "winner": winner.player_id,
                "winner_display_name": winner.display_name,
                "is_timeout": is_timeout,
            }));
            self.settle_fold_win(&winner);
            self.record_action(
                Some(actor.player_id.clone()),
                &action,
                applied_amount,
                is_timeout,
                true,
                Some(actor_display_name.clone()),
                action_street.clone(),
            );
            self.finalize_hand_record("fold_win");
            self.remove_players_waiting_to_leave();
            return self.action_result(
                action,
                applied_amount,
                &actor.player_id,
                &actor_display_name,
                true,
            );
        }

        let mut next_seat = self.determine_next_actor(actor_seat);
        if self.betting_round_complete() {
            next_seat = self.advance_street();
        } else {
            self.action_start_at = Some(now_epoch_seconds());
        }
        self.acting_seat = next_seat;
        if self.hand_active && self.acting_seat.is_some() {
            self.action_timeout_generation = self.action_timeout_generation.saturating_add(1);
        }
        self.last_action = Some(serde_json::json!({
            "player_id": actor.player_id,
            "display_name": actor.display_name,
            "action": action,
            "amount": applied_amount,
            "street": action_street,
            "is_timeout": is_timeout,
        }));
        self.record_action(
            Some(actor.player_id.clone()),
            &action,
            applied_amount,
            is_timeout,
            !self.hand_active,
            Some(actor_display_name.clone()),
            action_street,
        );
        if !self.hand_active {
            self.remove_players_waiting_to_leave();
        }
        self.action_result(
            action,
            applied_amount,
            &actor.player_id,
            &actor_display_name,
            !self.hand_active,
        )
    }

    fn apply_player_chips(&mut self, seat_no: usize, action: &str, amount: Option<i64>) -> i64 {
        let current_bet = self.current_bet;
        let min_raise = self.min_raise;
        let actor_index = self
            .players
            .iter()
            .position(|player| player.seat_no == seat_no)
            .expect("player exists");
        let mut reopen_actor_id: Option<String> = None;
        let committed = {
            let actor = self.players.get_mut(actor_index).expect("player exists");
            match action {
                "fold" => {
                    actor.status = "folded".to_string();
                    actor.acted_this_round = true;
                    0
                }
                "check" => {
                    if actor.current_bet != current_bet {
                        panic!("cannot check when facing a bet");
                    }
                    actor.acted_this_round = true;
                    0
                }
                "call" => {
                    let target = current_bet - actor.current_bet;
                    if target <= 0 {
                        panic!("nothing to call");
                    }
                    let committed = Self::commit_chips(actor, target);
                    actor.acted_this_round = true;
                    committed
                }
                "bet" | "raise" => {
                    let target_total =
                        amount.unwrap_or_else(|| panic!("raise amount must be positive"));
                    if target_total <= 0 {
                        panic!("raise amount must be positive");
                    }
                    if action == "bet" && current_bet != 0 {
                        panic!("use raise when a bet already exists");
                    }
                    if actor.acted_this_round && actor.current_bet < current_bet {
                        panic!("raise action is not reopened");
                    }
                    if target_total <= current_bet {
                        panic!("raise must exceed current bet");
                    }
                    let raise_size = target_total - current_bet;
                    let needed = target_total - actor.current_bet;
                    if needed > actor.stack {
                        panic!("raise exceeds player stack");
                    }
                    if raise_size < min_raise && actor.stack > needed {
                        panic!("raise is below minimum raise size");
                    }
                    let committed = Self::commit_chips(actor, needed);
                    let actual_raise_size = actor.current_bet - current_bet;
                    let is_full_raise = actual_raise_size >= min_raise;
                    if is_full_raise {
                        self.min_raise = self.min_raise.max(actual_raise_size);
                        reopen_actor_id = Some(actor.player_id.clone());
                    }
                    self.current_bet = actor.current_bet;
                    actor.acted_this_round = true;
                    committed
                }
                _ => panic!("unsupported action: {action}"),
            }
        };
        if let Some(actor_id) = reopen_actor_id {
            self.reset_other_players_action_flags(&actor_id);
        }
        committed
    }

    fn action_result(
        &self,
        action: String,
        amount: i64,
        actor_id: &str,
        actor_display_name: &str,
        hand_complete: bool,
    ) -> ActionResult {
        ActionResult {
            action,
            amount,
            actor: actor_id.to_string(),
            actor_display_name: actor_display_name.to_string(),
            street: self.street.clone(),
            next_to_act: self.acting_seat.map(|seat| seat as i64),
            hand_complete,
        }
    }

    fn post_blind(&mut self, seat_no: usize, blind_amount: i64, acted: bool) {
        let player = self
            .players
            .iter_mut()
            .find(|player| player.seat_no == seat_no)
            .expect("blind seat exists");
        let posted = Self::commit_chips(player, blind_amount);
        player.acted_this_round = acted;
        if posted < blind_amount {
            player.status = "all_in".to_string();
        }
    }

    fn commit_chips(player: &mut PlayerState, amount: i64) -> i64 {
        let committed = player.stack.min(amount);
        player.stack -= committed;
        player.current_bet += committed;
        player.total_committed += committed;
        if player.stack == 0 {
            player.status = "all_in".to_string();
        }
        committed
    }

    fn reset_other_players_action_flags(&mut self, actor_id: &str) {
        for player in &mut self.players {
            if player.player_id != actor_id && player.status == "active" {
                player.acted_this_round = false;
            }
        }
    }

    fn players_still_in_hand(&self) -> Vec<PlayerState> {
        self.ordered_players()
            .into_iter()
            .filter(|player| matches!(player.status.as_str(), "active" | "all_in"))
            .collect()
    }

    fn betting_round_complete(&self) -> bool {
        let actionable_players: Vec<&PlayerState> = self
            .players
            .iter()
            .filter(|player| player.status == "active")
            .collect();
        if actionable_players.is_empty() {
            return true;
        }
        actionable_players
            .iter()
            .all(|player| player.acted_this_round && player.current_bet == self.current_bet)
    }

    fn advance_street(&mut self) -> Option<usize> {
        if !self.state_machine.can_advance() {
            self.hand_active = false;
            return None;
        }
        self.state_machine.advance();
        self.street = self.state_machine.street.clone();
        self.deal_board_for_current_street();
        if self.street == "showdown" {
            self.action_start_at = None;
            self.settle_showdown();
            self.finalize_hand_record("showdown");
            return None;
        }

        self.action_start_at = Some(now_epoch_seconds() + 1.9);
        self.current_bet = 0;
        self.min_raise = self.big_blind;
        for player in &mut self.players {
            player.current_bet = 0;
            player.acted_this_round = player.status != "active";
        }
        let active_seats: Vec<usize> = self
            .ordered_players()
            .into_iter()
            .filter(|player| player.status == "active")
            .map(|player| player.seat_no)
            .collect();
        if active_seats.len() <= 1 {
            self.runout_to_showdown();
            return None;
        }
        if active_seats.len() == 2 {
            let button_seat = self.button_seat.unwrap_or(active_seats[0]);
            return Some(self.next_occupied_seat(button_seat, &active_seats));
        }
        Some(self.next_occupied_seat(self.button_seat.unwrap_or(1), &active_seats))
    }

    fn runout_to_showdown(&mut self) {
        while self.street != "showdown" {
            self.state_machine.advance();
            self.street = self.state_machine.street.clone();
            self.deal_board_for_current_street();
        }
        self.settle_showdown();
        self.finalize_hand_record("showdown");
    }

    fn deal_hole_cards(&mut self, players: &[PlayerState]) {
        for _ in 0..2 {
            for player in players {
                let card = self.draw_card();
                if let Some(target) = self
                    .players
                    .iter_mut()
                    .find(|item| item.player_id == player.player_id)
                {
                    target.hole_cards.push(card);
                }
            }
        }
    }

    fn deal_board_for_current_street(&mut self) {
        match self.street.as_str() {
            "flop" => {
                let c1 = self.draw_card();
                let c2 = self.draw_card();
                let c3 = self.draw_card();
                self.board.push(c1);
                self.board.push(c2);
                self.board.push(c3);
            }
            "turn" | "river" => {
                let card = self.draw_card();
                self.board.push(card);
            }
            _ => {}
        }
    }

    fn draw_card(&mut self) -> Card {
        self.deck.pop().unwrap_or_else(|| panic!("deck is empty"))
    }

    fn settle_showdown(&mut self) {
        let live_players = self
            .ordered_players()
            .into_iter()
            .filter(|player| matches!(player.status.as_str(), "active" | "all_in"))
            .collect::<Vec<_>>();
        let result = settle_showdown_with_rake(
            &self.board,
            &live_players
                .iter()
                .map(|player| PlayerShowdown {
                    player_id: player.player_id.clone(),
                    display_name: player.display_name.clone(),
                    seat_no: player.seat_no,
                    hole_cards: player.hole_cards.clone(),
                })
                .collect::<Vec<_>>(),
            &self.calculate_side_pots(),
            self.button_seat,
            self.hand_rake_config,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        validate_settlement_amounts(&result).unwrap_or_else(|err| panic!("{err}"));
        self.settlement = Some(result.clone());
        for player in &mut self.players {
            player.stack += result.payouts.get(&player.player_id).copied().unwrap_or(0);
            player.current_bet = 0;
            player.acted_this_round = true;
        }
        self.current_bet = 0;
        self.acting_seat = None;
        self.action_start_at = None;
        self.pending_restart_hand_start_at = None;
        self.hand_active = false;
        self.hand_ended_at = Some(now_iso());
        self.remove_players_waiting_to_leave();
    }

    fn settle_fold_win(&mut self, winner: &PlayerState) {
        let side_pots = self.calculate_side_pots();
        let total_amount: i64 = side_pots.iter().map(|pot| pot.amount).sum();
        if total_amount <= 0 {
            self.settlement = Some(SettlementResult {
                board: self.board.clone(),
                awards: Vec::new(),
                payouts: HashMap::from([(winner.player_id.clone(), 0)]),
                winners: Vec::new(),
                total_rake: 0,
            });
            self.action_start_at = None;
            self.pending_restart_hand_start_at = None;
            self.hand_ended_at = Some(now_iso());
            return;
        }

        let mut awards = Vec::new();
        let mut payouts: HashMap<String, i64> = HashMap::new();
        let mut total_rake = 0;
        let pot_rakes = crate::poker::settlement::allocate_rake_by_pot(&side_pots, self.hand_rake_config);
        for (pot, rake_amount) in side_pots.into_iter().zip(pot_rakes) {
            let player_id = if pot.is_return {
                pot.return_to_player_id
                    .clone()
                    .unwrap_or_else(|| winner.player_id.clone())
            } else {
                winner.player_id.clone()
            };
            let distributable_amount = pot.amount - rake_amount;
            total_rake += rake_amount;
            *payouts.entry(player_id.clone()).or_insert(0) += distributable_amount;
            awards.push(crate::poker::settlement::PotAward {
                amount: pot.amount,
                winner_ids: vec![player_id.clone()],
                payouts: HashMap::from([(player_id, distributable_amount)]),
                hand_name: None,
                winning_cards: Vec::new(),
                is_return: pot.is_return,
                rake_amount,
                distributable_amount,
            });
        }

        for player in &mut self.players {
            player.stack += payouts.get(&player.player_id).copied().unwrap_or(0);
            player.current_bet = 0;
            player.acted_this_round = true;
        }
        self.current_bet = 0;
        self.settlement = Some(SettlementResult {
            board: self.board.clone(),
            awards,
            payouts,
            winners: Vec::new(),
            total_rake,
        });
        self.action_start_at = None;
        self.pending_restart_hand_start_at = None;
        self.hand_ended_at = Some(now_iso());
    }

    fn default_timeout_action(&self, actor: &PlayerState) -> String {
        if actor.current_bet == self.current_bet {
            return "check".to_string();
        }
        "fold".to_string()
    }

    fn update_action_clock_for_actor(&mut self, actor_id: &str, is_timeout: bool) {
        let (base_seconds, _) = self.action_time_config();
        let action_start_at = self.action_start_at;
        let now = now_epoch_seconds();
        let Some(player) = self
            .players
            .iter_mut()
            .find(|player| player.player_id == actor_id)
        else {
            return;
        };
        if is_timeout {
            player.time_bank_remaining = 0.0;
            return;
        }

        if let Some(start_at) = action_start_at {
            let bank_used = (now - start_at - base_seconds).max(0.0);
            if bank_used > 0.0 {
                player.time_bank_remaining = (player.time_bank_remaining - bank_used).max(0.0);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_action(
        &mut self,
        player_id: Option<String>,
        action: &str,
        amount: i64,
        is_timeout: bool,
        hand_complete: bool,
        display_name: Option<String>,
        street: String,
    ) {
        self.action_history.push(ActionHistoryItem {
            hand_id: self.hand_id.clone(),
            player_id,
            display_name,
            action: action.to_string(),
            amount,
            street,
            next_to_act: self.acting_seat,
            hand_complete,
            is_timeout,
            created_at: now_iso(),
        });
    }

    fn finalize_hand_record(&mut self, end_reason: &str) {
        let Some(hand_id) = self.hand_id.clone() else {
            return;
        };
        let winner_detail_map: HashMap<String, (Vec<String>, Vec<String>, String)> = self
            .settlement
            .as_ref()
            .map(|settlement| {
                settlement
                    .winners
                    .iter()
                    .map(|winner| {
                        (
                            winner.player_id.clone(),
                            (
                                winner.hole_cards.iter().map(ToString::to_string).collect(),
                                winner.best_cards.iter().map(ToString::to_string).collect(),
                                winner.hand_name.clone(),
                            ),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let winner_ids = self
            .settlement
            .as_ref()
            .map(|settlement| {
                settlement
                    .payouts
                    .iter()
                    .filter_map(|(player_id, payout)| (*payout > 0).then_some(player_id.clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let record = HandRecord {
            hand_id,
            table_id: self.table_id.clone(),
            started_at: self.hand_started_at.clone(),
            ended_at: self.hand_ended_at.clone().or_else(|| Some(now_iso())),
            end_reason: end_reason.to_string(),
            small_blind: self.small_blind,
            big_blind: self.big_blind,
            button_seat: self.button_seat,
            board: self.board.iter().map(|card| card.to_string()).collect(),
            players: self
                .ordered_players()
                .into_iter()
                .map(|player| {
                    let hole_cards = player
                        .hole_cards
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>();
                    let evaluated = if player.hole_cards.len() + self.board.len() >= 5 {
                        let mut cards = player.hole_cards.clone();
                        cards.extend(self.board.clone());
                        evaluate_hand(&cards).ok()
                    } else {
                        None
                    };
                    let winner_detail = winner_detail_map.get(&player.player_id);
                    let best_cards = winner_detail
                        .map(|(_, best_cards, _)| best_cards.clone())
                        .or_else(|| {
                            evaluated.as_ref().map(|value| {
                                value.best_cards.iter().map(ToString::to_string).collect()
                            })
                        })
                        .unwrap_or_default();
                    let hand_name = winner_detail
                        .map(|(_, _, hand_name)| hand_name.clone())
                        .or_else(|| evaluated.as_ref().map(|value| value.name.clone()));

                    HandPlayerRecord {
                        player_id: player.player_id,
                        display_name: player.display_name,
                        seat_no: player.seat_no,
                        starting_stack: player.starting_stack,
                        ending_stack: player.stack,
                        total_committed: player.total_committed,
                        status: player.status,
                        connected: player.connected,
                        hole_cards: winner_detail
                            .map(|(hole_cards, _, _)| hole_cards.clone())
                            .unwrap_or(hole_cards),
                        best_cards,
                        hand_name,
                    }
                })
                .collect(),
            actions: self
                .action_history
                .iter()
                .map(|item| serde_json::to_value(item).unwrap())
                .collect(),
            settlement: self.settlement.as_ref().map(settlement_snapshot_value),
            winner_ids,
        };
        self.finished_hand_record = Some(record);
    }

    fn remove_players_waiting_to_leave(&mut self) {
        self.players.retain(|player| {
            !player.leave_after_hand || (self.hand_active && player.total_committed > 0)
        });
        self.reseat_players();
    }

    fn determine_next_actor(&self, current_seat: usize) -> Option<usize> {
        let active_seats: Vec<usize> = self
            .ordered_players()
            .into_iter()
            .filter(|player| player.status == "active")
            .map(|player| player.seat_no)
            .collect();
        if active_seats.is_empty() {
            return None;
        }
        Some(self.next_occupied_seat(current_seat, &active_seats))
    }

    /// Keep the timer and action handler pointed at a player who can still act.
    /// All-in players remain eligible to win pots, but must never receive another turn.
    fn repair_acting_seat(&mut self) {
        let Some(acting_seat) = self.acting_seat else {
            return;
        };
        let is_actionable = self
            .players
            .iter()
            .any(|player| player.seat_no == acting_seat && player.status == "active");
        if is_actionable {
            return;
        }

        if self.betting_round_complete() {
            self.acting_seat = self.advance_street();
            if self.acting_seat.is_some() {
                self.action_timeout_generation = self.action_timeout_generation.saturating_add(1);
            }
            return;
        }

        if let Some(next_seat) = self.determine_next_actor(acting_seat) {
            self.acting_seat = Some(next_seat);
            self.action_start_at = Some(now_epoch_seconds());
            self.action_timeout_generation = self.action_timeout_generation.saturating_add(1);
        } else if self.hand_active {
            self.advance_street();
        }
    }

    fn next_button(&self, occupied_seats: &[usize]) -> usize {
        if let Some(button_seat) = self.button_seat {
            self.next_occupied_seat(button_seat, occupied_seats)
        } else {
            occupied_seats[0]
        }
    }

    fn next_occupied_seat(&self, from_seat: usize, occupied_seats: &[usize]) -> usize {
        let mut ordered = occupied_seats.to_vec();
        ordered.sort_unstable();
        ordered
            .into_iter()
            .find(|seat| *seat > from_seat)
            .unwrap_or_else(|| *occupied_seats.first().unwrap())
    }

    fn seat_map(&self) -> HashMap<usize, PlayerState> {
        self.players
            .iter()
            .cloned()
            .map(|player| (player.seat_no, player))
            .collect()
    }

    fn ordered_players(&self) -> Vec<PlayerState> {
        let mut players = self.players.clone();
        players.sort_by_key(|player| player.seat_no);
        players
    }

    fn reseat_players(&mut self) {
        self.players.sort_by_key(|player| player.seat_no);
        for (index, player) in self.players.iter_mut().enumerate() {
            player.seat_no = index + 1;
        }
    }

    fn recompute_acting_seat(&mut self) {
        self.acting_seat = self.players.first().map(|player| player.seat_no);
    }
}

fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

fn now_epoch_seconds() -> f64 {
    Utc::now().timestamp_millis() as f64 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::PokerEngine;
    use crate::poker::settlement::SettlementResult;
    use std::collections::HashMap;

    #[test]
    fn join_table_does_not_start_after_two_players() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        assert!(!engine.hand_active);
        assert!(engine.pending_initial_hand_start_at.is_none());

        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);

        assert!(!engine.hand_active);
        assert!(engine.pending_initial_hand_start_at.is_none());
        assert_eq!(engine.players.len(), 2);
    }

    #[test]
    fn initial_start_can_be_scheduled_for_two_players() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);

        let start = engine.begin_initial_hand_start();
        assert!(start.is_some());
        assert!(engine.pending_initial_hand_start_at.is_some());
    }

    #[test]
    fn restart_can_be_scheduled_after_new_player_joins_settled_heads_up_table() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);
        engine.start_hand();

        engine.leave_table("p2");
        assert!(!engine.hand_active);
        assert!(engine.settlement.is_some());
        assert_eq!(engine.players.len(), 1);
        assert!(!engine.should_wait_for_restart_hand_start());

        engine.join_table("p3".to_string(), Some("Carol".to_string()), 1_000);
        assert!(engine.should_wait_for_restart_hand_start());
        assert!(engine.begin_restart_hand_start_with_delay(5.0).is_some());
        assert!(engine.pending_restart_hand_start_at.is_some());
    }

    #[test]
    fn disconnected_busted_player_does_not_block_restart_after_new_player_joins() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);
        engine.hand_id = Some("hand-1".to_string());
        engine.hand_active = false;
        engine.settlement = Some(SettlementResult {
            board: Vec::new(),
            awards: Vec::new(),
            payouts: HashMap::new(),
            winners: Vec::new(),
            total_rake: 0,
        });
        let disconnected = engine
            .players
            .iter_mut()
            .find(|player| player.player_id == "p2")
            .unwrap();
        disconnected.connected = false;
        disconnected.stack = 0;

        assert!(engine.players_awaiting_rebuy().is_empty());
        assert!(!engine.should_wait_for_restart_hand_start());

        engine.join_table("p3".to_string(), Some("Carol".to_string()), 1_000);

        assert!(engine.should_wait_for_restart_hand_start());
        assert!(engine.begin_restart_hand_start_with_delay(5.0).is_some());
        engine.start_hand();

        assert!(engine.hand_active);
        assert_eq!(engine.get_player("p1").unwrap().hole_cards.len(), 2);
        assert_eq!(engine.get_player("p3").unwrap().hole_cards.len(), 2);
        assert!(engine.get_player("p2").unwrap().hole_cards.is_empty());
        assert_eq!(engine.get_player("p2").unwrap().status, "waiting");
    }

    #[test]
    fn busted_player_blocks_restart_until_rebuy() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);
        engine.join_table("p3".to_string(), Some("Carol".to_string()), 1_000);
        engine.hand_id = Some("hand-1".to_string());
        engine.hand_active = false;
        engine.settlement = Some(SettlementResult {
            board: Vec::new(),
            awards: Vec::new(),
            payouts: HashMap::new(),
            winners: Vec::new(),
            total_rake: 0,
        });
        engine
            .players
            .iter_mut()
            .find(|player| player.player_id == "p1")
            .unwrap()
            .stack = 0;

        assert_eq!(engine.players_awaiting_rebuy(), vec!["p1".to_string()]);
        assert!(!engine.should_wait_for_restart_hand_start());

        let rebought = engine.rebuy_player("p1", 5_000).unwrap();

        assert_eq!(rebought.stack, 5_000);
        assert!(engine.players_awaiting_rebuy().is_empty());
        assert!(engine.should_wait_for_restart_hand_start());
    }

    #[test]
    fn start_hand_defers_first_action_until_after_deal_animation() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);

        engine.start_hand();

        assert!(engine.hand_active);
        assert!(engine.action_start_at.is_some());
    }

    #[test]
    fn heads_up_preflop_waits_for_big_blind_after_button_calls() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);

        engine.start_hand();

        assert_eq!(engine.street, "preflop");
        assert_eq!(engine.button_seat, Some(1));
        assert_eq!(engine.acting_seat, Some(1));

        engine.apply_action("p1".to_string(), "call".to_string(), None);

        assert_eq!(engine.street, "preflop");
        assert_eq!(engine.acting_seat, Some(2));

        engine.apply_action("p2".to_string(), "check".to_string(), None);

        assert_eq!(engine.street, "flop");
        assert_eq!(engine.board.len(), 3);
        assert_eq!(engine.acting_seat, Some(2));

        engine.apply_action("p2".to_string(), "check".to_string(), None);

        assert_eq!(engine.street, "flop");
        assert_eq!(engine.acting_seat, Some(1));
    }

    #[test]
    fn action_time_config_follows_blind_level() {
        let beginner = PokerEngine::new("beginner".to_string(), 6, 10, 20);
        let advanced = PokerEngine::new("advanced".to_string(), 6, 50, 100);
        let expert = PokerEngine::new("expert".to_string(), 6, 100, 200);

        assert_eq!(beginner.action_time_config(), (25.0, 10.0));
        assert_eq!(advanced.action_time_config(), (25.0, 10.0));
        assert_eq!(expert.action_time_config(), (25.0, 10.0));
    }

    #[test]
    fn timeout_checks_when_possible_and_folds_when_facing_bet() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);

        engine.start_hand();
        let fold_result = engine.apply_timeout_action();

        assert_eq!(fold_result.action, "fold");
        assert!(!engine.hand_active);

        let mut engine = PokerEngine::new("table-2".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);

        engine.start_hand();
        engine.apply_action("p1".to_string(), "call".to_string(), None);
        let check_result = engine.apply_timeout_action();

        assert_eq!(check_result.action, "check");
        assert_eq!(engine.street, "flop");
    }

    #[test]
    fn timeout_does_not_skip_next_hand() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);
        engine.join_table("p3".to_string(), Some("Carol".to_string()), 1_000);

        engine.start_hand();
        assert_eq!(engine.acting_seat, Some(1));

        engine.apply_timeout_action();

        let timed_out_player = engine.get_player("p1").unwrap();
        assert_eq!(timed_out_player.time_bank_remaining, 0.0);

        engine.hand_active = false;
        engine.settlement = None;
        engine.start_hand();

        let timed_out_player = engine.get_player("p1").unwrap();
        assert_eq!(timed_out_player.status, "active");
        assert_eq!(timed_out_player.hole_cards.len(), 2);
        assert_eq!(timed_out_player.time_bank_remaining, 10.0);
        assert_eq!(engine.get_player("p2").unwrap().hole_cards.len(), 2);
        assert_eq!(engine.get_player("p3").unwrap().hole_cards.len(), 2);
    }

    #[test]
    fn action_history_keeps_the_street_where_the_action_happened() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 1_000);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 1_000);

        engine.start_hand();
        engine.apply_action("p1".to_string(), "call".to_string(), None);
        engine.apply_action("p2".to_string(), "check".to_string(), None);

        let last_two = engine
            .action_history
            .iter()
            .rev()
            .take(2)
            .collect::<Vec<_>>();
        assert_eq!(last_two[0].street, "preflop");
        assert_eq!(last_two[1].street, "preflop");
    }

    #[test]
    fn all_in_runout_creates_hand_history_record() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 100);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 100);

        engine.start_hand();
        engine.apply_action("p1".to_string(), "raise".to_string(), Some(100));
        engine.apply_action("p2".to_string(), "call".to_string(), None);

        assert!(!engine.hand_active);
        assert_eq!(engine.street, "showdown");
        assert_eq!(engine.board.len(), 5);
        let record = engine
            .take_finished_hand_record()
            .expect("all-in showdown should be recorded");
        assert_eq!(record.end_reason, "showdown");
        assert_eq!(record.players.len(), 2);
        assert!(record.players.iter().any(|player| player.player_id == "p1"));
        assert!(record.players.iter().any(|player| player.player_id == "p2"));
        assert!(record.settlement.is_some());
    }

    #[test]
    fn facing_all_in_call_runs_out_without_another_action() {
        let mut engine = PokerEngine::new("all-in-call".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 200);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 200);
        engine.start_hand();

        engine.apply_action("p1".to_string(), "raise".to_string(), Some(200));
        assert_eq!(engine.acting_seat, Some(2));
        assert_eq!(engine.get_player("p1").unwrap().status, "all_in");

        engine.apply_action("p2".to_string(), "call".to_string(), None);
        assert_eq!(engine.street, "showdown");
        assert!(!engine.hand_active);
        assert_eq!(engine.acting_seat, None);
        assert_eq!(engine.board.len(), 5);
    }

    #[test]
    fn fold_win_keeps_main_and_side_awards() {
        let mut engine = PokerEngine::new("table-1".to_string(), 6, 10, 20);
        engine.join_table("p1".to_string(), Some("Alice".to_string()), 500);
        engine.join_table("p2".to_string(), Some("Bob".to_string()), 100);
        engine.join_table("p3".to_string(), Some("Carol".to_string()), 0);

        for player in &mut engine.players {
            player.current_bet = 0;
            player.total_committed = match player.player_id.as_str() {
                "p1" => 100,
                "p2" => 100,
                "p3" => 200,
                _ => 0,
            };
            player.status = if player.player_id == "p1" {
                "active"
            } else {
                "folded"
            }
            .to_string();
        }

        let winner = engine.get_player("p1").unwrap().clone();
        engine.settle_fold_win(&winner);

        let settlement = engine.settlement.as_ref().unwrap();
        assert_eq!(settlement.awards.len(), 2);
        assert_eq!(settlement.awards[0].amount, 300);
        assert_eq!(settlement.awards[0].winner_ids, vec!["p1"]);
        assert!(!settlement.awards[0].is_return);
        assert_eq!(settlement.awards[1].amount, 100);
        assert_eq!(settlement.awards[1].winner_ids, vec!["p3"]);
        assert!(settlement.awards[1].is_return);
        assert_eq!(settlement.payouts.get("p1"), Some(&300));
        assert_eq!(settlement.payouts.get("p3"), Some(&100));
    }
}
