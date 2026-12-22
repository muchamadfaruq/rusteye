use serde::Serialize;

#[derive(Debug, Clone)]
pub struct StoredSegment {
    pub filename: String,
    pub size_bytes: u64,
    pub modified_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordingSegment {
    pub camera_id: String,
    pub camera_name: String,
    pub filename: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub stream_url: String,
    pub download_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CameraStorageSummary {
    pub camera_id: String,
    pub camera_name: String,
    pub record_enabled: bool,
    pub max_mb: u64,
    pub used_bytes: u64,
    pub segment_count: usize,
    pub usage_percent: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CleanupReport {
    pub deleted_files: usize,
    pub freed_bytes: u64,
}
