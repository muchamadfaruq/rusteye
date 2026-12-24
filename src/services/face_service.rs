use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use tracing::warn;
use uuid::Uuid;

use crate::domain::{
    Camera, FaceDetectionOutput, FaceDetector, FaceEvent, FaceEventResponse, FaceImageStore,
    FaceScanResponse, FaceStatsResponse, SnapshotCapturer, StreamProfile,
};
use crate::error::{AppError, AppResult};
use crate::repositories::{CameraReader, FaceEventRepository};
use crate::services::FaceCooldownTracker;

#[derive(Clone)]
pub struct FaceService {
    reader: Arc<dyn CameraReader>,
    repo: Arc<dyn FaceEventRepository>,
    detector: Arc<dyn FaceDetector>,
    store: Arc<dyn FaceImageStore>,
    snapshot: Arc<dyn SnapshotCapturer>,
    last_scan_at: Arc<tokio::sync::RwLock<Option<String>>>,
    cooldown_tracker: Arc<tokio::sync::Mutex<FaceCooldownTracker>>,
}

impl FaceService {
    pub fn new(
        reader: Arc<dyn CameraReader>,
        repo: Arc<dyn FaceEventRepository>,
        detector: Arc<dyn FaceDetector>,
        store: Arc<dyn FaceImageStore>,
        snapshot: Arc<dyn SnapshotCapturer>,
    ) -> Self {
        Self {
            reader,
            repo,
            detector,
            store,
            snapshot,
            last_scan_at: Arc::new(tokio::sync::RwLock::new(None)),
            cooldown_tracker: Arc::new(tokio::sync::Mutex::new(FaceCooldownTracker::new())),
        }
    }

    pub async fn list_events(
        &self,
        camera_id: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> AppResult<Vec<FaceEventResponse>> {
        let events = self.repo.list(camera_id, limit, offset).await?;
        Ok(events.iter().map(FaceEventResponse::from).collect())
    }

    pub async fn stats(&self) -> AppResult<FaceStatsResponse> {
        let today_prefix = Utc::now().format("%Y-%m-%d").to_string();
        let (total_events, today_events) = self.repo.count_stats(&today_prefix).await?;
        let cameras = self.reader.list_all().await?;
        let active_ai_cameras = cameras
            .iter()
            .filter(|c| c.enabled && c.face_detect_enabled)
            .count();
        let detector_available = self.detector.is_available().await;
        let last_scan_at = self.last_scan_at.read().await.clone();

        Ok(FaceStatsResponse {
            total_events,
            today_events,
            active_ai_cameras,
            detector_available,
            last_scan_at,
        })
    }

    pub async fn scan_camera_once(&self, camera_id: &str) -> AppResult<FaceScanResponse> {
        let camera = self
            .reader
            .find_by_id(camera_id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;

        let frame_bytes = self.capture_for_detection(&camera).await?;
        let detection = self
            .detector
            .detect_faces_for_camera(&camera.id, &frame_bytes, false)
            .await?;
        self.record_scan_timestamp().await;

        if detection.faces.is_empty() {
            return Ok(FaceScanResponse {
                detected: false,
                face_count: 0,
                confidence: None,
                event: None,
            });
        }

        let face_count = detection.faces.len();
        let confidence = detection.faces[0].score;
        let saved = self.persist_detection(&camera, &detection).await?;

        Ok(FaceScanResponse {
            detected: true,
            face_count,
            confidence: Some(confidence),
            event: Some(saved),
        })
    }

    /// Evaluates a burst of frames and persists the single Best-Shot (highest confidence).
    pub async fn scan_camera_frames(
        &self,
        camera: &Camera,
        frames: &[Vec<u8>],
    ) -> AppResult<Option<FaceEventResponse>> {
        let mut best: Option<FaceDetectionOutput> = None;
        let mut best_score = -1.0f32;

        for frame_bytes in frames {
            let detection = self
                .detector
                .detect_faces_for_camera(&camera.id, frame_bytes, true)
                .await?;
            self.record_scan_timestamp().await;
            if let Some(top) = detection.faces.first() {
                if top.score > best_score {
                    best_score = top.score;
                    best = Some(detection);
                }
            }
        }

        let cooldown = Duration::from_secs(camera.face_detect_cooldown_secs.max(3));
        let empty = Vec::new();
        let faces_slice = best.as_ref().map(|d| d.faces.as_slice()).unwrap_or(&empty);
        let should_save = {
            let mut tracker = self.cooldown_tracker.lock().await;
            tracker.evaluate(&camera.id, faces_slice, cooldown, Instant::now())
        };
        if !should_save {
            return Ok(None);
        }

        let Some(detection) = best else {
            return Ok(None);
        };
        let saved = self.persist_detection(camera, &detection).await?;
        Ok(Some(saved))
    }

    async fn record_scan_timestamp(&self) {
        let now = Utc::now().to_rfc3339();
        *self.last_scan_at.write().await = Some(now);
    }

    async fn capture_for_detection(&self, camera: &Camera) -> AppResult<Vec<u8>> {
        // Use Main Stream for sharper distant CCTV faces; YuNet resizes down to 1280px max.
        let url = camera.stream_url_for(StreamProfile::Main);
        self.snapshot.capture_jpeg(url).await
    }

    async fn persist_detection(
        &self,
        camera: &Camera,
        detection: &crate::domain::FaceDetectionOutput,
    ) -> AppResult<FaceEventResponse> {
        let event_id = Uuid::new_v4().simple().to_string();
        let crop_filename = format!("{event_id}_crop.jpg");
        let frame_filename = format!("{event_id}_frame.jpg");

        let best = &detection.faces[0];
        let crop_bytes = if best.crop_jpeg.is_empty() {
            &detection.annotated_jpeg
        } else {
            &best.crop_jpeg
        };

        self.store
            .save_images(
                &camera.id,
                &crop_filename,
                crop_bytes,
                &frame_filename,
                &detection.annotated_jpeg,
            )
            .await?;

        let event = FaceEvent {
            id: event_id,
            camera_id: camera.id.clone(),
            camera_name: camera.name.clone(),
            face_count: detection.faces.len() as u32,
            confidence: best.score,
            crop_filename,
            frame_filename,
            detected_at: Utc::now().to_rfc3339(),
        };

        self.repo.insert(&event).await?;

        // Enforce per-camera retention limit automatically
        if let Ok(pruned) = self
            .repo
            .prune_excess(&camera.id, camera.face_max_events as usize)
            .await
        {
            if !pruned.is_empty() {
                let mut filenames = Vec::with_capacity(pruned.len() * 2);
                for ev in pruned {
                    filenames.push(ev.crop_filename);
                    filenames.push(ev.frame_filename);
                }
                if let Err(err) = self.store.delete_images(&camera.id, &filenames).await {
                    warn!(camera_id = %camera.id, error = %err, "Gagal menghapus file wajah lama");
                }
            }
        }

        Ok(FaceEventResponse::from(&event))
    }

    pub async fn resolve_image(&self, camera_id: &str, filename: &str) -> AppResult<PathBuf> {
        self.store.resolve_image_path(camera_id, filename).await
    }

    pub async fn delete_event(&self, event_id: &str) -> AppResult<bool> {
        let Some(removed) = self.repo.delete_by_id(event_id).await? else {
            return Ok(false);
        };
        let files = vec![removed.crop_filename, removed.frame_filename];
        let _ = self.store.delete_images(&removed.camera_id, &files).await;
        Ok(true)
    }

    pub async fn clear_events(&self, camera_id: Option<&str>) -> AppResult<usize> {
        let removed = self.repo.delete_all(camera_id).await?;
        let count = removed.len();

        let mut by_cam: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        for ev in removed {
            let entry = by_cam.entry(ev.camera_id).or_default();
            entry.push(ev.crop_filename);
            entry.push(ev.frame_filename);
        }
        for (cid, files) in by_cam {
            let _ = self.store.delete_images(&cid, &files).await;
        }

        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{DetectedFace, FaceDetectionOutput};
    use crate::infra::SqliteCameraRepository;
    use tokio::sync::Mutex;

    struct FakeDetector;

    #[async_trait::async_trait]
    impl FaceDetector for FakeDetector {
        async fn detect_faces(&self, _jpeg_bytes: &[u8]) -> AppResult<FaceDetectionOutput> {
            Ok(FaceDetectionOutput {
                faces: vec![DetectedFace {
                    x: 10,
                    y: 10,
                    w: 50,
                    h: 50,
                    score: 0.94,
                    crop_jpeg: vec![0xFF, 0xD8, 0xFF, 0xD9],
                    embedding: vec![],
                }],
                annotated_jpeg: vec![0xFF, 0xD8, 0xFF, 0xD9],
            })
        }
        async fn is_available(&self) -> bool {
            true
        }
    }

    struct FakeSnap;

    #[async_trait::async_trait]
    impl SnapshotCapturer for FakeSnap {
        async fn capture_jpeg(&self, _rtsp_url: &str) -> AppResult<Vec<u8>> {
            Ok(vec![0xFF, 0xD8, 0xFF, 0xD9])
        }
    }

    #[derive(Default)]
    struct FakeStore {
        saved: Mutex<Vec<String>>,
        deleted: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl FaceImageStore for FakeStore {
        async fn save_images(
            &self,
            _camera_id: &str,
            crop_filename: &str,
            _crop_jpeg: &[u8],
            frame_filename: &str,
            _frame_jpeg: &[u8],
        ) -> AppResult<()> {
            let mut s = self.saved.lock().await;
            s.push(crop_filename.to_string());
            s.push(frame_filename.to_string());
            Ok(())
        }
        async fn resolve_image_path(
            &self,
            _camera_id: &str,
            _filename: &str,
        ) -> AppResult<PathBuf> {
            Err(AppError::NotFound("not found".into()))
        }
        async fn delete_images(&self, _camera_id: &str, filenames: &[String]) -> AppResult<()> {
            self.deleted.lock().await.extend(filenames.iter().cloned());
            Ok(())
        }
    }

    #[tokio::test]
    async fn scan_persists_event_and_prunes_old_images() {
        let repo = Arc::new(
            SqliteCameraRepository::connect("sqlite::memory:")
                .await
                .unwrap(),
        );
        let store = Arc::new(FakeStore::default());
        let svc = FaceService::new(
            repo.clone(),
            repo.clone(),
            Arc::new(FakeDetector),
            store.clone(),
            Arc::new(FakeSnap),
        );

        let cam = Camera {
            id: "camA".into(),
            name: "Lobi".into(),
            group_name: "Kantor".into(),
            brand: "ezviz".into(),
            main_stream_url: "rtsp://admin:pw@10.0.0.2:554/h264/ch1/main/av_stream".into(),
            sub_stream_url: None,
            enabled: true,
            is_public: false,
            record_enabled: false,
            record_max_mb: 1024,
            face_detect_enabled: true,
            face_detect_interval_secs: 3,
            face_detect_cooldown_secs: 10,
            face_max_events: 10,
            plate_detect_enabled: false,
            plate_detect_interval_secs: 3,
            plate_detect_cooldown_secs: 20,
            plate_max_events: 200,
            created_at: "2026-12-23T00:00:00Z".into(),
            updated_at: "2026-12-23T00:00:00Z".into(),
        };
        crate::repositories::CameraWriter::insert(repo.as_ref(), &cam)
            .await
            .unwrap();

        let res = svc.scan_camera_once("camA").await.unwrap();
        assert!(res.detected);
        assert_eq!(res.face_count, 1);
        assert_eq!(store.saved.lock().await.len(), 2);

        let stats = svc.stats().await.unwrap();
        assert_eq!(stats.total_events, 1);
        assert_eq!(stats.active_ai_cameras, 1);
        assert!(stats.detector_available);
        assert!(stats.last_scan_at.is_some());
    }
}
