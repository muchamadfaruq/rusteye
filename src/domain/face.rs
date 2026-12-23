use serde::Serialize;

#[derive(Debug, Clone)]
pub struct DetectedFace {
    #[allow(dead_code)]
    pub x: u32,
    #[allow(dead_code)]
    pub y: u32,
    #[allow(dead_code)]
    pub w: u32,
    #[allow(dead_code)]
    pub h: u32,
    pub score: f32,
    pub crop_jpeg: Vec<u8>,
    pub embedding: Vec<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct FaceDetectionOutput {
    pub faces: Vec<DetectedFace>,
    pub annotated_jpeg: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct FaceEvent {
    pub id: String,
    pub camera_id: String,
    pub camera_name: String,
    pub face_count: u32,
    pub confidence: f32,
    pub crop_filename: String,
    pub frame_filename: String,
    pub detected_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FaceEventResponse {
    pub id: String,
    pub camera_id: String,
    pub camera_name: String,
    pub face_count: u32,
    pub confidence: f32,
    pub crop_filename: String,
    pub frame_filename: String,
    pub crop_url: String,
    pub frame_url: String,
    pub detected_at: String,
}

impl From<&FaceEvent> for FaceEventResponse {
    fn from(ev: &FaceEvent) -> Self {
        Self {
            id: ev.id.clone(),
            camera_id: ev.camera_id.clone(),
            camera_name: ev.camera_name.clone(),
            face_count: ev.face_count,
            confidence: ev.confidence,
            crop_filename: ev.crop_filename.clone(),
            frame_filename: ev.frame_filename.clone(),
            crop_url: format!("/api/faces/image/{}/{}", ev.camera_id, ev.crop_filename),
            frame_url: format!("/api/faces/image/{}/{}", ev.camera_id, ev.frame_filename),
            detected_at: ev.detected_at.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FaceStatsResponse {
    pub total_events: usize,
    pub today_events: usize,
    pub active_ai_cameras: usize,
    pub detector_available: bool,
    pub last_scan_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FaceScanResponse {
    pub detected: bool,
    pub face_count: usize,
    pub confidence: Option<f32>,
    pub event: Option<FaceEventResponse>,
}
