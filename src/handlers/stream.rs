use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::domain::{ProxiedResponse, StreamProfile};
use crate::error::AppResult;
use crate::handlers::extract_session_cookie;
use crate::state::AppState;

fn is_authenticated_admin(state: &AppState, headers: &HeaderMap) -> bool {
    extract_session_cookie(headers)
        .and_then(|token| state.auth_service.verify_session_token(&token))
        .is_some()
}

fn build_response(proxied: ProxiedResponse) -> Response {
    let status = StatusCode::from_u16(proxied.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut resp = (status, proxied.body).into_response();
    let headers = resp.headers_mut();

    if let Some(ct) = proxied.content_type {
        if let Ok(val) = HeaderValue::from_str(&ct) {
            headers.insert(header::CONTENT_TYPE, val);
        }
    }
    if let Some(loc) = proxied.location {
        if let Ok(val) = HeaderValue::from_str(&loc) {
            headers.insert(header::LOCATION, val);
        }
    }
    if let Some(link) = proxied.link {
        if let Ok(val) = HeaderValue::from_str(&link) {
            headers.insert(header::LINK, val);
        }
    }
    if let Some(cc) = proxied.cache_control {
        if let Ok(val) = HeaderValue::from_str(&cc) {
            headers.insert(header::CACHE_CONTROL, val);
        }
    } else {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }

    resp
}

pub async fn whep_offer(
    State(state): State<AppState>,
    Path((id, profile_raw)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<Response> {
    let profile: StreamProfile = profile_raw.parse()?;
    let is_admin = is_authenticated_admin(&state, &headers);
    let proxied = state
        .stream_service
        .proxy_whep_offer(&id, profile, body, is_admin)
        .await?;
    Ok(build_response(proxied))
}

pub async fn whep_session(
    State(state): State<AppState>,
    method: Method,
    Path((id, profile_raw, session_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<Response> {
    let profile: StreamProfile = profile_raw.parse()?;
    let is_admin = is_authenticated_admin(&state, &headers);
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);

    let proxied = state
        .stream_service
        .proxy_whep_session(
            method,
            &id,
            profile,
            &session_id,
            content_type,
            body,
            is_admin,
        )
        .await?;
    Ok(build_response(proxied))
}

pub async fn hls_proxy(
    State(state): State<AppState>,
    Path((id, profile_raw, file)): Path<(String, String, String)>,
    headers: HeaderMap,
    RawQuery(raw_query): RawQuery,
) -> AppResult<Response> {
    let profile: StreamProfile = profile_raw.parse()?;
    let is_admin = is_authenticated_admin(&state, &headers);
    let proxied = state
        .stream_service
        .proxy_hls(&id, profile, &file, raw_query.as_deref(), is_admin)
        .await?;
    Ok(build_response(proxied))
}
