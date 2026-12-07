use axum::{
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::api::admin::require_admin;
use crate::{db, state::AppState};

const PYTHON_SUPPORT_URL: &str = "http://127.0.0.1:8010"; // 正式流程只访问固定本机客服服务。

// 允许后端内部的客服模块复用错误类型。
pub(crate) type ApiError = (StatusCode, Json<serde_json::Value>);

// 定义管理员提交的测试问题。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewRequest {
    pub message: String, // 用户问题，不接受身份、地址等额外字段。
}

// 定义Python客服必须返回的数据结构。
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiReply {
    pub answer: String,    // 客服回答正文。
    pub needs_human: bool, // 表示建议人工协助，尚未执行转接。
}

// 统一生成接口错误，避免向调用方暴露内部错误详情。
fn api_error(status: StatusCode, message: &str) -> ApiError {
    (
        status,
        Json(serde_json::json!({
            "detail": message,
        })),
    )
}

// 将网络错误转换为明确的HTTP状态。
fn request_error(error: reqwest::Error) -> ApiError {
    if error.is_timeout() {
        api_error(
            StatusCode::GATEWAY_TIMEOUT, // Rust等待Python服务超时。
            "智能客服响应超时，请稍后再试。",
        )
    } else {
        api_error(
            StatusCode::BAD_GATEWAY, // 连接或响应读取失败。
            "无法连接智能客服服务，或读取响应失败。",
        )
    }
}

// 提供受管理员权限保护的智能客服联调接口。
pub async fn preview(
    headers: HeaderMap,
    Json(payload): Json<PreviewRequest>,
) -> Result<Json<AiReply>, ApiError> {
    require_admin(&headers)?; // 管理员测试入口继续保留身份校验。

    let reply = ask(&payload.message).await?; // 调用后端内部共用函数。
    Ok(Json(reply)) // 将结果转换为HTTP JSON响应。
}

// 保留原来的单句调用，管理员联调接口仍然可以继续使用。
pub(crate) async fn ask(message: &str) -> Result<AiReply, ApiError> {
    ask_with_history(message, &[]).await // 未指定会话时不查询任何聊天记录。
}

// 正式客服传入由Rust从数据库读取的历史。
async fn ask_with_history(
    message: &str,
    history: &[db::SupportAiHistory],
) -> Result<AiReply, ApiError> {
    ask_with_history_at(message, history, PYTHON_SUPPORT_URL).await
}

// 地址仅由后端内部传入；测试可使用独立服务，浏览器和模型不能指定地址。
async fn ask_with_history_at(
    message: &str,
    history: &[db::SupportAiHistory],
    python_url: &str,
) -> Result<AiReply, ApiError> {
    let message = message.trim(); // 当前问题仍执行原有校验。

    let length = message.chars().count(); // 按字符数计算，兼容中文。

    // 在Rust入口拦截空问题和超长问题。
    if length == 0 || length > 2000 {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "问题不能为空且最多2000个字符。",
        ));
    }

    // 创建本次联调使用的HTTP客户端。
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3)) // 建立连接最多等待3秒。
        .timeout(Duration::from_secs(25)) // 覆盖Python的22秒模型等待时限。
        .redirect(reqwest::redirect::Policy::none()) // 不跟随服务返回的重定向。
        .no_proxy() // 本机服务通信不经过系统代理。
        .build()
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "无法创建智能客服连接。"))?;

    // 只向固定的本机服务发送问题，不转发管理员令牌。
    let response = client
        .post(format!("{python_url}/support/answer"))
        .json(&serde_json::json!({
            "message": message,                  // 本次问题单独传递。
            "history": history,                  // 历史已由数据库限定会话、类型和长度。
        }))
        .send()
        .await
        .map_err(request_error)?;

    // 失败时只记录受限的分类和请求编号，关联Python日志，不打印问题、历史或密钥。
    if !response.status().is_success() {
        let status = response.status();
        let request_id = response
            .headers()
            .get("x-support-request-id")
            .and_then(|value| value.to_str().ok())
            .filter(|value| value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .unwrap_or("unavailable")
            .to_string();
        let body = response.json::<serde_json::Value>().await.ok();
        let code = body
            .as_ref()
            .and_then(|value| value.pointer("/detail/code"))
            .and_then(|value| value.as_str())
            .filter(|value| {
                value.len() <= 64
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            })
            .unwrap_or("unclassified");
        tracing::warn!(python_status = status.as_u16(), python_code = code, python_request_id = %request_id,
            "Support Python request failed");
        return Err(match status {
            reqwest::StatusCode::GATEWAY_TIMEOUT => api_error(
                StatusCode::GATEWAY_TIMEOUT,
                "智能客服响应超时，请稍后再试。",
            ),
            reqwest::StatusCode::SERVICE_UNAVAILABLE => api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "智能客服暂不可用，请检查Python服务和模型配置。",
            ),
            _ => api_error(
                StatusCode::BAD_GATEWAY,
                "智能客服调用失败，请检查Python服务日志。",
            ),
        });
    }

    // 再次校验跨服务返回结构，不能只相信HTTP成功状态。
    let mut reply = response
        .json::<AiReply>()
        .await
        .map_err(|_| api_error(StatusCode::BAD_GATEWAY, "智能客服返回的数据结构不正确。"))?;

    reply.answer = reply.answer.trim().to_string(); // 清理回答两端空白。
    let answer_length = reply.answer.chars().count(); // 按字符检查正文长度。

    // 防止空回答或超长回答进入后续聊天流程。
    if answer_length == 0 || answer_length > 1000 {
        return Err(api_error(
            StatusCode::BAD_GATEWAY,
            "智能客服返回的回答长度不正确。",
        ));
    }

    Ok(reply) // 返回校验后的回答和人工协助标记。
}

// 限定Python可以返回的动作，未知动作直接校验失败。
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum SupportAction {
    Answer,           // 继续原有知识问答。
    QueryMyRecharges, // 查询本人最近3笔充值申请。
    QueryMyBalance,   // 查询本人账户可用积分。
    QueryMyGames,     // 查询本人最近已结束牌局。
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupportDecision {
    action: SupportAction, // 不接受用户编号、SQL或接口地址。
}

// 模型只选择动作，不接收登录令牌或数据库连接信息。
async fn select_support_action(
    message: &str,
    history: &[db::SupportAiHistory],
    python_url: &str,
) -> Result<SupportAction, ApiError> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(8)) // 分流最多等待8秒，限制额外延迟。
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "无法创建客服分流连接。"))?;
    let response = client
        .post(format!("{python_url}/support/route"))
        .json(&serde_json::json!({"message": message, "history": history}))
        .send()
        .await
        .map_err(request_error)?;

    // 错误正文不回显，日志只记录状态与服务生成的受限编号。
    if !response.status().is_success() {
        let request_id = response
            .headers()
            .get("x-support-request-id")
            .and_then(|value| value.to_str().ok())
            .filter(|value| value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .unwrap_or("unavailable");
        tracing::warn!(
            python_status = response.status().as_u16(),
            python_request_id = request_id,
            "Support routing request failed"
        );
        return Err(api_error(StatusCode::BAD_GATEWAY, "客服分流暂时不可用。"));
    }
    let decision = response
        .json::<SupportDecision>()
        .await
        .map_err(|_| api_error(StatusCode::BAD_GATEWAY, "客服分流返回结构不正确。"))?;
    Ok(decision.action)
}

// 查询结果由固定模板展示，金额与状态不交给模型改写。
fn format_recharge_reply(
    snapshot: crate::api::support_tools::RechargeSnapshot,
    includes_unsupported_query: bool,
) -> AiReply {
    let timezone = chrono::FixedOffset::east_opt(8 * 3600).expect("Valid UTC+8 offset");
    let queried_at = snapshot
        .queried_at
        .with_timezone(&timezone)
        .format("%Y-%m-%d %H:%M:%S");
    let mut answer = format!("查询时间：{queried_at}（北京时间）。\n");
    if snapshot.records.is_empty() {
        answer.push_str("本次查询未找到当前账号的充值申请。");
    } else {
        answer.push_str("当前账号最近的充值申请（最多3笔）：\n");
        for (index, record) in snapshot.records.iter().enumerate() {
            let status = match record.status.as_str() {
                "pending" => "待审核",
                "processing" => "处理中",
                "completed" => "审核通过",
                "failed" => "审核失败",
                "cancelled" => "已取消",
                _ => "未知状态，请联系人工核实",
            };
            let created_at = record
                .created_at
                .with_timezone(&timezone)
                .format("%Y-%m-%d %H:%M");
            let mut order_id: String = record.order_id.chars().take(64).collect();
            if record.order_id.chars().count() > 64 {
                order_id.push('…');
            }
            answer.push_str(&format!(
                "{}. {}积分｜{}｜{}\n申请编号：{}\n",
                index + 1,
                record.points_amount,
                status,
                created_at,
                order_id
            ));
        }
        if snapshot.has_more {
            answer.push_str("还有更早的申请，请到资产页继续查看。\n");
        }
        answer.push_str(
            "以上为平台充值申请及审核状态；积分不是人民币金额，也不作为外部支付到账证明。",
        );
    }
    if includes_unsupported_query {
        answer.push_str(
            "\n本条只查询充值申请，没有查询余额、下分或游戏记录。\
                 如需账户可用积分，请另发“我的剩余积分”。",
        );
    }
    AiReply {
        answer,
        needs_human: false,
    }
}

// 直接展示数据库查询结果，不让模型修改积分数值。
fn format_balance_reply(snapshot: crate::api::support_tools::BalanceSnapshot) -> AiReply {
    let timezone = chrono::FixedOffset::east_opt(8 * 3600).expect("Valid UTC+8 offset");

    let queried_at = snapshot
        .queried_at
        .with_timezone(&timezone)
        .format("%Y-%m-%d %H:%M:%S");

    AiReply {
        answer: format!(
            "查询时间：{}（北京时间）。\n\
             当前账号的可用积分为：{}积分。\n\
             本条仅查询账户可用积分，不包含桌面筹码，也不代表人民币余额。\n\
             如需查看充值申请，请另发“充值记录”；本次没有查询充值、下分或游戏记录。",
            queried_at, snapshot.available_points,
        ),
        needs_human: false, // 查询成功后保持AI接待。
    }
}

// 固定格式展示本人牌局，避免模型改写筹码和输赢。
fn format_game_reply(
    snapshot: crate::api::support_tools::GameSnapshot,
) -> Result<AiReply, ApiError> {
    let timezone = chrono::FixedOffset::east_opt(8 * 3600).expect("Valid UTC+8 offset");

    let queried_at = snapshot
        .queried_at
        .with_timezone(&timezone)
        .format("%Y-%m-%d %H:%M:%S");

    let mut answer = format!("查询时间：{}（北京时间）。\n", queried_at,);

    if snapshot.records.is_empty() {
        answer.push_str("当前服务内存中未找到你已结束的牌局，不能据此认定你从未游戏。\n");
    } else {
        answer.push_str("当前可查的最近牌局（最多3手）：\n");

        for (index, record) in snapshot.records.iter().enumerate() {
            // 转换为北京时间；时间异常时返回错误，不展示猜测时间。
            let ended_at = chrono::DateTime::parse_from_rfc3339(&record.ended_at)
                .map_err(|_| {
                    api_error(StatusCode::BAD_GATEWAY, "牌局时间格式异常，暂时无法展示。")
                })?
                .with_timezone(&timezone);

            // 展示长度受控，完整编号仍可从牌局页面查看。
            let hand_id: String = record.hand_id.chars().take(64).collect();
            let table_id: String = record.table_id.chars().take(64).collect();

            answer.push_str(&format!(
                "{}. {}｜盲注{}/{}｜本手筹码变化{:+}积分\n\
                 筹码：{} → {}\n牌局：{}\n牌桌：{}\n",
                index + 1,
                ended_at.format("%Y-%m-%d %H:%M"),
                record.small_blind,
                record.big_blind,
                record.net_points,
                record.starting_stack,
                record.ending_stack,
                hand_id,
                table_id,
            ));
        }

        if snapshot.has_more {
            answer.push_str("当前内存中还有更早记录，可到牌局记录页查看。\n");
        }
    }

    answer.push_str("本手变化按结束筹码减开始筹码计算，不是账户余额，也不是全部历史收益。\n");
    answer.push_str(snapshot.scope_note);
    answer.push_str("\n本条只查询牌局摘要；余额请另发“我的剩余积分”，充值申请请另发“充值记录”。");

    Ok(AiReply {
        answer,
        needs_human: false, // 查询结果不会自动触发人工。
    })
}

// 每条消息最多分流一次、查询一次，不建立无限工具循环。
async fn ask_with_tools(
    state: &AppState, // 读取当前服务内存中的牌局摘要。
    pool: &sqlx::PgPool,
    user_id: &str,
    message: &str,
    history: &[db::SupportAiHistory],
    python_url: &str,
) -> Result<AiReply, ApiError> {
    let length = message.trim().chars().count();
    if length == 0 || length > 2000 {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "问题不能为空且最多2000个字符。",
        ));
    }
    // 分流与后续查询或回答共用28秒预算；查询本身另有3秒时限。
    tokio::time::timeout(Duration::from_secs(28), async {
        match select_support_action(message, history, python_url).await? {
            SupportAction::Answer => {
                tracing::info!("Support action: knowledge answer");
                ask_with_history_at(message, history, python_url).await
            }
            SupportAction::QueryMyRecharges => {
                tracing::info!("Support action: query own recharges");
                let snapshot = crate::api::support_tools::list_my_recharges(pool, user_id).await?;
                let includes_unsupported_query = ["余额", "下分", "游戏", "牌局", "输赢", "战绩"]
                    .iter()
                    .any(|term| message.contains(term));
                Ok(format_recharge_reply(snapshot, includes_unsupported_query))
            }
            SupportAction::QueryMyBalance => {
                tracing::info!("Support action: query own balance");

                // user_id沿用已经核对过的会话身份，不使用模型参数。
                let snapshot = crate::api::support_tools::get_my_balance(pool, user_id).await?;

                Ok(format_balance_reply(snapshot))
            }
            SupportAction::QueryMyGames => {
                tracing::info!("Support action: query own games");
                // 身份沿用已经校验过的会话所属玩家，不接收模型指定的用户编号。
                let snapshot = crate::api::support_tools::list_my_games(state, user_id).await?;
                format_game_reply(snapshot)
            }
        }
    })
    .await
    .map_err(|_| api_error(StatusCode::GATEWAY_TIMEOUT, "客服处理超时，请稍后再试。"))?
}

// 只有用户明确发送人工请求时才允许切换会话状态。
fn is_explicit_human_request(message: &str) -> bool {
    let normalized = message.trim().trim_matches(|character: char| {
        character.is_ascii_punctuation() || "，。！？、；：…".contains(character)
    });

    matches!(
        normalized,
        "人工"
            | "转人工"
            | "人工客服"
            | "联系人工"
            | "联系人工客服"
            | "找人工"
            | "找人工客服"
            | "我要人工"
            | "我要转人工"
    )
}

// 根据已保存的用户消息生成回复，供HTTP和WebSocket入口共同调用。
pub(crate) async fn reply_to_saved_message(
    state: &AppState,
    conversation_id: &str,
    message: &serde_json::Value,
) -> Result<Option<serde_json::Value>, sqlx::Error> {
    reply_to_saved_message_at(state, conversation_id, message, PYTHON_SUPPORT_URL).await
}

// 共用真实保存与推送流程；测试仅替换内部Python服务地址，不更改业务入口。
async fn reply_to_saved_message_at(
    state: &AppState,
    conversation_id: &str,
    message: &serde_json::Value,
    python_url: &str,
) -> Result<Option<serde_json::Value>, sqlx::Error> {
    // 只响应玩家消息，避免AI回复或管理员消息再次触发模型。
    if message["sender_type"].as_str() != Some("user") {
        return Ok(None);
    }

    let Some(pool) = state.db.as_ref() else {
        return Ok(None);
    };

    // 消息编号和正文都取自数据库保存结果，不使用浏览器指定的AI身份。
    let message_id = message["message_id"]
        .as_str()
        .ok_or_else(|| sqlx::Error::Protocol("Missing support message ID".into()))?;

    let content = message["content"]
        .as_str()
        .ok_or_else(|| sqlx::Error::Protocol("Missing support message content".into()))?;

    // 身份、内容与源消息均从数据库交叉核对，拒绝将其他消息或用户混入查询。
    let user_id: String = sqlx::query_scalar(
        r#"
        SELECT c.user_id FROM support_conversations AS c
        JOIN support_messages AS m ON m.conversation_id = c.conversation_id
        WHERE c.conversation_id = $1 AND m.message_id = $2
          AND m.sender_type = 'user' AND m.sender_id = c.user_id AND m.content = $3
        "#,
    )
    .bind(conversation_id)
    .bind(message_id)
    .bind(content)
    .fetch_one(pool)
    .await?;
    if message["conversation_id"].as_str() != Some(conversation_id)
        || message["sender_id"].as_str() != Some(user_id.as_str())
    {
        return Err(sqlx::Error::Protocol(
            "Support message ownership mismatch".into(),
        ));
    }

    // 在领取AI任务之前读取历史；数据库读取失败时，不消耗本条消息的领取资格。
    let history = db::load_support_ai_history(pool, conversation_id, message_id).await?;

    // 重复请求、待人工会话和关闭会话不会再次触发模型。
    if !db::claim_support_ai(pool, conversation_id, message_id).await? {
        return Ok(None);
    }

    // 仅记录历史条数，便于联调；不在日志中打印聊天正文。
    tracing::info!(history_count = history.len(), "Support AI context prepared");

    // 明确人工指令不调用模型；模型建议与服务故障都不能自行切换人工状态。
    let (mut answer, needs_human) = if is_explicit_human_request(content) {
        (
            "已收到你的人工服务请求，本会话已标记为待人工处理。".to_string(),
            true,
        )
    } else {
        match ask_with_tools(state, pool, &user_id, content, &history, python_url).await {
            // 即使模型返回needs_human=true，也只展示它的说明，不改变会话状态。
            Ok(reply) => (reply.answer, false),
            Err((status, _)) => {
                tracing::warn!(
                    conversation_id = %conversation_id,
                    failure_status = status.as_u16(),
                    "Support AI unavailable; conversation remains open"
                );

                (
                    "智能客服暂时无法回答。你可以补充问题细节；如需人工协助，请回复“人工”。"
                        .to_string(),
                    false,
                )
            }
        }
    };

    // 这段提示只有和pending状态一起成功保存后，才会显示给用户。
    if needs_human {
        answer.push_str("\n\n本会话已标记为待人工处理，尚不代表人工已经接入。");
    }

    // 发布前再次核对会话状态，防止人工接管后AI继续插话。
    let reply =
        db::finish_support_ai(pool, conversation_id, message_id, &answer, needs_human).await?;

    // 只推送数据库实际保存成功的AI消息。
    if let Some(saved) = reply.as_ref() {
        crate::ws::support::broadcast_message(state, conversation_id, saved.clone()).await;
    }

    Ok(reply)
}

#[cfg(test)]
#[path = "support_ai_tests.rs"]
mod tests;
