use std::fmt;

use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};

#[derive(Clone)]
pub struct AppConfig {
    pub bind_addr: String,
    pub database_url: String,
    pub admin_password: String,
    pub session_secret: String,
    pub mediamtx_internal_secret: String,
    pub cookie_secure: bool,
    pub session_ttl_secs: u64,
    pub mediamtx_api_url: String,
    pub mediamtx_whep_url: String,
    pub mediamtx_hls_url: String,
    pub static_dir: String,
    pub recordings_dir: String,
    pub faces_dir: String,
    pub face_model_path: String,
    pub face_script_path: String,
    pub face_score_threshold: f32,
    pub probe_timeout_secs: u64,
    pub snapshot_timeout_secs: u64,
}

impl fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppConfig")
            .field("bind_addr", &self.bind_addr)
            .field("database_url", &self.database_url)
            .field("admin_password", &"***")
            .field("session_secret", &"***")
            .field("mediamtx_internal_secret", &"***")
            .field("cookie_secure", &self.cookie_secure)
            .field("session_ttl_secs", &self.session_ttl_secs)
            .field("mediamtx_api_url", &self.mediamtx_api_url)
            .field("mediamtx_whep_url", &self.mediamtx_whep_url)
            .field("mediamtx_hls_url", &self.mediamtx_hls_url)
            .field("static_dir", &self.static_dir)
            .field("recordings_dir", &self.recordings_dir)
            .field("faces_dir", &self.faces_dir)
            .field("face_model_path", &self.face_model_path)
            .field("face_script_path", &self.face_script_path)
            .field("face_score_threshold", &self.face_score_threshold)
            .field("probe_timeout_secs", &self.probe_timeout_secs)
            .field("snapshot_timeout_secs", &self.snapshot_timeout_secs)
            .finish()
    }
}

impl AppConfig {
    pub fn from_env() -> AppResult<Self> {
        dotenvy::dotenv().ok();

        let admin_password = std::env::var("ADMIN_PASSWORD")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                AppError::Internal(
                    "Environment variable ADMIN_PASSWORD wajib diisi dan tidak boleh kosong"
                        .to_string(),
                )
            })?;

        let session_secret = std::env::var("SESSION_SECRET")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                let mut bytes = [0u8; 32];
                rand::thread_rng().fill_bytes(&mut bytes);
                hex::encode(bytes)
            });

        let mediamtx_internal_secret = std::env::var("MEDIAMTX_INTERNAL_SECRET")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                let mut hasher = Sha256::new();
                hasher.update(b"rusteye-mediamtx-internal:");
                hasher.update(session_secret.as_bytes());
                hex::encode(hasher.finalize())
            });

        let cookie_secure = std::env::var("COOKIE_SECURE")
            .ok()
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);

        let session_ttl_hours = parse_u64_env("SESSION_TTL_HOURS", 168)?;
        let session_ttl_secs = session_ttl_hours.max(1).saturating_mul(3600);

        let face_score_threshold = std::env::var("FACE_SCORE_THRESHOLD")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .map(|v| v.clamp(0.3, 0.98))
            .unwrap_or(0.55);

        Ok(Self {
            bind_addr: env_or_default("BIND_ADDR", "0.0.0.0:8080"),
            database_url: env_or_default("DATABASE_URL", "sqlite:data/rusteye.db?mode=rwc"),
            admin_password,
            session_secret,
            mediamtx_internal_secret,
            cookie_secure,
            session_ttl_secs,
            mediamtx_api_url: trim_trailing_slash(&env_or_default(
                "MEDIAMTX_API_URL",
                "http://mediamtx:9997",
            )),
            mediamtx_whep_url: trim_trailing_slash(&env_or_default(
                "MEDIAMTX_WHEP_URL",
                "http://mediamtx:8889",
            )),
            mediamtx_hls_url: trim_trailing_slash(&env_or_default(
                "MEDIAMTX_HLS_URL",
                "http://mediamtx:8888",
            )),
            static_dir: env_or_default("STATIC_DIR", "static"),
            recordings_dir: env_or_default("RECORDINGS_DIR", "recordings"),
            faces_dir: env_or_default("FACES_DIR", "faces"),
            face_model_path: env_or_default(
                "FACE_MODEL_PATH",
                "models/face_detection_yunet_2023mar.onnx",
            ),
            face_script_path: env_or_default("FACE_SCRIPT_PATH", "scripts/detect_faces.py"),
            face_score_threshold,
            probe_timeout_secs: parse_u64_env("PROBE_TIMEOUT_SECS", 10)?.max(2),
            snapshot_timeout_secs: parse_u64_env("SNAPSHOT_TIMEOUT_SECS", 12)?.max(2),
        })
    }
}

fn env_or_default(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn parse_u64_env(key: &str, default: u64) -> AppResult<u64> {
    match std::env::var(key) {
        Ok(raw) if !raw.trim().is_empty() => raw.trim().parse::<u64>().map_err(|_| {
            AppError::Internal(format!("Nilai env {key} harus berupa angka bulat positif"))
        }),
        _ => Ok(default),
    }
}

fn trim_trailing_slash(url: &str) -> String {
    url.trim_end_matches('/').to_string()
}
