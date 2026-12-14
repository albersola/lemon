use axum::{
    Json,
    extract::{Path as UrlPath, Query, State},
};
use serde::Deserialize;
use uuid::Uuid;

use super::{ApiError, require_session};
use crate::{
    state::AppState,
    workspace::changes::{self, Base, Change, FileDiff},
};

#[derive(Deserialize)]
pub struct ChangesQuery {
    #[serde(default)]
    base: Base,
}

#[derive(Deserialize)]
pub struct DiffQuery {
    path: String,
    old_path: Option<String>,
    #[serde(default)]
    base: Base,
}

pub async fn changes(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    Query(q): Query<ChangesQuery>,
) -> Result<Json<Vec<Change>>, ApiError> {
    let s = require_session(&st, &id)?;
    Ok(Json(changes::list(&s.cwd, s.base_ref.as_deref(), q.base).await?))
}

pub async fn diff(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    Query(q): Query<DiffQuery>,
) -> Result<Json<FileDiff>, ApiError> {
    let s = require_session(&st, &id)?;
    Ok(Json(
        changes::diff(&s.cwd, s.base_ref.as_deref(), q.base, &q.path, q.old_path.as_deref()).await?,
    ))
}
