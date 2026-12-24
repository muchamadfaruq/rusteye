use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::{
    CameraStorageSummary, CleanupReport, ClipExporter, RecordingFilter, RecordingMatch,
    RecordingSegment, RecordingSegmentRecord, RecordingStore, ThumbnailGenerator,
};
use crate::error::{AppError, AppResult};
use crate::repositories::{CameraReader, RecordingSegmentRepository};

const BYTES_PER_MB: u64 = 1024 * 1024;

#[derive(Clone)]
pub struct RecordingService {
    reader: Arc<dyn CameraReader>,
    segment_repo: Arc<dyn RecordingSegmentRepository>,
    store: Arc<dyn RecordingStore>,
    thumbnail_gen: Arc<dyn ThumbnailGenerator>,
    clip_exporter: Arc<dyn ClipExporter>,
}

impl RecordingService {
    pub fn new(
        reader: Arc<dyn CameraReader>,
        segment_repo: Arc<dyn RecordingSegmentRepository>,
        store: Arc<dyn RecordingStore>,
        thumbnail_gen: Arc<dyn ThumbnailGenerator>,
        clip_exporter: Arc<dyn ClipExporter>,
    ) -> Self {
        Self {
            reader,
            segment_repo,
            store,
            thumbnail_gen,
            clip_exporter,
        }
    }

    pub async fn sync_camera_index(&self, camera_id: &str) -> AppResult<usize> {
        let segments = self.store.list_segments(camera_id).await?;
        let now = Utc::now().to_rfc3339();
        let mut filenames = Vec::with_capacity(segments.len());
        let mut records = Vec::with_capacity(segments.len());

        for seg in segments {
            filenames.push(seg.filename.clone());
            records.push(RecordingSegmentRecord {
                id: Uuid::new_v4().simple().to_string(),
                camera_id: camera_id.to_string(),
                filename: seg.filename,
                start_time: seg.start_time,
                end_time: seg.end_time,
                duration_secs: seg.duration_secs,
                size_bytes: seg.size_bytes,
                is_pinned: false,
                thumbnail_path: None,
                created_at: now.clone(),
            });
        }

        self.segment_repo.upsert_segments_batch(&records).await?;

        let _ = self
            .segment_repo
            .prune_missing_filenames(camera_id, &filenames)
            .await;

        Ok(filenames.len())
    }

    pub async fn list_storage_summaries(&self) -> AppResult<Vec<CameraStorageSummary>> {
        let cameras = self.reader.list_all().await?;
        let mut summaries = Vec::with_capacity(cameras.len());

        for cam in cameras {
            let (used_bytes, segment_count) = self
                .segment_repo
                .camera_storage_stats(&cam.id)
                .await
                .unwrap_or((0, 0));
            let max_bytes = cam.record_max_mb.saturating_mul(BYTES_PER_MB).max(1);
            let usage_percent = ((used_bytes as f64 / max_bytes as f64) * 100.0).min(100.0) as f32;

            summaries.push(CameraStorageSummary {
                camera_id: cam.id,
                camera_name: cam.name,
                record_enabled: cam.record_enabled,
                max_mb: cam.record_max_mb,
                used_bytes,
                segment_count,
                usage_percent: (usage_percent * 10.0).round() / 10.0,
            });
        }

        Ok(summaries)
    }

    pub async fn list_camera_recordings(
        &self,
        camera_id: &str,
        filter: RecordingFilter,
    ) -> AppResult<Vec<RecordingSegment>> {
        let camera = self
            .reader
            .find_by_id(camera_id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;

        let mut records = self
            .segment_repo
            .list_segments_filtered(&camera.id, &filter)
            .await?;

        // Only run on-demand sync if index is completely empty (initial boot before first 60s tick)
        if records.is_empty() && filter.from.is_none() && filter.to.is_none() && filter.offset == 0 {
            let _ = self.sync_camera_index(&camera.id).await;
            records = self
                .segment_repo
                .list_segments_filtered(&camera.id, &filter)
                .await?;
        }

        Ok(records
            .into_iter()
            .map(|rec| RecordingSegment {
                stream_url: format!("/api/recordings/{}/{}", camera.id, rec.filename),
                download_url: format!("/api/recordings/{}/{}?download=1", camera.id, rec.filename),
                thumbnail_url: format!("/api/recordings/thumb/{}/{}", camera.id, rec.filename),
                id: rec.id,
                camera_id: camera.id.clone(),
                camera_name: camera.name.clone(),
                filename: rec.filename,
                size_bytes: rec.size_bytes,
                start_time: rec.start_time,
                end_time: rec.end_time.clone(),
                duration_secs: rec.duration_secs,
                is_pinned: rec.is_pinned,
                modified_at: rec.end_time,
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
        let freed = self.store.delete_segment(camera_id, filename).await?;
        let _ = self
            .segment_repo
            .delete_by_filename(camera_id, filename)
            .await;
        Ok(freed)
    }

    pub async fn enforce_all_quotas(&self) -> AppResult<CleanupReport> {
        let cameras = self.reader.list_all().await?;
        let mut total = CleanupReport::default();

        for cam in cameras {
            let max_bytes = cam.record_max_mb.saturating_mul(BYTES_PER_MB);
            let pinned: HashSet<String> = self
                .segment_repo
                .list_pinned_filenames(&cam.id)
                .await
                .unwrap_or_default()
                .into_iter()
                .collect();
            if let Ok(rep) = self.store.enforce_quota(&cam.id, max_bytes, &pinned).await {
                total.deleted_files += rep.deleted_files;
                total.freed_bytes += rep.freed_bytes;
            }
            let _ = self.sync_camera_index(&cam.id).await;
        }

        Ok(total)
    }

    pub async fn set_recording_pinned(
        &self,
        camera_id: &str,
        filename: &str,
        pinned: bool,
    ) -> AppResult<bool> {
        let _camera = self
            .reader
            .find_by_id(camera_id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;
        let _ = self.sync_camera_index(camera_id).await;
        let updated = self
            .segment_repo
            .set_pinned(camera_id, filename, pinned)
            .await?;
        if !updated {
            return Err(AppError::NotFound(
                "Segmen rekaman tidak ditemukan".to_string(),
            ));
        }
        Ok(pinned)
    }

    pub async fn get_or_generate_thumbnail(
        &self,
        camera_id: &str,
        filename: &str,
    ) -> AppResult<PathBuf> {
        let video_path = self.resolve_segment_file(camera_id, filename).await?;
        let thumb_path = video_path.with_extension("mp4.jpg");
        if thumb_path.is_file() {
            return Ok(thumb_path);
        }

        self.thumbnail_gen
            .generate_thumbnail(&video_path, &thumb_path)
            .await?;
        Ok(thumb_path)
    }

    pub async fn export_recording_clip(
        &self,
        camera_id: &str,
        filename: &str,
        start_secs: f64,
        duration_secs: f64,
    ) -> AppResult<(Vec<u8>, String)> {
        let video_path = self.resolve_segment_file(camera_id, filename).await?;
        let start = start_secs.max(0.0);
        let dur = duration_secs.clamp(5.0, 300.0);
        let bytes = self
            .clip_exporter
            .export_clip(&video_path, start, dur)
            .await?;
        let clean_name = filename.replace('/', "_");
        let clip_name = format!(
            "clip_{}s_{}s_{clean_name}",
            start.round() as u64,
            dur.round() as u64
        );
        Ok((bytes, clip_name))
    }

    pub async fn find_recording_for_timestamp(
        &self,
        camera_id: &str,
        timestamp: &str,
    ) -> AppResult<Option<RecordingMatch>> {
        let camera = self
            .reader
            .find_by_id(camera_id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;

        let target_dt = DateTime::parse_from_rfc3339(timestamp)
            .map(|dt| dt.with_timezone(&Utc))
            .map_err(|_| AppError::Validation("Format timestamp RFC3339 tidak valid".to_string()))?;
        let target_rfc3339 = target_dt.to_rfc3339();

        let _ = self.sync_camera_index(&camera.id).await;
        let Some(rec) = self
            .segment_repo
            .find_segment_at(&camera.id, &target_rfc3339)
            .await?
        else {
            return Ok(None);
        };

        let offset_secs = DateTime::parse_from_rfc3339(&rec.start_time)
            .map(|start| {
                let start_utc = start.with_timezone(&Utc);
                (target_dt - start_utc).num_milliseconds().max(0) as f64 / 1000.0
            })
            .unwrap_or(0.0);
        let preroll_secs = (offset_secs - 5.0).max(0.0);

        let segment = RecordingSegment {
            stream_url: format!("/api/recordings/{}/{}", camera.id, rec.filename),
            download_url: format!("/api/recordings/{}/{}?download=1", camera.id, rec.filename),
            thumbnail_url: format!("/api/recordings/thumb/{}/{}", camera.id, rec.filename),
            id: rec.id,
            camera_id: camera.id,
            camera_name: camera.name,
            filename: rec.filename,
            size_bytes: rec.size_bytes,
            start_time: rec.start_time,
            end_time: rec.end_time.clone(),
            duration_secs: rec.duration_secs,
            is_pinned: rec.is_pinned,
            modified_at: rec.end_time,
        };

        Ok(Some(RecordingMatch {
            segment,
            offset_secs,
            preroll_secs,
        }))
    }
}
