use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::domain::{PlateEventResponse, PlateScanResponse, PlateStatsResponse};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct ListPlatesQuery {
    pub camera_id: Option<String>,
    pub q: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

pub async fn list_plates(
    State(state): State<AppState>,
    Query(query): Query<ListPlatesQuery>,
) -> AppResult<Json<Vec<PlateEventResponse>>> {
    let camera_id = query.camera_id.as_deref().filter(|s| !s.trim().is_empty());
    let q = query.q.as_deref().filter(|s| !s.trim().is_empty());
    let limit = query.limit.unwrap_or(100);
    let offset = query.offset.unwrap_or(0);
    let events = state
        .plate_service
        .list_events(camera_id, q, limit, offset)
        .await?;
    Ok(Json(events))
}

pub async fn plate_stats(State(state): State<AppState>) -> AppResult<Json<PlateStatsResponse>> {
    let stats = state.plate_service.stats().await?;
    Ok(Json(stats))
}

pub async fn scan_camera_plates(
    State(state): State<AppState>,
    Path(camera_id): Path<String>,
) -> AppResult<Json<PlateScanResponse>> {
    let result = state.plate_service.scan_camera_once(&camera_id).await?;
    Ok(Json(result))
}

pub async fn serve_plate_image(
    State(state): State<AppState>,
    Path((camera_id, filename)): Path<(String, String)>,
    req: Request,
) -> AppResult<Response> {
    let path = state
        .plate_service
        .resolve_image_path(&camera_id, &filename)
        .await?;

    let mut resp = ServeFile::new(path)
        .oneshot(req)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal membaca gambar plat nomor: {e}")))?
        .into_response();

    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );

    Ok(resp)
}

pub async fn delete_plate(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    state.plate_service.delete_event(&id).await?;
    Ok(Json(json!({ "deleted": true })))
}

pub async fn clear_plates(
    State(state): State<AppState>,
    Query(query): Query<ListPlatesQuery>,
) -> AppResult<Json<serde_json::Value>> {
    let camera_id = query.camera_id.as_deref().filter(|s| !s.trim().is_empty());
    let deleted = state.plate_service.clear_events(camera_id).await?;
    Ok(Json(json!({ "deleted": deleted })))
}
