use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use tracing::{info, warn};

use crate::domain::{CleanupReport, RecordingStore, StoredSegment};
use crate::error::{AppError, AppResult};

#[derive(Clone)]
pub struct FsRecordingStore {
    root_dir: PathBuf,
}

impl FsRecordingStore {
    pub fn new(root_dir: impl Into<PathBuf>) -> AppResult<Self> {
        let root = root_dir.into();
        std::fs::create_dir_all(&root).map_err(|e| {
            AppError::Internal(format!("Gagal membuat direktori rekaman: {e}"))
        })?;
        Ok(Self { root_dir: root })
    }

    fn camera_dir(&self, camera_id: &str) -> AppResult<PathBuf> {
        validate_camera_id(camera_id)?;
        Ok(self.root_dir.join(format!("cam_{camera_id}_main")))
    }

    fn scan_files_sync(dir: &Path) -> AppResult<Vec<(PathBuf, String, u64, SystemTime)>> {
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let entries = std::fs::read_dir(dir).map_err(|e| {
            AppError::Internal(format!("Gagal membaca direktori rekaman kamera: {e}"))
        })?;

        let mut files = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToString::to_string)
            else {
                continue;
            };
            if !name.to_ascii_lowercase().ends_with(".mp4") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            files.push((path, name, meta.len(), modified));
        }

        // Oldest first (by modified timestamp, then filename)
        files.sort_by(|a, b| a.3.cmp(&b.3).then_with(|| a.1.cmp(&b.1)));
        Ok(files)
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

fn validate_filename(filename: &str) -> AppResult<()> {
    if filename.is_empty()
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || !filename.to_ascii_lowercase().ends_with(".mp4")
    {
        return Err(AppError::Validation(
            "Nama file rekaman tidak valid".to_string(),
        ));
    }
    Ok(())
}

#[async_trait]
impl RecordingStore for FsRecordingStore {
    async fn list_segments(&self, camera_id: &str) -> AppResult<Vec<StoredSegment>> {
        let dir = self.camera_dir(camera_id)?;
        tokio::task::spawn_blocking(move || {
            let mut files = Self::scan_files_sync(&dir)?;
            // Return newest first for UI browsing
            files.reverse();
            Ok(files
                .into_iter()
                .map(|(_, filename, size_bytes, modified)| {
                    let dt: DateTime<Utc> = modified.into();
                    StoredSegment {
                        filename,
                        size_bytes,
                        modified_at: dt.to_rfc3339(),
                    }
                })
                .collect())
        })
        .await
        .map_err(|e| AppError::Internal(format!("Task baca rekaman gagal: {e}")))?
    }

    async fn resolve_segment_path(&self, camera_id: &str, filename: &str) -> AppResult<PathBuf> {
        validate_filename(filename)?;
        let path = self.camera_dir(camera_id)?.join(filename);
        if !path.is_file() {
            return Err(AppError::NotFound(
                "File rekaman tidak ditemukan".to_string(),
            ));
        }
        Ok(path)
    }

    async fn delete_segment(&self, camera_id: &str, filename: &str) -> AppResult<u64> {
        validate_filename(filename)?;
        let path = self.camera_dir(camera_id)?.join(filename);
        tokio::task::spawn_blocking(move || {
            let meta = std::fs::metadata(&path)
                .map_err(|_| AppError::NotFound("File rekaman tidak ditemukan".to_string()))?;
            let size = meta.len();
            std::fs::remove_file(&path)
                .map_err(|e| AppError::Internal(format!("Gagal menghapus file rekaman: {e}")))?;
            Ok(size)
        })
        .await
        .map_err(|e| AppError::Internal(format!("Task hapus rekaman gagal: {e}")))?
    }

    async fn enforce_quota(&self, camera_id: &str, max_bytes: u64) -> AppResult<CleanupReport> {
        let dir = self.camera_dir(camera_id)?;
        let cam_id = camera_id.to_string();

        tokio::task::spawn_blocking(move || {
            let files = Self::scan_files_sync(&dir)?;
            let mut total_bytes: u64 = files.iter().map(|f| f.2).sum();
            let mut report = CleanupReport::default();

            if total_bytes <= max_bytes {
                return Ok(report);
            }

            let now = SystemTime::now();
            let total_files = files.len();

            for (idx, (path, name, size, modified)) in files.into_iter().enumerate() {
                if total_bytes <= max_bytes {
                    break;
                }

                // Avoid deleting the single newest segment while MediaMTX may still be actively writing it
                let is_newest = idx + 1 == total_files;
                let recently_written = now
                    .duration_since(modified)
                    .map(|d| d < Duration::from_secs(15))
                    .unwrap_or(false);
                if is_newest && recently_written {
                    continue;
                }

                match std::fs::remove_file(&path) {
                    Ok(()) => {
                        total_bytes = total_bytes.saturating_sub(size);
                        report.deleted_files += 1;
                        report.freed_bytes += size;
                        info!(
                            camera_id = %cam_id,
                            file = %name,
                            freed_bytes = size,
                            "Auto-hapus segmen rekaman lama sesuai batas ukuran"
                        );
                    }
                    Err(err) => {
                        warn!(
                            camera_id = %cam_id,
                            file = %name,
                            error = %err,
                            "Gagal menghapus file rekaman saat pembersihan kuota"
                        );
                    }
                }
            }

            Ok(report)
        })
        .await
        .map_err(|e| AppError::Internal(format!("Task pembersihan rekaman gagal: {e}")))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::thread;
    use uuid::Uuid;

    #[tokio::test]
    async fn enforces_per_camera_size_quota_deleting_oldest_first() {
        let tmp = std::env::temp_dir().join(format!("rusteye_rec_test_{}", Uuid::new_v4().simple()));
        let store = FsRecordingStore::new(&tmp).unwrap();
        let cam_dir = tmp.join("cam_testcam1_main");
        fs::create_dir_all(&cam_dir).unwrap();

        fs::write(cam_dir.join("2026-01-01_00-00-00.mp4"), vec![1u8; 400]).unwrap();
        thread::sleep(Duration::from_millis(20));
        fs::write(cam_dir.join("2026-01-01_00-05-00.mp4"), vec![2u8; 400]).unwrap();
        thread::sleep(Duration::from_millis(20));
        fs::write(cam_dir.join("2026-01-01_00-10-00.mp4"), vec![3u8; 400]).unwrap();

        // Total = 1200 bytes; limit to 500 bytes -> oldest two (800 bytes) deleted, newest kept
        let report = store.enforce_quota("testcam1", 500).await.unwrap();
        assert_eq!(report.deleted_files, 2);
        assert_eq!(report.freed_bytes, 800);

        let remaining = store.list_segments("testcam1").await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].filename, "2026-01-01_00-10-00.mp4");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_path_traversal_filenames() {
        assert!(validate_filename("../secret.mp4").is_err());
        assert!(validate_filename("foo/bar.mp4").is_err());
        assert!(validate_filename("clip.txt").is_err());
        assert!(validate_filename("2026-12-23_04-15-00.mp4").is_ok());
    }
}
