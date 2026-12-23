use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;
use tokio::time::timeout;
use tracing::{debug, info, warn};

use crate::domain::{DetectedPlate, PlateDetectionOutput, PlateDetector, PlateImageStore};
use crate::error::{AppError, AppResult};

#[derive(Debug, Serialize)]
struct PlateWorkerRequest<'a> {
    camera_id: &'a str,
    jpeg_b64: String,
    motion_check: bool,
}

#[derive(Debug, Deserialize)]
struct ScriptPlateItem {
    plate_number: String,
    confidence: f32,
    #[serde(default)]
    crop_jpeg_b64: String,
}

#[derive(Debug, Deserialize)]
struct ScriptPlateOutput {
    #[serde(default)]
    plates: Vec<ScriptPlateItem>,
    #[serde(default)]
    annotated_jpeg_b64: String,
    #[serde(default)]
    skipped_static: bool,
}

struct PersistentPlateWorker {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

#[derive(Clone)]
pub struct OpenCvPlateDetector {
    script_path: PathBuf,
    timeout: Duration,
    worker: Arc<Mutex<Option<PersistentPlateWorker>>>,
}

impl OpenCvPlateDetector {
    pub fn new(script_path: impl Into<PathBuf>) -> Self {
        Self {
            script_path: script_path.into(),
            timeout: Duration::from_secs(12),
            worker: Arc::new(Mutex::new(None)),
        }
    }

    fn spawn_worker(&self) -> AppResult<PersistentPlateWorker> {
        let mut child = Command::new("python3")
            .arg(&self.script_path)
            .arg("--worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                AppError::Internal(format!("Gagal menjalankan Python ALPR worker: {e}"))
            })?;

        let stdin = child.stdin.take().ok_or_else(|| {
            AppError::Internal("Gagal membuka stdin worker deteksi plat".to_string())
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            AppError::Internal("Gagal membuka stdout worker deteksi plat".to_string())
        })?;

        info!("Persistent Python ALPR worker (OpenCV + Tesseract) dimulai");
        Ok(PersistentPlateWorker {
            _child: child,
            stdin,
            stdout: BufReader::new(stdout),
        })
    }
}

#[async_trait]
impl PlateDetector for OpenCvPlateDetector {
    async fn detect_plates_for_camera(
        &self,
        camera_id: &str,
        jpeg_bytes: &[u8],
        motion_check: bool,
    ) -> AppResult<PlateDetectionOutput> {
        if jpeg_bytes.is_empty() {
            return Ok(PlateDetectionOutput::default());
        }
        if !self.script_path.is_file() {
            return Err(AppError::Internal(
                "Script deteksi plat nomor tidak ditemukan di server".to_string(),
            ));
        }

        let req = PlateWorkerRequest {
            camera_id,
            jpeg_b64: STANDARD.encode(jpeg_bytes),
            motion_check,
        };
        let mut req_line = serde_json::to_string(&req)
            .map_err(|e| AppError::Internal(format!("Gagal serialisasi request ALPR: {e}")))?;
        req_line.push('\n');

        let mut guard = self.worker.lock().await;
        if guard.is_none() {
            *guard = Some(self.spawn_worker()?);
        }

        let response_line = {
            let worker = guard.as_mut().unwrap();
            let io_fut = async {
                worker.stdin.write_all(req_line.as_bytes()).await?;
                worker.stdin.flush().await?;
                let mut line = String::new();
                let n = worker.stdout.read_line(&mut line).await?;
                if n == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "ALPR worker exited",
                    ));
                }
                Ok(line)
            };

            match timeout(self.timeout, io_fut).await {
                Ok(Ok(line)) => line,
                Ok(Err(e)) => {
                    warn!(error = %e, "Persistent ALPR worker terputus, akan di-restart otomatis");
                    *guard = None;
                    return Err(AppError::Internal(format!(
                        "Proses deteksi plat nomor terputus: {e}"
                    )));
                }
                Err(_) => {
                    warn!("Persistent ALPR worker timeout, merestart worker");
                    *guard = None;
                    return Err(AppError::BadGateway(
                        "Proses deteksi plat nomor timeout".to_string(),
                    ));
                }
            }
        };

        let parsed: ScriptPlateOutput = serde_json::from_str(response_line.trim()).map_err(|e| {
            AppError::Internal(format!("Output deteksi plat nomor tidak valid: {e}"))
        })?;

        if parsed.skipped_static || parsed.plates.is_empty() {
            return Ok(PlateDetectionOutput::default());
        }

        let annotated_jpeg = STANDARD
            .decode(parsed.annotated_jpeg_b64.as_bytes())
            .unwrap_or_else(|_| jpeg_bytes.to_vec());

        let plates = parsed
            .plates
            .into_iter()
            .map(|p| DetectedPlate {
                plate_number: p.plate_number,
                confidence: p.confidence,
                crop_jpeg: STANDARD
                    .decode(p.crop_jpeg_b64.as_bytes())
                    .unwrap_or_default(),
            })
            .collect::<Vec<_>>();

        debug!(count = plates.len(), "Plat nomor terdeteksi pada frame kamera");

        Ok(PlateDetectionOutput {
            plates,
            annotated_jpeg,
        })
    }

    async fn is_available(&self) -> bool {
        if !self.script_path.is_file() {
            return false;
        }
        let has_onnx_ocr = std::path::Path::new("models/plate_ocr_cct_global.onnx").is_file();
        if has_onnx_ocr {
            let check = Command::new("python3")
                .args(["-c", "import cv2"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            return matches!(
                timeout(Duration::from_secs(4), check).await,
                Ok(Ok(status)) if status.success()
            );
        }
        let check = Command::new("tesseract")
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        matches!(timeout(Duration::from_secs(4), check).await, Ok(Ok(status)) if status.success())
    }
}

#[derive(Clone)]
pub struct FsPlateImageStore {
    root_dir: PathBuf,
}

impl FsPlateImageStore {
    pub fn new(root_dir: impl Into<PathBuf>) -> AppResult<Self> {
        let root = root_dir.into();
        std::fs::create_dir_all(&root).map_err(|e| {
            AppError::Internal(format!("Gagal membuat folder riwayat plat nomor: {e}"))
        })?;
        Ok(Self { root_dir: root })
    }

    fn camera_dir(&self, camera_id: &str) -> AppResult<PathBuf> {
        validate_camera_id(camera_id)?;
        Ok(self.root_dir.join(format!("cam_{camera_id}")))
    }
}

fn validate_camera_id(camera_id: &str) -> AppResult<()> {
    if camera_id.is_empty()
        || !camera_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(AppError::Validation("ID kamera tidak valid".to_string()));
    }
    Ok(())
}

fn validate_image_filename(filename: &str) -> AppResult<()> {
    if filename.is_empty()
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || !filename.to_ascii_lowercase().ends_with(".jpg")
    {
        return Err(AppError::Validation(
            "Nama file gambar plat tidak valid".to_string(),
        ));
    }
    Ok(())
}

#[async_trait]
impl PlateImageStore for FsPlateImageStore {
    async fn save_images(
        &self,
        camera_id: &str,
        crop_filename: &str,
        crop_jpeg: &[u8],
        frame_filename: &str,
        frame_jpeg: &[u8],
    ) -> AppResult<()> {
        validate_image_filename(crop_filename)?;
        validate_image_filename(frame_filename)?;
        let dir = self.camera_dir(camera_id)?;
        let crop_path = dir.join(crop_filename);
        let frame_path = dir.join(frame_filename);
        let crop_data = crop_jpeg.to_vec();
        let frame_data = frame_jpeg.to_vec();

        tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&dir).map_err(|e| {
                AppError::Internal(format!("Gagal membuat folder plat kamera: {e}"))
            })?;
            std::fs::write(&crop_path, crop_data).map_err(|e| {
                AppError::Internal(format!("Gagal menyimpan foto crop plat: {e}"))
            })?;
            std::fs::write(&frame_path, frame_data).map_err(|e| {
                AppError::Internal(format!("Gagal menyimpan frame deteksi plat: {e}"))
            })?;
            Ok(())
        })
        .await
        .map_err(|e| AppError::Internal(format!("Task simpan gambar plat gagal: {e}")))?
    }

    async fn resolve_image_path(&self, camera_id: &str, filename: &str) -> AppResult<PathBuf> {
        validate_image_filename(filename)?;
        let path = self.camera_dir(camera_id)?.join(filename);
        if !path.is_file() {
            return Err(AppError::NotFound(
                "Foto riwayat plat tidak ditemukan".to_string(),
            ));
        }
        Ok(path)
    }

    async fn delete_images(&self, camera_id: &str, filenames: &[String]) -> AppResult<()> {
        let dir = self.camera_dir(camera_id)?;
        let list = filenames.to_vec();
        tokio::task::spawn_blocking(move || {
            for name in list {
                if validate_image_filename(&name).is_ok() {
                    let _ = std::fs::remove_file(dir.join(name));
                }
            }
            Ok(())
        })
        .await
        .map_err(|e| AppError::Internal(format!("Task hapus gambar plat gagal: {e}")))?
    }
}
