use axum::{
    body::Body,
    http::{Request, StatusCode},
    middleware::Next,
    response::Response,
};
use std::{
    collections::{HashMap, VecDeque},
    net::SocketAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::state::AppState;

#[derive(Clone, Copy)]
struct Rule {
    requests: usize,
    window: Duration,
}

pub struct RateLimiter {
    buckets: Mutex<HashMap<String, VecDeque<Instant>>>,
    rule: Rule,
    support_rule: Rule,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::from_env()
    }
}

impl RateLimiter {
    pub fn from_env() -> Self {
        let requests = std::env::var("RATE_LIMIT_REQUESTS")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|value: &usize| *value > 0)
            .unwrap_or(60);
        let window_seconds = std::env::var("RATE_LIMIT_WINDOW_SECONDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|value: &u64| *value > 0)
            .unwrap_or(60);
        let support_requests = std::env::var("SUPPORT_RATE_LIMIT_REQUESTS")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|value: &usize| *value > 0)
            .unwrap_or(600);
        let support_window_seconds = std::env::var("SUPPORT_RATE_LIMIT_WINDOW_SECONDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|value: &u64| *value > 0)
            .unwrap_or(60);
        Self {
            buckets: Mutex::new(HashMap::new()),
            rule: Rule {
                requests,
                window: Duration::from_secs(window_seconds),
            },
            support_rule: Rule {
                requests: support_requests,
                window: Duration::from_secs(support_window_seconds),
            },
        }
    }

    fn allow(&self, key: String, rule: Rule) -> Option<u64> {
        let now = Instant::now();
        let mut buckets = self.buckets.lock().expect("rate limiter mutex poisoned");
        let bucket = buckets.entry(key).or_default();
        while bucket
            .front()
            .is_some_and(|timestamp| now.duration_since(*timestamp) >= rule.window)
        {
            bucket.pop_front();
        }
        if bucket.len() >= rule.requests {
            return bucket.front().map(|timestamp| {
                rule.window
                    .saturating_sub(now.duration_since(*timestamp))
                    .as_secs()
                    .max(1)
            });
        }
        bucket.push_back(now);
        None
    }
}

pub async fn middleware(
    state: axum::extract::State<AppState>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if request.method() == axum::http::Method::OPTIONS || !is_limited_path(path) {
        return next.run(request).await;
    }

    let client = request
        .extensions()
        .get::<SocketAddr>()
        .map(ToString::to_string)
        .unwrap_or_else(|| "unknown-client".to_string());
    let is_support = path.starts_with("/api/admin/support/");
    let key = format!("{client}:{}", rate_limit_group(path));
    let rule = if is_support {
        state.rate_limiter.support_rule
    } else {
        state.rate_limiter.rule
    };
    if let Some(retry_after) = state.rate_limiter.allow(key, rule) {
        let body = axum::Json(serde_json::json!({
            "detail": "请求过于频繁，请稍后再试",
            "retry_after_seconds": retry_after,
        }));
        let mut response = (StatusCode::TOO_MANY_REQUESTS, body).into_response();
        response.headers_mut().insert(
            axum::http::header::RETRY_AFTER,
            retry_after
                .to_string()
                .parse()
                .expect("retry-after is a valid header value"),
        );
        return response;
    }
    next.run(request).await
}

fn is_limited_path(path: &str) -> bool {
    path == "/api/auth/register"
        || path == "/api/auth/email-code"
        || path == "/api/auth/password-reset-code"
        || path == "/api/auth/password-reset"
        || path == "/api/auth/login"
        || path == "/api/exchange/recharge"
        || path == "/api/exchange/withdraw"
        || path == "/api/matchmaking/quick-join"
        || path == "/api/matchmaking/bot"
        || path.starts_with("/api/admin/")
}

fn rate_limit_group(path: &str) -> &'static str {
    if path == "/api/auth/register" {
        "register"
    } else if path == "/api/auth/email-code" {
        "email-code"
    } else if path == "/api/auth/password-reset-code" {
        "reset-code"
    } else if path == "/api/auth/password-reset" {
        "password-reset"
    } else if path == "/api/auth/login" {
        "login"
    } else if path.starts_with("/api/admin/") {
        "admin"
    } else if path.starts_with("/api/exchange/") {
        "exchange"
    } else {
        "matchmaking"
    }
}

use axum::response::IntoResponse;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_rejects_after_rule_is_exhausted() {
        let limiter = RateLimiter {
            buckets: Mutex::new(HashMap::new()),
            rule: Rule {
                requests: 1,
                window: Duration::from_secs(60),
            },
            support_rule: Rule {
                requests: 1,
                window: Duration::from_secs(60),
            },
        };
        assert_eq!(limiter.allow("test".to_string(), limiter.rule), None);
        assert!(limiter.allow("test".to_string(), limiter.rule).is_some());
    }

    #[test]
    fn support_rule_is_independent_from_general_rule() {
        let limiter = RateLimiter {
            buckets: Mutex::new(HashMap::new()),
            rule: Rule {
                requests: 1,
                window: Duration::from_secs(60),
            },
            support_rule: Rule {
                requests: 2,
                window: Duration::from_secs(60),
            },
        };
        assert_eq!(
            limiter.allow("client:admin".to_string(), limiter.rule),
            None
        );
        assert_eq!(
            limiter.allow("client:support".to_string(), limiter.support_rule),
            None
        );
        assert_eq!(
            limiter.allow("client:support".to_string(), limiter.support_rule),
            None
        );
        assert!(limiter
            .allow("client:support".to_string(), limiter.support_rule)
            .is_some());
    }
}
