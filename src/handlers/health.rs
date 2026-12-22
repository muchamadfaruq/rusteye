use axum::extract::State;
use axum::Json;
use serde::Serialize;

use crate::error::AppResult;
use crate::state::AppState;

#[derive(Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub app: &'static str,
    pub version: &'static str,
}

#[derive(Serialize)]
pub struct SettingsInfoResponse {
    pub app: &'static str,
    pub version: &'static str,
    pub relay_online: bool,
    pub total_cameras: usize,
    pub enabled_cameras: usize,
    pub public_cameras: usize,
}

pub async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        app: "RustEye",
        version: env!("CARGO_PKG_VERSION"),
    })
}

pub async fn settings_info(
    State(state): State<AppState>,
) -> AppResult<Json<SettingsInfoResponse>> {
    let cameras = state.camera_service.list_cameras().await?;
    let total_cameras = cameras.len();
    let enabled_cameras = cameras.iter().filter(|c| c.enabled).count();
    let public_cameras = cameras.iter().filter(|c| c.enabled && c.is_public).count();
    let relay_online = state.camera_service.relay_healthy().await;

    Ok(Json(SettingsInfoResponse {
        app: "RustEye",
        version: env!("CARGO_PKG_VERSION"),
        relay_online,
        total_cameras,
        enabled_cameras,
        public_cameras,
    }))
}
