use axum::{body::Body, extract::State, http::Request, middleware::Next, response::Response};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::state::AppState;

#[derive(Default)]
pub struct Metrics {
    pub http_requests_total: AtomicU64,
    pub http_errors_total: AtomicU64,
    pub http_request_duration_ms_total: AtomicU64,
}

impl Metrics {
    pub fn observe_http(&self, status: u16, started: Instant) {
        self.http_requests_total.fetch_add(1, Ordering::Relaxed);
        if status >= 400 {
            self.http_errors_total.fetch_add(1, Ordering::Relaxed);
        }
        self.http_request_duration_ms_total.fetch_add(
            started.elapsed().as_millis().min(u64::MAX as u128) as u64,
            Ordering::Relaxed,
        );
    }

    pub fn prometheus(&self, tables: usize, websocket_connections: usize) -> String {
        format!(
            "# HELP fengyue_http_requests_total Total HTTP requests.\n# TYPE fengyue_http_requests_total counter\nfengyue_http_requests_total {}\n# HELP fengyue_http_errors_total HTTP responses with status 400 or higher.\n# TYPE fengyue_http_errors_total counter\nfengyue_http_errors_total {}\n# HELP fengyue_http_request_duration_ms_total Total observed HTTP duration in milliseconds.\n# TYPE fengyue_http_request_duration_ms_total counter\nfengyue_http_request_duration_ms_total {}\n# HELP fengyue_tables Current in-memory tables.\n# TYPE fengyue_tables gauge\nfengyue_tables {}\n# HELP fengyue_websocket_connections Current WebSocket connections.\n# TYPE fengyue_websocket_connections gauge\nfengyue_websocket_connections {}\n",
            self.http_requests_total.load(Ordering::Relaxed),
            self.http_errors_total.load(Ordering::Relaxed),
            self.http_request_duration_ms_total.load(Ordering::Relaxed),
            tables,
            websocket_connections,
        )
    }
}

pub async fn middleware(state: State<AppState>, request: Request<Body>, next: Next) -> Response {
    let started = Instant::now();
    let response = next.run(request).await;
    state
        .metrics
        .observe_http(response.status().as_u16(), started);
    response
}
