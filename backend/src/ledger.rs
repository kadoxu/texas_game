//! In-memory account ledger for the MVP.

use std::collections::HashMap;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub ledger_id: String,
    pub user_id: String,
    pub kind: String,
    pub amount: i64,
    pub balance_after: i64,
    pub table_id: Option<String>,
    pub hand_id: Option<String>,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Default)]
pub struct LedgerStore {
    entries: Vec<LedgerEntry>,
}

impl LedgerStore {
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        user_id: impl Into<String>,
        kind: impl Into<String>,
        amount: i64,
        balance_after: i64,
        table_id: Option<String>,
        hand_id: Option<String>,
        note: Option<String>,
    ) -> LedgerEntry {
        let entry = LedgerEntry {
            ledger_id: Uuid::new_v4().to_string(),
            user_id: user_id.into(),
            kind: kind.into(),
            amount,
            balance_after,
            table_id,
            hand_id,
            note,
            created_at: Utc::now().to_rfc3339(),
        };
        self.entries.push(entry.clone());
        entry
    }

    pub fn list_by_user(&self, user_id: &str, limit: usize, offset: usize) -> Vec<LedgerEntry> {
        self.entries
            .iter()
            .rev()
            .filter(|entry| entry.user_id == user_id)
            .skip(offset)
            .take(limit)
            .cloned()
            .collect()
    }

    pub fn count_by_user(&self, user_id: &str) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.user_id == user_id)
            .count()
    }

    pub fn sum_by_user_kind(&self, user_id: &str) -> HashMap<String, i64> {
        let mut summary = HashMap::new();
        for entry in self.entries.iter().filter(|entry| entry.user_id == user_id) {
            *summary.entry(entry.kind.clone()).or_insert(0) += entry.amount;
        }
        summary
    }
}

#[cfg(test)]
mod tests {
    use super::LedgerStore;

    #[test]
    fn list_by_user_returns_newest_first() {
        let mut store = LedgerStore::default();
        store.record(
            "u1",
            "table_buy_in",
            -100,
            900,
            Some("t1".to_string()),
            None,
            None,
        );
        store.record(
            "u2",
            "table_buy_in",
            -50,
            950,
            Some("t1".to_string()),
            None,
            None,
        );
        store.record(
            "u1",
            "table_cash_out",
            80,
            980,
            Some("t1".to_string()),
            None,
            None,
        );

        let entries = store.list_by_user("u1", 10, 0);

        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].kind, "table_cash_out");
        assert_eq!(entries[1].kind, "table_buy_in");
    }
}
