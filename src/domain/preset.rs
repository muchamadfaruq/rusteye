use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::domain::camera::validate_rtsp_url;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Deserialize)]
pub struct PresetUrlParams {
    pub brand: String,
    pub host: String,
    pub port: Option<u16>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub channel: Option<u16>,
    pub custom_main_path: Option<String>,
    pub custom_sub_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BuiltStreamUrls {
    pub main_stream_url: String,
    pub sub_stream_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetMetadata {
    pub id: String,
    pub label: String,
    pub description: String,
    pub default_username: String,
    pub default_port: u16,
    pub password_label: String,
    pub password_placeholder: String,
    pub requires_channel: bool,
    pub supports_custom_path: bool,
    pub example_path: String,
}

/// Strategy trait for brand-specific RTSP URL generation (Open/Closed Principle).
pub trait CameraBrandPreset: Send + Sync {
    fn metadata(&self) -> PresetMetadata;
    fn build_urls(&self, params: &PresetUrlParams) -> AppResult<BuiltStreamUrls>;
}

/// RFC 3986 percent-encoding for RTSP userinfo components.
pub fn encode_rtsp_cred(input: &str) -> String {
    let mut encoded = String::with_capacity(input.len());
    for byte in input.bytes() {
        let is_unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}

fn format_base_authority(params: &PresetUrlParams, default_port: u16, default_user: &str) -> AppResult<String> {
    let host = params.host.trim();
    if host.is_empty() {
        return Err(AppError::Validation(
            "Alamat IP atau hostname kamera wajib diisi".to_string(),
        ));
    }

    let host_part = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };

    let port = params.port.unwrap_or(default_port);
    let user = params
        .username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_user);
    let pass = params.password.as_deref().unwrap_or("");

    let userinfo = if !user.is_empty() && !pass.is_empty() {
        format!("{}:{}@", encode_rtsp_cred(user), encode_rtsp_cred(pass))
    } else if !user.is_empty() {
        format!("{}@", encode_rtsp_cred(user))
    } else if !pass.is_empty() {
        format!(":{}@", encode_rtsp_cred(pass))
    } else {
        String::new()
    };

    Ok(format!("rtsp://{userinfo}{host_part}:{port}"))
}

fn normalize_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    }
}

pub struct EzvizPreset;

impl CameraBrandPreset for EzvizPreset {
    fn metadata(&self) -> PresetMetadata {
        PresetMetadata {
            id: "ezviz".to_string(),
            label: "EZVIZ".to_string(),
            description: "Gunakan username 'admin' dan Verification Code 6 huruf kapital di stiker kamera.".to_string(),
            default_username: "admin".to_string(),
            default_port: 554,
            password_label: "Verification Code".to_string(),
            password_placeholder: "Contoh: ABCDEF".to_string(),
            requires_channel: true,
            supports_custom_path: false,
            example_path: "/h264/ch1/main/av_stream".to_string(),
        }
    }

    fn build_urls(&self, params: &PresetUrlParams) -> AppResult<BuiltStreamUrls> {
        let base = format_base_authority(params, 554, "admin")?;
        let ch = params.channel.unwrap_or(1).max(1);
        let main = validate_rtsp_url(&format!("{base}/h264/ch{ch}/main/av_stream"))?;
        let sub = validate_rtsp_url(&format!("{base}/h264/ch{ch}/sub/av_stream"))?;
        Ok(BuiltStreamUrls {
            main_stream_url: main,
            sub_stream_url: Some(sub),
        })
    }
}

pub struct HikvisionPreset;

impl CameraBrandPreset for HikvisionPreset {
    fn metadata(&self) -> PresetMetadata {
        PresetMetadata {
            id: "hikvision".to_string(),
            label: "Hikvision".to_string(),
            description: "Format ISAPI RTSP standar Hikvision / HiLook (Channel 101 = Main, 102 = Sub).".to_string(),
            default_username: "admin".to_string(),
            default_port: 554,
            password_label: "Password Kamera".to_string(),
            password_placeholder: "Password RTSP / NVR".to_string(),
            requires_channel: true,
            supports_custom_path: false,
            example_path: "/Streaming/Channels/101".to_string(),
        }
    }

    fn build_urls(&self, params: &PresetUrlParams) -> AppResult<BuiltStreamUrls> {
        let base = format_base_authority(params, 554, "admin")?;
        let ch = params.channel.unwrap_or(1).max(1);
        let main = validate_rtsp_url(&format!("{base}/Streaming/Channels/{ch}01"))?;
        let sub = validate_rtsp_url(&format!("{base}/Streaming/Channels/{ch}02"))?;
        Ok(BuiltStreamUrls {
            main_stream_url: main,
            sub_stream_url: Some(sub),
        })
    }
}

pub struct DahuaPreset;

impl CameraBrandPreset for DahuaPreset {
    fn metadata(&self) -> PresetMetadata {
        PresetMetadata {
            id: "dahua".to_string(),
            label: "Dahua / IMOU".to_string(),
            description: "Format realmonitor Dahua / IMOU (subtype=0 untuk Main HD, subtype=1 untuk Sub SD).".to_string(),
            default_username: "admin".to_string(),
            default_port: 554,
            password_label: "Password / Safety Code".to_string(),
            password_placeholder: "Password kamera".to_string(),
            requires_channel: true,
            supports_custom_path: false,
            example_path: "/cam/realmonitor?channel=1&subtype=0".to_string(),
        }
    }

    fn build_urls(&self, params: &PresetUrlParams) -> AppResult<BuiltStreamUrls> {
        let base = format_base_authority(params, 554, "admin")?;
        let ch = params.channel.unwrap_or(1).max(1);
        let main =
            validate_rtsp_url(&format!("{base}/cam/realmonitor?channel={ch}&subtype=0"))?;
        let sub =
            validate_rtsp_url(&format!("{base}/cam/realmonitor?channel={ch}&subtype=1"))?;
        Ok(BuiltStreamUrls {
            main_stream_url: main,
            sub_stream_url: Some(sub),
        })
    }
}

pub struct TapoPreset;

impl CameraBrandPreset for TapoPreset {
    fn metadata(&self) -> PresetMetadata {
        PresetMetadata {
            id: "tapo".to_string(),
            label: "TP-Link Tapo".to_string(),
            description: "Gunakan akun Kamera (Camera Account) yang dibuat di aplikasi Tapo.".to_string(),
            default_username: String::new(),
            default_port: 554,
            password_label: "Password Camera Account".to_string(),
            password_placeholder: "Password akun kamera Tapo".to_string(),
            requires_channel: false,
            supports_custom_path: false,
            example_path: "/stream1".to_string(),
        }
    }

    fn build_urls(&self, params: &PresetUrlParams) -> AppResult<BuiltStreamUrls> {
        let base = format_base_authority(params, 554, "")?;
        let main = validate_rtsp_url(&format!("{base}/stream1"))?;
        let sub = validate_rtsp_url(&format!("{base}/stream2"))?;
        Ok(BuiltStreamUrls {
            main_stream_url: main,
            sub_stream_url: Some(sub),
        })
    }
}

pub struct GenericRtspPreset;

impl CameraBrandPreset for GenericRtspPreset {
    fn metadata(&self) -> PresetMetadata {
        PresetMetadata {
            id: "generic".to_string(),
            label: "Generic RTSP / ONVIF".to_string(),
            description: "Cocok untuk kamera RTSP/ONVIF lain dengan path stream kustom.".to_string(),
            default_username: "admin".to_string(),
            default_port: 554,
            password_label: "Password Kamera".to_string(),
            password_placeholder: "Opsional".to_string(),
            requires_channel: false,
            supports_custom_path: true,
            example_path: "/stream1".to_string(),
        }
    }

    fn build_urls(&self, params: &PresetUrlParams) -> AppResult<BuiltStreamUrls> {
        let base = format_base_authority(params, 554, "")?;
        let main_path = params
            .custom_main_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(normalize_path)
            .unwrap_or_else(|| "/stream1".to_string());

        let main = validate_rtsp_url(&format!("{base}{main_path}"))?;
        let sub = params
            .custom_sub_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(normalize_path)
            .map(|p| validate_rtsp_url(&format!("{base}{p}")))
            .transpose()?;

        Ok(BuiltStreamUrls {
            main_stream_url: main,
            sub_stream_url: sub,
        })
    }
}

#[derive(Clone, Default)]
pub struct BrandPresetRegistry {
    presets: Vec<Arc<dyn CameraBrandPreset>>,
}

impl BrandPresetRegistry {
    pub fn new() -> Self {
        Self {
            presets: Vec::new(),
        }
    }

    pub fn default_registry() -> Self {
        let mut reg = Self::new();
        reg.register(Arc::new(EzvizPreset));
        reg.register(Arc::new(HikvisionPreset));
        reg.register(Arc::new(DahuaPreset));
        reg.register(Arc::new(TapoPreset));
        reg.register(Arc::new(GenericRtspPreset));
        reg
    }

    pub fn register(&mut self, preset: Arc<dyn CameraBrandPreset>) {
        let id = preset.metadata().id;
        self.presets.retain(|p| p.metadata().id != id);
        self.presets.push(preset);
    }

    pub fn list_metadata(&self) -> Vec<PresetMetadata> {
        self.presets.iter().map(|p| p.metadata()).collect()
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn CameraBrandPreset>> {
        let normalized = id.trim().to_ascii_lowercase();
        self.presets
            .iter()
            .find(|p| p.metadata().id.to_ascii_lowercase() == normalized)
            .cloned()
    }

    pub fn has_brand(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    pub fn build_urls(&self, params: &PresetUrlParams) -> AppResult<BuiltStreamUrls> {
        let preset = self.get(&params.brand).ok_or_else(|| {
            AppError::Validation(format!("Preset brand tidak dikenali: '{}'", params.brand))
        })?;
        preset.build_urls(params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CustomBrandPreset;

    impl CameraBrandPreset for CustomBrandPreset {
        fn metadata(&self) -> PresetMetadata {
            PresetMetadata {
                id: "reolink".to_string(),
                label: "Reolink".to_string(),
                description: "Custom brand test".to_string(),
                default_username: "admin".to_string(),
                default_port: 554,
                password_label: "Password".to_string(),
                password_placeholder: "".to_string(),
                requires_channel: true,
                supports_custom_path: false,
                example_path: "/h264Preview_01_main".to_string(),
            }
        }

        fn build_urls(&self, params: &PresetUrlParams) -> AppResult<BuiltStreamUrls> {
            let base = format_base_authority(params, 554, "admin")?;
            let ch = params.channel.unwrap_or(1).max(1);
            Ok(BuiltStreamUrls {
                main_stream_url: format!("{base}/h264Preview_{ch:02}_main"),
                sub_stream_url: Some(format!("{base}/h264Preview_{ch:02}_sub")),
            })
        }
    }

    #[test]
    fn builds_ezviz_urls() {
        let reg = BrandPresetRegistry::default_registry();
        let urls = reg
            .build_urls(&PresetUrlParams {
                brand: "ezviz".into(),
                host: "192.168.1.50".into(),
                port: None,
                username: None,
                password: Some("ABCDEF".into()),
                channel: Some(1),
                custom_main_path: None,
                custom_sub_path: None,
            })
            .unwrap();
        assert_eq!(
            urls.main_stream_url,
            "rtsp://admin:ABCDEF@192.168.1.50:554/h264/ch1/main/av_stream"
        );
        assert_eq!(
            urls.sub_stream_url.as_deref(),
            Some("rtsp://admin:ABCDEF@192.168.1.50:554/h264/ch1/sub/av_stream")
        );
    }

    #[test]
    fn builds_hikvision_dahua_tapo_and_generic_urls() {
        let reg = BrandPresetRegistry::default_registry();

        let hik = reg
            .build_urls(&PresetUrlParams {
                brand: "hikvision".into(),
                host: "192.168.1.10".into(),
                port: Some(8554),
                username: Some("admin".into()),
                password: Some("p@ss:1".into()),
                channel: Some(2),
                custom_main_path: None,
                custom_sub_path: None,
            })
            .unwrap();
        assert_eq!(
            hik.main_stream_url,
            "rtsp://admin:p%40ss%3A1@192.168.1.10:8554/Streaming/Channels/201"
        );
        assert_eq!(
            hik.sub_stream_url.as_deref(),
            Some("rtsp://admin:p%40ss%3A1@192.168.1.10:8554/Streaming/Channels/202")
        );

        let dahua = reg
            .build_urls(&PresetUrlParams {
                brand: "dahua".into(),
                host: "192.168.1.11".into(),
                port: None,
                username: Some("admin".into()),
                password: Some("pass".into()),
                channel: Some(1),
                custom_main_path: None,
                custom_sub_path: None,
            })
            .unwrap();
        assert_eq!(
            dahua.main_stream_url,
            "rtsp://admin:pass@192.168.1.11:554/cam/realmonitor?channel=1&subtype=0"
        );

        let tapo = reg
            .build_urls(&PresetUrlParams {
                brand: "tapo".into(),
                host: "192.168.1.12".into(),
                port: None,
                username: Some("tapocam".into()),
                password: Some("tapopass".into()),
                channel: None,
                custom_main_path: None,
                custom_sub_path: None,
            })
            .unwrap();
        assert_eq!(
            tapo.main_stream_url,
            "rtsp://tapocam:tapopass@192.168.1.12:554/stream1"
        );
        assert_eq!(
            tapo.sub_stream_url.as_deref(),
            Some("rtsp://tapocam:tapopass@192.168.1.12:554/stream2")
        );

        let gen = reg
            .build_urls(&PresetUrlParams {
                brand: "generic".into(),
                host: "192.168.1.13".into(),
                port: None,
                username: None,
                password: None,
                channel: None,
                custom_main_path: Some("live/main".into()),
                custom_sub_path: None,
            })
            .unwrap();
        assert_eq!(gen.main_stream_url, "rtsp://192.168.1.13:554/live/main");
        assert!(gen.sub_stream_url.is_none());
    }

    #[test]
    fn supports_registering_custom_brand_preset_ocp() {
        let mut reg = BrandPresetRegistry::default_registry();
        reg.register(Arc::new(CustomBrandPreset));
        let built = reg
            .build_urls(&PresetUrlParams {
                brand: "reolink".into(),
                host: "192.168.1.77".into(),
                port: None,
                username: Some("admin".into()),
                password: Some("pw".into()),
                channel: Some(1),
                custom_main_path: None,
                custom_sub_path: None,
            })
            .unwrap();
        assert_eq!(
            built.main_stream_url,
            "rtsp://admin:pw@192.168.1.77:554/h264Preview_01_main"
        );
    }
}
