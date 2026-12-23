use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamProfile {
    Main,
    #[default]
    Sub,
}

impl StreamProfile {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Sub => "sub",
        }
    }
}

impl FromStr for StreamProfile {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "main" | "hd" => Ok(Self::Main),
            "sub" | "sd" => Ok(Self::Sub),
            other => Err(AppError::Validation(format!(
                "Profil stream tidak valid: '{other}'. Gunakan 'main' atau 'sub'"
            ))),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Camera {
    pub id: String,
    pub name: String,
    pub group_name: String,
    pub brand: String,
    pub main_stream_url: String,
    pub sub_stream_url: Option<String>,
    pub enabled: bool,
    pub is_public: bool,
    pub record_enabled: bool,
    pub record_max_mb: u64,
    pub face_detect_enabled: bool,
    pub face_detect_interval_secs: u64,
    pub face_detect_cooldown_secs: u64,
    pub face_max_events: u64,
    pub plate_detect_enabled: bool,
    pub plate_detect_interval_secs: u64,
    pub plate_detect_cooldown_secs: u64,
    pub plate_max_events: u64,
    pub created_at: String,
    pub updated_at: String,
}

impl fmt::Debug for Camera {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Camera")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("group_name", &self.group_name)
            .field("brand", &self.brand)
            .field("main_stream_url", &mask_rtsp_url(&self.main_stream_url))
            .field(
                "sub_stream_url",
                &self.sub_stream_url.as_deref().map(mask_rtsp_url),
            )
            .field("enabled", &self.enabled)
            .field("is_public", &self.is_public)
            .field("record_enabled", &self.record_enabled)
            .field("record_max_mb", &self.record_max_mb)
            .field("face_detect_enabled", &self.face_detect_enabled)
            .field("face_detect_interval_secs", &self.face_detect_interval_secs)
            .field("face_detect_cooldown_secs", &self.face_detect_cooldown_secs)
            .field("face_max_events", &self.face_max_events)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

impl Camera {
    pub fn has_sub_stream(&self) -> bool {
        self.sub_stream_url
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn main_path_name(&self) -> String {
        format!("cam_{}_main", self.id)
    }

    pub fn sub_path_name(&self) -> String {
        format!("cam_{}_sub", self.id)
    }

    pub fn mediamtx_path(&self, profile: StreamProfile) -> String {
        match profile {
            StreamProfile::Sub if self.has_sub_stream() => self.sub_path_name(),
            _ => self.main_path_name(),
        }
    }

    pub fn stream_url_for(&self, profile: StreamProfile) -> &str {
        match profile {
            StreamProfile::Sub => self
                .sub_stream_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&self.main_stream_url),
            StreamProfile::Main => &self.main_stream_url,
        }
    }
}

#[derive(Clone, Deserialize)]
pub struct CreateCameraInput {
    pub name: String,
    pub group_name: Option<String>,
    pub brand: Option<String>,
    pub main_stream_url: String,
    pub sub_stream_url: Option<String>,
    pub enabled: Option<bool>,
    pub is_public: Option<bool>,
    pub record_enabled: Option<bool>,
    pub record_max_mb: Option<u64>,
    pub face_detect_enabled: Option<bool>,
    pub face_detect_interval_secs: Option<u64>,
    pub face_detect_cooldown_secs: Option<u64>,
    pub face_max_events: Option<u64>,
    pub plate_detect_enabled: Option<bool>,
    pub plate_detect_interval_secs: Option<u64>,
    pub plate_detect_cooldown_secs: Option<u64>,
    pub plate_max_events: Option<u64>,
}

impl fmt::Debug for CreateCameraInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateCameraInput")
            .field("name", &self.name)
            .field("group_name", &self.group_name)
            .field("brand", &self.brand)
            .field("main_stream_url", &mask_rtsp_url(&self.main_stream_url))
            .field(
                "sub_stream_url",
                &self.sub_stream_url.as_deref().map(mask_rtsp_url),
            )
            .field("enabled", &self.enabled)
            .field("is_public", &self.is_public)
            .field("record_enabled", &self.record_enabled)
            .field("record_max_mb", &self.record_max_mb)
            .field("face_detect_enabled", &self.face_detect_enabled)
            .field("face_detect_interval_secs", &self.face_detect_interval_secs)
            .field("face_detect_cooldown_secs", &self.face_detect_cooldown_secs)
            .field("face_max_events", &self.face_max_events)
            .finish()
    }
}

#[derive(Clone, Deserialize)]
pub struct UpdateCameraInput {
    pub name: Option<String>,
    pub group_name: Option<String>,
    pub brand: Option<String>,
    pub main_stream_url: Option<String>,
    pub sub_stream_url: Option<String>,
    pub clear_sub_stream: Option<bool>,
    pub enabled: Option<bool>,
    pub is_public: Option<bool>,
    pub record_enabled: Option<bool>,
    pub record_max_mb: Option<u64>,
    pub face_detect_enabled: Option<bool>,
    pub face_detect_interval_secs: Option<u64>,
    pub face_detect_cooldown_secs: Option<u64>,
    pub face_max_events: Option<u64>,
    pub plate_detect_enabled: Option<bool>,
    pub plate_detect_interval_secs: Option<u64>,
    pub plate_detect_cooldown_secs: Option<u64>,
    pub plate_max_events: Option<u64>,
}

impl fmt::Debug for UpdateCameraInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateCameraInput")
            .field("name", &self.name)
            .field("group_name", &self.group_name)
            .field("brand", &self.brand)
            .field(
                "main_stream_url",
                &self.main_stream_url.as_deref().map(mask_rtsp_url),
            )
            .field(
                "sub_stream_url",
                &self.sub_stream_url.as_deref().map(mask_rtsp_url),
            )
            .field("clear_sub_stream", &self.clear_sub_stream)
            .field("enabled", &self.enabled)
            .field("is_public", &self.is_public)
            .field("record_enabled", &self.record_enabled)
            .field("record_max_mb", &self.record_max_mb)
            .field("face_detect_enabled", &self.face_detect_enabled)
            .field("face_detect_interval_secs", &self.face_detect_interval_secs)
            .field("face_detect_cooldown_secs", &self.face_detect_cooldown_secs)
            .field("face_max_events", &self.face_max_events)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CameraResponse {
    pub id: String,
    pub name: String,
    pub group_name: String,
    pub brand: String,
    pub main_stream_masked: String,
    pub sub_stream_masked: Option<String>,
    pub has_sub_stream: bool,
    pub enabled: bool,
    pub is_public: bool,
    pub record_enabled: bool,
    pub record_max_mb: u64,
    pub face_detect_enabled: bool,
    pub face_detect_interval_secs: u64,
    pub face_detect_cooldown_secs: u64,
    pub face_max_events: u64,
    pub plate_detect_enabled: bool,
    pub plate_detect_interval_secs: u64,
    pub plate_detect_cooldown_secs: u64,
    pub plate_max_events: u64,
    pub created_at: String,
    pub updated_at: String,
    pub whep_sub_url: String,
    pub whep_main_url: String,
    pub hls_sub_url: String,
    pub hls_main_url: String,
    pub snapshot_url: String,
}

impl From<&Camera> for CameraResponse {
    fn from(cam: &Camera) -> Self {
        let sub_profile = if cam.has_sub_stream() { "sub" } else { "main" };
        Self {
            id: cam.id.clone(),
            name: cam.name.clone(),
            group_name: cam.group_name.clone(),
            brand: cam.brand.clone(),
            main_stream_masked: mask_rtsp_url(&cam.main_stream_url),
            sub_stream_masked: cam
                .sub_stream_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(mask_rtsp_url),
            has_sub_stream: cam.has_sub_stream(),
            enabled: cam.enabled,
            is_public: cam.is_public,
            record_enabled: cam.record_enabled,
            record_max_mb: cam.record_max_mb,
            face_detect_enabled: cam.face_detect_enabled,
            face_detect_interval_secs: cam.face_detect_interval_secs,
            face_detect_cooldown_secs: cam.face_detect_cooldown_secs,
            face_max_events: cam.face_max_events,
            plate_detect_enabled: cam.plate_detect_enabled,
            plate_detect_interval_secs: cam.plate_detect_interval_secs,
            plate_detect_cooldown_secs: cam.plate_detect_cooldown_secs,
            plate_max_events: cam.plate_max_events,
            created_at: cam.created_at.clone(),
            updated_at: cam.updated_at.clone(),
            whep_sub_url: format!("/stream/whep/{}/{sub_profile}", cam.id),
            whep_main_url: format!("/stream/whep/{}/main", cam.id),
            hls_sub_url: format!("/stream/hls/{}/{sub_profile}/index.m3u8", cam.id),
            hls_main_url: format!("/stream/hls/{}/main/index.m3u8", cam.id),
            snapshot_url: format!("/api/cameras/{}/snapshot?profile=main", cam.id),
        }
    }
}

/// Sanitized camera projection for unauthenticated public viewers (never exposes RTSP URLs or IPs).
#[derive(Debug, Clone, Serialize)]
pub struct PublicCameraResponse {
    pub id: String,
    pub name: String,
    pub group_name: String,
    pub has_sub_stream: bool,
    pub enabled: bool,
    pub is_public: bool,
    pub whep_sub_url: String,
    pub whep_main_url: String,
    pub hls_sub_url: String,
    pub hls_main_url: String,
    pub snapshot_url: String,
}

impl From<&Camera> for PublicCameraResponse {
    fn from(cam: &Camera) -> Self {
        let sub_profile = if cam.has_sub_stream() { "sub" } else { "main" };
        Self {
            id: cam.id.clone(),
            name: cam.name.clone(),
            group_name: cam.group_name.clone(),
            has_sub_stream: cam.has_sub_stream(),
            enabled: cam.enabled,
            is_public: cam.is_public,
            whep_sub_url: format!("/stream/whep/{}/{sub_profile}", cam.id),
            whep_main_url: format!("/stream/whep/{}/main", cam.id),
            hls_sub_url: format!("/stream/hls/{}/{sub_profile}/index.m3u8", cam.id),
            hls_main_url: format!("/stream/hls/{}/main/index.m3u8", cam.id),
            snapshot_url: format!("/api/public/cameras/{}/snapshot?profile=main", cam.id),
        }
    }
}

pub fn validate_rtsp_url(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "URL RTSP tidak boleh kosong".to_string(),
        ));
    }

    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("rtsp://") && !lower.starts_with("rtsps://") {
        return Err(AppError::Validation(
            "URL stream harus dimulai dengan rtsp:// atau rtsps://".to_string(),
        ));
    }

    let parsed = Url::parse(trimmed).map_err(|_| {
        AppError::Validation(
            "Format URL RTSP tidak valid. Pastikan karakter khusus pada password sudah di-encode."
                .to_string(),
        )
    })?;

    if parsed.host_str().is_none_or(|h| h.is_empty()) {
        return Err(AppError::Validation(
            "URL RTSP harus memiliki alamat IP atau hostname kamera".to_string(),
        ));
    }

    Ok(trimmed.to_string())
}

pub fn mask_rtsp_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if let Ok(parsed) = Url::parse(trimmed) {
        let has_user = !parsed.username().is_empty();
        let has_pass = parsed.password().is_some();
        if !has_user && !has_pass {
            return parsed.to_string();
        }

        let scheme = parsed.scheme();
        let host = parsed.host_str().unwrap_or_default();
        let host_formatted = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        let port = parsed
            .port()
            .map(|p| format!(":{p}"))
            .unwrap_or_default();
        let path = parsed.path();
        let query = parsed
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();

        let auth = if has_user {
            format!("{}:***", parsed.username())
        } else {
            "***".to_string()
        };

        return format!("{scheme}://{auth}@{host_formatted}{port}{path}{query}");
    }

    // Fallback masking for malformed URLs that may still carry credentials
    if let Some(scheme_idx) = trimmed.find("://") {
        let after_scheme = &trimmed[scheme_idx + 3..];
        let scheme = &trimmed[..scheme_idx];
        let path_start = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..path_start];
        let rest = &after_scheme[path_start..];
        if let Some(at_idx) = authority.rfind('@') {
            let host_part = &authority[at_idx + 1..];
            let user_part = &authority[..at_idx];
            let masked_auth = match user_part.split_once(':') {
                Some((user, _)) if !user.is_empty() => format!("{user}:***"),
                _ => "***:***".to_string(),
            };
            return format!("{scheme}://{masked_auth}@{host_part}{rest}");
        }
    }

    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_rtsp_credentials_properly() {
        let raw = "rtsp://admin:SECRET123@192.168.1.50:554/h264/ch1/main/av_stream";
        assert_eq!(
            mask_rtsp_url(raw),
            "rtsp://admin:***@192.168.1.50:554/h264/ch1/main/av_stream"
        );
    }

    #[test]
    fn masks_rtsp_with_query_and_special_password() {
        let raw = "rtsp://admin:p%40ss%3A123@192.168.1.20:554/cam/realmonitor?channel=1&subtype=0";
        assert_eq!(
            mask_rtsp_url(raw),
            "rtsp://admin:***@192.168.1.20:554/cam/realmonitor?channel=1&subtype=0"
        );
    }

    #[test]
    fn keeps_url_without_credentials() {
        let raw = "rtsp://192.168.1.10:554/stream1";
        assert_eq!(mask_rtsp_url(raw), raw);
    }

    #[test]
    fn masks_malformed_url_fallback() {
        let raw = "rtsp://admin:super@secret@192.168.1.10:554/stream1";
        let masked = mask_rtsp_url(raw);
        assert!(!masked.contains("super@secret"));
        assert!(masked.contains("***"));
    }

    #[test]
    fn debug_impl_never_leaks_password() {
        let cam = Camera {
            id: "abc".into(),
            name: "Garasi".into(),
            group_name: "Rumah".into(),
            brand: "ezviz".into(),
            main_stream_url: "rtsp://admin:MYVERIFCODE@192.168.1.5:554/h264/ch1/main/av_stream"
                .into(),
            sub_stream_url: Some(
                "rtsp://admin:MYVERIFCODE@192.168.1.5:554/h264/ch1/sub/av_stream".into(),
            ),
            enabled: true,
            is_public: false,
            record_enabled: false,
            record_max_mb: 1024,
            face_detect_enabled: false,
            face_detect_interval_secs: 3,
            face_detect_cooldown_secs: 15,
            face_max_events: 200,
            plate_detect_enabled: false,
            plate_detect_interval_secs: 3,
            plate_detect_cooldown_secs: 20,
            plate_max_events: 200,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        };
        let dbg = format!("{cam:?}");
        assert!(!dbg.contains("MYVERIFCODE"));
        assert!(dbg.contains("admin:***"));
    }

    #[test]
    fn validates_rtsp_scheme_and_host() {
        assert!(validate_rtsp_url("http://192.168.1.10/stream").is_err());
        assert!(validate_rtsp_url("rtsp:///stream").is_err());
        assert!(validate_rtsp_url("rtsp://admin:pass@192.168.1.10:554/stream1").is_ok());
        assert!(validate_rtsp_url("rtsps://192.168.1.10:322/stream1").is_ok());
    }
}
