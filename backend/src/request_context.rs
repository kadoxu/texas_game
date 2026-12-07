use axum::{
    body::Body,
    http::{Request, Response},
    middleware::Next,
};
use uuid::Uuid;

pub const REQUEST_ID_HEADER: &str = "x-request-id";

/// Assigns a server-owned correlation id without logging query parameters.
pub async fn middleware(mut request: Request<Body>, next: Next) -> Response<Body> {
    let request_id = Uuid::new_v4().to_string();
    request.headers_mut().insert(
        REQUEST_ID_HEADER,
        request_id.parse().expect("UUID is a valid header value"),
    );

    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let span = tracing::info_span!(
        "http_request",
        request_id = %request_id,
        method = %method,
        path = %path,
    );
    let _entered = span.enter();
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        REQUEST_ID_HEADER,
        request_id.parse().expect("UUID is a valid header value"),
    );
    response
}

pub fn from_headers(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers
        .get(REQUEST_ID_HEADER)
        .and_then(|value| value.to_str().ok())
}
