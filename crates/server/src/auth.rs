use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use subtle::ConstantTimeEq;

use crate::AppState;

/// Constant-time comparison, so response timing can't be used to guess the
/// token byte by byte. (A length mismatch returns early; that reveals only
/// the length, which the ≥32-char rule already makes useless to know.)
pub fn token_matches(expected: &str, provided: &str) -> bool {
    expected.as_bytes().ct_eq(provided.as_bytes()).into()
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
}

/// Guards `/api/*` routes other than `/api/health` and `/api/auth`: the access token, or a session
/// from an email sign-in (`crate::signin`). Pass-through when the
/// server runs without a token.
pub async fn require_bearer(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if state.authorized(bearer(req.headers())) {
        return next.run(req).await;
    }
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
        axum::Json(serde_json::json!({ "error": "unauthorized" })),
    )
        .into_response()
}
