use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use crate::state::AppState;

const COOKIE: &str = "lemon_auth";
const PUBLIC: &[&str] = &["/api/login", "/api/logout", "/api/health"];

fn cookie_value(token: &str) -> String {
    token.bytes().map(|b| format!("{b:02x}")).collect()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn authorized(headers: &HeaderMap, token: &str) -> bool {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    if bearer.is_some_and(|b| ct_eq(b.trim().as_bytes(), token.as_bytes())) {
        return true;
    }
    let expected = cookie_value(token);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .any(|(k, v)| k == COOKIE && ct_eq(v.as_bytes(), expected.as_bytes()))
}

pub async fn middleware(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let Some(token) = st.config.token.as_deref() else {
        return next.run(req).await;
    };
    let path = req.uri().path();
    let protected = (path.starts_with("/api/") || path.starts_with("/ws/")) && !PUBLIC.contains(&path);
    if !protected || authorized(req.headers(), token) {
        return next.run(req).await;
    }
    (StatusCode::UNAUTHORIZED, "unauthorized").into_response()
}

#[derive(Deserialize)]
pub struct LoginReq {
    token: String,
}

pub async fn login(State(st): State<AppState>, Json(req): Json<LoginReq>) -> Response {
    let Some(token) = st.config.token.as_deref() else {
        return StatusCode::NO_CONTENT.into_response();
    };
    if !ct_eq(req.token.trim().as_bytes(), token.as_bytes()) {
        tracing::warn!("failed login attempt");
        return (StatusCode::UNAUTHORIZED, "invalid token").into_response();
    }
    tracing::info!("login ok");
    let cookie = format!(
        "{COOKIE}={}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}",
        cookie_value(token),
        30 * 24 * 3600
    );
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

pub async fn logout() -> Response {
    let cookie = format!("{COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0");
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

#[derive(Serialize)]
pub struct Me {
    auth_required: bool,
}

pub async fn me(State(st): State<AppState>) -> Json<Me> {
    Json(Me { auth_required: st.config.token.is_some() })
}
