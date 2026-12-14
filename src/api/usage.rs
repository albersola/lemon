use std::path::PathBuf;

use axum::{
    Json,
    extract::{Path as UrlPath, Query, State},
};
use serde::Deserialize;
use uuid::Uuid;

use super::{ApiError, require_session};
use crate::{
    state::AppState,
    workspace::usage::{
        self, GlobalUsage, LemonSessionCounts, SessionUsageInput, StatsRange, StatsResponse, Usage,
    },
};

#[derive(Deserialize, Default)]
pub struct UsageQuery {
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize, Default)]
pub struct StatsQuery {
    range: Option<String>,
    #[serde(default)]
    tz: i64,
}

pub async fn usage(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    Query(q): Query<UsageQuery>,
) -> Result<Json<Usage>, ApiError> {
    let s = require_session(&st, &id)?;
    Ok(Json(
        usage::for_session(&st.config.home, &s.command, &s.cwd, s.started_at, &st.usage, q.refresh).await?,
    ))
}

pub async fn global(
    State(st): State<AppState>,
    Query(q): Query<UsageQuery>,
) -> Result<Json<GlobalUsage>, ApiError> {
    let active: Vec<SessionUsageInput> = st
        .snapshot()
        .into_iter()
        .filter(|s| s.archived_at.is_none())
        .map(|s| SessionUsageInput {
            id: s.id,
            name: s.name,
            command: s.command,
            cwd: PathBuf::from(s.cwd),
            project: s.project,
            branch: s.branch,
            status: s.status,
            running: s.running,
            started_at: s.started_at,
        })
        .collect();
    Ok(Json(
        usage::global_usage(&st.config.home, active, &st.usage, q.refresh).await?,
    ))
}

pub async fn stats(
    State(st): State<AppState>,
    Query(q): Query<StatsQuery>,
) -> Result<Json<StatsResponse>, ApiError> {
    let all = st.snapshot();
    let total = all.len();
    let archived = all.iter().filter(|s| s.archived_at.is_some()).count();
    let active = total.saturating_sub(archived);
    let running = all.iter().filter(|s| s.archived_at.is_none() && s.running).count();
    let counts = LemonSessionCounts { active, running, archived, total };
    let range = StatsRange::parse(q.range.as_deref());

    Ok(Json(
        usage::collect_stats(&st.config.home, range, q.tz, counts, &st.stats).await?,
    ))
}
