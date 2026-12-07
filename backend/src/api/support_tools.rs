use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use std::time::Duration;

use crate::{
    api::{auth, support_ai::ApiError},
    state::AppState,
};

// 定义客服可以读取的充值字段，不包含收款账号、付款说明或凭证。
#[derive(Serialize, sqlx::FromRow)]
pub struct RechargeRecord {
    pub order_id: String,          // 平台充值申请编号，不是外部转账单号。
    pub points_amount: i64,        // 申请积分，不能直接解释为人民币。
    pub status: String,            // 平台审核状态，不证明外部支付实际到账。
    pub created_at: DateTime<Utc>, // 申请创建时间，序列化为带时区的时间。
    pub updated_at: DateTime<Utc>, // 申请最近更新时间。
}

// 定义查询快照，明确本次结果的范围。
#[derive(Serialize)]
pub struct RechargeSnapshot {
    pub records: Vec<RechargeRecord>, // 最近最多3笔充值申请。
    pub has_more: bool,               // 是否还有更早的充值申请。
    pub queried_at: DateTime<Utc>,    // 本次查询完成时间，不代表持续实时同步。
}

// 生成受控错误，不向客户端暴露数据库错误详情。
fn tool_error(status: StatusCode, message: &str) -> ApiError {
    (status, Json(serde_json::json!({ "detail": message })))
}

// 身份必须来自后端认证或已校验归属的会话，不能使用模型生成的用户编号。
pub(crate) async fn list_my_recharges(
    pool: &PgPool,
    user_id: &str,
) -> Result<RechargeSnapshot, ApiError> {
    // 多取一条判断是否还有记录；先在数据库筛选本人充值，再排序和限制数量。
    let query = sqlx::query_as::<_, RechargeRecord>(
        r#"
        SELECT order_id, points_amount, status, created_at, updated_at
        FROM exchange_orders
        WHERE user_id = $1 AND direction = 'recharge'
        ORDER BY created_at DESC, order_id DESC
        LIMIT 4
        "#,
    )
    .bind(user_id) // 参数绑定，用户身份不能拼进SQL。
    .fetch_all(pool);

    // 查询失败时返回错误，不能伪装成没有充值记录。
    let mut records = tokio::time::timeout(Duration::from_secs(3), query)
        .await
        .map_err(|_| {
            tool_error(
                StatusCode::GATEWAY_TIMEOUT,
                "充值记录查询超时，请稍后再试。",
            )
        })?
        .map_err(|_| {
            tool_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "暂时无法查询充值记录，请稍后再试。",
            )
        })?;

    let has_more = records.len() > 3; // 第4条仅用于判断是否还有更早记录。
    records.truncate(3); // 对外最多返回3条。

    Ok(RechargeSnapshot {
        records,
        has_more,
        queried_at: Utc::now(),
    })
}

// 提供登录用户自己的查询入口，便于独立验证工具。
pub async fn my_recharges(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<RechargeSnapshot>, ApiError> {
    // 使用现有登录会话解析身份，不接受浏览器提供的用户编号。
    let user_id = auth::current_user_id(&state, &headers).await?;
    let pool = state.db.as_ref().ok_or_else(|| {
        tool_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "充值记录查询需要启用PostgreSQL。",
        )
    })?;
    let snapshot = list_my_recharges(pool, &user_id).await?;
    Ok(Json(snapshot))
}

// 定义账户可用积分的查询快照，不包含昵称、邮箱或付款资料。
#[derive(Serialize)]
pub struct BalanceSnapshot {
    pub available_points: i64,                    // 账户可用积分，不包含桌面筹码。
    pub queried_at: DateTime<Utc>,                 // 查询完成时间，不代表余额持续不变。
}


// 只读取当前身份对应的积分，不执行任何余额修改。
// user_id必须由认证或已校验归属的客服会话确定，不能来自模型参数。
pub(crate) async fn get_my_balance(
    pool: &PgPool,
    user_id: &str,
) -> Result<BalanceSnapshot, ApiError> {
    // 只选择需要的积分字段，避免读取完整账号资料。
    let query = sqlx::query_scalar::<_, i64>(
        "SELECT chips FROM users WHERE user_id = $1",
    )
    .bind(user_id)                                 // 使用参数绑定，不能拼接SQL。
    .fetch_optional(pool);                        // 区分账号不存在与余额为0。

    // 数据库出错时返回明确错误，不能将错误当作余额为0。
    let available_points = tokio::time::timeout(
        Duration::from_secs(3),
        query,
    )
    .await
    .map_err(|_| {
        tool_error(
            StatusCode::GATEWAY_TIMEOUT,
            "积分查询超时，请稍后再试。",
        )
    })?
    .map_err(|_| {
        tool_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "暂时无法查询积分，请稍后再试。",
        )
    })?
    .ok_or_else(|| {
        tool_error(
            StatusCode::UNAUTHORIZED,
            "当前账号不可用，请重新登录。",
        )
    })?;

    Ok(BalanceSnapshot {
        available_points,
        queried_at: Utc::now(),
    })
}


// 提供登录用户本人的余额查询入口，便于先独立验证数据与权限。
pub async fn my_balance(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<BalanceSnapshot>, ApiError> {
    // 身份只从现有登录令牌中解析。
    let user_id = auth::current_user_id(&state, &headers).await?;

    let pool = state.db.as_ref().ok_or_else(|| {
        tool_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "积分查询需要启用PostgreSQL。",
        )
    })?;

    let snapshot = get_my_balance(pool, &user_id).await?;

    Ok(Json(snapshot))
}

// 定义本人单手牌局摘要，不包含其他玩家资料和底牌。
#[derive(Serialize)]
pub struct MyGameRecord {
    pub hand_id: String,                          // 单手牌局编号。
    pub table_id: String,                         // 牌桌编号。
    pub ended_at: String,                         // 原始带时区的结束时间。
    pub small_blind: i64,                         // 小盲积分。
    pub big_blind: i64,                           // 大盲积分。
    pub starting_stack: i64,                      // 本手开始时的桌面筹码。
    pub ending_stack: i64,                        // 本手结束时的桌面筹码。
    pub net_points: i64,                          // 本手结束减开始，不是账户总收益。
}


// 明确记录来源和范围，避免将内存数据当成完整历史。
#[derive(Serialize)]
pub struct GameSnapshot {
    pub records: Vec<MyGameRecord>,               // 最近最多3手。
    pub has_more: bool,                           // 当前内存是否还有更早记录。
    pub source: &'static str,                     // 固定标识内存来源。
    pub scope_note: &'static str,                 // 向调用方说明保留范围。
    pub queried_at: DateTime<Utc>,                // 本次查询完成时间。
}


// 查询身份必须由登录认证或已校验归属的会话提供。
pub(crate) async fn list_my_games(
    state: &AppState,
    user_id: &str,
) -> Result<GameSnapshot, ApiError> {
    // 限制等待锁的时间；失败不能伪装成没有游戏记录。
    let history = tokio::time::timeout(
        Duration::from_secs(3),
        state.hand_history.read(),
    )
    .await
    .map_err(|_| {
        tool_error(
            StatusCode::GATEWAY_TIMEOUT,
            "牌局记录查询繁忙，请稍后再试。",
        )
    })?;

    // 多取一条，只用于判断是否还有更早记录。
    let hands = history
        .latest_completed_by_player(user_id, 4)
        .map_err(|_| {
            tool_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "牌局记录时间格式异常，暂时无法查询。",
            )
        })?;

    drop(history);                                // 后续整理结果不继续持有内存读锁。

    let has_more = hands.len() > 3;
    let mut records = Vec::new();

    for hand in hands.into_iter().take(3) {
        // 再次取出本人的记录，不能使用其他玩家筹码。
        let player = hand.players.iter()
            .find(|player| player.player_id == user_id)
            .ok_or_else(|| {
                tool_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "牌局归属数据异常，暂时无法查询。",
                )
            })?;

        // 遇到异常数值返回错误，不用溢出结果或默认0。
        let net_points = player.ending_stack
            .checked_sub(player.starting_stack)
            .ok_or_else(|| {
                tool_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "牌局筹码数据异常，暂时无法查询。",
                )
            })?;

        records.push(MyGameRecord {
            hand_id: hand.hand_id.clone(),
            table_id: hand.table_id.clone(),
            ended_at: hand.ended_at.clone().unwrap_or_default(),
            small_blind: hand.small_blind,
            big_blind: hand.big_blind,
            starting_stack: player.starting_stack,
            ending_stack: player.ending_stack,
            net_points,
        });
    }

    Ok(GameSnapshot {
        records,
        has_more,
        source: "memory",
        scope_note: "仅包含当前服务内存中的已结束牌局，不保证保留重启前的记录；空结果不代表从未游戏。",
        queried_at: Utc::now(),
    })
}


// 提供登录用户本人的游戏记录查询入口。
pub async fn my_games(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<GameSnapshot>, ApiError> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let snapshot = list_my_games(&state, &user_id).await?;

    Ok(Json(snapshot))
}


#[cfg(test)]
mod tests {
    use super::*;

    // 未登录和无效令牌必须在查询数据前被拒绝。
    #[tokio::test]
    async fn rejects_missing_and_invalid_login() {
        let state = AppState::new();
        let mut headers = HeaderMap::new();
        for token in [None, Some("Bearer invalid-test-token")] {
            if let Some(token) = token {
                headers.insert(axum::http::header::AUTHORIZATION, token.parse().unwrap());
            }
            let result = my_recharges(State(state.clone()), headers.clone()).await;
            assert!(matches!(result, Err((StatusCode::UNAUTHORIZED, _))));
        }
    }

    // 已登录但数据库不可用时，不得返回空记录冒充查询成功。
    #[tokio::test]
    async fn reports_unavailable_database_after_login() {
        let state = AppState::new();
        state
            .tokens
            .write()
            .await
            .insert("test-token".into(), "user-a".into());
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            "Bearer test-token".parse().unwrap(),
        );
        let result = my_recharges(State(state), headers).await;
        assert!(matches!(result, Err((StatusCode::SERVICE_UNAVAILABLE, _))));
    }

    // 通过真实HTTP请求验证路由注册与认证，测试服务只绑定随机本机端口。
    #[tokio::test]
    async fn http_route_enforces_player_login() {
        let state = AppState::new();
        state
            .tokens
            .write()
            .await
            .insert("route-test-token".into(), "user-a".into());
        let app = axum::Router::new()
            .nest("/api", crate::api::router())
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (shutdown, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = stopped.await;
                })
                .await
                .unwrap();
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("http://{address}/api/support/me/recharges?user_id=other-user");
        let unauthenticated = client.get(&url).send().await.unwrap();
        let invalid = client
            .get(&url)
            .bearer_auth("invalid-token")
            .send()
            .await
            .unwrap();
        let authenticated = client
            .get(&url)
            .bearer_auth("route-test-token")
            .send()
            .await
            .unwrap();
        let _ = shutdown.send(()); // 请求完成后先关闭临时服务，再判断结果。
        server.await.unwrap();
        assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(invalid.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(authenticated.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    // 显式指定数据库后，仅创建会话临时表，不读取或改写业务表。
    #[tokio::test]
    #[ignore = "需要显式设置SUPPORT_TEST_DATABASE_URL；只使用临时表"]
    async fn query_limits_records_and_isolates_users() {
        let url = std::env::var("SUPPORT_TEST_DATABASE_URL").expect("Test database URL required");
        // 单连接保证建表、插入和查询都使用同一会话的临时表。
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .expect("Test database connection failed");
        sqlx::query(
            "CREATE TEMP TABLE exchange_orders (
                order_id TEXT, user_id TEXT, direction TEXT, points_amount BIGINT,
                status TEXT, created_at TIMESTAMPTZ, updated_at TIMESTAMPTZ
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        // 混入其他人的记录和本人的下分，验证筛选先于数量限制。
        sqlx::query(
            "INSERT INTO pg_temp.exchange_orders VALUES
            ('r1','user-a','recharge',100,'pending','2026-01-01 00:00:00+00','2026-01-01 00:00:00+00'),
            ('r2','user-a','recharge',200,'completed','2026-01-02 00:00:00+00','2026-01-02 00:00:00+00'),
            ('r3','user-a','recharge',300,'failed','2026-01-03 00:00:00+00','2026-01-03 00:00:00+00'),
            ('r4','user-a','recharge',400,'processing','2026-01-04 00:00:00+00','2026-01-04 00:00:00+00'),
            ('other','user-b','recharge',999,'pending','2026-01-05 00:00:00+00','2026-01-05 00:00:00+00'),
            ('withdraw','user-a','withdraw',888,'pending','2026-01-06 00:00:00+00','2026-01-06 00:00:00+00')"
        ).execute(&pool).await.unwrap();
        let result = list_my_recharges(&pool, "user-a")
            .await
            .unwrap_or_else(|_| panic!("Query failed"));
        assert!(result.has_more);
        assert_eq!(
            result
                .records
                .iter()
                .map(|r| r.order_id.as_str())
                .collect::<Vec<_>>(),
            ["r4", "r3", "r2"]
        );
        // 模拟SQL注入形状的身份也必须按普通字符串匹配。
        let empty = list_my_recharges(&pool, "user-a' OR TRUE --")
            .await
            .unwrap_or_else(|_| panic!("Query failed"));
        assert!(empty.records.is_empty());
        assert!(!empty.has_more);
        let other = list_my_recharges(&pool, "user-b")
            .await
            .unwrap_or_else(|_| panic!("Query failed"));
        assert_eq!(other.records.len(), 1);
        assert_eq!(other.records[0].order_id, "other");
        assert!(!other.has_more);
        let value = serde_json::to_value(other).unwrap();
        assert_eq!(value["records"][0].as_object().unwrap().len(), 5);
        pool.close().await; // 关闭会话后临时表自动释放。
    }
}
