//! Documentation comment.

pub mod gateway;
pub mod support;

use crate::state::AppState;
use axum::{routing::get, Router};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tables/{table_id}", get(gateway::table_socket))
        .route("/support/{conversation_id}", get(support::user_socket))
        .route(
            "/admin/support/{conversation_id}",
            get(support::admin_socket),
        )
}
