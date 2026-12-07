//! Documentation comment.
//!
//! Documentation comment.
//! Documentation comment.

use crate::{
    ledger::LedgerStore,
    metrics::Metrics,
    poker::{engine::PokerEngine, history::HandHistoryStore},
    rate_limit::RateLimiter,
};
use sqlx::PgPool;
use std::time::Instant;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tokio::sync::{mpsc::UnboundedSender, RwLock};

pub type TableConnections = HashMap<String, HashMap<String, UnboundedSender<String>>>;
pub type SupportConnections = HashMap<String, HashMap<String, UnboundedSender<String>>>;

#[derive(Clone, Debug)]
pub struct BotTableConfig {
    pub bot_ids: Vec<String>,
    pub difficulty: String,
    pub bot_joined_at: HashMap<String, Instant>,
    pub bot_exit_at: HashMap<String, Instant>,
    pub bot_exit_checked: HashSet<String>,
    pub next_bot_join_at: Option<Instant>,
    pub lifecycle_started: bool,
}

#[derive(Clone, Default)]
pub struct AppState {
    pub users_by_username: Arc<RwLock<HashMap<String, crate::api::auth::User>>>,
    pub users_by_id: Arc<RwLock<HashMap<String, crate::api::auth::User>>>,
    pub tokens: Arc<RwLock<HashMap<String, String>>>,
    pub tables: Arc<RwLock<HashMap<String, PokerEngine>>>,
    pub connections: Arc<RwLock<TableConnections>>,
    pub support_connections: Arc<RwLock<SupportConnections>>,
    pub admin_support_tickets: Arc<RwLock<HashMap<String, Instant>>>,
    pub hand_history: Arc<RwLock<HandHistoryStore>>,
    pub ledger: Arc<RwLock<LedgerStore>>,
    pub bot_tables: Arc<RwLock<HashMap<String, BotTableConfig>>>,
    pub db: Option<PgPool>,
    pub rate_limiter: Arc<RateLimiter>,
    pub metrics: Arc<Metrics>,
}

impl AppState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_db(db: Option<PgPool>) -> Self {
        Self {
            db,
            rate_limiter: Arc::new(RateLimiter::from_env()),
            metrics: Arc::new(Metrics::default()),
            ..Self::default()
        }
    }
}
