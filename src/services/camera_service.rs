use std::sync::Arc;

use chrono::Utc;
use serde::Serialize;
use tracing::warn;
use uuid::Uuid;

use crate::domain::{
    validate_rtsp_url, BrandPresetRegistry, Camera, CameraResponse, CreateCameraInput,
    PublicCameraResponse, RelaySync, SyncReport, UpdateCameraInput,
};
use crate::error::{AppError, AppResult};
use crate::repositories::{CameraReader, CameraWriter};

#[derive(Debug, Clone, Serialize)]
pub struct CameraMutationResult {
    pub camera: CameraResponse,
    pub relay_synced: bool,
    pub relay_warning: Option<String>,
}

/// Orchestrates camera CRUD and MediaMTX synchronization using abstracted traits (DIP & ISP).
#[derive(Clone)]
pub struct CameraService {
    reader: Arc<dyn CameraReader>,
    writer: Arc<dyn CameraWriter>,
    relay: Arc<dyn RelaySync>,
    presets: Arc<BrandPresetRegistry>,
}

impl CameraService {
    pub fn new(
        reader: Arc<dyn CameraReader>,
        writer: Arc<dyn CameraWriter>,
        relay: Arc<dyn RelaySync>,
        presets: Arc<BrandPresetRegistry>,
    ) -> Self {
        Self {
            reader,
            writer,
            relay,
            presets,
        }
    }

    pub async fn list_cameras(&self) -> AppResult<Vec<CameraResponse>> {
        let cameras = self.reader.list_all().await?;
        Ok(cameras.iter().map(CameraResponse::from).collect())
    }

    pub async fn list_public_cameras(&self) -> AppResult<Vec<PublicCameraResponse>> {
        let cameras = self.reader.list_all().await?;
        Ok(cameras
            .iter()
            .filter(|c| c.enabled && c.is_public)
            .map(PublicCameraResponse::from)
            .collect())
    }

    pub async fn get_camera(&self, id: &str) -> AppResult<CameraResponse> {
        let camera = self
            .reader
            .find_by_id(id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;
        Ok(CameraResponse::from(&camera))
    }

    pub async fn create_camera(&self, input: CreateCameraInput) -> AppResult<CameraMutationResult> {
        let name = input.name.trim().to_string();
        if name.is_empty() {
            return Err(AppError::Validation(
                "Nama kamera tidak boleh kosong".to_string(),
            ));
        }

        let group_name = input
            .group_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Umum")
            .to_string();

        let brand = input
            .brand
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("generic")
            .to_ascii_lowercase();

        if !self.presets.has_brand(&brand) {
            return Err(AppError::Validation(format!(
                "Brand kamera '{brand}' tidak didukung"
            )));
        }

        let main_stream_url = validate_rtsp_url(&input.main_stream_url)?;
        let sub_stream_url = input
            .sub_stream_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(validate_rtsp_url)
            .transpose()?;

        let record_max_mb = validate_record_max_mb(input.record_max_mb.unwrap_or(1024))?;
        let face_detect_interval_secs = input.face_detect_interval_secs.unwrap_or(3).clamp(2, 60);
        let face_detect_cooldown_secs = input.face_detect_cooldown_secs.unwrap_or(15).clamp(3, 300);
        let face_max_events = input.face_max_events.unwrap_or(200).clamp(10, 5000);

        let now = Utc::now().to_rfc3339();
        let camera = Camera {
            id: Uuid::new_v4().simple().to_string(),
            name,
            group_name,
            brand,
            main_stream_url,
            sub_stream_url,
            enabled: input.enabled.unwrap_or(true),
            is_public: input.is_public.unwrap_or(false),
            record_enabled: input.record_enabled.unwrap_or(false),
            record_max_mb,
            face_detect_enabled: input.face_detect_enabled.unwrap_or(false),
            face_detect_interval_secs,
            face_detect_cooldown_secs,
            face_max_events,
            plate_detect_enabled: input.plate_detect_enabled.unwrap_or(false),
            plate_detect_interval_secs: input.plate_detect_interval_secs.unwrap_or(3).clamp(2, 60),
            plate_detect_cooldown_secs: input.plate_detect_cooldown_secs.unwrap_or(20).clamp(3, 300),
            plate_max_events: input.plate_max_events.unwrap_or(200).clamp(10, 5000),
            created_at: now.clone(),
            updated_at: now,
        };

        self.writer.insert(&camera).await?;

        let (relay_synced, relay_warning) = match self.relay.upsert_camera(&camera).await {
            Ok(()) => (true, None),
            Err(err) => {
                warn!(camera_id = %camera.id, error = %err, "Gagal sinkronisasi kamera baru ke MediaMTX");
                (
                    false,
                    Some("Kamera tersimpan, namun gagal sinkron ke MediaMTX. Coba tombol Sinkronkan di Pengaturan.".to_string()),
                )
            }
        };

        Ok(CameraMutationResult {
            camera: CameraResponse::from(&camera),
            relay_synced,
            relay_warning,
        })
    }

    pub async fn update_camera(
        &self,
        id: &str,
        input: UpdateCameraInput,
    ) -> AppResult<CameraMutationResult> {
        let mut camera = self
            .reader
            .find_by_id(id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;

        if let Some(name) = input.name {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err(AppError::Validation(
                    "Nama kamera tidak boleh kosong".to_string(),
                ));
            }
            camera.name = trimmed.to_string();
        }

        if let Some(group) = input.group_name {
            let trimmed = group.trim();
            camera.group_name = if trimmed.is_empty() {
                "Umum".to_string()
            } else {
                trimmed.to_string()
            };
        }

        if let Some(brand) = input.brand {
            let normalized = brand.trim().to_ascii_lowercase();
            if !normalized.is_empty() {
                if !self.presets.has_brand(&normalized) {
                    return Err(AppError::Validation(format!(
                        "Brand kamera '{normalized}' tidak didukung"
                    )));
                }
                camera.brand = normalized;
            }
        }

        // Preserve existing RTSP credentials if user leaves the URL field blank when editing.
        if let Some(main_url) = input.main_stream_url {
            if !main_url.trim().is_empty() {
                camera.main_stream_url = validate_rtsp_url(&main_url)?;
            }
        }

        if input.clear_sub_stream.unwrap_or(false) {
            camera.sub_stream_url = None;
        } else if let Some(sub_url) = input.sub_stream_url {
            if !sub_url.trim().is_empty() {
                camera.sub_stream_url = Some(validate_rtsp_url(&sub_url)?);
            }
        }

        if let Some(enabled) = input.enabled {
            camera.enabled = enabled;
        }

        if let Some(is_public) = input.is_public {
            camera.is_public = is_public;
        }

        if let Some(record_enabled) = input.record_enabled {
            camera.record_enabled = record_enabled;
        }

        if let Some(record_max_mb) = input.record_max_mb {
            camera.record_max_mb = validate_record_max_mb(record_max_mb)?;
        }

        if let Some(face_detect_enabled) = input.face_detect_enabled {
            camera.face_detect_enabled = face_detect_enabled;
        }
        if let Some(interval) = input.face_detect_interval_secs {
            camera.face_detect_interval_secs = interval.clamp(2, 60);
        }
        if let Some(cooldown) = input.face_detect_cooldown_secs {
            camera.face_detect_cooldown_secs = cooldown.clamp(3, 300);
        }
        if let Some(max_events) = input.face_max_events {
            camera.face_max_events = max_events.clamp(10, 5000);
        }
        if let Some(plate_detect_enabled) = input.plate_detect_enabled {
            camera.plate_detect_enabled = plate_detect_enabled;
        }
        if let Some(interval) = input.plate_detect_interval_secs {
            camera.plate_detect_interval_secs = interval.clamp(2, 60);
        }
        if let Some(cooldown) = input.plate_detect_cooldown_secs {
            camera.plate_detect_cooldown_secs = cooldown.clamp(3, 300);
        }
        if let Some(max_events) = input.plate_max_events {
            camera.plate_max_events = max_events.clamp(10, 5000);
        }

        camera.updated_at = Utc::now().to_rfc3339();
        self.writer.update(&camera).await?;

        let (relay_synced, relay_warning) = match self.relay.upsert_camera(&camera).await {
            Ok(()) => (true, None),
            Err(err) => {
                warn!(camera_id = %camera.id, error = %err, "Gagal sinkronisasi perubahan kamera ke MediaMTX");
                (
                    false,
                    Some("Perubahan tersimpan, namun gagal sinkron ke MediaMTX.".to_string()),
                )
            }
        };

        Ok(CameraMutationResult {
            camera: CameraResponse::from(&camera),
            relay_synced,
            relay_warning,
        })
    }

    pub async fn delete_camera(&self, id: &str) -> AppResult<bool> {
        let deleted = self.writer.delete(id).await?;
        if deleted {
            if let Err(err) = self.relay.remove_camera(id).await {
                warn!(camera_id = id, error = %err, "Gagal menghapus path kamera di MediaMTX");
            }
        }
        Ok(deleted)
    }

    pub async fn sync_all_to_relay(&self) -> AppResult<SyncReport> {
        let cameras = self.reader.list_all().await?;
        self.relay.sync_all(&cameras).await
    }

    pub async fn relay_healthy(&self) -> bool {
        self.relay.health_check().await
    }
}

fn validate_record_max_mb(mb: u64) -> AppResult<u64> {
    if mb < 50 {
        return Err(AppError::Validation(
            "Batas maksimal rekaman minimal 50 MB".to_string(),
        ));
    }
    if mb > 1_048_576 {
        return Err(AppError::Validation(
            "Batas maksimal rekaman tidak boleh melebihi 1.048.576 MB (1 TB)".to_string(),
        ));
    }
    Ok(mb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use tokio::sync::Mutex;

    #[derive(Default)]
    struct InMemoryCameraRepo {
        items: Mutex<Vec<Camera>>,
    }

    #[async_trait]
    impl CameraReader for InMemoryCameraRepo {
        async fn list_all(&self) -> AppResult<Vec<Camera>> {
            Ok(self.items.lock().await.clone())
        }

        async fn find_by_id(&self, id: &str) -> AppResult<Option<Camera>> {
            Ok(self
                .items
                .lock()
                .await
                .iter()
                .find(|c| c.id == id)
                .cloned())
        }
    }

    #[async_trait]
    impl CameraWriter for InMemoryCameraRepo {
        async fn insert(&self, camera: &Camera) -> AppResult<()> {
            self.items.lock().await.push(camera.clone());
            Ok(())
        }

        async fn update(&self, camera: &Camera) -> AppResult<()> {
            let mut list = self.items.lock().await;
            let slot = list
                .iter_mut()
                .find(|c| c.id == camera.id)
                .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".into()))?;
            *slot = camera.clone();
            Ok(())
        }

        async fn delete(&self, id: &str) -> AppResult<bool> {
            let mut list = self.items.lock().await;
            let before = list.len();
            list.retain(|c| c.id != id);
            Ok(list.len() < before)
        }
    }

    #[derive(Default)]
    struct MockRelaySync {
        upserted: Mutex<Vec<String>>,
        removed: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl RelaySync for MockRelaySync {
        async fn upsert_camera(&self, camera: &Camera) -> AppResult<()> {
            if !camera.enabled {
                self.removed.lock().await.push(camera.id.clone());
            } else {
                self.upserted.lock().await.push(camera.id.clone());
            }
            Ok(())
        }

        async fn remove_camera(&self, camera_id: &str) -> AppResult<()> {
            self.removed.lock().await.push(camera_id.to_string());
            Ok(())
        }

        async fn sync_all(&self, cameras: &[Camera]) -> AppResult<SyncReport> {
            Ok(SyncReport {
                synced: cameras.iter().filter(|c| c.enabled).count(),
                removed: 0,
                errors: Vec::new(),
            })
        }

        async fn health_check(&self) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn camera_service_crud_syncs_and_masks_urls() {
        let repo = Arc::new(InMemoryCameraRepo::default());
        let relay = Arc::new(MockRelaySync::default());
        let presets = Arc::new(BrandPresetRegistry::default_registry());
        let svc = CameraService::new(repo.clone(), repo.clone(), relay.clone(), presets);

        let created = svc
            .create_camera(CreateCameraInput {
                name: "Pintu Utama".into(),
                group_name: Some("Depan".into()),
                brand: Some("ezviz".into()),
                main_stream_url: "rtsp://admin:SECRET@192.168.1.50:554/h264/ch1/main/av_stream"
                    .into(),
                sub_stream_url: Some(
                    "rtsp://admin:SECRET@192.168.1.50:554/h264/ch1/sub/av_stream".into(),
                ),
                enabled: Some(true),
                is_public: Some(true),
                record_enabled: Some(true),
                record_max_mb: Some(500),
                face_detect_enabled: Some(true),
                face_detect_interval_secs: Some(3),
                face_detect_cooldown_secs: Some(15),
                face_max_events: Some(150),
                plate_detect_enabled: None,
                plate_detect_interval_secs: None,
                plate_detect_cooldown_secs: None,
                plate_max_events: None,
            })
            .await
            .unwrap();

        assert!(created.relay_synced);
        assert!(created.camera.is_public);
        assert_eq!(svc.list_public_cameras().await.unwrap().len(), 1);
        assert!(!created.camera.main_stream_masked.contains("SECRET"));
        assert!(created.camera.main_stream_masked.contains("admin:***"));
        assert_eq!(relay.upserted.lock().await.len(), 1);

        // Editing without URLs preserves existing secrets
        let updated = svc
            .update_camera(
                &created.camera.id,
                UpdateCameraInput {
                    name: Some("Pintu Depan HD".into()),
                    group_name: None,
                    brand: None,
                    main_stream_url: Some(String::new()),
                    sub_stream_url: None,
                    clear_sub_stream: None,
                    enabled: Some(false),
                    is_public: None,
                    record_enabled: None,
                    record_max_mb: None,
                    face_detect_enabled: None,
                    face_detect_interval_secs: None,
                    face_detect_cooldown_secs: None,
                    face_max_events: None,
                    plate_detect_enabled: None,
                    plate_detect_interval_secs: None,
                    plate_detect_cooldown_secs: None,
                    plate_max_events: None,
                },
            )
            .await
            .unwrap();

        assert_eq!(updated.camera.name, "Pintu Depan HD");
        assert!(!updated.camera.enabled);
        assert!(svc.list_public_cameras().await.unwrap().is_empty());
        let raw = repo.find_by_id(&created.camera.id).await.unwrap().unwrap();
        assert!(raw.main_stream_url.contains("SECRET"));
        assert_eq!(relay.removed.lock().await.len(), 1);

        assert!(svc.delete_camera(&created.camera.id).await.unwrap());
        assert!(svc.list_cameras().await.unwrap().is_empty());
    }
}
