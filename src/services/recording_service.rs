use std::path::PathBuf;
use std::sync::Arc;

use crate::domain::{CameraStorageSummary, CleanupReport, RecordingSegment, RecordingStore};
use crate::error::{AppError, AppResult};
use crate::repositories::CameraReader;

const BYTES_PER_MB: u64 = 1024 * 1024;

#[derive(Clone)]
pub struct RecordingService {
    reader: Arc<dyn CameraReader>,
    store: Arc<dyn RecordingStore>,
}

impl RecordingService {
    pub fn new(reader: Arc<dyn CameraReader>, store: Arc<dyn RecordingStore>) -> Self {
        Self { reader, store }
    }

    pub async fn list_storage_summaries(&self) -> AppResult<Vec<CameraStorageSummary>> {
        let cameras = self.reader.list_all().await?;
        let mut summaries = Vec::with_capacity(cameras.len());

        for cam in cameras {
            let segments = self.store.list_segments(&cam.id).await.unwrap_or_default();
            let used_bytes: u64 = segments.iter().map(|s| s.size_bytes).sum();
            let max_bytes = cam.record_max_mb.saturating_mul(BYTES_PER_MB).max(1);
            let usage_percent = ((used_bytes as f64 / max_bytes as f64) * 100.0).min(100.0) as f32;

            summaries.push(CameraStorageSummary {
                camera_id: cam.id,
                camera_name: cam.name,
                record_enabled: cam.record_enabled,
                max_mb: cam.record_max_mb,
                used_bytes,
                segment_count: segments.len(),
                usage_percent: (usage_percent * 10.0).round() / 10.0,
            });
        }

        Ok(summaries)
    }

    pub async fn list_camera_recordings(&self, camera_id: &str) -> AppResult<Vec<RecordingSegment>> {
        let camera = self
            .reader
            .find_by_id(camera_id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;

        let segments = self.store.list_segments(&camera.id).await?;
        Ok(segments
            .into_iter()
            .map(|seg| RecordingSegment {
                stream_url: format!("/api/recordings/{}/{}", camera.id, seg.filename),
                download_url: format!("/api/recordings/{}/{}?download=1", camera.id, seg.filename),
                camera_id: camera.id.clone(),
                camera_name: camera.name.clone(),
                filename: seg.filename,
                size_bytes: seg.size_bytes,
                modified_at: seg.modified_at,
            })
            .collect())
    }

    pub async fn resolve_segment_file(
        &self,
        camera_id: &str,
        filename: &str,
    ) -> AppResult<PathBuf> {
        let _camera = self
            .reader
            .find_by_id(camera_id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;
        self.store.resolve_segment_path(camera_id, filename).await
    }

    pub async fn delete_recording(&self, camera_id: &str, filename: &str) -> AppResult<u64> {
        let _camera = self
            .reader
            .find_by_id(camera_id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;
        self.store.delete_segment(camera_id, filename).await
    }

    pub async fn enforce_all_quotas(&self) -> AppResult<CleanupReport> {
        let cameras = self.reader.list_all().await?;
        let mut total = CleanupReport::default();

        for cam in cameras {
            let max_bytes = cam.record_max_mb.saturating_mul(BYTES_PER_MB);
            if let Ok(rep) = self.store.enforce_quota(&cam.id, max_bytes).await {
                total.deleted_files += rep.deleted_files;
                total.freed_bytes += rep.freed_bytes;
            }
        }

        Ok(total)
    }
}
