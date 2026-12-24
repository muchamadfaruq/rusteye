use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::domain::{FaceEventResponse, FaceScanResponse, FaceStatsResponse};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct FaceListQuery {
    pub camera_id: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
pub struct FaceClearQuery {
    pub camera_id: Option<String>,
}

pub async fn list_faces(
    State(state): State<AppState>,
    Query(query): Query<FaceListQuery>,
) -> AppResult<Json<Vec<FaceEventResponse>>> {
    let limit = query.limit.unwrap_or(48).clamp(1, 500);
    let offset = query.offset.unwrap_or(0);
    let events = state
        .face_service
        .list_events(query.camera_id.as_deref(), limit, offset)
        .await?;
    Ok(Json(events))
}

pub async fn face_stats(State(state): State<AppState>) -> AppResult<Json<FaceStatsResponse>> {
    let stats = state.face_service.stats().await?;
    Ok(Json(stats))
}

pub async fn scan_camera(
    State(state): State<AppState>,
    Path(camera_id): Path<String>,
) -> AppResult<Json<FaceScanResponse>> {
    let result = state.face_service.scan_camera_once(&camera_id).await?;
    Ok(Json(result))
}

pub async fn serve_face_image(
    State(state): State<AppState>,
    Path((camera_id, filename)): Path<(String, String)>,
    req: Request,
) -> AppResult<Response> {
    let path = state.face_service.resolve_image(&camera_id, &filename).await?;
    let mut resp = ServeFile::new(path)
        .oneshot(req)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal membaca foto wajah: {e}")))?
        .into_response();

    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    Ok(resp)
}

pub async fn delete_face(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let deleted = state.face_service.delete_event(&id).await?;
    if !deleted {
        return Err(AppError::NotFound(
            "Riwayat wajah tidak ditemukan".to_string(),
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn clear_faces(
    State(state): State<AppState>,
    Query(query): Query<FaceClearQuery>,
) -> AppResult<Json<serde_json::Value>> {
    let deleted = state
        .face_service
        .clear_events(query.camera_id.as_deref())
        .await?;
    Ok(Json(json!({ "deleted": deleted })))
}
