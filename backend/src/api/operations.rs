use axum::{extract::{Query, State}, http::HeaderMap, Json};
use chrono::{Datelike, Duration, FixedOffset, NaiveDate, Utc};
use serde::Deserialize;
use sqlx::Row;
use uuid::Uuid;

use crate::{api::{admin::require_admin, auth}, state::AppState};

#[derive(Debug, Default, Deserialize)]
pub struct Page { pub limit: Option<i64>, pub offset: Option<i64> }

#[derive(Deserialize)]
pub struct CheckinMonth { pub month: String }

fn checkin_today_at(now: chrono::DateTime<Utc>) -> NaiveDate {
    now.with_timezone(&FixedOffset::east_opt(8 * 60 * 60).expect("valid Beijing offset"))
        .date_naive()
}

pub async fn checkins(State(state): State<AppState>, headers: HeaderMap, Query(query): Query<CheckinMonth>) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let Some(pool) = state.db.as_ref() else { return Err(error("签到记录需要启用 PostgreSQL")); };
    let (year, month) = query.month.split_once('-').ok_or_else(|| error("月份格式应为 YYYY-MM"))?;
    if year.len() != 4 || month.len() != 2 || !year.bytes().all(|c| c.is_ascii_digit()) || !month.bytes().all(|c| c.is_ascii_digit()) {
        return Err(error("月份格式应为 YYYY-MM"));
    }
    let year = year.parse::<i32>().map_err(|_| error("月份无效"))?;
    let month = month.parse::<u32>().map_err(|_| error("月份无效"))?;
    let start = NaiveDate::from_ymd_opt(year, month, 1).ok_or_else(|| error("月份无效"))?;
    if !(2020..=2100).contains(&year) { return Err(error("月份超出范围")); }
    let end = if month == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1) } else { NaiveDate::from_ymd_opt(year, month + 1, 1) }.ok_or_else(|| error("月份无效"))?;
    let rows = sqlx::query("SELECT checkin_date, reward_amount FROM daily_checkins WHERE user_id=$1 AND checkin_date >= $2 AND checkin_date < $3 ORDER BY checkin_date")
        .bind(&user_id).bind(start).bind(end).fetch_all(pool).await.map_err(|_| error("读取签到记录失败"))?;
    Ok(Json(serde_json::json!({"month": format!("{:04}-{:02}", start.year(), start.month()), "checkins": rows.iter().map(|row| serde_json::json!({"date": row.get::<NaiveDate,_>("checkin_date"), "reward": row.get::<i64,_>("reward_amount")})).collect::<Vec<_>>()})))
}

pub async fn summary(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let Some(pool) = state.db.as_ref() else { return Err(error("运营功能需要启用 PostgreSQL")); };
    let row = sqlx::query("SELECT invite_code, last_checkin_date FROM users WHERE user_id=$1").bind(&user_id).fetch_one(pool).await.map_err(|_| error("读取运营信息失败"))?;
    let code = crate::db::ensure_invite_code(pool, &user_id).await.map_err(|_| error("生成邀请码失败"))?;
    let today = checkin_today_at(Utc::now());
    let checked = row.try_get::<Option<chrono::NaiveDate>, _>("last_checkin_date").ok().flatten() == Some(today);
    let rewards: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount),0)::BIGINT FROM operation_rewards WHERE user_id=$1 AND status='completed'").bind(&user_id).fetch_one(pool).await.unwrap_or(0);
    Ok(Json(serde_json::json!({"invite_code": code, "invite_link": format!("/register?invite={}", code), "checked_in_today": checked, "total_rewards": rewards})))
}

pub async fn checkin(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let Some(pool) = state.db.as_ref() else { return Err(error("签到需要启用 PostgreSQL")); };
    let today = checkin_today_at(Utc::now());
    let base: i64 = setting(pool, "ops_checkin_reward", 10).await;
    let streak_bonus: i64 = setting(pool, "ops_streak_bonus", 50).await;
    let mut tx = pool.begin().await.map_err(|_| error("签到失败"))?;
    let last: Option<chrono::NaiveDate> = sqlx::query_scalar("SELECT last_checkin_date FROM users WHERE user_id=$1 FOR UPDATE").bind(&user_id).fetch_one(&mut *tx).await.map_err(|_| error("签到失败"))?;
    if last == Some(today) { return Err(error("今天已经签到过了")); }
    let streak = if last == Some(today - Duration::days(1)) { sqlx::query_scalar::<_, i32>("SELECT COALESCE(MAX(consecutive_days),0) FROM daily_checkins WHERE user_id=$1").bind(&user_id).fetch_one(&mut *tx).await.unwrap_or(0) + 1 } else { 1 };
    let bonus: i64 = if streak % 7 == 0 { streak_bonus } else { 0 };
    let amount = base + bonus;
    let id = Uuid::new_v4().to_string();
    sqlx::query("UPDATE users SET chips=chips+$2,last_checkin_date=$3,updated_at=now() WHERE user_id=$1").bind(&user_id).bind(amount).bind(today).execute(&mut *tx).await.map_err(|_| error("签到失败"))?;
    sqlx::query("INSERT INTO daily_checkins(id,user_id,checkin_date,consecutive_days,reward_amount) VALUES($1,$2,$3,$4,$5)").bind(&id).bind(&user_id).bind(today).bind(streak).bind(amount).execute(&mut *tx).await.map_err(|_| error("签到失败"))?;
    sqlx::query("INSERT INTO operation_rewards(reward_id,user_id,reward_type,amount,note) VALUES($1,$2,'daily_checkin',$3,$4)").bind(Uuid::new_v4().to_string()).bind(&user_id).bind(amount).bind(format!("连续签到 {} 天", streak)).execute(&mut *tx).await.map_err(|_| error("签到失败"))?;
    sqlx::query("INSERT INTO ledger_entries(ledger_id,user_id,kind,amount,balance_after,note) SELECT $1,user_id,'daily_checkin',$2,chips,$3 FROM users WHERE user_id=$4").bind(Uuid::new_v4().to_string()).bind(amount).bind(format!("签到奖励，连续 {} 天", streak)).bind(&user_id).execute(&mut *tx).await.map_err(|_| error("签到流水失败"))?;
    tx.commit().await.map_err(|_| error("签到失败"))?;
    Ok(Json(serde_json::json!({"reward": amount, "streak": streak})))
}

pub async fn rewards(State(state): State<AppState>, headers: HeaderMap, Query(page): Query<Page>) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> { list_rewards(&state, &auth::current_user_id(&state, &headers).await?, page).await }
pub async fn invites(State(state): State<AppState>, headers: HeaderMap, Query(page): Query<Page>) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let Some(pool) = state.db.as_ref() else { return Err(error("需要数据库")); };
    let rows = sqlx::query("SELECT u.username,u.nickname,u.created_at,COALESCE(SUM(r.amount) FILTER (WHERE r.status='completed'),0)::BIGINT AS rebate,COALESCE(SUM(r.amount) FILTER (WHERE r.status='pending'),0)::BIGINT AS pending_rebate FROM users u LEFT JOIN operation_rewards r ON r.source_user_id=u.user_id AND r.user_id=$1 AND r.reward_type='invite_rebate' WHERE u.inviter_user_id=$1 GROUP BY u.user_id,u.username,u.nickname,u.created_at ORDER BY u.created_at DESC LIMIT $2 OFFSET $3")
        .bind(&user_id).bind(page.limit.unwrap_or(50).clamp(1, 100)).bind(page.offset.unwrap_or(0).max(0)).fetch_all(pool).await.map_err(|_| error("读取邀请记录失败"))?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE inviter_user_id=$1").bind(&user_id).fetch_one(pool).await.map_err(|_| error("读取邀请统计失败"))?;
    let total_rebate: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount),0)::BIGINT FROM operation_rewards WHERE user_id=$1 AND reward_type='invite_rebate' AND status='completed'").bind(&user_id).fetch_one(pool).await.map_err(|_| error("读取返利统计失败"))?;
    let pending_rebate: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount),0)::BIGINT FROM operation_rewards WHERE user_id=$1 AND reward_type='invite_rebate' AND status='pending'").bind(&user_id).fetch_one(pool).await.map_err(|_| error("读取待返利失败"))?;
    let rate_bps = setting(pool, "ops_invite_rate_bps", 200).await;
    Ok(Json(serde_json::json!({"count": count, "total_rebate": total_rebate, "pending_rebate": pending_rebate, "rate_bps": rate_bps, "invites": rows.iter().map(|r| serde_json::json!({"username": r.get::<String,_>("username"), "nickname": r.get::<String,_>("nickname"), "created_at": r.get::<chrono::DateTime<Utc>,_>("created_at"), "rebate": r.get::<i64,_>("rebate"), "pending_rebate": r.get::<i64,_>("pending_rebate")})).collect::<Vec<_>>()})))
}

pub async fn claim_invite_rebate(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let user_id = auth::current_user_id(&state, &headers).await?;
    let Some(pool) = state.db.as_ref() else { return Err(error("需要数据库")); };
    let mut tx = pool.begin().await.map_err(|_| error("返利入账失败"))?;
    let amount: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount),0)::BIGINT FROM operation_rewards WHERE user_id=$1 AND reward_type='invite_rebate' AND status='pending'")
        .bind(&user_id).fetch_one(&mut *tx).await.map_err(|_| error("读取待返利失败"))?;
    if amount <= 0 { return Err(error("暂无待入账返利")); }
    sqlx::query("UPDATE operation_rewards SET status='completed' WHERE user_id=$1 AND reward_type='invite_rebate' AND status='pending'")
        .bind(&user_id).execute(&mut *tx).await.map_err(|_| error("返利入账失败"))?;
    sqlx::query("UPDATE users SET chips=chips+$2,updated_at=now() WHERE user_id=$1")
        .bind(&user_id).bind(amount).execute(&mut *tx).await.map_err(|_| error("返利入账失败"))?;
    sqlx::query("INSERT INTO ledger_entries(ledger_id,user_id,kind,amount,balance_after,note) SELECT $1,user_id,'invite_rebate',$2,chips,$3 FROM users WHERE user_id=$4")
        .bind(Uuid::new_v4().to_string()).bind(amount).bind("邀请返利入账").bind(&user_id).execute(&mut *tx).await.map_err(|_| error("返利流水写入失败"))?;
    tx.commit().await.map_err(|_| error("返利入账失败"))?;
    Ok(Json(serde_json::json!({"amount": amount})))
}

pub async fn admin_rewards(State(state): State<AppState>, headers: HeaderMap, Query(page): Query<Page>) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> { require_admin(&headers)?; list_rewards(&state, "", page).await }

pub async fn process_recharge_rebate(pool: &sqlx::PgPool, order_id: &str, invitee_id: &str, recharge_amount: i64) -> Result<(), sqlx::Error> {
    let Some(inviter_id) = sqlx::query_scalar::<_, String>(
        "SELECT inviter_user_id FROM users WHERE user_id=$1 AND inviter_user_id IS NOT NULL",
    )
    .bind(invitee_id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(());
    };
    let previous_recharges: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM exchange_orders WHERE user_id=$1 AND direction='recharge' AND status='completed' AND order_id<>$2")
        .bind(invitee_id).bind(order_id).fetch_one(pool).await?;
    if previous_recharges > 0 { return Ok(()); }
    let min_amount = setting(pool, "ops_min_recharge", 100).await;
    if recharge_amount < min_amount { return Ok(()); }
    let rate_bps = setting(pool, "ops_invite_rate_bps", 200).await;
    let single_cap = setting(pool, "ops_single_rebate_cap", 100).await;
    let user_cap = setting(pool, "ops_user_rebate_cap", 500).await;
    let paid: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount),0)::BIGINT FROM operation_rewards WHERE user_id=$1 AND reward_type='invite_rebate'")
        .bind(&inviter_id).fetch_one(pool).await?;
    let amount = (recharge_amount.saturating_mul(rate_bps) / 10_000).min(single_cap).min((user_cap - paid).max(0));
    if amount <= 0 { return Ok(()); }
    let mut tx = pool.begin().await?;
    let inserted = sqlx::query("INSERT INTO operation_rewards(reward_id,user_id,reward_type,amount,source_user_id,source_order_id,status,note) VALUES($1,$2,'invite_rebate',$3,$4,$5,'pending',$6) ON CONFLICT(reward_type,source_order_id) DO NOTHING")
        .bind(Uuid::new_v4().to_string()).bind(&inviter_id).bind(amount).bind(invitee_id).bind(order_id).bind(format!("邀请用户首次充值返利 {} 积分", recharge_amount)).execute(&mut *tx).await?.rows_affected() > 0;
    let _ = inserted;
    tx.commit().await
}
pub async fn admin_invites(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> { require_admin(&headers)?; let Some(pool)=state.db.as_ref() else{return Err(error("需要数据库"))}; let rows=sqlx::query("SELECT inviter_user_id,COUNT(*) AS count FROM users WHERE inviter_user_id IS NOT NULL GROUP BY inviter_user_id ORDER BY count DESC LIMIT 100").fetch_all(pool).await.map_err(|_|error("读取邀请统计失败"))?; Ok(Json(serde_json::json!({"invites":rows.iter().map(|r|serde_json::json!({"inviter_user_id":r.get::<String,_>("inviter_user_id"),"count":r.get::<i64,_>("count")})).collect::<Vec<_>>()}))) }

pub async fn admin_settings(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> { require_admin(&headers)?; let Some(pool)=state.db.as_ref() else{return Err(error("需要数据库"))}; Ok(Json(serde_json::json!({"checkin_reward":setting(pool,"ops_checkin_reward",10).await,"streak_bonus":setting(pool,"ops_streak_bonus",50).await,"invite_rate_bps":setting(pool,"ops_invite_rate_bps",200).await,"min_recharge":setting(pool,"ops_min_recharge",100).await,"single_rebate_cap":setting(pool,"ops_single_rebate_cap",100).await,"user_rebate_cap":setting(pool,"ops_user_rebate_cap",500).await}))) }

#[derive(Deserialize)] pub struct Settings { pub checkin_reward:i64,pub streak_bonus:i64,pub invite_rate_bps:i64,pub min_recharge:i64,pub single_rebate_cap:i64,pub user_rebate_cap:i64 }
pub async fn update_admin_settings(State(state): State<AppState>, headers: HeaderMap, Json(v): Json<Settings>) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> { require_admin(&headers)?; if v.checkin_reward<0||v.streak_bonus<0||!(0..=10000).contains(&v.invite_rate_bps)||v.min_recharge<0||v.single_rebate_cap<0||v.user_rebate_cap<0{return Err(error("运营配置不合法"))}; let Some(pool)=state.db.as_ref() else{return Err(error("需要数据库"))}; for (k,n) in [("ops_checkin_reward",v.checkin_reward),("ops_streak_bonus",v.streak_bonus),("ops_invite_rate_bps",v.invite_rate_bps),("ops_min_recharge",v.min_recharge),("ops_single_rebate_cap",v.single_rebate_cap),("ops_user_rebate_cap",v.user_rebate_cap)] {sqlx::query("INSERT INTO app_settings(setting_key,setting_value,updated_at) VALUES($1,$2,now()) ON CONFLICT(setting_key) DO UPDATE SET setting_value=EXCLUDED.setting_value,updated_at=now()").bind(k).bind(n.to_string()).execute(pool).await.map_err(|_|error("保存运营配置失败"))?;} Ok(Json(serde_json::json!({"saved":true}))) }

async fn list_rewards(state: &AppState, user_id: &str, page: Page) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let Some(pool) = state.db.as_ref() else { return Err(error("需要数据库")); };
    let limit = page.limit.unwrap_or(50).clamp(1, 100);
    let offset = page.offset.unwrap_or(0).max(0);
    let rows = if user_id.is_empty() {
        sqlx::query("SELECT reward_id,user_id,reward_type,amount,status,note,created_at FROM operation_rewards ORDER BY created_at DESC LIMIT $1 OFFSET $2")
            .bind(limit).bind(offset).fetch_all(pool).await
    } else {
        sqlx::query("SELECT reward_id,user_id,reward_type,amount,status,note,created_at FROM operation_rewards WHERE user_id=$1 ORDER BY created_at DESC LIMIT $2 OFFSET $3")
            .bind(user_id).bind(limit).bind(offset).fetch_all(pool).await
    }.map_err(|_| error("读取奖励记录失败"))?;
    Ok(Json(serde_json::json!({"rewards": rows.iter().map(|r| serde_json::json!({
        "reward_id": r.get::<String, _>("reward_id"),
        "user_id": r.try_get::<String, _>("user_id").ok(),
        "reward_type": r.get::<String, _>("reward_type"),
        "amount": r.get::<i64, _>("amount"),
        "status": r.get::<String, _>("status"),
        "note": r.try_get::<String, _>("note").ok(),
        "created_at": r.get::<chrono::DateTime<Utc>, _>("created_at")
    })).collect::<Vec<_>>()})))
}
pub async fn setting(pool:&sqlx::PgPool,key:&str,default:i64)->i64{sqlx::query_scalar::<_,String>("SELECT setting_value FROM app_settings WHERE setting_key=$1").bind(key).fetch_optional(pool).await.ok().flatten().and_then(|v|v.parse().ok()).unwrap_or(default)}
fn make_code(id:&str)->String{format!("FY{}",id.chars().filter(|c|c.is_ascii_alphanumeric()).take(8).collect::<String>().to_uppercase())}
fn error(message:&str)->(axum::http::StatusCode,Json<serde_json::Value>){(axum::http::StatusCode::BAD_REQUEST,Json(serde_json::json!({"detail":message})))}
