//! 工具分流、本人查询、保存与推送验收；数据库测试只使用会话临时表。
use super::*;
use crate::api::support_tools::{RechargeRecord, RechargeSnapshot};
use chrono::{TimeZone, Utc};
use sqlx::{postgres::PgPoolOptions, Row};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

// 仅精确人工指令（允许外围标点）触发；一般问题不能被当成转接命令。
#[test]
fn only_explicit_human_commands_match() {
    for input in [
        "人工",
        " 人工 ",
        "人工。",
        "转人工！",
        "联系人工客服",
        "我要转人工",
    ] {
        assert!(
            is_explicit_human_request(input),
            "Expected command: {input}"
        );
    }
    for input in [
        "不知道这个问题怎么处理",
        "请告诉我人工客服的工作时间",
        "下分审核失败怎么办？",
        "人工模式是什么？",
    ] {
        assert!(
            !is_explicit_human_request(input),
            "Unexpected transfer: {input}"
        );
    }
}

#[test]
fn recharge_text_preserves_data_and_scope() {
    let now = Utc.with_ymd_and_hms(2026, 12, 7, 0, 1, 0).unwrap();
    let reply = format_recharge_reply(
        RechargeSnapshot {
            queried_at: now,
            has_more: true,
            records: ["pending", "completed", "unexpected"]
                .iter()
                .enumerate()
                .map(|(i, status)| RechargeRecord {
                    order_id: format!("test-order-{i}"),
                    points_amount: 100 + i as i64,
                    status: status.to_string(),
                    created_at: now,
                    updated_at: now,
                })
                .collect(),
        },
        false,
    );
    for text in [
        "08:01",
        "100积分",
        "101积分",
        "待审核",
        "审核通过",
        "未知状态",
        "test-order-0",
        "更早",
        "不是人民币",
        "不作为外部支付到账证明",
    ] {
        assert!(reply.answer.contains(text), "Missing: {text}");
    }
    assert!(!reply.needs_human);
    assert!(reply.answer.chars().count() <= 1000);
    let empty = format_recharge_reply(
        RechargeSnapshot {
            queried_at: now,
            has_more: false,
            records: vec![],
        },
        true,
    );
    assert!(empty.answer.contains("本次查询未找到"));
    assert!(!empty.answer.contains("查询失败"));
    assert!(empty.answer.contains("本条只查询充值申请"));
}

#[test]
fn route_protocol_rejects_identity_and_unknown_actions() {
    for raw in [
        r#"{"action":"query_other_user"}"#,
        r#"{"action":"query_my_recharges","user_id":"other"}"#,
        r#"{"action":null}"#,
    ] {
        assert!(serde_json::from_str::<SupportDecision>(raw).is_err());
    }
}

// 真实HTTP模拟Python；断言只发问题和历史，不发数据库身份或登录令牌。
async fn mock_python(
    mode: Arc<AtomicUsize>,
    calls: Arc<AtomicUsize>,
    pool: sqlx::PgPool,
) -> (String, tokio::task::JoinHandle<()>) {
    let answer_mode = mode.clone();
    let route = axum::Router::new()
        .route("/support/route", axum::routing::post(move |headers: HeaderMap, Json(payload): Json<serde_json::Value>| {
            let mode = mode.clone(); let calls = calls.clone(); let pool = pool.clone();
            async move {
                assert!(!headers.contains_key("authorization"));
                assert_eq!(payload.as_object().unwrap().len(), 2);
                calls.fetch_add(1, Ordering::SeqCst);
                match mode.load(Ordering::SeqCst) {
                    1 | 5 => (StatusCode::OK, Json(serde_json::json!({"action":"answer"}))),
                    2 => (StatusCode::BAD_GATEWAY, Json(serde_json::json!({"detail":"private-error"}))),
                    3 => (StatusCode::OK, Json(serde_json::json!({"action":"query_other_user"}))),
                    6 => (StatusCode::OK, Json(serde_json::json!({"action":"query_my_games"}))),
                    4 => {
                        // 模拟模型等待期间人工接管，随后查询结果不应发布。
                        sqlx::query("UPDATE pg_temp.support_conversations SET status='pending' WHERE conversation_id='test-conversation'").execute(&pool).await.unwrap();
                        (StatusCode::OK, Json(serde_json::json!({"action":"query_my_recharges"})))
                    }
                    _ => (StatusCode::OK, Json(serde_json::json!({"action":"query_my_recharges"}))),
                }
            }
        }))
        .route("/support/answer", axum::routing::post(move || {
            let mode = answer_mode.clone();
            async move {
                Json(serde_json::json!({
                    "answer":"知识问答测试回复。",
                    "needs_human": mode.load(Ordering::SeqCst) == 5
                }))
            }
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, route).await.unwrap();
    });
    (format!("http://{address}"), task)
}

async fn fixture() -> sqlx::PgPool {
    let url = std::env::var("SUPPORT_TEST_DATABASE_URL").expect("Test database URL required");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .expect("Test database connection failed");
    sqlx::raw_sql(r#"
        CREATE TEMP TABLE users (user_id TEXT PRIMARY KEY, username TEXT, nickname TEXT, chips BIGINT);
        CREATE TEMP TABLE auth_sessions (token_hash TEXT, user_id TEXT, revoked_at TIMESTAMPTZ, expires_at TIMESTAMPTZ);
        CREATE TEMP TABLE support_conversations (
            conversation_id TEXT PRIMARY KEY, user_id TEXT, status TEXT,
            assigned_admin_id TEXT, unread_user_count INTEGER DEFAULT 0, unread_admin_count INTEGER DEFAULT 0,
            last_message_at TIMESTAMPTZ, created_at TIMESTAMPTZ DEFAULT now(), updated_at TIMESTAMPTZ DEFAULT now()
        );
        CREATE TEMP TABLE support_messages (
            message_id TEXT PRIMARY KEY, conversation_id TEXT, sender_type TEXT, sender_id TEXT,
            content TEXT, client_message_id TEXT, ai_claimed BOOLEAN DEFAULT false,
            created_at TIMESTAMPTZ DEFAULT now(), UNIQUE(conversation_id, client_message_id)
        );
        CREATE TEMP TABLE exchange_orders (
            order_id TEXT, user_id TEXT, direction TEXT, points_amount BIGINT, status TEXT,
            created_at TIMESTAMPTZ DEFAULT now(), updated_at TIMESTAMPTZ DEFAULT now()
        );
        INSERT INTO users VALUES ('user-a','test-a','Test A',0),('user-b','test-b','Test B',0);
        INSERT INTO support_conversations (conversation_id,user_id,status) VALUES ('test-conversation','user-a','open'),('other-conversation','user-b','open');
        INSERT INTO exchange_orders (order_id,user_id,direction,points_amount,status,created_at) VALUES
          ('own-1','user-a','recharge',100,'pending','2026-12-01 00:00:00+00'),
          ('own-2','user-a','recharge',200,'completed','2026-12-02 00:00:00+00'),
          ('own-3','user-a','recharge',300,'failed','2026-12-03 00:00:00+00'),
          ('own-4','user-a','recharge',400,'processing','2026-12-04 00:00:00+00'),
          ('private-other','user-b','recharge',999999,'completed','2026-12-05 00:00:00+00'),
          ('withdraw-only','user-a','withdraw',888888,'pending','2026-12-06 00:00:00+00');
    "#).execute(&pool).await.unwrap();
    pool
}

async fn source(pool: &sqlx::PgPool, content: &str) -> serde_json::Value {
    db::create_support_message(pool, "test-conversation", "user", "user-a", content, None)
        .await
        .unwrap()
}

// 合成牌局包含未公开底牌，验证工具只返回本人白名单摘要。
fn game_fixture(
    id: &str,
    user_id: &str,
    ended_at: Option<&str>,
    ending_stack: i64,
) -> crate::poker::history::HandRecord {
    serde_json::from_value(serde_json::json!({
        "hand_id":id, "table_id":"test-table", "started_at":null, "ended_at":ended_at,
        "end_reason":"showdown", "small_blind":10, "big_blind":20, "button_seat":null,
        "board":[], "actions":[], "settlement":null, "winner_ids":[],
        "players":[{
            "player_id":user_id, "display_name":"private-player", "seat_no":0,
            "starting_stack":1000, "ending_stack":ending_stack, "total_committed":100,
            "status":"active", "connected":true, "hole_cards":["secret-hole-card"]
        }]
    }))
    .unwrap()
}

#[tokio::test]
async fn game_tool_is_scoped_sorted_and_routes_to_real_memory() {
    let state = AppState::new();
    {
        let mut history = state.hand_history.write().await;
        // 插入顺序故意与时间不同，不能把HashMap或插入顺序当作最近顺序。
        for (id, time, stack) in [
            ("game-2", "2026-12-02T00:00:00Z", 1100),
            ("game-4", "2026-12-04T00:00:00Z", 900),
            ("game-1", "2026-12-01T00:00:00Z", 1000),
            ("game-3", "2026-12-03T00:00:00Z", 1200),
        ] {
            history.record(game_fixture(id, "user-a", Some(time), stack));
        }
        history.record(game_fixture(
            "other-game",
            "user-b",
            Some("2026-12-05T00:00:00Z"),
            9999,
        ));
        history.record(game_fixture("unfinished", "user-a", None, 0));
    }
    let snapshot = crate::api::support_tools::list_my_games(&state, "user-a")
        .await
        .unwrap_or_else(|_| panic!("Game query failed"));
    assert!(snapshot.has_more);
    assert_eq!(snapshot.source, "memory");
    assert_eq!(
        snapshot
            .records
            .iter()
            .map(|record| record.hand_id.as_str())
            .collect::<Vec<_>>(),
        ["game-4", "game-3", "game-2"]
    );
    assert_eq!(
        snapshot
            .records
            .iter()
            .map(|record| record.net_points)
            .collect::<Vec<_>>(),
        [-100, 200, 100]
    );
    let public = serde_json::to_string(&snapshot).unwrap();
    for hidden in [
        "secret-hole-card",
        "private-player",
        "other-game",
        "unfinished",
        "player_id",
    ] {
        assert!(!public.contains(hidden));
    }
    let text = format_game_reply(snapshot).unwrap_or_else(|_| panic!("Game formatting failed"));
    assert!(text.answer.contains("-100积分") && text.answer.contains("+200积分"));
    assert!(text.answer.contains("08:00") && text.answer.contains("不保证保留重启前"));
    assert!(text.answer.chars().count() <= 1000);
    assert!(!text.needs_human);
    // 独立模拟Python分流，实际执行内存查询；无需运行数据库。
    let pool = PgPoolOptions::new()
        .connect_lazy("postgresql://unused@127.0.0.1:1/unused")
        .unwrap();
    let (url, server) = mock_python(
        Arc::new(AtomicUsize::new(6)),
        Arc::new(AtomicUsize::new(0)),
        pool.clone(),
    )
    .await;
    let reply = ask_with_tools(&state, &pool, "user-a", "我的游戏记录", &[], &url)
        .await
        .unwrap_or_else(|_| panic!("Game routing failed"));
    assert!(reply.answer.contains("game-4") && !reply.answer.contains("other-game"));
    server.abort();
    // 空内存只表示当前范围查不到，不代表从未游戏。
    state.hand_history.write().await.clear();
    let empty = crate::api::support_tools::list_my_games(&state, "user-a")
        .await
        .unwrap_or_else(|_| panic!("Empty query failed"));
    let reply = format_game_reply(empty).unwrap_or_else(|_| panic!("Empty formatting failed"));
    assert!(reply.answer.contains("不能据此认定你从未游戏"));
    // 异常时间与异常筹码必须返回错误，不能生成错误日期或默认收益。
    state.hand_history.write().await.record(game_fixture(
        "bad-time",
        "user-a",
        Some("not-a-time"),
        900,
    ));
    assert!(crate::api::support_tools::list_my_games(&state, "user-a")
        .await
        .is_err());
    state.hand_history.write().await.clear();
    state.hand_history.write().await.record(game_fixture(
        "bad-stack",
        "user-a",
        Some("2026-12-05T00:00:00Z"),
        i64::MIN,
    ));
    assert!(crate::api::support_tools::list_my_games(&state, "user-a")
        .await
        .is_err());
}

#[tokio::test]
#[ignore = "需要SUPPORT_TEST_DATABASE_URL；临时表+模拟Python，无真实模型费用"]
async fn chat_query_is_scoped_saved_idempotent_and_pushed() {
    let pool = fixture().await;
    let state = AppState::with_db(Some(pool.clone()));
    let mode = Arc::new(AtomicUsize::new(0));
    let calls = Arc::new(AtomicUsize::new(0));
    let (url, server) = mock_python(mode.clone(), calls.clone(), pool.clone()).await;
    let (user_tx, mut user_rx) = tokio::sync::mpsc::unbounded_channel();
    let (admin_tx, mut admin_rx) = tokio::sync::mpsc::unbounded_channel();
    let (other_tx, mut other_rx) = tokio::sync::mpsc::unbounded_channel();
    {
        let mut connections = state.support_connections.write().await;
        connections
            .entry("test-conversation".into())
            .or_default()
            .insert("user".into(), user_tx);
        connections
            .entry("test-conversation".into())
            .or_default()
            .insert("admin".into(), admin_tx);
        connections
            .entry("other-conversation".into())
            .or_default()
            .insert("other".into(), other_tx);
    }
    let message = source(&pool, "查询我的充值记录").await;
    let saved = reply_to_saved_message_at(&state, "test-conversation", &message, &url)
        .await
        .unwrap()
        .unwrap();
    let answer = saved["content"].as_str().unwrap();
    for text in [
        "own-4",
        "own-3",
        "own-2",
        "400积分",
        "300积分",
        "200积分",
        "更早",
    ] {
        assert!(answer.contains(text));
    }
    for text in [
        "own-1",
        "private-other",
        "999999",
        "withdraw-only",
        "888888",
    ] {
        assert!(!answer.contains(text));
    }
    assert_eq!(
        db::get_support_conversation(&pool, "test-conversation")
            .await
            .unwrap()["status"],
        "open"
    );
    for receiver in [&mut user_rx, &mut admin_rx] {
        let pushed: serde_json::Value =
            serde_json::from_str(&receiver.try_recv().unwrap()).unwrap();
        assert_eq!(pushed["message"]["message_id"], saved["message_id"]);
        assert_eq!(pushed["type"], "message_created");
        let status: serde_json::Value =
            serde_json::from_str(&receiver.try_recv().unwrap()).unwrap();
        assert_eq!(status["type"], "conversation_updated");
        assert_eq!(status["conversation"]["status"], "open");
    }
    assert!(other_rx.try_recv().is_err());
    assert!(
        reply_to_saved_message_at(&state, "test-conversation", &message, &url)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    // 伪造消息归属、正文或会话都必须在调用模型前被拒绝。
    let mut forged = message.clone();
    forged["sender_id"] = "user-b".into();
    assert!(
        reply_to_saved_message_at(&state, "test-conversation", &forged, &url)
            .await
            .is_err()
    );
    forged = message.clone();
    forged["content"] = "替换正文".into();
    assert!(
        reply_to_saved_message_at(&state, "test-conversation", &forged, &url)
            .await
            .is_err()
    );
    assert!(
        reply_to_saved_message_at(&state, "other-conversation", &message, &url)
            .await
            .is_err()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    // 普通知识请求仍然走原问答服务。
    mode.store(1, Ordering::SeqCst);
    let ordinary = source(&pool, "如何查看充值记录？").await;
    let reply = reply_to_saved_message_at(&state, "test-conversation", &ordinary, &url)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reply["content"], "知识问答测试回复。");
    // 游戏工具也经过源消息归属、落库与当前会话推送流程。
    state.hand_history.write().await.record(game_fixture(
        "saved-own-game",
        "user-a",
        Some("2026-12-05T00:00:00Z"),
        850,
    ));
    state.hand_history.write().await.record(game_fixture(
        "saved-other-game",
        "user-b",
        Some("2026-12-06T00:00:00Z"),
        9999,
    ));
    mode.store(6, Ordering::SeqCst);
    let game_message = source(&pool, "我的游戏记录").await;
    let game_reply = reply_to_saved_message_at(&state, "test-conversation", &game_message, &url)
        .await
        .unwrap()
        .unwrap();
    assert!(game_reply["content"]
        .as_str()
        .unwrap()
        .contains("saved-own-game"));
    assert!(game_reply["content"].as_str().unwrap().contains("-150积分"));
    assert!(!game_reply["content"]
        .as_str()
        .unwrap()
        .contains("saved-other-game"));
    assert!(!game_reply["content"]
        .as_str()
        .unwrap()
        .contains("secret-hole-card"));
    assert_eq!(
        db::get_support_conversation(&pool, "test-conversation")
            .await
            .unwrap()["status"],
        "open"
    );
    assert!(db::list_support_messages(&pool, "test-conversation")
        .await
        .unwrap()
        .iter()
        .any(|saved| saved["message_id"] == game_reply["message_id"]));
    let mut game_pushed = false;
    while let Ok(event) = user_rx.try_recv() {
        let event: serde_json::Value = serde_json::from_str(&event).unwrap();
        if event["type"] == "message_created"
            && event["message"]["message_id"] == game_reply["message_id"]
        {
            game_pushed = true;
        }
    }
    assert!(game_pushed);
    assert!(other_rx.try_recv().is_err());
    // 模型即使建议人工，也不能自行改变会话状态。
    mode.store(5, Ordering::SeqCst);
    let suggested = source(&pool, "这个问题资料没有写，帮不了我吗？").await;
    let reply = reply_to_saved_message_at(&state, "test-conversation", &suggested, &url)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reply["content"], "知识问答测试回复。");
    assert_eq!(
        db::get_support_conversation(&pool, "test-conversation")
            .await
            .unwrap()["status"],
        "open"
    );

    // 未知动作或服务失败只给出人工入口提示，当前状态仍保持open。
    for failure_mode in [2, 3] {
        sqlx::query("UPDATE pg_temp.support_conversations SET status='open' WHERE conversation_id='test-conversation'").execute(&pool).await.unwrap();
        mode.store(failure_mode, Ordering::SeqCst);
        let message = source(&pool, "查询充值记录").await;
        let reply = reply_to_saved_message_at(&state, "test-conversation", &message, &url)
            .await
            .unwrap()
            .unwrap();
        assert!(reply["content"].as_str().unwrap().contains("暂时无法回答"));
        assert!(reply["content"].as_str().unwrap().contains("请回复“人工”"));
        assert!(!reply["content"].as_str().unwrap().contains("private-error"));
        assert_eq!(
            db::get_support_conversation(&pool, "test-conversation")
                .await
                .unwrap()["status"],
            "open"
        );
    }
    // 用户明确输入人工时不调用模型，并立即进入待人工状态。
    let previous_calls = calls.load(Ordering::SeqCst);
    let manual = source(&pool, "人工。").await;
    let reply = reply_to_saved_message_at(&state, "test-conversation", &manual, &url)
        .await
        .unwrap()
        .unwrap();
    assert!(reply["content"]
        .as_str()
        .unwrap()
        .contains("已收到你的人工服务请求"));
    assert!(reply["content"]
        .as_str()
        .unwrap()
        .contains("已标记为待人工处理"));
    assert_eq!(calls.load(Ordering::SeqCst), previous_calls);
    assert_eq!(
        db::get_support_conversation(&pool, "test-conversation")
            .await
            .unwrap()["status"],
        "pending"
    );

    // 待人工状态不调用模型；恢复后模型等待期间再接管也不发布查询结果。
    let count = calls.load(Ordering::SeqCst);
    let pending = source(&pool, "充值记录").await;
    assert!(
        reply_to_saved_message_at(&state, "test-conversation", &pending, &url)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(calls.load(Ordering::SeqCst), count);
    sqlx::query("UPDATE pg_temp.support_conversations SET status='open' WHERE conversation_id='test-conversation'").execute(&pool).await.unwrap();
    mode.store(4, Ordering::SeqCst);
    let message = source(&pool, "查询充值记录").await;
    assert!(
        reply_to_saved_message_at(&state, "test-conversation", &message, &url)
            .await
            .unwrap()
            .is_none()
    );
    // 数据库工具失败不能伪装空记录。
    sqlx::query("DROP TABLE pg_temp.exchange_orders")
        .execute(&pool)
        .await
        .unwrap();
    let result = ask_with_tools(&state, &pool, "user-a", "充值记录", &[], &url).await;
    assert!(result.is_err());
    server.abort();
    pool.close().await;
}

#[tokio::test]
#[ignore = "需要SUPPORT_TEST_DATABASE_URL与已启动的Python服务；会真实调用模型"]
async fn live_route_runs_database_query_and_saves_reply() {
    use sha2::{Digest, Sha256};
    let pool = fixture().await;
    let state = AppState::with_db(Some(pool.clone()));
    // 合成登录会话只写入临时表，走与正式服务相同的认证与HTTP消息入口。
    let token = "isolated-live-test-session";
    let token_hash = format!("{:x}", Sha256::digest(token.as_bytes()));
    sqlx::query(
        "INSERT INTO pg_temp.auth_sessions VALUES ($1,'user-a',NULL,now()+interval '1 hour')",
    )
    .bind(token_hash)
    .execute(&pool)
    .await
    .unwrap();
    let (user_tx, mut user_rx) = tokio::sync::mpsc::unbounded_channel();
    state
        .support_connections
        .write()
        .await
        .entry("test-conversation".into())
        .or_default()
        .insert("test-user".into(), user_tx);
    let app = axum::Router::new()
        .nest("/api", crate::api::router())
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(35))
        .build()
        .unwrap();
    // 参数中的他人编号不能覆盖登录身份；本人取数接口也必须只返回本人的3笔。
    let preview = client
        .get(format!(
            "http://{address}/api/support/me/recharges?user_id=user-b"
        ))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let records: serde_json::Value = preview.json().await.unwrap();
    assert_eq!(records["records"].as_array().unwrap().len(), 3);
    assert_eq!(records["records"][0]["order_id"], "own-4");
    let denied = client
        .post(format!(
            "http://{address}/api/support/conversations/other-conversation/messages"
        ))
        .bearer_auth(token)
        .json(&serde_json::json!({"content":"充值记录"}))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
    let response = client.post(format!("http://{address}/api/support/conversations/test-conversation/messages"))
        .bearer_auth(token)
        .json(&serde_json::json!({"content":"查询我的最近三笔充值申请", "client_message_id":"test-live-query"}))
        .send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: serde_json::Value = response.json().await.unwrap();
    let saved = &body["ai_reply"];
    let content = saved["content"].as_str().unwrap();
    assert!(
        content.contains("own-4") && content.contains("own-3") && content.contains("own-2"),
        "Live route did not return fixture records"
    );
    assert!(!content.contains("private-other"));
    assert!(!content.contains("withdraw-only"));
    assert_eq!(
        db::get_support_conversation(&pool, "test-conversation")
            .await
            .unwrap()["status"],
        "open"
    );
    let count: i64 =
        sqlx::query("SELECT COUNT(*) AS n FROM pg_temp.support_messages WHERE sender_type='ai'")
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("n");
    assert_eq!(count, 1);
    // 网络推送的源消息和回复都来自已保存结果，随后跟随当前状态。
    let mut pushed_ai = false;
    while let Ok(event) = user_rx.try_recv() {
        let event: serde_json::Value = serde_json::from_str(&event).unwrap();
        if event["type"] == "message_created" && event["message"]["sender_type"] == "ai" {
            assert_eq!(event["message"]["message_id"], saved["message_id"]);
            pushed_ai = true;
        }
    }
    assert!(pushed_ai);
    server.abort();
    pool.close().await;
}
