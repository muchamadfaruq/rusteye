use serde::Serialize;

#[derive(Debug, Clone)]
pub struct StoredSegment {
    pub filename: String,
    pub size_bytes: u64,
    pub start_time: String,
    pub end_time: String,
    pub duration_secs: f64,
}

#[derive(Debug, Clone)]
pub struct RecordingSegmentRecord {
    pub id: String,
    pub camera_id: String,
    pub filename: String,
    pub start_time: String,
    pub end_time: String,
    pub duration_secs: f64,
    pub size_bytes: u64,
    pub is_pinned: bool,
    pub thumbnail_path: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct RecordingFilter {
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordingSegment {
    pub id: String,
    pub camera_id: String,
    pub camera_name: String,
    pub filename: String,
    pub size_bytes: u64,
    pub start_time: String,
    pub end_time: String,
    pub duration_secs: f64,
    pub is_pinned: bool,
    pub modified_at: String,
    pub stream_url: String,
    pub download_url: String,
    pub thumbnail_url: String,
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

#[derive(Debug, Clone, Serialize)]
pub struct RecordingMatch {
    pub segment: RecordingSegment,
    pub offset_secs: f64,
    pub preroll_secs: f64,
}
