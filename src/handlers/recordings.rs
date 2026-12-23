use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::domain::{
    CameraStorageSummary, CleanupReport, RecordingFilter, RecordingMatch, RecordingSegment,
};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct DownloadQuery {
    pub download: Option<u8>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ListRecordingsQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

fn normalize_bound(raw: Option<String>, is_end: bool) -> Option<String> {
    let s = raw?.trim().to_string();
    if s.is_empty() {
        return None;
    }
    // Date-only `YYYY-MM-DD` -> expand to full day UTC range
    if s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' {
        return Some(if is_end {
            format!("{s}T23:59:59.999999Z")
        } else {
            format!("{s}T00:00:00Z")
        });
    }
    Some(s)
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
    Query(query): Query<ListRecordingsQuery>,
) -> AppResult<Json<Vec<RecordingSegment>>> {
    let filter = RecordingFilter {
        from: normalize_bound(query.from, false),
        to: normalize_bound(query.to, true),
        limit: query.limit.unwrap_or(100).clamp(1, 500),
        offset: query.offset.unwrap_or(0),
    };
    let segments = state
        .recording_service
        .list_camera_recordings(&camera_id, filter)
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
        let download_name = filename.replace('/', "_");
        let disp = format!("attachment; filename=\"{download_name}\"");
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

#[derive(Debug, Deserialize)]
pub struct LocateRecordingQuery {
    pub timestamp: String,
}

pub async fn locate_recording(
    State(state): State<AppState>,
    Path(camera_id): Path<String>,
    Query(query): Query<LocateRecordingQuery>,
) -> AppResult<Json<RecordingMatch>> {
    let matched = state
        .recording_service
        .find_recording_for_timestamp(&camera_id, &query.timestamp)
        .await?
        .ok_or_else(|| {
            AppError::NotFound(
                "Rekaman video untuk waktu kejadian ini tidak tersedia atau sudah terhapus"
                    .to_string(),
            )
        })?;
    Ok(Json(matched))
}

#[derive(Debug, Deserialize)]
pub struct PinRecordingRequest {
    pub pinned: bool,
}

pub async fn toggle_pin_recording(
    State(state): State<AppState>,
    Path((camera_id, filename)): Path<(String, String)>,
    Json(payload): Json<PinRecordingRequest>,
) -> AppResult<Json<serde_json::Value>> {
    let is_pinned = state
        .recording_service
        .set_recording_pinned(&camera_id, &filename, payload.pinned)
        .await?;
    Ok(Json(json!({ "is_pinned": is_pinned })))
}

pub async fn serve_recording_thumbnail(
    State(state): State<AppState>,
    Path((camera_id, filename)): Path<(String, String)>,
    req: Request,
) -> AppResult<Response> {
    let thumb_path = state
        .recording_service
        .get_or_generate_thumbnail(&camera_id, &filename)
        .await?;

    let mut resp = ServeFile::new(thumb_path)
        .oneshot(req)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal membaca thumbnail rekaman: {e}")))?
        .into_response();

    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );

    Ok(resp)
}

#[derive(Debug, Default, Deserialize)]
pub struct ExportClipQuery {
    pub start: Option<f64>,
    pub duration: Option<f64>,
}

pub async fn export_recording_clip(
    State(state): State<AppState>,
    Path((camera_id, filename)): Path<(String, String)>,
    Query(query): Query<ExportClipQuery>,
) -> AppResult<Response> {
    let start_secs = query.start.unwrap_or(0.0).max(0.0);
    let duration_secs = query.duration.unwrap_or(60.0).clamp(5.0, 300.0);

    let (bytes, clip_name) = state
        .recording_service
        .export_recording_clip(&camera_id, &filename, start_secs, duration_secs)
        .await?;

    let mut resp = bytes.into_response();
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    let disp = format!("attachment; filename=\"{clip_name}\"");
    if let Ok(val) = HeaderValue::from_str(&disp) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, val);
    }
    Ok(resp)
}

pub async fn cleanup_recordings(
    State(state): State<AppState>,
) -> AppResult<Json<CleanupReport>> {
    let report = state.recording_service.enforce_all_quotas().await?;
    Ok(Json(report))
}
