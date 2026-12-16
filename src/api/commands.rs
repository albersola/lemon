use std::path::PathBuf;

use axum::{
    Json,
    extract::{Path as UrlPath, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{ApiError, require_session};
use crate::{
    chat::{AgentKind, commands::{SlashCommand, list_commands}},
    state::AppState,
};

#[derive(Deserialize)]
pub struct ListQuery {
    agent: String,
    cwd: Option<String>,
}

#[derive(Serialize)]
pub struct CommandsResponse {
    pub agent: AgentKind,
    pub commands: Vec<SlashCommand>,
}

pub async fn list(
    State(st): State<AppState>,
    Query(q): Query<ListQuery>,
) -> Result<Json<CommandsResponse>, ApiError> {
    let agent = AgentKind::parse(&q.agent)
        .ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, format!("unknown agent: {}", q.agent)))?;
    let cwd = q
        .cwd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir());
    let home = st.config.home.clone();

    let commands = tokio::task::spawn_blocking(move || {
        list_commands(agent, cwd.as_deref(), &home, &[], false)
    })
    .await
    .map_err(ApiError::internal)?;

    Ok(Json(CommandsResponse { agent, commands }))
}

pub async fn session_commands(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
) -> Result<Json<CommandsResponse>, ApiError> {
    let s = require_session(&st, &id)?;
    let agent = s.agent;
    let cwd = s.cwd.clone();
    let home = st.config.home.clone();
    let dynamic = s.chat.discovered_commands();

    let commands = tokio::task::spawn_blocking(move || {
        let dir = cwd.is_dir().then_some(cwd.as_path());
        list_commands(agent, dir, &home, &dynamic, true)
    })
    .await
    .map_err(ApiError::internal)?;

    Ok(Json(CommandsResponse { agent, commands }))
}
