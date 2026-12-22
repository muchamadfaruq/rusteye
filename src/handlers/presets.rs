use axum::extract::State;
use axum::Json;

use crate::domain::{BuiltStreamUrls, PresetMetadata, PresetUrlParams};
use crate::error::AppResult;
use crate::state::AppState;

pub async fn list_presets(State(state): State<AppState>) -> Json<Vec<PresetMetadata>> {
    Json(state.preset_registry.list_metadata())
}

pub async fn build_url(
    State(state): State<AppState>,
    Json(params): Json<PresetUrlParams>,
) -> AppResult<Json<BuiltStreamUrls>> {
    let built = state.preset_registry.build_urls(&params)?;
    Ok(Json(built))
}
