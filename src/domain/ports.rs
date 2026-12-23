use std::collections::HashSet;
use std::path::PathBuf;

use async_trait::async_trait;
use bytes::Bytes;
use http::Method;
use serde::Serialize;

use crate::domain::auth::{MediaMtxAuthRequest, SessionUser};
use crate::domain::camera::Camera;
use crate::domain::face::FaceDetectionOutput;
use crate::domain::plate::PlateDetectionOutput;
use crate::domain::probe::ProbeResult;
use crate::domain::recording::{CleanupReport, StoredSegment};
use crate::error::AppResult;

#[derive(Debug, Clone, Default, Serialize)]
pub struct SyncReport {
    pub synced: usize,
    pub removed: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ProxiedResponse {
    pub status: u16,
    pub content_type: Option<String>,
    pub location: Option<String>,
    pub link: Option<String>,
    pub cache_control: Option<String>,
    pub body: Bytes,
}

/// Manages camera path synchronization on the external media relay (ISP).
#[async_trait]
pub trait RelaySync: Send + Sync {
    async fn upsert_camera(&self, camera: &Camera) -> AppResult<()>;
    async fn remove_camera(&self, camera_id: &str) -> AppResult<()>;
    async fn sync_all(&self, cameras: &[Camera]) -> AppResult<SyncReport>;
    async fn health_check(&self) -> bool;
}

/// Proxies WHEP (WebRTC) and HLS media endpoints through the backend (ISP).
#[async_trait]
pub trait RelayProxy: Send + Sync {
    async fn proxy_whep_offer(
        &self,
        path: &str,
        token: &str,
        sdp_offer: Bytes,
    ) -> AppResult<ProxiedResponse>;

    async fn proxy_whep_session(
        &self,
        method: Method,
        path: &str,
        session_id: &str,
        token: &str,
        content_type: Option<String>,
        body: Bytes,
    ) -> AppResult<ProxiedResponse>;

    async fn proxy_hls(
        &self,
        path: &str,
        file: &str,
        raw_query: Option<&str>,
        token: &str,
    ) -> AppResult<ProxiedResponse>;
}

/// Probes an RTSP stream to inspect connectivity, codec, resolution, and FPS (ISP).
#[async_trait]
pub trait StreamProber: Send + Sync {
    async fn probe(&self, rtsp_url: &str) -> AppResult<ProbeResult>;
}

/// Captures JPEG frame(s) from a stream (ISP).
#[async_trait]
pub trait SnapshotCapturer: Send + Sync {
    async fn capture_jpeg(&self, rtsp_url: &str) -> AppResult<Vec<u8>>;
    async fn capture_burst_jpegs(
        &self,
        stream_url: &str,
        max_frames: u8,
        fps: f32,
    ) -> AppResult<Vec<Vec<u8>>> {
        let _ = (max_frames, fps);
        let single = self.capture_jpeg(stream_url).await?;
        Ok(vec![single])
    }
}

/// Generates a lightweight JPEG thumbnail image from a recorded video file (ISP).
#[async_trait]
pub trait ThumbnailGenerator: Send + Sync {
    async fn generate_thumbnail(
        &self,
        video_path: &std::path::Path,
        output_path: &std::path::Path,
    ) -> AppResult<()>;
}

/// Exports a trimmed MP4 clip from a recorded segment using stream copy without re-encoding (ISP).
#[async_trait]
pub trait ClipExporter: Send + Sync {
    async fn export_clip(
        &self,
        video_path: &std::path::Path,
        start_secs: f64,
        duration_secs: f64,
    ) -> AppResult<Vec<u8>>;
}

/// Handles admin authentication, session cookies, and MediaMTX stream authorization.
pub trait AuthService: Send + Sync {
    fn verify_admin_password(&self, candidate: &str) -> bool;
    fn create_session_token(&self) -> AppResult<(String, i64)>;
    fn verify_session_token(&self, token: &str) -> Option<SessionUser>;
    fn create_stream_token(&self, path: &str, ttl_secs: u64) -> AppResult<String>;
    fn verify_stream_token(&self, token: &str, expected_path: &str) -> bool;
    fn authorize_mediamtx(&self, req: &MediaMtxAuthRequest) -> bool;
}

/// Manages stored camera recording files and per-camera size-based auto-pruning (ISP).
#[async_trait]
pub trait RecordingStore: Send + Sync {
    async fn list_segments(&self, camera_id: &str) -> AppResult<Vec<StoredSegment>>;
    async fn resolve_segment_path(&self, camera_id: &str, filename: &str) -> AppResult<PathBuf>;
    async fn delete_segment(&self, camera_id: &str, filename: &str) -> AppResult<u64>;
    async fn enforce_quota(
        &self,
        camera_id: &str,
        max_bytes: u64,
        pinned_filenames: &HashSet<String>,
    ) -> AppResult<CleanupReport>;
}

/// Detects human faces inside a JPEG frame (ISP).
#[async_trait]
pub trait FaceDetector: Send + Sync {
    async fn detect_faces(&self, jpeg_bytes: &[u8]) -> AppResult<FaceDetectionOutput>;
    async fn detect_faces_for_camera(
        &self,
        _camera_id: &str,
        jpeg_bytes: &[u8],
        _motion_check: bool,
    ) -> AppResult<FaceDetectionOutput> {
        self.detect_faces(jpeg_bytes).await
    }
    async fn is_available(&self) -> bool;
}

/// Stores and serves cropped face snapshots and annotated detection frames (ISP).
#[async_trait]
pub trait FaceImageStore: Send + Sync {
    async fn save_images(
        &self,
        camera_id: &str,
        crop_filename: &str,
        crop_jpeg: &[u8],
        frame_filename: &str,
        frame_jpeg: &[u8],
    ) -> AppResult<()>;
    async fn resolve_image_path(&self, camera_id: &str, filename: &str) -> AppResult<PathBuf>;
    async fn delete_images(&self, camera_id: &str, filenames: &[String]) -> AppResult<()>;
}

/// Detects vehicle license plates inside a JPEG frame (ISP).
#[async_trait]
pub trait PlateDetector: Send + Sync {
    async fn detect_plates_for_camera(
        &self,
        camera_id: &str,
        jpeg_bytes: &[u8],
        motion_check: bool,
    ) -> AppResult<PlateDetectionOutput>;
    async fn is_available(&self) -> bool;
}

/// Stores and serves cropped license plate snapshots and annotated detection frames (ISP).
#[async_trait]
pub trait PlateImageStore: Send + Sync {
    async fn save_images(
        &self,
        camera_id: &str,
        crop_filename: &str,
        crop_jpeg: &[u8],
        frame_filename: &str,
        frame_jpeg: &[u8],
    ) -> AppResult<()>;
    async fn resolve_image_path(&self, camera_id: &str, filename: &str) -> AppResult<PathBuf>;
    async fn delete_images(&self, camera_id: &str, filenames: &[String]) -> AppResult<()>;
}
