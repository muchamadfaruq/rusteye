use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;

use crate::domain::{
    CameraResponse, CreateCameraInput, ProbeResult, PublicCameraResponse, StreamProfile,
    SyncReport, UpdateCameraInput,
};
use crate::error::{AppError, AppResult};
use crate::services::CameraMutationResult;
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct ProfileQuery {
    pub profile: Option<String>,
}

impl ProfileQuery {
    fn resolve(&self, default: StreamProfile) -> AppResult<StreamProfile> {
        match self.profile.as_deref() {
            Some(raw) if !raw.trim().is_empty() => raw.parse::<StreamProfile>(),
            _ => Ok(default),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ProbeRawUrlRequest {
    pub rtsp_url: String,
}

pub async fn list_cameras(State(state): State<AppState>) -> AppResult<Json<Vec<CameraResponse>>> {
    let cameras = state.camera_service.list_cameras().await?;
    Ok(Json(cameras))
}

pub async fn list_public_cameras(
    State(state): State<AppState>,
) -> AppResult<Json<Vec<PublicCameraResponse>>> {
    let cameras = state.camera_service.list_public_cameras().await?;
    Ok(Json(cameras))
}

pub async fn get_camera(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<CameraResponse>> {
    let camera = state.camera_service.get_camera(&id).await?;
    Ok(Json(camera))
}

pub async fn create_camera(
    State(state): State<AppState>,
    Json(input): Json<CreateCameraInput>,
) -> AppResult<(StatusCode, Json<CameraMutationResult>)> {
    let result = state.camera_service.create_camera(input).await?;
    Ok((StatusCode::CREATED, Json(result)))
}

pub async fn update_camera(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<UpdateCameraInput>,
) -> AppResult<Json<CameraMutationResult>> {
    let result = state.camera_service.update_camera(&id, input).await?;
    Ok(Json(result))
}

pub async fn delete_camera(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let deleted = state.camera_service.delete_camera(&id).await?;
    if !deleted {
        return Err(AppError::NotFound("Kamera tidak ditemukan".to_string()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn probe_camera(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ProfileQuery>,
) -> AppResult<Json<ProbeResult>> {
    let profile = query.resolve(StreamProfile::Main)?;
    let result = state.stream_service.probe_camera(&id, profile).await?;
    Ok(Json(result))
}

pub async fn probe_raw_url(
    State(state): State<AppState>,
    Json(payload): Json<ProbeRawUrlRequest>,
) -> AppResult<Json<ProbeResult>> {
    let result = state
        .stream_service
        .probe_raw_url(&payload.rtsp_url)
        .await?;
    Ok(Json(result))
}

pub async fn snapshot_camera(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ProfileQuery>,
) -> AppResult<Response> {
    let profile = query.resolve(StreamProfile::Main)?;
    let jpeg = state
        .stream_service
        .capture_camera_snapshot(&id, profile, true)
        .await?;

    Ok(jpeg_response(jpeg))
}

pub async fn snapshot_public_camera(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ProfileQuery>,
) -> AppResult<Response> {
    let profile = query.resolve(StreamProfile::Main)?;
    let jpeg = state
        .stream_service
        .capture_camera_snapshot(&id, profile, false)
        .await?;

    Ok(jpeg_response(jpeg))
}

fn jpeg_response(jpeg: Vec<u8>) -> Response {
    let mut resp = (StatusCode::OK, jpeg).into_response();
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, no-cache, must-revalidate"),
    );
    resp
}

pub async fn sync_cameras(State(state): State<AppState>) -> AppResult<Json<SyncReport>> {
    let report = state.camera_service.sync_all_to_relay().await?;
    Ok(Json(report))
}
