use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::timeout;
use tracing::{debug, warn};

use crate::domain::{DetectedFace, FaceDetectionOutput, FaceDetector, FaceImageStore};
use crate::error::{AppError, AppResult};

#[derive(Debug, Deserialize)]
struct ScriptFaceItem {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    score: f32,
    #[serde(default)]
    crop_jpeg_b64: String,
}

#[derive(Debug, Deserialize)]
struct ScriptOutput {
    #[serde(default)]
    faces: Vec<ScriptFaceItem>,
    #[serde(default)]
    annotated_jpeg_b64: String,
}

#[derive(Clone)]
pub struct OpenCvFaceDetector {
    script_path: PathBuf,
    model_path: PathBuf,
    score_threshold: f32,
    timeout: Duration,
}

impl OpenCvFaceDetector {
    pub fn new(
        script_path: impl Into<PathBuf>,
        model_path: impl Into<PathBuf>,
        score_threshold: f32,
    ) -> Self {
        Self {
            script_path: script_path.into(),
            model_path: model_path.into(),
            score_threshold: score_threshold.clamp(0.3, 0.98),
            timeout: Duration::from_secs(10),
        }
    }
}

#[async_trait]
impl FaceDetector for OpenCvFaceDetector {
    async fn detect_faces(&self, jpeg_bytes: &[u8]) -> AppResult<FaceDetectionOutput> {
        if jpeg_bytes.is_empty() {
            return Ok(FaceDetectionOutput::default());
        }
        if !self.script_path.is_file() {
            return Err(AppError::Internal(
                "Script deteksi wajah tidak ditemukan di server".to_string(),
            ));
        }

        let mut child = Command::new("python3")
            .arg(&self.script_path)
            .arg(&self.model_path)
            .arg(self.score_threshold.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                AppError::Internal(format!("Gagal menjalankan Python OpenCV detector: {e}"))
            })?;

        if let Some(mut stdin) = child.stdin.take() {
            let payload = jpeg_bytes.to_vec();
            let _ = stdin.write_all(&payload).await;
            let _ = stdin.shutdown().await;
        }

        let output = match timeout(self.timeout, child.wait_with_output()).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => {
                return Err(AppError::Internal(format!(
                    "Proses deteksi wajah gagal: {e}"
                )));
            }
            Err(_) => {
                return Err(AppError::BadGateway(
                    "Proses deteksi wajah timeout".to_string(),
                ));
            }
        };

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            warn!(error = %stderr.trim(), "Script deteksi wajah mengembalikan error");
            return Err(AppError::Internal(
                "Deteksi wajah gagal dijalankan (pastikan python3 & opencv terpasang)".to_string(),
            ));
        }

        let parsed: ScriptOutput = serde_json::from_slice(&output.stdout).map_err(|e| {
            AppError::Internal(format!("Output deteksi wajah tidak valid: {e}"))
        })?;

        if parsed.faces.is_empty() {
            return Ok(FaceDetectionOutput::default());
        }

        let annotated_jpeg = STANDARD
            .decode(parsed.annotated_jpeg_b64.as_bytes())
            .unwrap_or_else(|_| jpeg_bytes.to_vec());

        let faces = parsed
            .faces
            .into_iter()
            .map(|f| DetectedFace {
                x: f.x,
                y: f.y,
                w: f.w,
                h: f.h,
                score: f.score,
                crop_jpeg: STANDARD
                    .decode(f.crop_jpeg_b64.as_bytes())
                    .unwrap_or_default(),
            })
            .collect::<Vec<_>>();

        debug!(count = faces.len(), "Wajah terdeteksi pada frame kamera");

        Ok(FaceDetectionOutput {
            faces,
            annotated_jpeg,
        })
    }

    async fn is_available(&self) -> bool {
        if !self.script_path.is_file() {
            return false;
        }
        let check = Command::new("python3")
            .args(["-c", "import cv2"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        matches!(timeout(Duration::from_secs(4), check).await, Ok(Ok(status)) if status.success())
    }
}

#[derive(Clone)]
pub struct FsFaceImageStore {
    root_dir: PathBuf,
}

impl FsFaceImageStore {
    pub fn new(root_dir: impl Into<PathBuf>) -> AppResult<Self> {
        let root = root_dir.into();
        std::fs::create_dir_all(&root).map_err(|e| {
            AppError::Internal(format!("Gagal membuat folder riwayat wajah: {e}"))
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
            "Nama file gambar wajah tidak valid".to_string(),
        ));
    }
    Ok(())
}

#[async_trait]
impl FaceImageStore for FsFaceImageStore {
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
                AppError::Internal(format!("Gagal membuat folder wajah kamera: {e}"))
            })?;
            std::fs::write(&crop_path, crop_data).map_err(|e| {
                AppError::Internal(format!("Gagal menyimpan foto crop wajah: {e}"))
            })?;
            std::fs::write(&frame_path, frame_data).map_err(|e| {
                AppError::Internal(format!("Gagal menyimpan frame deteksi wajah: {e}"))
            })?;
            Ok(())
        })
        .await
        .map_err(|e| AppError::Internal(format!("Task simpan gambar wajah gagal: {e}")))?
    }

    async fn resolve_image_path(&self, camera_id: &str, filename: &str) -> AppResult<PathBuf> {
        validate_image_filename(filename)?;
        let path = self.camera_dir(camera_id)?.join(filename);
        if !path.is_file() {
            return Err(AppError::NotFound(
                "Foto riwayat wajah tidak ditemukan".to_string(),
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
                    let path = dir.join(name);
                    let _ = std::fs::remove_file(path);
                }
            }
            Ok(())
        })
        .await
        .map_err(|e| AppError::Internal(format!("Task hapus gambar wajah gagal: {e}")))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_face_image_filenames() {
        assert!(validate_image_filename("../evil.jpg").is_err());
        assert!(validate_image_filename("a/b.jpg").is_err());
        assert!(validate_image_filename("face.png").is_err());
        assert!(validate_image_filename("ev123_crop.jpg").is_ok());
    }
}
