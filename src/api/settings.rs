use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::ApiError;
use crate::{session::now_ms, state::AppState};

pub const UI_SETTINGS_KEY: &str = "ui";

#[derive(Serialize)]
pub struct SettingsResponse {
    pub settings: Option<Value>,
    pub updated_at: Option<u64>,
}

#[derive(Deserialize)]
pub struct SaveSettingsReq {
    pub settings: Value,
}

pub async fn get(State(st): State<AppState>) -> Result<Json<SettingsResponse>, ApiError> {
    let row = st
        .db
        .get_setting(UI_SETTINGS_KEY.into())
        .await
        .map_err(ApiError::internal)?;
    match row {
        Some((raw, updated_at)) => {
            let parsed = serde_json::from_str::<Value>(&raw).ok();
            Ok(Json(SettingsResponse { settings: parsed, updated_at: Some(updated_at) }))
        }
        None => Ok(Json(SettingsResponse { settings: None, updated_at: None })),
    }
}

pub async fn put(
    State(st): State<AppState>,
    Json(req): Json<SaveSettingsReq>,
) -> Result<Json<SettingsResponse>, ApiError> {
    if !req.settings.is_object() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "settings must be a JSON object".into()));
    }
    let json = serde_json::to_string(&req.settings).map_err(ApiError::internal)?;
    if json.len() > 64 * 1024 {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "settings payload too large".into()));
    }
    let ts = now_ms();
    st.db
        .save_setting(UI_SETTINGS_KEY.into(), json, ts)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(SettingsResponse { settings: Some(req.settings), updated_at: Some(ts) }))
}
