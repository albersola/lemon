use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::Deserialize;

use super::ApiError;
use crate::{
    chat::AgentKind,
    state::AppState,
    workspace::providers::{ProviderAction, ProviderActionResponse, ProvidersResponse},
};

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub refresh: bool,
}

pub async fn list(
    State(st): State<AppState>,
    Query(q): Query<ListQuery>,
) -> Json<ProvidersResponse> {
    Json(st.providers.list(&st.config.home, q.refresh).await)
}

fn parse_agent(raw: &str) -> Result<AgentKind, ApiError> {
    AgentKind::parse(raw).ok_or_else(|| {
        ApiError(
            StatusCode::BAD_REQUEST,
            format!("unsupported provider '{raw}'; expected claude, codex, or agy"),
        )
    })
}

pub async fn install(
    State(st): State<AppState>,
    Path(agent): Path<String>,
) -> Result<Json<ProviderActionResponse>, ApiError> {
    let kind = parse_agent(&agent)?;
    let res = st
        .providers
        .install_or_update(kind, &st.config.home, ProviderAction::Install)
        .await?;
    Ok(Json(res))
}

pub async fn update(
    State(st): State<AppState>,
    Path(agent): Path<String>,
) -> Result<Json<ProviderActionResponse>, ApiError> {
    let kind = parse_agent(&agent)?;
    let res = st
        .providers
        .install_or_update(kind, &st.config.home, ProviderAction::Update)
        .await?;
    Ok(Json(res))
}
