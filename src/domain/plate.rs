use serde::Serialize;

#[derive(Debug, Clone)]
pub struct DetectedPlate {
    pub plate_number: String,
    pub confidence: f32,
    pub crop_jpeg: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct PlateDetectionOutput {
    pub plates: Vec<DetectedPlate>,
    pub annotated_jpeg: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PlateEvent {
    pub id: String,
    pub camera_id: String,
    pub camera_name: String,
    pub plate_number: String,
    pub confidence: f32,
    pub crop_filename: String,
    pub frame_filename: String,
    pub detected_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlateEventResponse {
    pub id: String,
    pub camera_id: String,
    pub camera_name: String,
    pub plate_number: String,
    pub confidence: f32,
    pub crop_filename: String,
    pub frame_filename: String,
    pub crop_url: String,
    pub frame_url: String,
    pub detected_at: String,
}

impl From<&PlateEvent> for PlateEventResponse {
    fn from(ev: &PlateEvent) -> Self {
        Self {
            id: ev.id.clone(),
            camera_id: ev.camera_id.clone(),
            camera_name: ev.camera_name.clone(),
            plate_number: ev.plate_number.clone(),
            confidence: ev.confidence,
            crop_filename: ev.crop_filename.clone(),
            frame_filename: ev.frame_filename.clone(),
            crop_url: format!("/api/plates/image/{}/{}", ev.camera_id, ev.crop_filename),
            frame_url: format!("/api/plates/image/{}/{}", ev.camera_id, ev.frame_filename),
            detected_at: ev.detected_at.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PlateStatsResponse {
    pub total_events: usize,
    pub today_events: usize,
    pub active_plate_cameras: usize,
    pub detector_available: bool,
    pub last_scan_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlateScanResponse {
    pub detected: bool,
    pub plate_count: usize,
    pub plates: Vec<String>,
    pub events: Vec<PlateEventResponse>,
}
