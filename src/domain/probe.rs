use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeResult {
    pub online: bool,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f32>,
    pub latency_ms: u64,
    pub webrtc_compatible: bool,
    pub hint: Option<String>,
    pub error: Option<String>,
}

impl ProbeResult {
    pub fn offline(latency_ms: u64, error: String) -> Self {
        Self {
            online: false,
            video_codec: None,
            audio_codec: None,
            width: None,
            height: None,
            fps: None,
            latency_ms,
            webrtc_compatible: false,
            hint: None,
            error: Some(error),
        }
    }
}
