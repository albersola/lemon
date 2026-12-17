pub mod assets;
pub mod auth;
mod changes;
mod commands;
mod files;
mod projects;
mod providers;
mod sessions;
mod settings;
mod update;
mod usage;
mod ws;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use uuid::Uuid;

use crate::{session::Session, state::AppState, workspace::WorkspaceError};

#[derive(Debug)]
pub struct ApiError(pub StatusCode, pub String);

impl ApiError {
    pub fn internal(e: impl std::fmt::Display) -> ApiError {
        tracing::error!("{e}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    }
}

impl From<WorkspaceError> for ApiError {
    fn from(e: WorkspaceError) -> Self {
        match e {
            WorkspaceError::BadRequest(m) => ApiError(StatusCode::BAD_REQUEST, m),
            WorkspaceError::NotFound(m) => ApiError(StatusCode::NOT_FOUND, m),
            WorkspaceError::Forbidden(m) => ApiError(StatusCode::FORBIDDEN, m),
            WorkspaceError::Conflict(m) => ApiError(StatusCode::CONFLICT, m),
            WorkspaceError::TooLarge(m) => ApiError(StatusCode::PAYLOAD_TOO_LARGE, m),
            WorkspaceError::Internal(m) => ApiError(StatusCode::INTERNAL_SERVER_ERROR, m),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}

pub(crate) fn require_session(st: &AppState, id: &Uuid) -> Result<Arc<Session>, ApiError> {
    st.get_session(id)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such session".into()))
}

/// New-session requests can carry pasted images as base64.
const SESSION_CREATE_BODY_LIMIT: usize = crate::chat::attachments::MAX_IMAGES_PER_PROMPT
    * crate::chat::attachments::MAX_IMAGE_BYTES
    * 4
    / 3
    + 1024 * 1024;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/login", post(auth::login))
        .route("/api/logout", post(auth::logout))
        .route("/api/me", get(auth::me))
        .route("/api/health", get(health))
        .route("/api/usage", get(usage::global))
        .route("/api/stats", get(usage::stats))
        .route("/api/update", get(update::status).post(update::start))
        .route("/api/settings", get(settings::get).put(settings::put))
        .route("/api/commands", get(commands::list))
        .route("/api/providers", get(providers::list))
        .route("/api/providers/{agent}/install", post(providers::install))
        .route("/api/providers/{agent}/update", post(providers::update))
        .route("/api/projects", get(projects::list).post(projects::create))
        .route(
            "/api/sessions",
            get(sessions::list)
                .post(sessions::create)
                .layer(DefaultBodyLimit::max(SESSION_CREATE_BODY_LIMIT)),
        )
        .route("/api/sessions/{id}", patch(sessions::rename).delete(sessions::remove))
        .route("/api/sessions/{id}/archive", post(sessions::archive))
        .route("/api/sessions/{id}/unarchive", post(sessions::unarchive))
        .route("/api/sessions/{id}/relaunch", post(sessions::relaunch))
        .route("/api/sessions/{id}/commands", get(commands::session_commands))
        .route("/api/sessions/{id}/tree", get(files::tree))
        .route("/api/sessions/{id}/file", get(files::file))
        .route("/api/sessions/{id}/raw", get(files::raw))
        .route("/api/sessions/{id}/attachments/{file}", get(sessions::attachment))
        .route("/api/sessions/{id}/usage", get(usage::usage))
        .route("/api/sessions/{id}/changes", get(changes::changes))
        .route("/api/sessions/{id}/diff", get(changes::diff))
        .route("/ws/events", get(ws::events_ws))
        .route("/ws/{id}/chat", get(ws::chat_ws))
        .route("/ws/{id}/shell", get(ws::shell_ws))
        .fallback(assets::serve)
        .layer(middleware::from_fn_with_state(state.clone(), auth::middleware))
        .with_state(state)
}

async fn health(State(st): State<AppState>) -> Json<serde_json::Value> {
    let running = st.all().iter().filter(|s| s.running()).count();
    Json(serde_json::json!({ "version": env!("CARGO_PKG_VERSION"), "running": running }))
}
