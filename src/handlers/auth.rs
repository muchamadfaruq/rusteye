use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::domain::MediaMtxAuthRequest;
use crate::error::{AppError, AppResult};
use crate::handlers::{extract_session_cookie, SESSION_COOKIE_NAME};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct LoginRequest {
    pub password: String,
}

#[derive(Serialize)]
pub struct MeResponse {
    pub authenticated: bool,
    pub username: Option<String>,
    pub expires_at: Option<i64>,
}

fn build_session_cookie(token: &str, max_age_secs: u64, secure: bool) -> String {
    let mut cookie = format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age_secs}"
    );
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

pub async fn login(
    State(state): State<AppState>,
    Json(payload): Json<LoginRequest>,
) -> AppResult<Response> {
    if !state.auth_service.verify_admin_password(&payload.password) {
        return Err(AppError::Unauthorized(
            "Password admin tidak sesuai".to_string(),
        ));
    }

    let (token, expires_at) = state.auth_service.create_session_token()?;
    let cookie = build_session_cookie(&token, state.session_ttl_secs, state.cookie_secure);

    let mut resp = (
        StatusCode::OK,
        Json(json!({
            "authenticated": true,
            "username": "admin",
            "expires_at": expires_at
        })),
    )
        .into_response();

    let cookie_value = HeaderValue::from_str(&cookie)
        .map_err(|_| AppError::Internal("Gagal membuat header cookie sesi".to_string()))?;
    resp.headers_mut().insert(header::SET_COOKIE, cookie_value);
    Ok(resp)
}

pub async fn logout(State(state): State<AppState>) -> AppResult<Response> {
    let cookie = build_session_cookie("", 0, state.cookie_secure);
    let mut resp = (StatusCode::OK, Json(json!({ "authenticated": false }))).into_response();
    let cookie_value = HeaderValue::from_str(&cookie)
        .map_err(|_| AppError::Internal("Gagal menghapus cookie sesi".to_string()))?;
    resp.headers_mut().insert(header::SET_COOKIE, cookie_value);
    Ok(resp)
}

pub async fn me(State(state): State<AppState>, headers: HeaderMap) -> Json<MeResponse> {
    let user = extract_session_cookie(&headers)
        .and_then(|token| state.auth_service.verify_session_token(&token));

    match user {
        Some(u) => Json(MeResponse {
            authenticated: true,
            username: Some(u.username),
            expires_at: Some(u.expires_at),
        }),
        None => Json(MeResponse {
            authenticated: false,
            username: None,
            expires_at: None,
        }),
    }
}

/// Callback endpoint configured as `authHTTPAddress` in `mediamtx.yml`.
pub async fn mediamtx_auth(
    State(state): State<AppState>,
    Json(req): Json<MediaMtxAuthRequest>,
) -> StatusCode {
    if state.auth_service.authorize_mediamtx(&req) {
        StatusCode::OK
    } else {
        StatusCode::UNAUTHORIZED
    }
}
