use async_trait::async_trait;

use crate::domain::{RecordingFilter, RecordingSegmentRecord};
use crate::error::AppResult;

#[async_trait]
pub trait RecordingSegmentRepository: Send + Sync {
    async fn upsert_segments_batch(&self, segments: &[RecordingSegmentRecord]) -> AppResult<()>;
    async fn list_segments_filtered(
        &self,
        camera_id: &str,
        filter: &RecordingFilter,
    ) -> AppResult<Vec<RecordingSegmentRecord>>;
    async fn delete_by_filename(&self, camera_id: &str, filename: &str) -> AppResult<()>;
    async fn prune_missing_filenames(
        &self,
        camera_id: &str,
        existing_filenames: &[String],
    ) -> AppResult<usize>;
    async fn camera_storage_stats(&self, camera_id: &str) -> AppResult<(u64, usize)>;
    async fn find_segment_at(
        &self,
        camera_id: &str,
        timestamp: &str,
    ) -> AppResult<Option<RecordingSegmentRecord>>;
    async fn set_pinned(&self, camera_id: &str, filename: &str, pinned: bool) -> AppResult<bool>;
    async fn list_pinned_filenames(&self, camera_id: &str) -> AppResult<Vec<String>>;
}
