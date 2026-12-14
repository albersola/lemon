use axum::{
    Json,
    body::Body,
    extract::{Path as UrlPath, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::Response,
};
use serde::Deserialize;
use uuid::Uuid;

use super::{ApiError, require_session};
use crate::{
    state::AppState,
    workspace::files::{self, FileContent, Tree},
};

#[derive(Deserialize)]
pub struct PathQuery {
    #[serde(default)]
    path: String,
}

#[derive(Deserialize)]
pub struct RawQuery {
    #[serde(default)]
    path: String,
    #[serde(default)]
    download: bool,
}

pub async fn tree(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    Query(q): Query<PathQuery>,
) -> Result<Json<Tree>, ApiError> {
    let s = require_session(&st, &id)?;
    Ok(Json(files::tree(&s.cwd, &q.path).await?))
}

pub async fn file(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    Query(q): Query<PathQuery>,
) -> Result<Json<FileContent>, ApiError> {
    let s = require_session(&st, &id)?;
    Ok(Json(files::file(&s.cwd, &st.config.home, &q.path).await?))
}

pub async fn raw(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    Query(q): Query<RawQuery>,
) -> Result<Response, ApiError> {
    let s = require_session(&st, &id)?;
    let raw = files::raw(&s.cwd, &st.config.home, &q.path).await?;

    let disp_kind = if q.download { "attachment" } else { "inline" };
    let disposition = format!("{disp_kind}; filename=\"{}\"", raw.filename);

    let mut res = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, raw.mime)
        .header(header::CONTENT_DISPOSITION, disposition)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, no-cache");

    if !q.download && (raw.mime == "image/svg+xml" || raw.mime.starts_with("text/html")) {
        res = res.header(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; sandbox"),
        );
    }

    res.body(Body::from(raw.bytes)).map_err(ApiError::internal)
}
