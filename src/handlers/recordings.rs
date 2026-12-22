use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::domain::{CameraStorageSummary, CleanupReport, RecordingSegment};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct DownloadQuery {
    pub download: Option<u8>,
}

pub async fn storage_summary(
    State(state): State<AppState>,
) -> AppResult<Json<Vec<CameraStorageSummary>>> {
    let summaries = state.recording_service.list_storage_summaries().await?;
    Ok(Json(summaries))
}

pub async fn list_recordings(
    State(state): State<AppState>,
    Path(camera_id): Path<String>,
) -> AppResult<Json<Vec<RecordingSegment>>> {
    let segments = state
        .recording_service
        .list_camera_recordings(&camera_id)
        .await?;
    Ok(Json(segments))
}

pub async fn stream_recording(
    State(state): State<AppState>,
    Path((camera_id, filename)): Path<(String, String)>,
    Query(query): Query<DownloadQuery>,
    req: Request,
) -> AppResult<Response> {
    let file_path = state
        .recording_service
        .resolve_segment_file(&camera_id, &filename)
        .await?;

    let mut resp = ServeFile::new(file_path)
        .oneshot(req)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal membaca file rekaman: {e}")))?
        .into_response();

    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));

    if query.download == Some(1) {
        let disp = format!("attachment; filename=\"{filename}\"");
        if let Ok(val) = HeaderValue::from_str(&disp) {
            resp.headers_mut().insert(header::CONTENT_DISPOSITION, val);
        }
    }

    Ok(resp)
}

pub async fn delete_recording(
    State(state): State<AppState>,
    Path((camera_id, filename)): Path<(String, String)>,
) -> AppResult<Json<serde_json::Value>> {
    let freed_bytes = state
        .recording_service
        .delete_recording(&camera_id, &filename)
        .await?;
    Ok(Json(json!({ "deleted": true, "freed_bytes": freed_bytes })))
}

pub async fn cleanup_recordings(
    State(state): State<AppState>,
) -> AppResult<Json<CleanupReport>> {
    let report = state.recording_service.enforce_all_quotas().await?;
    Ok(Json(report))
}
