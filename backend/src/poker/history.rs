//! Documentation comment.
//!
//! Documentation comment.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HandPlayerRecord {
    /// Documentation comment.
    pub player_id: String,
    /// Documentation comment.
    pub display_name: String,
    /// Documentation comment.
    pub seat_no: usize,
    /// Documentation comment.
    pub starting_stack: i64,
    /// Documentation comment.
    pub ending_stack: i64,
    /// Documentation comment.
    pub total_committed: i64,
    /// Documentation comment.
    pub status: String,
    /// Documentation comment.
    pub connected: bool,
    #[serde(default)]
    pub hole_cards: Vec<String>,
    #[serde(default)]
    pub best_cards: Vec<String>,
    #[serde(default)]
    pub hand_name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HandRecord {
    /// Documentation comment.
    pub hand_id: String,
    /// Documentation comment.
    pub table_id: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub end_reason: String,
    pub small_blind: i64,
    pub big_blind: i64,
    pub button_seat: Option<usize>,
    #[serde(default)]
    pub board: Vec<String>,
    #[serde(default)]
    pub players: Vec<HandPlayerRecord>,
    #[serde(default)]
    pub actions: Vec<serde_json::Value>,
    pub settlement: Option<serde_json::Value>,
    #[serde(default)]
    pub winner_ids: Vec<String>,
}

#[derive(Default, Clone)]
pub struct HandHistoryStore {
    by_hand_id: HashMap<String, HandRecord>,
    table_index: HashMap<String, Vec<String>>,
}

impl HandHistoryStore {
    // 按结束时间读取本人已完成牌局，只克隆最终需要的少量记录。
    pub fn latest_completed_by_player(
        &self,
        player_id: &str,
        limit: usize,
    ) -> Result<Vec<HandRecord>, chrono::ParseError> {
        let mut records = Vec::new();
        for record in self.by_hand_id.values() {
            if !record.players.iter().any(|player| player.player_id == player_id) {
                continue;
            }
            let Some(ended_at) = record.ended_at.as_deref() else { continue; };
            let time = chrono::DateTime::parse_from_rfc3339(ended_at)?;
            records.push((time, record));          // 暂存引用，不克隆所有历史的底牌与动作。
        }
        records.sort_unstable_by(|left, right| {
            right.0.cmp(&left.0)
                .then_with(|| right.1.hand_id.cmp(&left.1.hand_id))
        });
        Ok(records.into_iter().take(limit).map(|(_, record)| record.clone()).collect())
    }

    /// Documentation comment.
    pub fn record(&mut self, record: HandRecord) {
        self.by_hand_id
            .insert(record.hand_id.clone(), record.clone());
        let table_records = self.table_index.entry(record.table_id.clone()).or_default();
        table_records.retain(|hand_id| hand_id != &record.hand_id);
        table_records.push(record.hand_id);
    }

    /// Documentation comment.
    pub fn get(&self, hand_id: &str) -> Option<HandRecord> {
        self.by_hand_id.get(hand_id).cloned()
    }

    /// Documentation comment.
    pub fn list_recent(
        &self,
        limit: usize,
        offset: usize,
        small_blind: Option<i64>,
        big_blind: Option<i64>,
        end_reason: Option<&str>,
    ) -> Vec<HandRecord> {
        self.filter_records(
            self.by_hand_id
                .values()
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect(),
            limit,
            offset,
            small_blind,
            big_blind,
            end_reason,
        )
    }

    /// Documentation comment.
    pub fn count_recent(
        &self,
        small_blind: Option<i64>,
        big_blind: Option<i64>,
        end_reason: Option<&str>,
    ) -> usize {
        self.filter_records(
            self.by_hand_id
                .values()
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect(),
            usize::MAX,
            0,
            small_blind,
            big_blind,
            end_reason,
        )
        .len()
    }

    /// Documentation comment.
    pub fn list_by_table(
        &self,
        table_id: &str,
        limit: usize,
        offset: usize,
        small_blind: Option<i64>,
        big_blind: Option<i64>,
        end_reason: Option<&str>,
    ) -> Vec<HandRecord> {
        let records = self
            .table_index
            .get(table_id)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .rev()
            .filter_map(|hand_id| self.by_hand_id.get(&hand_id).cloned())
            .collect();
        self.filter_records(records, limit, offset, small_blind, big_blind, end_reason)
    }

    /// Documentation comment.
    pub fn count_by_table(
        &self,
        table_id: &str,
        small_blind: Option<i64>,
        big_blind: Option<i64>,
        end_reason: Option<&str>,
    ) -> usize {
        self.list_by_table(table_id, usize::MAX, 0, small_blind, big_blind, end_reason)
            .len()
    }

    /// Documentation comment.
    pub fn list_by_player(
        &self,
        player_id: &str,
        limit: usize,
        offset: usize,
        small_blind: Option<i64>,
        big_blind: Option<i64>,
        end_reason: Option<&str>,
    ) -> Vec<HandRecord> {
        let records = self
            .by_hand_id
            .values()
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .filter(|record| {
                record
                    .players
                    .iter()
                    .any(|player| player.player_id == player_id)
            })
            .collect();
        self.filter_records(records, limit, offset, small_blind, big_blind, end_reason)
    }

    /// Documentation comment.
    pub fn count_by_player(
        &self,
        player_id: &str,
        small_blind: Option<i64>,
        big_blind: Option<i64>,
        end_reason: Option<&str>,
    ) -> usize {
        self.list_by_player(player_id, usize::MAX, 0, small_blind, big_blind, end_reason)
            .len()
    }

    /// Documentation comment.
    pub fn clear(&mut self) {
        self.by_hand_id.clear();
        self.table_index.clear();
    }

    pub fn remove_by_date(&mut self, date: &str) -> usize {
        let before = self.by_hand_id.len();
        self.by_hand_id.retain(|_, record| {
            let record_date = record
                .ended_at
                .as_deref()
                .or(record.started_at.as_deref())
                .and_then(|value| value.get(..10));
            record_date != Some(date)
        });
        self.rebuild_table_index();
        before.saturating_sub(self.by_hand_id.len())
    }

    fn rebuild_table_index(&mut self) {
        self.table_index.clear();
        for record in self.by_hand_id.values() {
            self.table_index
                .entry(record.table_id.clone())
                .or_default()
                .push(record.hand_id.clone());
        }
    }

    fn filter_records(
        &self,
        records: Vec<HandRecord>,
        limit: usize,
        offset: usize,
        small_blind: Option<i64>,
        big_blind: Option<i64>,
        end_reason: Option<&str>,
    ) -> Vec<HandRecord> {
        records
            .into_iter()
            .filter(|record| {
                small_blind.is_none_or(|value| record.small_blind == value)
                    && big_blind.is_none_or(|value| record.big_blind == value)
                    && end_reason.is_none_or(|value| record.end_reason == value)
            })
            .skip(offset)
            .take(limit)
            .collect()
    }
}
