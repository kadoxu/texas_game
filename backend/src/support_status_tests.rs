//! 验证恢复AI时通知与状态的事务一致性；所有数据只存于单连接的临时表。

use super::*;
use tokio::sync::mpsc;

#[tokio::test]
#[ignore = "需要显式设置SUPPORT_TEST_DATABASE_URL；只使用临时表，不读取或改写业务表"]
async fn resume_ai_is_atomic_idempotent_and_pushed_to_its_conversation() {
    let url = std::env::var("SUPPORT_TEST_DATABASE_URL").expect("Test database URL required");
    let pool = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();

    // 临时表遮蔽同名业务表，且所有调用共用此连接；连接关闭时测试数据自动消失。
    sqlx::raw_sql(r#"
        CREATE TEMP TABLE users (user_id TEXT PRIMARY KEY, username TEXT, nickname TEXT, chips BIGINT);
        CREATE TEMP TABLE support_conversations (
            conversation_id TEXT PRIMARY KEY, user_id TEXT NOT NULL, status TEXT NOT NULL,
            assigned_admin_id TEXT, unread_user_count INTEGER NOT NULL DEFAULT 0,
            unread_admin_count INTEGER NOT NULL DEFAULT 0, last_message_at TIMESTAMPTZ,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now(), updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
        );
        CREATE TEMP TABLE support_messages (
            message_id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, sender_type TEXT NOT NULL,
            sender_id TEXT NOT NULL, content TEXT NOT NULL, client_message_id TEXT,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
            UNIQUE (conversation_id, client_message_id)
        );
        INSERT INTO users VALUES ('test-user', 'test-user', 'Test', 0);
        INSERT INTO support_conversations (conversation_id, user_id, status)
        VALUES ('test-conversation', 'test-user', 'pending');
    "#).execute(&pool).await.unwrap();

    // 并发恢复只允许首次状态转换新增一条通知；未读数也只增加一次。
    let (first, second) = tokio::join!(
        update_support_status(&pool, "test-conversation", "open"),
        update_support_status(&pool, "test-conversation", "open"),
    );
    let first = first.unwrap();
    let second = second.unwrap();
    assert_eq!(usize::from(first.1.is_some()) + usize::from(second.1.is_some()), 1);
    assert_eq!(second.0["status"], "open");
    assert_eq!(second.0["unread_user_count"], 1);
    let notice = first.1.or(second.1).unwrap();
    assert_eq!(notice["content"], "本次人工服务已结束，很高兴为您服务。");
    assert_eq!(notice["sender_type"], "system");
    assert_eq!(list_support_messages(&pool, "test-conversation").await.unwrap().len(), 1);

    // 两端使用已授权会话的连接池接收消息和状态，其他会话不能收到此通知。
    let state = crate::state::AppState::with_db(Some(pool.clone()));
    let (user_tx, mut user_rx) = mpsc::unbounded_channel();
    let (admin_tx, mut admin_rx) = mpsc::unbounded_channel();
    let (other_tx, mut other_rx) = mpsc::unbounded_channel();
    {
        let mut connections = state.support_connections.write().await;
        connections.entry("test-conversation".into()).or_default().insert("user".into(), user_tx);
        connections.entry("test-conversation".into()).or_default().insert("admin".into(), admin_tx);
        connections.entry("other-conversation".into()).or_default().insert("other".into(), other_tx);
    }
    crate::ws::support::broadcast_message(&state, "test-conversation", notice).await;
    for receiver in [&mut user_rx, &mut admin_rx] {
        let message: serde_json::Value = serde_json::from_str(&receiver.try_recv().unwrap()).unwrap();
        let status: serde_json::Value = serde_json::from_str(&receiver.try_recv().unwrap()).unwrap();
        assert_eq!(message["type"], "message_created");
        assert_eq!(status["type"], "conversation_updated");
        assert_eq!(status["conversation"]["status"], "open");
        assert!(status["conversation"].get("chips").is_none());
        assert!(status["conversation"].get("username").is_none());
    }
    assert!(other_rx.try_recv().is_err());

    // 找不到会话时返回错误，不能声称恢复成功。
    assert!(matches!(update_support_status(&pool, "missing", "open").await, Err(sqlx::Error::RowNotFound)));

    // 模拟通知写入失败，状态必须仍为pending，且不能留下新的未读数。
    update_support_status(&pool, "test-conversation", "pending").await.unwrap();
    sqlx::query("DELETE FROM support_messages").execute(&pool).await.unwrap();
    sqlx::query("ALTER TABLE support_messages ADD CONSTRAINT reject_notice CHECK (sender_type <> 'system')")
        .execute(&pool).await.unwrap();
    assert!(update_support_status(&pool, "test-conversation", "open").await.is_err());
    let current = get_support_conversation(&pool, "test-conversation").await.unwrap();
    assert_eq!(current["status"], "pending");
    assert_eq!(current["unread_user_count"], 1);
    assert!(list_support_messages(&pool, "test-conversation").await.unwrap().is_empty());
    pool.close().await;
}
