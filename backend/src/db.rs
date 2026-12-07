//! PostgreSQL persistence for users and account ledger.

use std::collections::HashMap;

use crate::{api::auth::User, ledger::LedgerEntry};
use anyhow::Context;
use chrono::{DateTime, Utc};
use sqlx::{postgres::PgPoolOptions, PgPool, Row};
use uuid::Uuid;

// 定义传给Python的历史消息，只包含角色和正文。
#[derive(serde::Serialize)]
pub struct SupportAiHistory {
    pub role: String,                            // user表示玩家，assistant表示客服。
    pub content: String,                         // 不传用户身份、余额或其他数据库字段。
}

pub struct ExchangeOrderStatusUpdate {
    pub order: sqlx::postgres::PgRow,
    pub refund: Option<(User, LedgerEntry)>,
}

#[derive(Debug, Default)]
pub struct AdminCleanupResult {
    pub game_ledger_entries: u64,
    pub rake_entries: u64,
    pub hand_settlements: u64,
    pub exchange_ledger_entries: u64,
    pub exchange_orders: u64,
}

pub async fn connect_from_env() -> anyhow::Result<Option<PgPool>> {
    let database_url = match std::env::var("DATABASE_URL") {
        Ok(value) if !value.trim().is_empty() => value,
        _ => return Ok(None),
    };
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(&database_url)
        .await
        .context("failed to connect PostgreSQL with DATABASE_URL")?;
    migrate(&pool).await?;
    Ok(Some(pool))
}

async fn migrate(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            user_id TEXT PRIMARY KEY,
            username TEXT NOT NULL UNIQUE,
            nickname TEXT NOT NULL,
            avatar_url TEXT NOT NULL DEFAULT '',
            chips BIGINT NOT NULL DEFAULT 0,
            password_hash TEXT NOT NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
        )
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query("CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email_unique ON users (lower(username)) WHERE username LIKE '%@%'")
        .execute(pool).await?;
    sqlx::query(r#"CREATE TABLE IF NOT EXISTS email_verification_codes (
        email TEXT PRIMARY KEY, code_hash TEXT NOT NULL, expires_at TIMESTAMPTZ NOT NULL,
        last_sent_at TIMESTAMPTZ NOT NULL, attempts INTEGER NOT NULL DEFAULT 0,
        sends_in_window INTEGER NOT NULL DEFAULT 1, window_started_at TIMESTAMPTZ NOT NULL DEFAULT now()
    )"#).execute(pool).await?;
    sqlx::query(r#"CREATE TABLE IF NOT EXISTS password_reset_codes (
        email TEXT PRIMARY KEY, code_hash TEXT NOT NULL, expires_at TIMESTAMPTZ NOT NULL,
        last_sent_at TIMESTAMPTZ NOT NULL, attempts INTEGER NOT NULL DEFAULT 0,
        sends_in_window INTEGER NOT NULL DEFAULT 1, window_started_at TIMESTAMPTZ NOT NULL DEFAULT now()
    )"#).execute(pool).await?;

    sqlx::query("ALTER TABLE users ADD COLUMN IF NOT EXISTS last_checkin_date DATE")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE users ADD COLUMN IF NOT EXISTS invite_code TEXT")
        .execute(pool).await?;
    sqlx::query("ALTER TABLE users ADD COLUMN IF NOT EXISTS inviter_user_id TEXT")
        .execute(pool).await?;
    sqlx::query("CREATE UNIQUE INDEX IF NOT EXISTS idx_users_invite_code ON users(invite_code) WHERE invite_code IS NOT NULL")
        .execute(pool).await?;
    sqlx::query(r#"CREATE TABLE IF NOT EXISTS daily_checkins (
        id TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
        checkin_date DATE NOT NULL, consecutive_days INTEGER NOT NULL, reward_amount BIGINT NOT NULL,
        created_at TIMESTAMPTZ NOT NULL DEFAULT now(), UNIQUE(user_id, checkin_date)
    )"#).execute(pool).await?;
    sqlx::query(r#"CREATE TABLE IF NOT EXISTS operation_rewards (
        reward_id TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
        reward_type TEXT NOT NULL, amount BIGINT NOT NULL, source_user_id TEXT, source_order_id TEXT,
        status TEXT NOT NULL DEFAULT 'completed', note TEXT, created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
        UNIQUE(reward_type, source_order_id)
    )"#).execute(pool).await?;

    sqlx::query("ALTER TABLE users ADD COLUMN IF NOT EXISTS wallet_address TEXT")
        .execute(pool)
        .await?;

    sqlx::query("ALTER TABLE users ADD COLUMN IF NOT EXISTS wallet_provider TEXT")
        .execute(pool)
        .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS auth_sessions (
            session_id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
            token_hash TEXT NOT NULL UNIQUE,
            expires_at TIMESTAMPTZ NOT NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
            revoked_at TIMESTAMPTZ
        )
        "#,
    )
    .execute(pool)
    .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_auth_sessions_user ON auth_sessions(user_id)")
        .execute(pool)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_auth_sessions_active ON auth_sessions(token_hash, expires_at) WHERE revoked_at IS NULL")
        .execute(pool)
        .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS ledger_entries (
            ledger_id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            amount BIGINT NOT NULL,
            balance_after BIGINT NOT NULL,
            table_id TEXT,
            hand_id TEXT,
            note TEXT,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now()
        )
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_ledger_entries_user_created ON ledger_entries(user_id, created_at DESC)",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS rake_entries (
            rake_id TEXT PRIMARY KEY,
            hand_id TEXT NOT NULL,
            table_id TEXT NOT NULL,
            pot_index INTEGER NOT NULL,
            pot_type TEXT NOT NULL,
            pot_amount BIGINT NOT NULL,
            rake_amount BIGINT NOT NULL,
            distributable_amount BIGINT NOT NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
            UNIQUE (hand_id, pot_index)
        )
        "#,
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_rake_entries_created ON rake_entries(created_at DESC)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS hand_settlements (
            hand_id TEXT PRIMARY KEY,
            table_id TEXT NOT NULL,
            total_rake BIGINT NOT NULL DEFAULT 0,
            settled_at TIMESTAMPTZ NOT NULL DEFAULT now()
        )
        "#,
    )
    .execute(pool)
    .await?;
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS admin_audit_logs (
            audit_id TEXT PRIMARY KEY,
            admin_subject TEXT NOT NULL,
            action TEXT NOT NULL,
            target TEXT NOT NULL,
            before_value JSONB,
            after_value JSONB,
            success BOOLEAN NOT NULL,
            error_message TEXT,
            request_id TEXT,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now()
        )
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS support_conversations (
            conversation_id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
            status TEXT NOT NULL DEFAULT 'open',
            assigned_admin_id TEXT,
            unread_admin_count INTEGER NOT NULL DEFAULT 0,
            unread_user_count INTEGER NOT NULL DEFAULT 0,
            last_message_at TIMESTAMPTZ,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
        )
        "#,
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_support_conversations_user ON support_conversations(user_id, updated_at DESC)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_support_conversations_admin ON support_conversations(status, updated_at DESC)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS support_messages (
            message_id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL REFERENCES support_conversations(conversation_id) ON DELETE CASCADE,
            sender_type TEXT NOT NULL,
            sender_id TEXT NOT NULL,
            content TEXT NOT NULL,
            client_message_id TEXT,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
            UNIQUE (conversation_id, client_message_id)
        )
        "#,
    )
    .execute(pool)
    .await?;

    // 为每条消息记录是否已经领取过AI处理任务，已有消息默认未领取。
    sqlx::query(
        "ALTER TABLE support_messages ADD COLUMN IF NOT EXISTS ai_claimed BOOLEAN NOT NULL DEFAULT false",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_support_messages_conversation ON support_messages(conversation_id, created_at ASC)",
    )
    .execute(pool)
    .await?;
    sqlx::query("ALTER TABLE admin_audit_logs ADD COLUMN IF NOT EXISTS request_id TEXT")
        .execute(pool)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_admin_audit_logs_created ON admin_audit_logs(created_at DESC)")
        .execute(pool)
        .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS exchange_orders (
            order_id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
            wallet_address TEXT NOT NULL,
            direction TEXT NOT NULL DEFAULT 'points_to_odin',
            points_amount BIGINT NOT NULL CHECK (points_amount > 0),
            token_amount NUMERIC(38, 18) NOT NULL,
            points_per_token BIGINT NOT NULL CHECK (points_per_token > 0),
            status TEXT NOT NULL,
            tx_id TEXT,
            failure_reason TEXT,
            payment_note TEXT,
            coupon_code TEXT,
            coupon_redeem_points BIGINT,
            payment_images TEXT NOT NULL DEFAULT '[]',
            idempotency_key TEXT,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
            completed_at TIMESTAMPTZ
        )
        "#,
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "ALTER TABLE exchange_orders ADD COLUMN IF NOT EXISTS direction TEXT NOT NULL DEFAULT 'points_to_odin'",
    )
    .execute(pool)
    .await?;
    sqlx::query("ALTER TABLE exchange_orders ADD COLUMN IF NOT EXISTS payment_note TEXT")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE exchange_orders ADD COLUMN IF NOT EXISTS coupon_code TEXT")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE exchange_orders ADD COLUMN IF NOT EXISTS coupon_redeem_points BIGINT")
        .execute(pool)
        .await?;
    sqlx::query(
        "ALTER TABLE exchange_orders ADD COLUMN IF NOT EXISTS payment_images TEXT NOT NULL DEFAULT '[]'",
    )
    .execute(pool)
    .await?;
    sqlx::query("ALTER TABLE exchange_orders ADD COLUMN IF NOT EXISTS idempotency_key TEXT")
        .execute(pool)
        .await?;
    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_exchange_orders_idempotency ON exchange_orders(user_id, direction, idempotency_key) WHERE idempotency_key IS NOT NULL",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_exchange_orders_user_created ON exchange_orders(user_id, created_at DESC)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS app_settings (
            setting_key TEXT PRIMARY KEY,
            setting_value TEXT NOT NULL,
            updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
        )
        "#,
    )
    .execute(pool)
    .await?;
    for (key, value) in [
        ("ops_checkin_reward", "10"),
        ("ops_streak_bonus", "50"),
        ("ops_invite_rate_bps", "200"),
        ("ops_min_recharge", "100"),
        ("ops_single_rebate_cap", "100"),
        ("ops_user_rebate_cap", "500"),
    ] {
        sqlx::query("INSERT INTO app_settings (setting_key, setting_value) VALUES ($1, $2) ON CONFLICT (setting_key) DO NOTHING")
            .bind(key).bind(value).execute(pool).await?;
    }
    let default_rate = std::env::var("EXCHANGE_POINTS_PER_TOKEN")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|number| *number > 0)
        .unwrap_or(100_000);
    let default_daily_limit = std::env::var("EXCHANGE_DAILY_POINTS_LIMIT")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|number| *number > 0)
        .unwrap_or(1_000_000);
    sqlx::query(
        r#"
        INSERT INTO app_settings (setting_key, setting_value)
        VALUES ('exchange_points_per_token', $1), ('exchange_daily_points_limit', $2)
        ON CONFLICT (setting_key) DO NOTHING
        "#,
    )
    .bind(default_rate.to_string())
    .bind(default_daily_limit.to_string())
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO app_settings (setting_key, setting_value) VALUES ('external_site_url', '') ON CONFLICT (setting_key) DO NOTHING",
    )
    .execute(pool)
    .await?;
    let default_rake_rate = std::env::var("RAKE_RATE_BPS")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|number| (0..=10_000).contains(number))
        .unwrap_or(500);
    let default_rake_min_amount = std::env::var("RAKE_MIN_AMOUNT")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|number| *number >= 0)
        .unwrap_or(5);
    let default_rake_max_amount = std::env::var("RAKE_MAX_AMOUNT")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|number| *number >= 0)
        .unwrap_or(400);
    sqlx::query(
        r#"
        INSERT INTO app_settings (setting_key, setting_value)
        VALUES ('rake_enabled', 'true'), ('rake_rate_bps', $1), ('rake_min_amount', $2)
        ON CONFLICT (setting_key) DO NOTHING
        "#,
    )
    .bind(default_rake_rate.to_string())
    .bind(default_rake_min_amount.to_string())
    .execute(pool)
    .await?;
    sqlx::query(
        r#"
        INSERT INTO app_settings (setting_key, setting_value)
        VALUES ('rake_max_amount', $1)
        ON CONFLICT (setting_key) DO NOTHING
        "#,
    )
    .bind(default_rake_max_amount.to_string())
    .execute(pool)
    .await?;
    for tier in ["beginner", "advanced", "expert"] {
        for (key, value) in [
            (format!("rake_enabled_{tier}"), "true".to_string()),
            (
                format!("rake_rate_bps_{tier}"),
                default_rake_rate.to_string(),
            ),
            (
                format!("rake_min_amount_{tier}"),
                default_rake_min_amount.to_string(),
            ),
            (
                format!("rake_max_amount_{tier}"),
                default_rake_max_amount.to_string(),
            ),
        ] {
            sqlx::query(
                "INSERT INTO app_settings (setting_key, setting_value) VALUES ($1, $2) ON CONFLICT (setting_key) DO NOTHING",
            )
            .bind(key)
            .bind(value)
            .execute(pool)
            .await?;
        }
    }
    Ok(())
}

pub async fn get_rake_settings(pool: &PgPool) -> Result<(bool, i64, i64, i64), sqlx::Error> {
    get_rake_settings_for_tier(pool, "beginner").await
}

pub async fn get_rake_settings_for_tier(
    pool: &PgPool,
    tier: &str,
) -> Result<(bool, i64, i64, i64), sqlx::Error> {
    let suffix = match tier {
        "advanced" | "expert" => tier,
        _ => "beginner",
    };
    let keys = [
        format!("rake_enabled_{suffix}"),
        format!("rake_rate_bps_{suffix}"),
        format!("rake_min_amount_{suffix}"),
        format!("rake_max_amount_{suffix}"),
    ];
    let rows = sqlx::query(
        "SELECT setting_key, setting_value FROM app_settings WHERE setting_key = ANY($1)",
    )
    .bind(&keys)
    .fetch_all(pool)
    .await?;
    let mut enabled = true;
    let mut rate = 500;
    let mut min_amount = 5;
    let mut max_amount = 400;
    for row in rows {
        let key: String = row.get("setting_key");
        let value: String = row.get("setting_value");
        match key.as_str() {
            key if key == keys[0] => enabled = value == "true",
            key if key == keys[1] => rate = value.parse().unwrap_or(rate),
            key if key == keys[2] => min_amount = value.parse().unwrap_or(min_amount),
            key if key == keys[3] => max_amount = value.parse().unwrap_or(max_amount),
            _ => {}
        }
    }
    Ok((enabled, rate, min_amount, max_amount))
}

pub async fn update_rake_settings(
    pool: &PgPool,
    enabled: bool,
    rate_bps: i64,
    min_amount: i64,
    max_amount: i64,
) -> Result<(), sqlx::Error> {
    update_rake_settings_for_tier(pool, "beginner", enabled, rate_bps, min_amount, max_amount).await
}

pub async fn update_rake_settings_for_tier(
    pool: &PgPool,
    tier: &str,
    enabled: bool,
    rate_bps: i64,
    min_amount: i64,
    max_amount: i64,
) -> Result<(), sqlx::Error> {
    let suffix = match tier {
        "advanced" | "expert" => tier,
        _ => "beginner",
    };
    let mut tx = pool.begin().await?;
    for (key, value) in [
        (format!("rake_enabled_{suffix}"), enabled.to_string()),
        (format!("rake_rate_bps_{suffix}"), rate_bps.to_string()),
        (format!("rake_min_amount_{suffix}"), min_amount.to_string()),
        (format!("rake_max_amount_{suffix}"), max_amount.to_string()),
    ] {
        sqlx::query(
            r#"
            INSERT INTO app_settings (setting_key, setting_value, updated_at)
            VALUES ($1, $2, now())
            ON CONFLICT (setting_key)
            DO UPDATE SET setting_value = EXCLUDED.setting_value, updated_at = now()
            "#,
        )
        .bind(key)
        .bind(value)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

pub async fn record_rake_entries(
    pool: &PgPool,
    hand_id: &str,
    table_id: &str,
    awards: &[serde_json::Value],
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let hand_id_exists = sqlx::query("SELECT 1 FROM hand_settlements WHERE hand_id = $1")
        .bind(hand_id)
        .fetch_optional(&mut *tx)
        .await?
        .is_some();
    if hand_id_exists {
        tx.commit().await?;
        return Ok(());
    }
    let total_rake: i64 = awards
        .iter()
        .filter_map(|award| award.get("rake_amount").and_then(serde_json::Value::as_i64))
        .sum();
    sqlx::query("INSERT INTO hand_settlements (hand_id, table_id, total_rake) VALUES ($1, $2, $3)")
        .bind(hand_id)
        .bind(table_id)
        .bind(total_rake)
        .execute(&mut *tx)
        .await?;
    for (pot_index, award) in awards.iter().enumerate() {
        let amount = award
            .get("amount")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0);
        let rake_amount = award
            .get("rake_amount")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0);
        let distributable_amount = award
            .get("distributable_amount")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(amount);
        if rake_amount <= 0 {
            continue;
        }
        let pot_type = if pot_index == 0 { "main" } else { "side" };
        sqlx::query(
            r#"
            INSERT INTO rake_entries
                (rake_id, hand_id, table_id, pot_index, pot_type, pot_amount, rake_amount, distributable_amount)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT (hand_id, pot_index) DO NOTHING
            "#,
        )
        .bind(Uuid::new_v4().to_string())
        .bind(hand_id)
        .bind(table_id)
        .bind(pot_index as i32)
        .bind(pot_type)
        .bind(amount)
        .bind(rake_amount)
        .bind(distributable_amount)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

pub async fn create_support_conversation(
    pool: &PgPool,
    user_id: &str,
) -> Result<serde_json::Value, sqlx::Error> {
    let conversation_id = Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO support_conversations (conversation_id, user_id) VALUES ($1, $2)")
        .bind(&conversation_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    get_support_conversation(pool, &conversation_id).await
}

pub async fn delete_support_conversation(
    pool: &PgPool,
    conversation_id: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM support_conversations WHERE conversation_id = $1")
        .bind(conversation_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn list_support_conversations_for_user(
    pool: &PgPool,
    user_id: &str,
) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT conversation_id, user_id, status, assigned_admin_id,
               unread_user_count, unread_admin_count, last_message_at,
               created_at, updated_at
        FROM support_conversations
        WHERE user_id = $1
        ORDER BY updated_at DESC
        "#,
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| support_conversation_json(&row))
        .collect())
}

pub async fn list_support_conversations_for_admin(
    pool: &PgPool,
    status: Option<&str>,
) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT c.conversation_id, c.user_id, c.status, c.assigned_admin_id,
               c.unread_user_count, c.unread_admin_count, c.last_message_at,
               c.created_at, c.updated_at, u.username, u.nickname
        FROM support_conversations c
        JOIN users u ON u.user_id = c.user_id
        WHERE ($1::TEXT IS NULL OR c.status = $1)
        ORDER BY c.updated_at DESC
        LIMIT 100
        "#,
    )
    .bind(status)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut value = support_conversation_json(&row);
            if let Some(object) = value.as_object_mut() {
                object.insert(
                    "username".into(),
                    serde_json::Value::String(row.get("username")),
                );
                object.insert(
                    "nickname".into(),
                    serde_json::Value::String(row.get("nickname")),
                );
            }
            value
        })
        .collect())
}

pub async fn get_support_conversation(
    pool: &PgPool,
    conversation_id: &str,
) -> Result<serde_json::Value, sqlx::Error> {
    let row = sqlx::query(
        r#"
        SELECT c.conversation_id, c.user_id, c.status, c.assigned_admin_id,
               c.unread_user_count, c.unread_admin_count, c.last_message_at,
               c.created_at, c.updated_at, u.username, u.nickname, u.chips
        FROM support_conversations c
        JOIN users u ON u.user_id = c.user_id
        WHERE c.conversation_id = $1
        "#,
    )
    .bind(conversation_id)
    .fetch_one(pool)
    .await?;
    let mut value = support_conversation_json(&row);
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "username".into(),
            serde_json::Value::String(row.get("username")),
        );
        object.insert(
            "nickname".into(),
            serde_json::Value::String(row.get("nickname")),
        );
        object.insert(
            "chips".into(),
            serde_json::Value::Number(row.get::<i64, _>("chips").into()),
        );
    }
    Ok(value)
}

pub async fn list_support_messages(
    pool: &PgPool,
    conversation_id: &str,
) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT message_id, conversation_id, sender_type, sender_id,
               content, client_message_id, created_at
        FROM support_messages
        WHERE conversation_id = $1
        ORDER BY created_at ASC
        LIMIT 500
        "#,
    )
    .bind(conversation_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(support_message_json).collect())
}

// 读取当前问题之前的近期历史；只能查询当前会话，不包含系统通知。
pub async fn load_support_ai_history(
    pool: &PgPool,
    conversation_id: &str,
    source_message_id: &str,
) -> Result<Vec<SupportAiHistory>, sqlx::Error> {
    // 确认源消息是该会话所属玩家发送的，避免错误编号串入其他会话。
    let source_time: DateTime<Utc> = sqlx::query_scalar(
        r#"
        SELECT m.created_at
        FROM support_messages AS m
        JOIN support_conversations AS c
          ON c.conversation_id = m.conversation_id
        WHERE m.conversation_id = $1
          AND m.message_id = $2
          AND m.sender_type = 'user'
          AND m.sender_id = c.user_id
        "#,
    )
    .bind(conversation_id)
    .bind(source_message_id)
    .fetch_one(pool)
    .await?;

    // 从最近的记录开始读取，排除本次问题、较晚消息和系统通知。
    let rows = sqlx::query(
        r#"
        SELECT sender_type, content
        FROM support_messages
        WHERE conversation_id = $1
          AND created_at < $2
          AND sender_type IN ('user', 'admin', 'ai')
        ORDER BY created_at DESC, message_id DESC
        LIMIT 10
        "#,
    )
    .bind(conversation_id)
    .bind(source_time)
    .fetch_all(pool)
    .await?;

    let mut history = Vec::new();                 // 暂时按从新到旧的顺序收集。
    let mut total_chars = 0usize;                 // 与Python的8000字符总预算一致。

    for row in rows {
        let sender_type: String = row.get("sender_type");
        let raw: String = row.get("content");
        let content = raw.trim().to_string();     // 与Python去除两端空白的行为保持一致。
        let length = content.chars().count();

        // 空记录没有上下文价值，直接跳过。
        if length == 0 {
            continue;
        }

        // 保留完整消息；超过预算时停止向更早的历史扩展。
        if length > 2000 || total_chars + length > 8000 {
            break;
        }

        let role = match sender_type.as_str() {
            "user" => "user",                      // 玩家发言映射为user。
            "admin" | "ai" => "assistant",         // 人工和AI回复都作为历史客服发言。
            _ => continue,                        // 其他类型不作为模型历史。
        };

        total_chars += length;
        history.push(SupportAiHistory {
            role: role.to_string(),
            content,
        });
    }

    history.reverse();                            // Python要求按从早到晚排列。
    Ok(history)
}

pub async fn create_support_message(
    pool: &PgPool,
    conversation_id: &str,
    sender_type: &str,
    sender_id: &str,
    content: &str,
    client_message_id: Option<&str>,
) -> Result<serde_json::Value, sqlx::Error> {
    let mut tx = pool.begin().await?;

    // 用户和管理员不能使用AI回复保留的消息编号前缀。
    if client_message_id.is_some_and(|value| value.starts_with("ai:")) {
        return Err(sqlx::Error::Protocol(
            "Reserved support message identifier".into(),
        ));
    }

    // 同一会话的消息保存按顺序执行，避免并发重复提交同时通过检查。
    sqlx::query(
        "SELECT conversation_id FROM support_conversations WHERE conversation_id = $1 FOR UPDATE",
    )
    .bind(conversation_id)
    .fetch_one(&mut *tx)
    .await?;

    let existing = if let Some(client_message_id) = client_message_id {
        sqlx::query(
            r#"
            SELECT message_id, conversation_id, sender_type, sender_id,
                   content, client_message_id, created_at
            FROM support_messages
            WHERE conversation_id = $1 AND client_message_id = $2
            "#,
        )
        .bind(conversation_id)
        .bind(client_message_id)
        .fetch_optional(&mut *tx)
        .await?
    } else {
        None
    };

    // 同一客户端消息编号只能重试同一发送者、同一内容的消息。
    if let Some(row) = existing {
        let same_sender_type = row.get::<String, _>("sender_type") == sender_type;
        let same_sender_id = row.get::<String, _>("sender_id") == sender_id;
        let same_content = row.get::<String, _>("content") == content;

        if !same_sender_type || !same_sender_id || !same_content {
            return Err(sqlx::Error::Protocol(
                "Support message identifier reused with different data".into(),
            ));
        }

        tx.commit().await?;                       // 重复提交不再增加未读数。
        return Ok(support_message_json(row));     // 返回第一次保存的消息。
    }


    let message_id = Uuid::new_v4().to_string();
    let row = sqlx::query(
        r#"
        INSERT INTO support_messages
            (message_id, conversation_id, sender_type, sender_id, content, client_message_id)
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING message_id, conversation_id, sender_type, sender_id,
                  content, client_message_id, created_at
        "#,
    )
    .bind(&message_id)
    .bind(conversation_id)
    .bind(sender_type)
    .bind(sender_id)
    .bind(content)
    .bind(client_message_id)
    .fetch_one(&mut *tx)
    .await?;
    // 玩家发消息增加管理员未读数；人工客服或AI回复增加玩家未读数。
    sqlx::query(
        r#"
        UPDATE support_conversations
        SET last_message_at = now(),
            updated_at = now(),
            unread_admin_count = unread_admin_count + CASE WHEN $2 = 'user' THEN 1 ELSE 0 END,
            unread_user_count = unread_user_count + CASE WHEN $2 IN ('admin', 'ai') THEN 1 ELSE 0 END,
            status = CASE
                WHEN $2 = 'admin' AND status <> 'closed' THEN 'pending'
                WHEN $2 = 'user' AND status = 'resolved' THEN 'open'
                ELSE status
            END
        WHERE conversation_id = $1
        "#,
    )
    .bind(conversation_id)
    .bind(sender_type)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(support_message_json(row))
}

// 原子领取一次AI处理资格，同一条消息最多成功领取一次。
pub async fn claim_support_ai(
    pool: &PgPool,
    conversation_id: &str,
    message_id: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        r#"
        UPDATE support_messages AS m
        SET ai_claimed = true
        WHERE m.message_id = $1
          AND m.conversation_id = $2
          AND m.sender_type = 'user'
          AND m.ai_claimed = false
          AND EXISTS (
              SELECT 1
              FROM support_conversations AS c
              WHERE c.conversation_id = m.conversation_id
                AND c.status = 'open'
          )
        "#,
    )
    .bind(message_id)
    .bind(conversation_id)
    .execute(pool)
    .await?;

    Ok(result.rows_affected() == 1)               // 只有首次领取成功时才允许调用模型。
}


// 保存AI回复，并在同一事务中更新未读数和人工处理状态。
pub async fn finish_support_ai(
    pool: &PgPool,
    conversation_id: &str,
    source_message_id: &str,
    content: &str,
    needs_human: bool,
) -> Result<Option<serde_json::Value>, sqlx::Error> {
    let mut tx = pool.begin().await?;

    // 发布回复前锁定会话，与人工消息保存共用同一把数据库行锁。
    let status: Option<String> = sqlx::query_scalar(
        "SELECT status FROM support_conversations WHERE conversation_id = $1 FOR UPDATE",
    )
    .bind(conversation_id)
    .fetch_optional(&mut *tx)
    .await?;

    // 等待模型期间，如果人工已接管或会话关闭，不再插入AI回复。
    if status.as_deref() != Some("open") {
        tx.commit().await?;
        return Ok(None);
    }

    let reply_key = format!("ai:{source_message_id}"); // 每条源消息对应唯一的AI回复编号。

    // 数据库唯一约束进一步防止同一条消息被保存两次AI回复。
    let row = sqlx::query(
        r#"
        INSERT INTO support_messages
            (message_id, conversation_id, sender_type, sender_id, content, client_message_id)
        VALUES ($1, $2, 'ai', 'support-ai', $3, $4)
        ON CONFLICT (conversation_id, client_message_id) DO NOTHING
        RETURNING message_id, conversation_id, sender_type, sender_id,
                  content, client_message_id, created_at
        "#,
    )
    .bind(Uuid::new_v4().to_string())
    .bind(conversation_id)
    .bind(content)
    .bind(reply_key)
    .fetch_optional(&mut *tx)
    .await?;

    // 已有回复时，不重复更新会话和未读数。
    let Some(row) = row else {
        tx.commit().await?;
        return Ok(None);
    };

    // 回复与待人工状态一并提交，避免只显示提示却未保存处理状态。
    sqlx::query(
        r#"
        UPDATE support_conversations
        SET last_message_at = now(),
            updated_at = now(),
            unread_user_count = unread_user_count + 1,
            status = CASE WHEN $2 THEN 'pending' ELSE status END
        WHERE conversation_id = $1
        "#,
    )
    .bind(conversation_id)
    .bind(needs_human)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;                           // 等数据库保存成功后，调用方才能推送回复。
    Ok(Some(support_message_json(row)))
}


pub async fn mark_support_read(
    pool: &PgPool,
    conversation_id: &str,
    reader_type: &str,
) -> Result<(), sqlx::Error> {
    let column = if reader_type == "admin" {
        "unread_admin_count"
    } else {
        "unread_user_count"
    };
    let query = format!(
        "UPDATE support_conversations SET {column} = 0, updated_at = now() WHERE conversation_id = $1"
    );
    sqlx::query(&query)
        .bind(conversation_id)
        .execute(pool)
        .await?;
    Ok(())
}


pub async fn update_support_status(
    pool: &PgPool,
    conversation_id: &str,
    status: &str,
) -> Result<(serde_json::Value, Option<serde_json::Value>), sqlx::Error> {
    let mut tx = pool.begin().await?;

    // 与消息保存使用相同的会话行锁；并发点击只允许首次pending→open生成通知。
    let current: String = sqlx::query_scalar(
        "SELECT status FROM support_conversations WHERE conversation_id = $1 FOR UPDATE",
    )
    .bind(conversation_id)
    .fetch_one(&mut *tx)
    .await?;
    let resumed = current == "pending" && status == "open";

    // 通知由后端固定生成，不经过模型，也不作为管理员消息再次触发人工状态。
    let message = if resumed {
        let row = sqlx::query(
            r#"
            INSERT INTO support_messages
                (message_id, conversation_id, sender_type, sender_id, content)
            VALUES ($1, $2, 'system', 'support-system', $3)
            RETURNING message_id, conversation_id, sender_type, sender_id,
                      content, client_message_id, created_at
            "#,
        )
        .bind(Uuid::new_v4().to_string())
        .bind(conversation_id)
        .bind("本次人工服务已结束，很高兴为您服务。")
        .fetch_one(&mut *tx)
        .await?;
        Some(support_message_json(row))
    } else {
        None                                     // 重复恢复请求不新增通知或用户未读数。
    };

    // 状态、通知和未读数在同一事务内提交，离线用户重开聊天也能看到通知。
    let row = sqlx::query(
        r#"
        UPDATE support_conversations
        SET status = $2,
            updated_at = clock_timestamp(),
            last_message_at = CASE WHEN $3 THEN clock_timestamp() ELSE last_message_at END,
            unread_user_count = unread_user_count + CASE WHEN $3 THEN 1 ELSE 0 END
        WHERE conversation_id = $1
        RETURNING *
        "#,
    )
    .bind(conversation_id)
    .bind(status)
    .bind(resumed)
    .fetch_one(&mut *tx)
    .await?;
    let conversation = support_conversation_json(&row);
    tx.commit().await?;                            // 成功提交后，接口才向已连接用户推送。
    Ok((conversation, message))
}

fn support_conversation_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "conversation_id": row.get::<String, _>("conversation_id"),
        "user_id": row.get::<String, _>("user_id"),
        "status": row.get::<String, _>("status"),
        "assigned_admin_id": row.try_get::<String, _>("assigned_admin_id").ok(),
        "unread_user_count": row.get::<i32, _>("unread_user_count"),
        "unread_admin_count": row.get::<i32, _>("unread_admin_count"),
        "last_message_at": row.try_get::<DateTime<Utc>, _>("last_message_at").ok(),
        "created_at": row.get::<DateTime<Utc>, _>("created_at"),
        "updated_at": row.get::<DateTime<Utc>, _>("updated_at")
    })
}

fn support_message_json(row: sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "message_id": row.get::<String, _>("message_id"),
        "conversation_id": row.get::<String, _>("conversation_id"),
        "sender_type": row.get::<String, _>("sender_type"),
        "sender_id": row.get::<String, _>("sender_id"),
        "content": row.get::<String, _>("content"),
        "client_message_id": row.try_get::<String, _>("client_message_id").ok(),
        "created_at": row.get::<DateTime<Utc>, _>("created_at")
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn record_admin_audit(
    pool: &PgPool,
    admin_subject: &str,
    action: &str,
    target: &str,
    before_value: Option<&serde_json::Value>,
    after_value: Option<&serde_json::Value>,
    success: bool,
    error_message: Option<&str>,
    request_id: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        INSERT INTO admin_audit_logs
            (audit_id, admin_subject, action, target, before_value, after_value, success, error_message, request_id)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
        "#,
    )
    .bind(Uuid::new_v4().to_string())
    .bind(admin_subject)
    .bind(action)
    .bind(target)
    .bind(before_value)
    .bind(after_value)
    .bind(success)
    .bind(error_message)
    .bind(request_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_admin_audit_logs(
    pool: &PgPool,
    action: Option<&str>,
    limit: usize,
) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT audit_id, admin_subject, action, target, before_value, after_value,
               success, error_message, request_id, created_at
        FROM admin_audit_logs
        WHERE ($1::text IS NULL OR action = $1)
        ORDER BY created_at DESC
        LIMIT $2
        "#,
    )
    .bind(action)
    .bind(limit as i64)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "audit_id": row.get::<String, _>("audit_id"),
                "admin_subject": row.get::<String, _>("admin_subject"),
                "action": row.get::<String, _>("action"),
                "target": row.get::<String, _>("target"),
                "before_value": row.get::<Option<serde_json::Value>, _>("before_value"),
                "after_value": row.get::<Option<serde_json::Value>, _>("after_value"),
                "success": row.get::<bool, _>("success"),
                "error_message": row.get::<Option<String>, _>("error_message"),
                "request_id": row.get::<Option<String>, _>("request_id"),
                "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at"),
            })
        })
        .collect())
}

pub async fn rake_stats(
    pool: &PgPool,
    table_id: Option<&str>,
    hand_id: Option<&str>,
    date: Option<&str>,
) -> Result<(i64, i64, i64, Vec<serde_json::Value>), sqlx::Error> {
    let total: i64 = sqlx::query(
        "SELECT COALESCE(SUM(rake_amount), 0)::BIGINT AS value FROM rake_entries
         WHERE ($1::text IS NULL OR table_id = $1) AND ($2::text IS NULL OR hand_id = $2)
           AND ($3::date IS NULL OR created_at::date = $3::date)",
    )
    .bind(table_id)
    .bind(hand_id)
    .bind(date)
    .fetch_one(pool)
    .await?
    .get("value");
    let today: i64 = sqlx::query(
        "SELECT COALESCE(SUM(rake_amount), 0)::BIGINT AS value FROM rake_entries
         WHERE created_at >= CURRENT_DATE
           AND ($1::text IS NULL OR table_id = $1) AND ($2::text IS NULL OR hand_id = $2)
           AND ($3::date IS NULL OR created_at::date = $3::date)",
    )
    .bind(table_id)
    .bind(hand_id)
    .bind(date)
    .fetch_one(pool)
    .await?
    .get("value");
    let hands: i64 = sqlx::query(
        "SELECT COUNT(DISTINCT hand_id)::BIGINT AS value FROM rake_entries
         WHERE ($1::text IS NULL OR table_id = $1) AND ($2::text IS NULL OR hand_id = $2)
           AND ($3::date IS NULL OR created_at::date = $3::date)",
    )
    .bind(table_id)
    .bind(hand_id)
    .bind(date)
    .fetch_one(pool)
    .await?
    .get("value");
    let rows = sqlx::query(
        "SELECT table_id, hand_id, pot_type, pot_amount, rake_amount, distributable_amount, created_at
         FROM rake_entries
         WHERE ($1::text IS NULL OR table_id = $1) AND ($2::text IS NULL OR hand_id = $2)
           AND ($3::date IS NULL OR created_at::date = $3::date)
         ORDER BY created_at DESC LIMIT 100",
    )
    .bind(table_id).bind(hand_id).bind(date).fetch_all(pool).await?;
    let items = rows
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "table_id": row.get::<String, _>("table_id"),
                "hand_id": row.get::<String, _>("hand_id"),
                "pot_type": row.get::<String, _>("pot_type"),
                "pot_amount": row.get::<i64, _>("pot_amount"),
                "rake_amount": row.get::<i64, _>("rake_amount"),
                "distributable_amount": row.get::<i64, _>("distributable_amount"),
                "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at"),
            })
        })
        .collect();
    Ok((total, today, hands, items))
}

pub async fn admin_cleanup_data_by_date(
    pool: &PgPool,
    date: chrono::NaiveDate,
) -> Result<AdminCleanupResult, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let order_rows = sqlx::query(
        r#"
        SELECT order_id
        FROM exchange_orders
        WHERE direction IN ('recharge', 'withdraw')
          AND created_at >= $1::date
          AND created_at < $1::date + INTERVAL '1 day'
        "#,
    )
    .bind(date)
    .fetch_all(&mut *tx)
    .await?;
    let order_ids = order_rows
        .into_iter()
        .map(|row| row.get::<String, _>("order_id"))
        .collect::<Vec<_>>();
    let order_notes = order_ids
        .iter()
        .flat_map(|order_id| {
            [
                format!("recharge order {order_id}"),
                format!("withdraw order {order_id}"),
                format!("refund withdraw order {order_id}"),
            ]
        })
        .collect::<Vec<_>>();

    let exchange_ledger_entries = if order_notes.is_empty() {
        0
    } else {
        sqlx::query("DELETE FROM ledger_entries WHERE note = ANY($1)")
            .bind(&order_notes)
            .execute(&mut *tx)
            .await?
            .rows_affected()
    };

    let exchange_orders = sqlx::query(
        r#"
        DELETE FROM exchange_orders
        WHERE direction IN ('recharge', 'withdraw')
          AND created_at >= $1::date
          AND created_at < $1::date + INTERVAL '1 day'
        "#,
    )
    .bind(date)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    let game_ledger_entries = sqlx::query(
        r#"
        DELETE FROM ledger_entries
        WHERE kind IN ('table_buy_in', 'table_rebuy', 'table_cash_out')
          AND created_at >= $1::date
          AND created_at < $1::date + INTERVAL '1 day'
        "#,
    )
    .bind(date)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    let rake_entries = sqlx::query(
        r#"
        DELETE FROM rake_entries
        WHERE created_at >= $1::date
          AND created_at < $1::date + INTERVAL '1 day'
        "#,
    )
    .bind(date)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    let hand_settlements = sqlx::query(
        r#"
        DELETE FROM hand_settlements
        WHERE settled_at >= $1::date
          AND settled_at < $1::date + INTERVAL '1 day'
        "#,
    )
    .bind(date)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    tx.commit().await?;
    Ok(AdminCleanupResult {
        game_ledger_entries,
        rake_entries,
        hand_settlements,
        exchange_ledger_entries,
        exchange_orders,
    })
}

#[cfg(feature = "odin-exchange")]
pub async fn get_exchange_settings(pool: &PgPool) -> Result<(i64, i64), sqlx::Error> {
    let rows = sqlx::query(
        "SELECT setting_key, setting_value FROM app_settings WHERE setting_key IN ('exchange_points_per_token', 'exchange_daily_points_limit')",
    )
    .fetch_all(pool)
    .await?;
    let mut rate = 100_000;
    let mut daily_limit = 1_000_000;
    for row in rows {
        let key: String = row.get("setting_key");
        let value: String = row.get("setting_value");
        if let Ok(parsed) = value.parse::<i64>() {
            if key == "exchange_points_per_token" && parsed > 0 {
                rate = parsed;
            } else if key == "exchange_daily_points_limit" && parsed > 0 {
                daily_limit = parsed;
            }
        }
    }
    Ok((rate, daily_limit))
}

#[cfg(feature = "odin-exchange")]
pub async fn get_external_site_url(pool: &PgPool) -> Result<String, sqlx::Error> {
    let row = sqlx::query(
        "SELECT setting_value FROM app_settings WHERE setting_key = 'external_site_url'",
    )
    .fetch_optional(pool)
    .await?;
    Ok(row
        .map(|value| value.get::<String, _>("setting_value"))
        .unwrap_or_default())
}

#[cfg(feature = "odin-exchange")]
pub async fn update_external_site_url(pool: &PgPool, url: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        INSERT INTO app_settings (setting_key, setting_value, updated_at)
        VALUES ('external_site_url', $1, now())
        ON CONFLICT (setting_key)
        DO UPDATE SET setting_value = EXCLUDED.setting_value, updated_at = now()
        "#,
    )
    .bind(url)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(feature = "odin-exchange")]
pub async fn update_exchange_settings(
    pool: &PgPool,
    points_per_token: i64,
    daily_limit: i64,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    for (key, value) in [
        ("exchange_points_per_token", points_per_token.to_string()),
        ("exchange_daily_points_limit", daily_limit.to_string()),
    ] {
        sqlx::query(
            r#"
            INSERT INTO app_settings (setting_key, setting_value, updated_at)
            VALUES ($1, $2, now())
            ON CONFLICT (setting_key)
            DO UPDATE SET setting_value = EXCLUDED.setting_value, updated_at = now()
            "#,
        )
        .bind(key)
        .bind(value)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// 查询用户今天已经创建的兑换积分，只有待处理和已完成订单计入额度。
#[cfg(feature = "odin-exchange")]
pub async fn exchange_points_today(pool: &PgPool, user_id: &str) -> Result<i64, sqlx::Error> {
    let row = sqlx::query(
        r#"
        SELECT COALESCE(SUM(points_amount), 0) AS total
        FROM exchange_orders
        WHERE user_id = $1
          AND created_at >= CURRENT_DATE
          AND status IN ('pending', 'processing', 'completed')
        "#,
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    Ok(row.get("total"))
}

/// 在一个事务中锁定用户、校验额度、扣除积分、写入账本并创建兑换订单。
#[cfg(feature = "odin-exchange")]
#[allow(clippy::too_many_arguments)]
pub async fn create_exchange_order(
    pool: &PgPool,
    order_id: &str,
    user_id: &str,
    wallet_address: &str,
    points_amount: i64,
    token_amount: &str,
    points_per_token: i64,
    daily_limit: i64,
) -> Result<Option<(User, LedgerEntry)>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let user_row = sqlx::query(
        r#"
        SELECT user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        FROM users
        WHERE user_id = $1
        FOR UPDATE
        "#,
    )
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(user_row) = user_row else {
        tx.commit().await?;
        return Ok(None);
    };
    let current_user = row_to_user(user_row);
    if current_user.chips < points_amount {
        tx.commit().await?;
        return Ok(None);
    }
    let used_today: i64 = sqlx::query(
        r#"
        SELECT COALESCE(SUM(points_amount), 0) AS total
        FROM exchange_orders
        WHERE user_id = $1
          AND created_at >= CURRENT_DATE
          AND status IN ('pending', 'processing', 'completed')
        "#,
    )
    .bind(user_id)
    .fetch_one(&mut *tx)
    .await?
    .get("total");
    if used_today.saturating_add(points_amount) > daily_limit {
        tx.commit().await?;
        return Ok(None);
    }

    let user_row = sqlx::query(
        r#"
        UPDATE users
        SET chips = chips - $2, updated_at = now()
        WHERE user_id = $1
        RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        "#,
    )
    .bind(user_id)
    .bind(points_amount)
    .fetch_one(&mut *tx)
    .await?;
    let user = row_to_user(user_row);

    let ledger_row = sqlx::query(
        r#"
        INSERT INTO ledger_entries (ledger_id, user_id, kind, amount, balance_after, note)
        VALUES ($1, $2, 'exchange_debit', $3, $4, $5)
        RETURNING ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
        "#,
    )
    .bind(Uuid::new_v4().to_string())
    .bind(user_id)
    .bind(-points_amount)
    .bind(user.chips)
    .bind(format!("exchange order {order_id}"))
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO exchange_orders
            (order_id, user_id, wallet_address, direction, points_amount, token_amount, points_per_token, status)
        VALUES ($1, $2, $3, 'points_to_odin', $4, $5::numeric, $6, 'pending')
        "#,
    )
    .bind(order_id)
    .bind(user_id)
    .bind(wallet_address)
    .bind(points_amount)
    .bind(token_amount)
    .bind(points_per_token)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(Some((user, row_to_ledger_entry(ledger_row))))
}

/// 创建 ODIN 入账订单。此事务只创建待审核订单，不增加用户积分。
#[cfg(feature = "odin-exchange")]
#[allow(clippy::too_many_arguments)]
pub async fn create_token_deposit_order(
    pool: &PgPool,
    order_id: &str,
    user_id: &str,
    wallet_address: &str,
    points_amount: i64,
    token_amount: &str,
    points_per_token: i64,
    tx_id: &str,
) -> Result<Option<sqlx::postgres::PgRow>, sqlx::Error> {
    let row = sqlx::query(
        r#"
        INSERT INTO exchange_orders
            (order_id, user_id, wallet_address, direction, points_amount, token_amount,
             points_per_token, status, tx_id)
        VALUES ($1, $2, $3, 'odin_to_points', $4, $5::numeric, $6, 'pending', $7)
        RETURNING order_id, user_id, wallet_address, direction, points_amount,
                  token_amount::text, points_per_token, status, tx_id, failure_reason,
                  payment_note, coupon_code, payment_images,
                  created_at, updated_at
        "#,
    )
    .bind(order_id)
    .bind(user_id)
    .bind(wallet_address)
    .bind(points_amount)
    .bind(token_amount)
    .bind(points_per_token)
    .bind(tx_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

/// 创建用户充值申请。审核完成前不增加积分。
pub async fn create_recharge_order(
    pool: &PgPool,
    order_id: &str,
    user_id: &str,
    payment_note: &str,
    coupon_code: Option<&str>,
    points_amount: i64,
    payment_images: &str,
    idempotency_key: Option<&str>,
) -> Result<Option<sqlx::postgres::PgRow>, sqlx::Error> {
    let row = sqlx::query(
        r#"
        INSERT INTO exchange_orders
            (order_id, user_id, wallet_address, direction, points_amount, token_amount,
             points_per_token, status, payment_note, coupon_code, payment_images, idempotency_key)
        VALUES ($1, $2, 'fiat-recharge', 'recharge', $3, '0', 1, 'pending', $4, $5, $6, $7)
        ON CONFLICT DO NOTHING
        RETURNING order_id, user_id, wallet_address, direction, points_amount,
                  token_amount::text, points_per_token, status, tx_id, failure_reason,
                  payment_note, coupon_code, payment_images, created_at, updated_at
        "#,
    )
    .bind(order_id)
    .bind(user_id)
    .bind(points_amount)
    .bind(payment_note)
    .bind(coupon_code)
    .bind(payment_images)
    .bind(idempotency_key)
    .fetch_optional(pool)
    .await?;
    if row.is_some() || idempotency_key.is_none() {
        return Ok(row);
    }
    sqlx::query(
        r#"
        SELECT order_id, user_id, wallet_address, direction, points_amount,
               token_amount::text, points_per_token, status, tx_id, failure_reason,
               payment_note, coupon_code, payment_images, created_at, updated_at
        FROM exchange_orders
        WHERE user_id = $1 AND direction = 'recharge' AND idempotency_key = $2
        "#,
    )
    .bind(user_id)
    .bind(idempotency_key)
    .fetch_optional(pool)
    .await
}

/// 创建用户下分申请。提交时先扣除积分作为冻结，审核失败或取消时退回。
#[allow(clippy::too_many_arguments)]
pub async fn create_withdraw_order(
    pool: &PgPool,
    order_id: &str,
    user_id: &str,
    payment_channel: &str,
    payment_note: &str,
    points_amount: i64,
    payment_images: &str,
    idempotency_key: Option<&str>,
) -> Result<Option<(sqlx::postgres::PgRow, User, LedgerEntry)>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let user_row = sqlx::query(
        r#"
        SELECT user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        FROM users
        WHERE user_id = $1
        FOR UPDATE
        "#,
    )
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(user_row) = user_row else {
        tx.commit().await?;
        return Ok(None);
    };
    let current_user = row_to_user(user_row);

    if let Some(idempotency_key) = idempotency_key {
        let existing = sqlx::query(
            r#"
            SELECT order_id, user_id, wallet_address, direction, points_amount,
                   token_amount::text, points_per_token, status, tx_id, failure_reason,
                   payment_note, coupon_code, payment_images, created_at, updated_at
            FROM exchange_orders
            WHERE user_id = $1 AND direction = 'withdraw' AND idempotency_key = $2
            "#,
        )
        .bind(user_id)
        .bind(idempotency_key)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(order_row) = existing {
            tx.commit().await?;
            return Ok(Some((
                order_row,
                current_user.clone(),
                LedgerEntry {
                    ledger_id: String::new(),
                    user_id: user_id.to_string(),
                    kind: "idempotent_replay".to_string(),
                    amount: 0,
                    balance_after: current_user.chips,
                    table_id: None,
                    hand_id: None,
                    note: Some("existing withdrawal order returned".to_string()),
                    created_at: Utc::now().to_rfc3339(),
                },
            )));
        }
    }
    if current_user.chips < points_amount {
        tx.commit().await?;
        return Ok(None);
    }

    let user_row = sqlx::query(
        r#"
        UPDATE users
        SET chips = chips - $2, updated_at = now()
        WHERE user_id = $1
        RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        "#,
    )
    .bind(user_id)
    .bind(points_amount)
    .fetch_one(&mut *tx)
    .await?;
    let user = row_to_user(user_row);

    let ledger_row = sqlx::query(
        r#"
        INSERT INTO ledger_entries (ledger_id, user_id, kind, amount, balance_after, note)
        VALUES ($1, $2, 'exchange_debit', $3, $4, $5)
        RETURNING ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
        "#,
    )
    .bind(Uuid::new_v4().to_string())
    .bind(user_id)
    .bind(-points_amount)
    .bind(user.chips)
    .bind(format!("withdraw order {order_id}"))
    .fetch_one(&mut *tx)
    .await?;

    let order_row = sqlx::query(
        r#"
        INSERT INTO exchange_orders
            (order_id, user_id, wallet_address, direction, points_amount, token_amount,
             points_per_token, status, payment_note, payment_images, idempotency_key)
        VALUES ($1, $2, $3, 'withdraw', $4, '0', 1, 'pending', $5, $6, $7)
        RETURNING order_id, user_id, wallet_address, direction, points_amount,
                  token_amount::text, points_per_token, status, tx_id, failure_reason,
                  payment_note, coupon_code, payment_images, created_at, updated_at
        "#,
    )
    .bind(order_id)
    .bind(user_id)
    .bind(payment_channel)
    .bind(points_amount)
    .bind(payment_note)
    .bind(payment_images)
    .bind(idempotency_key)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(Some((order_row, user, row_to_ledger_entry(ledger_row))))
}

#[cfg(feature = "odin-exchange")]
pub async fn list_exchange_orders(
    pool: &PgPool,
    user_id: &str,
) -> Result<Vec<sqlx::postgres::PgRow>, sqlx::Error> {
    sqlx::query(
        r#"
        SELECT order_id, user_id, wallet_address, direction, points_amount, token_amount::text,
               points_per_token, status, tx_id, failure_reason, payment_note, coupon_code, payment_images, created_at, updated_at
        FROM exchange_orders
        WHERE user_id = $1
        ORDER BY created_at DESC
        LIMIT 100
        "#,
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

#[cfg(feature = "odin-exchange")]
pub async fn get_exchange_order(
    pool: &PgPool,
    order_id: &str,
    user_id: &str,
) -> Result<Option<sqlx::postgres::PgRow>, sqlx::Error> {
    sqlx::query(
        r#"
        SELECT order_id, user_id, wallet_address, direction, points_amount, token_amount::text,
               points_per_token, status, tx_id, failure_reason, payment_note, coupon_code, payment_images, created_at, updated_at
        FROM exchange_orders
        WHERE order_id = $1 AND user_id = $2
        "#,
    )
    .bind(order_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

#[cfg(feature = "odin-exchange")]
pub async fn admin_list_exchange_orders(
    pool: &PgPool,
    limit: usize,
    offset: usize,
    status: Option<&str>,
) -> Result<Vec<sqlx::postgres::PgRow>, sqlx::Error> {
    if let Some(status) = status {
        sqlx::query(
            r#"
            SELECT e.order_id, e.user_id, u.username, u.nickname, e.wallet_address, e.direction, e.points_amount,
                   e.token_amount::text AS token_amount, e.points_per_token, e.status, e.tx_id,
                   e.failure_reason, e.payment_note, e.coupon_code, e.payment_images, e.created_at, e.updated_at
            FROM exchange_orders e
            LEFT JOIN users u ON u.user_id = e.user_id
            WHERE e.status = $1 AND e.direction NOT IN ('recharge', 'withdraw')
            ORDER BY e.created_at DESC
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(status)
        .bind(limit as i64)
        .bind(offset as i64)
        .fetch_all(pool)
        .await
    } else {
        sqlx::query(
            r#"
            SELECT e.order_id, e.user_id, u.username, u.nickname, e.wallet_address, e.direction, e.points_amount,
                   e.token_amount::text AS token_amount, e.points_per_token, e.status, e.tx_id,
                   e.failure_reason, e.payment_note, e.coupon_code, e.payment_images, e.created_at, e.updated_at
            FROM exchange_orders e
            LEFT JOIN users u ON u.user_id = e.user_id
            WHERE e.direction NOT IN ('recharge', 'withdraw')
            ORDER BY e.created_at DESC
            LIMIT $1 OFFSET $2
            "#,
        )
        .bind(limit as i64)
        .bind(offset as i64)
        .fetch_all(pool)
        .await
    }
}

#[cfg(feature = "odin-exchange")]
pub async fn admin_count_exchange_orders(
    pool: &PgPool,
    status: Option<&str>,
) -> Result<usize, sqlx::Error> {
    let row = if let Some(status) = status {
        sqlx::query("SELECT COUNT(*) AS count FROM exchange_orders WHERE status = $1 AND direction NOT IN ('recharge', 'withdraw')")
            .bind(status)
            .fetch_one(pool)
            .await?
    } else {
        sqlx::query("SELECT COUNT(*) AS count FROM exchange_orders WHERE direction NOT IN ('recharge', 'withdraw')")
            .fetch_one(pool)
            .await?
    };
    let count: i64 = row.get("count");
    Ok(count as usize)
}

pub async fn admin_list_recharge_orders(
    pool: &PgPool,
    limit: usize,
    offset: usize,
    status: Option<&str>,
    user: Option<&str>,
    date: Option<&str>,
) -> Result<Vec<sqlx::postgres::PgRow>, sqlx::Error> {
    sqlx::query(
        r#"
        SELECT e.order_id, e.user_id, u.username, u.nickname, e.wallet_address, e.direction, e.points_amount,
               e.token_amount::text AS token_amount, e.points_per_token, e.status, e.tx_id,
               e.failure_reason, e.payment_note, e.coupon_code, e.coupon_redeem_points, e.payment_images, e.created_at, e.updated_at
        FROM exchange_orders e
        LEFT JOIN users u ON u.user_id = e.user_id
        WHERE e.direction IN ('recharge', 'withdraw')
          AND ($1::text IS NULL OR e.status = $1)
          AND (
            $2::text IS NULL
            OR u.username ILIKE '%' || $2 || '%'
            OR u.nickname ILIKE '%' || $2 || '%'
          )
          AND ($3::date IS NULL OR (e.created_at >= $3::date AND e.created_at < $3::date + INTERVAL '1 day'))
        ORDER BY e.created_at DESC
        LIMIT $4 OFFSET $5
        "#,
    )
    .bind(status)
    .bind(user)
    .bind(date)
    .bind(limit as i64)
    .bind(offset as i64)
    .fetch_all(pool)
    .await
}

pub async fn admin_list_coupon_orders(
    pool: &PgPool,
    limit: usize,
    offset: usize,
) -> Result<Vec<sqlx::postgres::PgRow>, sqlx::Error> {
    sqlx::query(
        r#"
        SELECT e.order_id, e.user_id, u.username, u.nickname, e.wallet_address, e.direction, e.points_amount,
               e.token_amount::text AS token_amount, e.points_per_token, e.status, e.tx_id,
               e.failure_reason, e.payment_note, e.coupon_code, e.payment_images, e.created_at, e.updated_at
        FROM exchange_orders e
        LEFT JOIN users u ON u.user_id = e.user_id
        WHERE e.direction = 'recharge'
          AND e.coupon_code IS NOT NULL
          AND btrim(e.coupon_code) <> ''
        ORDER BY e.created_at DESC
        LIMIT $1 OFFSET $2
        "#,
    )
    .bind(limit as i64)
    .bind(offset as i64)
    .fetch_all(pool)
    .await
}

pub async fn admin_count_coupon_orders(pool: &PgPool) -> Result<usize, sqlx::Error> {
    let row = sqlx::query(
        r#"
        SELECT COUNT(*) AS count
        FROM exchange_orders
        WHERE direction = 'recharge'
          AND coupon_code IS NOT NULL
          AND btrim(coupon_code) <> ''
        "#,
    )
    .fetch_one(pool)
    .await?;
    Ok(row.get::<i64, _>("count") as usize)
}

pub async fn admin_update_coupon_redeem_points(
    pool: &PgPool,
    order_id: &str,
    redeem_points: Option<i64>,
) -> Result<Option<sqlx::postgres::PgRow>, sqlx::Error> {
    sqlx::query(
        r#"
        WITH updated AS (
            UPDATE exchange_orders
            SET coupon_redeem_points = $2, updated_at = now()
            WHERE order_id = $1
              AND direction = 'recharge'
              AND coupon_code IS NOT NULL
              AND btrim(coupon_code) <> ''
            RETURNING *
        )
        SELECT e.order_id, e.user_id, u.username, u.nickname, e.wallet_address,
               e.direction, e.points_amount, e.token_amount::text AS token_amount, e.points_per_token,
               e.status, e.tx_id, e.failure_reason, e.payment_note, e.coupon_code, e.coupon_redeem_points,
               e.payment_images, e.created_at, e.updated_at
        FROM updated e
        LEFT JOIN users u ON u.user_id = e.user_id
        "#,
    )
    .bind(order_id)
    .bind(redeem_points)
    .fetch_optional(pool)
    .await
}

pub async fn list_recharge_orders_by_user(
    pool: &PgPool,
    user_id: &str,
    limit: usize,
    offset: usize,
) -> Result<Vec<sqlx::postgres::PgRow>, sqlx::Error> {
    sqlx::query(
        r#"
        SELECT order_id, user_id, wallet_address, direction, points_amount,
               token_amount::text AS token_amount, points_per_token, status, tx_id,
               failure_reason, payment_note, coupon_code, payment_images, created_at, updated_at
        FROM exchange_orders
        WHERE user_id = $1 AND direction IN ('recharge', 'withdraw')
        ORDER BY created_at DESC
        LIMIT $2 OFFSET $3
        "#,
    )
    .bind(user_id)
    .bind(limit as i64)
    .bind(offset as i64)
    .fetch_all(pool)
    .await
}

pub async fn count_recharge_orders_by_user(
    pool: &PgPool,
    user_id: &str,
) -> Result<usize, sqlx::Error> {
    let row = sqlx::query(
        "SELECT COUNT(*) AS count FROM exchange_orders WHERE user_id = $1 AND direction IN ('recharge', 'withdraw')",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    Ok(row.get::<i64, _>("count") as usize)
}

pub async fn admin_count_recharge_orders(
    pool: &PgPool,
    status: Option<&str>,
    user: Option<&str>,
    date: Option<&str>,
) -> Result<usize, sqlx::Error> {
    let row = sqlx::query(
        r#"
        SELECT COUNT(*) AS count
        FROM exchange_orders e
        LEFT JOIN users u ON u.user_id = e.user_id
        WHERE e.direction IN ('recharge', 'withdraw')
          AND ($1::text IS NULL OR e.status = $1)
          AND (
            $2::text IS NULL
            OR u.username ILIKE '%' || $2 || '%'
            OR u.nickname ILIKE '%' || $2 || '%'
          )
          AND ($3::date IS NULL OR (e.created_at >= $3::date AND e.created_at < $3::date + INTERVAL '1 day'))
        "#,
    )
    .bind(status)
    .bind(user)
    .bind(date)
    .fetch_one(pool)
    .await?;
    Ok(row.get::<i64, _>("count") as usize)
}

pub async fn admin_update_exchange_order_status(
    pool: &PgPool,
    order_id: &str,
    next_status: &str,
    tx_id: Option<&str>,
    failure_reason: Option<&str>,
) -> Result<Option<ExchangeOrderStatusUpdate>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let order = sqlx::query(
        r#"
        SELECT order_id, user_id, wallet_address, direction, points_amount, status
        FROM exchange_orders
        WHERE order_id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(order) = order else {
        tx.commit().await?;
        return Ok(None);
    };
    let current_status: String = order.get("status");
    if matches!(
        current_status.as_str(),
        "completed" | "failed" | "cancelled"
    ) {
        tx.commit().await?;
        return Ok(None);
    }
    let user_id: String = order.get("user_id");
    let direction: String = order.get("direction");
    let points_amount: i64 = order.get("points_amount");

    let balance_change = if next_status == "completed" && direction == "recharge" {
        let user_row = sqlx::query(
            r#"
            UPDATE users
            SET chips = chips + $2, updated_at = now()
            WHERE user_id = $1
            RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
            "#,
        )
        .bind(&user_id)
        .bind(points_amount)
        .fetch_one(&mut *tx)
        .await?;
        let user = row_to_user(user_row);
        let ledger_row = sqlx::query(
            r#"
            INSERT INTO ledger_entries (ledger_id, user_id, kind, amount, balance_after, note)
            VALUES ($1, $2, 'exchange_credit', $3, $4, $5)
            RETURNING ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
            "#,
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&user_id)
        .bind(points_amount)
        .bind(user.chips)
        .bind(format!("recharge order {order_id}"))
        .fetch_one(&mut *tx)
        .await?;
        Some((user, row_to_ledger_entry(ledger_row)))
    } else if matches!(next_status, "failed" | "cancelled") && direction == "withdraw" {
        let user_row = sqlx::query(
            r#"
            UPDATE users
            SET chips = chips + $2, updated_at = now()
            WHERE user_id = $1
            RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
            "#,
        )
        .bind(&user_id)
        .bind(points_amount)
        .fetch_one(&mut *tx)
        .await?;
        let user = row_to_user(user_row);
        let ledger_row = sqlx::query(
            r#"
            INSERT INTO ledger_entries (ledger_id, user_id, kind, amount, balance_after, note)
            VALUES ($1, $2, 'exchange_refund', $3, $4, $5)
            RETURNING ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
            "#,
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&user_id)
        .bind(points_amount)
        .bind(user.chips)
        .bind(format!("refund withdraw order {order_id}"))
        .fetch_one(&mut *tx)
        .await?;
        Some((user, row_to_ledger_entry(ledger_row)))
    } else {
        #[cfg(feature = "odin-exchange")]
        if next_status == "completed" && direction == "odin_to_points" {
            let user_row = sqlx::query(
            r#"
            UPDATE users
            SET chips = chips + $2, updated_at = now()
            WHERE user_id = $1
            RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
            "#,
        )
        .bind(&user_id)
        .bind(points_amount)
        .fetch_one(&mut *tx)
        .await?;
            let user = row_to_user(user_row);
            let ledger_row = sqlx::query(
            r#"
            INSERT INTO ledger_entries (ledger_id, user_id, kind, amount, balance_after, note)
            VALUES ($1, $2, 'exchange_credit', $3, $4, $5)
            RETURNING ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
            "#,
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&user_id)
        .bind(points_amount)
        .bind(user.chips)
        .bind(format!("ODIN deposit exchange order {order_id}"))
        .fetch_one(&mut *tx)
        .await?;
            Some((user, row_to_ledger_entry(ledger_row)))
        } else if matches!(next_status, "failed" | "cancelled") && direction == "points_to_odin" {
            let user_row = sqlx::query(
            r#"
            UPDATE users
            SET chips = chips + $2, updated_at = now()
            WHERE user_id = $1
            RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
            "#,
        )
        .bind(&user_id)
        .bind(points_amount)
        .fetch_one(&mut *tx)
        .await?;
            let user = row_to_user(user_row);
            let ledger_row = sqlx::query(
            r#"
            INSERT INTO ledger_entries (ledger_id, user_id, kind, amount, balance_after, note)
            VALUES ($1, $2, 'exchange_refund', $3, $4, $5)
            RETURNING ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
            "#,
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&user_id)
        .bind(points_amount)
        .bind(user.chips)
        .bind(format!("refund exchange order {order_id}"))
        .fetch_one(&mut *tx)
        .await?;
            Some((user, row_to_ledger_entry(ledger_row)))
        } else {
            None
        }
        #[cfg(not(feature = "odin-exchange"))]
        {
            None
        }
    };

    sqlx::query(
        r#"
        UPDATE exchange_orders
        SET status = $2,
            tx_id = COALESCE($3, tx_id),
            failure_reason = $4,
            updated_at = now(),
            completed_at = CASE WHEN $2 IN ('completed', 'failed', 'cancelled') THEN now() ELSE completed_at END
        WHERE order_id = $1
        "#,
    )
    .bind(order_id)
    .bind(next_status)
    .bind(tx_id)
    .bind(failure_reason)
    .execute(&mut *tx)
    .await?;

    let updated = sqlx::query(
        r#"
        SELECT e.order_id, e.user_id, u.username, u.nickname, e.wallet_address, e.direction, e.points_amount,
               e.token_amount::text AS token_amount, e.points_per_token, e.status, e.tx_id,
               e.failure_reason, e.payment_note, e.coupon_code, e.payment_images, e.created_at, e.updated_at
        FROM exchange_orders e
        LEFT JOIN users u ON u.user_id = e.user_id
        WHERE e.order_id = $1
        "#,
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(ExchangeOrderStatusUpdate {
        order: updated,
        refund: balance_change,
    }))
}

pub async fn create_user(pool: &PgPool, user: &User) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        INSERT INTO users (user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        "#,
    )
    .bind(&user.user_id)
    .bind(&user.username)
    .bind(&user.nickname)
    .bind(&user.avatar_url)
    .bind(user.chips)
    .bind(&user.password_hash)
    .bind(&user.wallet_address)
    .bind(&user.wallet_provider)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn bind_inviter(pool: &PgPool, user_id: &str, invite_code: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE users SET inviter_user_id=(SELECT user_id FROM users WHERE invite_code=$2 AND user_id<>$1) WHERE user_id=$1 AND inviter_user_id IS NULL")
        .bind(user_id).bind(invite_code).execute(pool).await?;
    Ok(result.rows_affected() > 0)
}

pub async fn ensure_invite_code(pool: &PgPool, user_id: &str) -> Result<String, sqlx::Error> {
    if let Some(code) = sqlx::query_scalar::<_, String>(
        "SELECT invite_code FROM users WHERE user_id=$1 AND invite_code IS NOT NULL",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?
    {
        return Ok(code);
    }
    let code = format!("FY{}", user_id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect::<String>().to_uppercase());
    let code = sqlx::query_scalar::<_, String>("UPDATE users SET invite_code=$2 WHERE user_id=$1 AND invite_code IS NULL RETURNING invite_code")
        .bind(user_id).bind(&code).fetch_optional(pool).await?.unwrap_or(code);
    Ok(code)
}

pub async fn update_password_hash(
    pool: &PgPool,
    user_id: &str,
    password_hash: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE users SET password_hash = $2, updated_at = now() WHERE user_id = $1")
        .bind(user_id)
        .bind(password_hash)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn create_auth_session(
    pool: &PgPool,
    session_id: &str,
    user_id: &str,
    token_hash: &str,
    expires_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO auth_sessions (session_id, user_id, token_hash, expires_at) VALUES ($1, $2, $3, $4)",
    )
    .bind(session_id)
    .bind(user_id)
    .bind(token_hash)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_user_id_by_session(
    pool: &PgPool,
    token_hash: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT user_id FROM auth_sessions WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| row.get("user_id")))
}

pub async fn revoke_auth_session(pool: &PgPool, token_hash: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE auth_sessions SET revoked_at = now() WHERE token_hash = $1 AND revoked_at IS NULL",
    )
    .bind(token_hash)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_user_by_username(
    pool: &PgPool,
    username: &str,
) -> Result<Option<User>, sqlx::Error> {
    let row = sqlx::query(
        r#"
        SELECT user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        FROM users
        WHERE username = $1
        "#,
    )
    .bind(username)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(row_to_user))
}

pub async fn get_user_by_id(pool: &PgPool, user_id: &str) -> Result<Option<User>, sqlx::Error> {
    let row = sqlx::query(
        r#"
        SELECT user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        FROM users
        WHERE user_id = $1
        "#,
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(row_to_user))
}

pub async fn list_users(
    pool: &PgPool,
    limit: usize,
    offset: usize,
) -> Result<Vec<User>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        FROM users
        ORDER BY created_at DESC
        LIMIT $1 OFFSET $2
        "#,
    )
    .bind(limit as i64)
    .bind(offset as i64)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(row_to_user).collect())
}

pub async fn list_admin_users(
    pool: &PgPool,
    limit: usize,
    offset: usize,
) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT user_id, username, nickname, chips, invite_code, created_at FROM users ORDER BY created_at DESC LIMIT $1 OFFSET $2",
    )
    .bind(limit as i64)
    .bind(offset as i64)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| serde_json::json!({
        "user_id": row.get::<String, _>("user_id"),
        "username": row.get::<String, _>("username"),
        "nickname": row.get::<String, _>("nickname"),
        "chips": row.get::<i64, _>("chips"),
        "invite_code": row.get::<Option<String>, _>("invite_code"),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at"),
    })).collect())
}

pub async fn count_users(pool: &PgPool) -> Result<usize, sqlx::Error> {
    let row = sqlx::query("SELECT COUNT(*) AS count FROM users")
        .fetch_one(pool)
        .await?;
    let count: i64 = row.get("count");
    Ok(count as usize)
}

pub async fn debit_user_chips(
    pool: &PgPool,
    user_id: &str,
    amount: i64,
) -> Result<Option<User>, sqlx::Error> {
    let row = sqlx::query(
        r#"
        UPDATE users
        SET chips = chips - $2, updated_at = now()
        WHERE user_id = $1 AND chips >= $2
        RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        "#,
    )
    .bind(user_id)
    .bind(amount)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(row_to_user))
}

pub async fn credit_user_chips(
    pool: &PgPool,
    user_id: &str,
    amount: i64,
) -> Result<Option<User>, sqlx::Error> {
    let row = sqlx::query(
        r#"
        UPDATE users
        SET chips = chips + $2, updated_at = now()
        WHERE user_id = $1
        RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        "#,
    )
    .bind(user_id)
    .bind(amount)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(row_to_user))
}

pub async fn credit_user_chips_with_ledger(
    pool: &PgPool,
    user_id: &str,
    amount: i64,
    kind: &str,
    table_id: Option<String>,
    hand_id: Option<String>,
    note: Option<String>,
) -> Result<Option<(User, LedgerEntry)>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let user_row = sqlx::query(
        r#"
        UPDATE users
        SET chips = chips + $2, updated_at = now()
        WHERE user_id = $1
        RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        "#,
    )
    .bind(user_id)
    .bind(amount)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(user_row) = user_row else {
        tx.commit().await?;
        return Ok(None);
    };
    let user = row_to_user(user_row);

    let ledger_id = Uuid::new_v4().to_string();
    let ledger_row = sqlx::query(
        r#"
        INSERT INTO ledger_entries (ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        RETURNING ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
        "#,
    )
    .bind(&ledger_id)
    .bind(user_id)
    .bind(kind)
    .bind(amount)
    .bind(user.chips)
    .bind(table_id)
    .bind(hand_id)
    .bind(note)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Some((user, row_to_ledger_entry(ledger_row))))
}

pub async fn debit_user_chips_with_ledger(
    pool: &PgPool,
    user_id: &str,
    amount: i64,
    kind: &str,
    table_id: Option<String>,
    hand_id: Option<String>,
    note: Option<String>,
) -> Result<Option<(User, LedgerEntry)>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let user_row = sqlx::query(
        r#"
        UPDATE users
        SET chips = chips - $2, updated_at = now()
        WHERE user_id = $1 AND chips >= $2
        RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        "#,
    )
    .bind(user_id)
    .bind(amount)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(user_row) = user_row else {
        tx.commit().await?;
        return Ok(None);
    };
    let user = row_to_user(user_row);

    let ledger_id = Uuid::new_v4().to_string();
    let ledger_row = sqlx::query(
        r#"
        INSERT INTO ledger_entries (ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        RETURNING ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
        "#,
    )
    .bind(&ledger_id)
    .bind(user_id)
    .bind(kind)
    .bind(-amount)
    .bind(user.chips)
    .bind(table_id)
    .bind(hand_id)
    .bind(note)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Some((user, row_to_ledger_entry(ledger_row))))
}

pub async fn adjust_user_chips_with_ledger(
    pool: &PgPool,
    user_id: &str,
    amount: i64,
    note: Option<String>,
) -> Result<Option<(User, LedgerEntry)>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let user_row = sqlx::query(
        r#"
        UPDATE users
        SET chips = chips + $2, updated_at = now()
        WHERE user_id = $1 AND chips + $2 >= 0
        RETURNING user_id, username, nickname, avatar_url, chips, password_hash, wallet_address, wallet_provider
        "#,
    )
    .bind(user_id)
    .bind(amount)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(user_row) = user_row else {
        tx.commit().await?;
        return Ok(None);
    };
    let user = row_to_user(user_row);

    let ledger_id = Uuid::new_v4().to_string();
    let ledger_row = sqlx::query(
        r#"
        INSERT INTO ledger_entries (ledger_id, user_id, kind, amount, balance_after, note)
        VALUES ($1, $2, 'admin_adjust', $3, $4, $5)
        RETURNING ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
        "#,
    )
    .bind(&ledger_id)
    .bind(user_id)
    .bind(amount)
    .bind(user.chips)
    .bind(note)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Some((user, row_to_ledger_entry(ledger_row))))
}

#[allow(clippy::too_many_arguments)]
pub async fn record_ledger(
    pool: &PgPool,
    user_id: &str,
    kind: &str,
    amount: i64,
    balance_after: i64,
    table_id: Option<String>,
    hand_id: Option<String>,
    note: Option<String>,
) -> Result<LedgerEntry, sqlx::Error> {
    let ledger_id = Uuid::new_v4().to_string();
    let row = sqlx::query(
        r#"
        INSERT INTO ledger_entries (ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        RETURNING ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
        "#,
    )
    .bind(&ledger_id)
    .bind(user_id)
    .bind(kind)
    .bind(amount)
    .bind(balance_after)
    .bind(table_id)
    .bind(hand_id)
    .bind(note)
    .fetch_one(pool)
    .await?;
    Ok(row_to_ledger_entry(row))
}

pub async fn list_ledger_by_user(
    pool: &PgPool,
    user_id: &str,
    limit: usize,
    offset: usize,
) -> Result<Vec<LedgerEntry>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT ledger_id, user_id, kind, amount, balance_after, table_id, hand_id, note, created_at
        FROM ledger_entries
        WHERE user_id = $1
        ORDER BY created_at DESC
        LIMIT $2 OFFSET $3
        "#,
    )
    .bind(user_id)
    .bind(limit as i64)
    .bind(offset as i64)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(row_to_ledger_entry).collect())
}

pub async fn count_ledger_by_user(pool: &PgPool, user_id: &str) -> Result<usize, sqlx::Error> {
    let row = sqlx::query("SELECT COUNT(*) AS count FROM ledger_entries WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(pool)
        .await?;
    let count: i64 = row.get("count");
    Ok(count as usize)
}

pub async fn sum_ledger_by_user_kind(
    pool: &PgPool,
    user_id: &str,
) -> Result<HashMap<String, i64>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT kind, COALESCE(SUM(amount), 0)::BIGINT AS amount
        FROM ledger_entries
        WHERE user_id = $1
        GROUP BY kind
        "#,
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| (row.get("kind"), row.get("amount")))
        .collect())
}

fn row_to_user(row: sqlx::postgres::PgRow) -> User {
    User {
        user_id: row.get("user_id"),
        username: row.get("username"),
        nickname: row.get("nickname"),
        avatar_url: row.get("avatar_url"),
        chips: row.get("chips"),
        wallet_address: row.get("wallet_address"),
        wallet_provider: row.get("wallet_provider"),
        password_hash: row.get("password_hash"),
    }
}

fn row_to_ledger_entry(row: sqlx::postgres::PgRow) -> LedgerEntry {
    let created_at: DateTime<Utc> = row.get("created_at");
    LedgerEntry {
        ledger_id: row.get("ledger_id"),
        user_id: row.get("user_id"),
        kind: row.get("kind"),
        amount: row.get("amount"),
        balance_after: row.get("balance_after"),
        table_id: row.get("table_id"),
        hand_id: row.get("hand_id"),
        note: row.get("note"),
        created_at: created_at.to_rfc3339(),
    }
}

#[cfg(test)]
#[path = "support_status_tests.rs"]
mod support_status_tests;
