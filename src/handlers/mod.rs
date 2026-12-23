pub mod auth;
pub mod cameras;
pub mod faces;
pub mod health;
pub mod plates;
pub mod presets;
pub mod recordings;
pub mod stream;

use axum::http::{header, HeaderMap};

pub const SESSION_COOKIE_NAME: &str = "rusteye_session";

pub fn extract_session_cookie(headers: &HeaderMap) -> Option<String> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(cookie_header) = value.to_str() else {
            continue;
        };
        for pair in cookie_header.split(';') {
            let trimmed = pair.trim();
            if let Some((name, val)) = trimmed.split_once('=') {
                if name.trim() == SESSION_COOKIE_NAME && !val.trim().is_empty() {
                    return Some(val.trim().to_string());
                }
            }
        }
    }
    None
}
