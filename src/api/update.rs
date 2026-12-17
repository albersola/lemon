use axum::{
    Json,
    extract::{Query, State},
};
use serde::Deserialize;

use super::ApiError;
use crate::{state::AppState, update::UpdateStatus};

#[derive(Deserialize)]
pub struct StatusQuery {
    #[serde(default)]
    pub refresh: bool,
}

pub async fn status(State(st): State<AppState>, Query(q): Query<StatusQuery>) -> Json<UpdateStatus> {
    Json(st.updater.status(q.refresh).await)
}

pub async fn start(State(st): State<AppState>) -> Result<Json<UpdateStatus>, ApiError> {
    Ok(Json(st.updater.start().await?))
}
