use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use tracing::warn;
use uuid::Uuid;

use crate::domain::{
    Camera, DetectedPlate, PlateDetectionOutput, PlateDetector, PlateEvent, PlateEventResponse,
    PlateImageStore, PlateScanResponse, PlateStatsResponse, SnapshotCapturer, StreamProfile,
};
use crate::error::{AppError, AppResult};
use crate::repositories::{CameraReader, PlateEventRepository};

#[derive(Clone)]
pub struct PlateService {
    reader: Arc<dyn CameraReader>,
    repo: Arc<dyn PlateEventRepository>,
    detector: Arc<dyn PlateDetector>,
    store: Arc<dyn PlateImageStore>,
    snapshot: Arc<dyn SnapshotCapturer>,
    last_scan_at: Arc<tokio::sync::RwLock<Option<String>>>,
    /// Per-(camera_id, plate_number) cooldown so distinct plates are never dropped
    recent_plates: Arc<tokio::sync::Mutex<HashMap<(String, String), Instant>>>,
}

impl PlateService {
    pub fn new(
        reader: Arc<dyn CameraReader>,
        repo: Arc<dyn PlateEventRepository>,
        detector: Arc<dyn PlateDetector>,
        store: Arc<dyn PlateImageStore>,
        snapshot: Arc<dyn SnapshotCapturer>,
    ) -> Self {
        Self {
            reader,
            repo,
            detector,
            store,
            snapshot,
            last_scan_at: Arc::new(tokio::sync::RwLock::new(None)),
            recent_plates: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        }
    }

    pub async fn list_events(
        &self,
        camera_id: Option<&str>,
        query: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> AppResult<Vec<PlateEventResponse>> {
        let events = self.repo.list(camera_id, query, limit, offset).await?;
        Ok(events.iter().map(PlateEventResponse::from).collect())
    }

    pub async fn stats(&self) -> AppResult<PlateStatsResponse> {
        let today_prefix = Utc::now().format("%Y-%m-%d").to_string();
        let (total_events, today_events) = self.repo.count_stats(&today_prefix).await?;
        let cameras = self.reader.list_all().await?;
        let active_plate_cameras = cameras
            .iter()
            .filter(|c| c.enabled && c.plate_detect_enabled)
            .count();
        let detector_available = self.detector.is_available().await;
        let last_scan_at = self.last_scan_at.read().await.clone();

        Ok(PlateStatsResponse {
            total_events,
            today_events,
            active_plate_cameras,
            detector_available,
            last_scan_at,
        })
    }

    pub async fn scan_camera_once(&self, camera_id: &str) -> AppResult<PlateScanResponse> {
        let camera = self
            .reader
            .find_by_id(camera_id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;

        let frame_bytes = self.capture_for_detection(&camera).await?;
        let detection = self
            .detector
            .detect_plates_for_camera(&camera.id, &frame_bytes, false)
            .await?;
        self.record_scan_timestamp().await;

        if detection.plates.is_empty() {
            return Ok(PlateScanResponse {
                detected: false,
                plate_count: 0,
                plates: Vec::new(),
                events: Vec::new(),
            });
        }

        let mut events = Vec::new();
        let mut plate_numbers = Vec::new();
        for plate in &detection.plates {
            plate_numbers.push(plate.plate_number.clone());
            let saved = self.persist_plate(&camera, plate, &detection).await?;
            events.push(saved);
        }

        Ok(PlateScanResponse {
            detected: true,
            plate_count: events.len(),
            plates: plate_numbers,
            events,
        })
    }

    /// Evaluates a burst of frames and persists the Best-Shot per unique plate number.
    pub async fn scan_camera_frames(
        &self,
        camera: &Camera,
        frames: &[Vec<u8>],
    ) -> AppResult<Vec<PlateEventResponse>> {
        let mut best_by_plate: HashMap<String, (DetectedPlate, PlateDetectionOutput)> =
            HashMap::new();

        for frame_bytes in frames {
            let detection = self
                .detector
                .detect_plates_for_camera(&camera.id, frame_bytes, true)
                .await?;
            self.record_scan_timestamp().await;
            for plate in &detection.plates {
                let replace = match best_by_plate.get(&plate.plate_number) {
                    None => true,
                    Some((prev, _)) => plate.confidence > prev.confidence,
                };
                if replace {
                    best_by_plate.insert(
                        plate.plate_number.clone(),
                        (plate.clone(), detection.clone()),
                    );
                }
            }
        }

        if best_by_plate.is_empty() {
            return Ok(Vec::new());
        }

        // Keep parked-vehicle memory for at least 10 minutes (600s) so static frames
        // skipped by motion pre-filter never cause a parked car/motorcycle to re-trigger.
        let parked_ttl = Duration::from_secs(camera.plate_detect_cooldown_secs.max(600));
        let now = Instant::now();
        let mut saved_events = Vec::new();

        for (plate_number, (plate, detection)) in best_by_plate {
            let should_save = {
                let mut map = self.recent_plates.lock().await;
                map.retain(|_, last_seen| now.duration_since(*last_seen) < parked_ttl);

                // Match exact plate OR 1-character OCR jitter (e.g. DK 5458 CA vs DK 5458 GA) on same camera
                let existing_key = map
                    .keys()
                    .find(|(cid, prev_plate)| {
                        cid == &camera.id && is_same_or_similar_plate(prev_plate, &plate_number)
                    })
                    .cloned();

                if let Some(k) = existing_key {
                    if let Some(last_seen) = map.get_mut(&k) {
                        *last_seen = now;
                    }
                    false
                } else {
                    map.insert((camera.id.clone(), plate_number), now);
                    true
                }
            };
            if should_save {
                let saved = self.persist_plate(camera, &plate, &detection).await?;
                saved_events.push(saved);
            }
        }

        Ok(saved_events)
    }

    async fn record_scan_timestamp(&self) {
        let now = Utc::now().to_rfc3339();
        *self.last_scan_at.write().await = Some(now);
    }

    async fn capture_for_detection(&self, camera: &Camera) -> AppResult<Vec<u8>> {
        let url = camera.stream_url_for(StreamProfile::Main);
        self.snapshot.capture_jpeg(url).await
    }

    async fn persist_plate(
        &self,
        camera: &Camera,
        plate: &DetectedPlate,
        detection: &PlateDetectionOutput,
    ) -> AppResult<PlateEventResponse> {
        let id = Uuid::new_v4().simple().to_string();
        let ts = Utc::now();
        let stamp = ts.format("%Y%m%d_%H%M%S").to_string();
        let short_id = &id[..8];
        let crop_filename = format!("{stamp}_{short_id}_plate.jpg");
        let frame_filename = format!("{stamp}_{short_id}_frame.jpg");

        let crop_bytes = if plate.crop_jpeg.is_empty() {
            detection.annotated_jpeg.as_slice()
        } else {
            plate.crop_jpeg.as_slice()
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

        let event = PlateEvent {
            id,
            camera_id: camera.id.clone(),
            camera_name: camera.name.clone(),
            plate_number: plate.plate_number.clone(),
            confidence: plate.confidence,
            crop_filename,
            frame_filename,
            detected_at: ts.to_rfc3339(),
        };

        self.repo.insert(&event).await?;

        if let Ok(pruned) = self
            .repo
            .prune_excess(&camera.id, camera.plate_max_events as usize)
            .await
        {
            if !pruned.is_empty() {
                let files: Vec<String> = pruned
                    .into_iter()
                    .flat_map(|ev| [ev.crop_filename, ev.frame_filename])
                    .collect();
                if let Err(err) = self.store.delete_images(&camera.id, &files).await {
                    warn!(camera_id = %camera.id, error = %err, "Gagal membersihkan gambar plat lama");
                }
            }
        }

        Ok(PlateEventResponse::from(&event))
    }

    pub async fn resolve_image_path(&self, camera_id: &str, filename: &str) -> AppResult<PathBuf> {
        self.store.resolve_image_path(camera_id, filename).await
    }

    pub async fn delete_event(&self, id: &str) -> AppResult<()> {
        let Some(ev) = self.repo.delete(id).await? else {
            return Err(AppError::NotFound(
                "Riwayat plat nomor tidak ditemukan".to_string(),
            ));
        };
        let _ = self
            .store
            .delete_images(&ev.camera_id, &[ev.crop_filename, ev.frame_filename])
            .await;
        Ok(())
    }

    pub async fn clear_events(&self, camera_id: Option<&str>) -> AppResult<usize> {
        let removed = self.repo.clear_all(camera_id).await?;
        let count = removed.len();
        let mut by_cam: HashMap<String, Vec<String>> = HashMap::new();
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

/// Returns true if two normalized plate strings are identical, differ by at most 1 character,
/// or share the exact same 4-digit numeric core (handles OCR jitter on parked vehicles such as
/// `R 1859 DT`, `B 1859 DI`, `K 1859 DT`).
fn is_same_or_similar_plate(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let ca: Vec<char> = a.chars().filter(|c| !c.is_whitespace()).collect();
    let cb: Vec<char> = b.chars().filter(|c| !c.is_whitespace()).collect();
    if ca.len() == cb.len() && ca.len() >= 4 {
        let diffs = ca.iter().zip(cb.iter()).filter(|(x, y)| x != y).count();
        if diffs <= 1 {
            return true;
        }
    }
    // Same 4-digit core number on the same camera within parked TTL (e.g. `1859`)
    let da: String = ca.iter().filter(|c| c.is_ascii_digit()).collect();
    let db: String = cb.iter().filter(|c| c.is_ascii_digit()).collect();
    da.len() == 4 && da == db
}
