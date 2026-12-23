use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};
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

    /// Scans both legacy flat `.mp4` files and date-nested `YYYY-MM-DD/*.mp4` files.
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
            let Some(name) = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToString::to_string)
            else {
                continue;
            };

            if path.is_file() {
                if !name.to_ascii_lowercase().ends_with(".mp4") {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                files.push((path, name, meta.len(), modified));
            } else if path.is_dir() && is_date_dir_name(&name) {
                let Ok(sub_entries) = std::fs::read_dir(&path) else {
                    continue;
                };
                for sub in sub_entries.flatten() {
                    let sub_path = sub.path();
                    if !sub_path.is_file() {
                        continue;
                    }
                    let Some(sub_name) = sub_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(ToString::to_string)
                    else {
                        continue;
                    };
                    if !sub_name.to_ascii_lowercase().ends_with(".mp4") {
                        continue;
                    }
                    let Ok(meta) = sub.metadata() else {
                        continue;
                    };
                    let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    let rel_name = format!("{name}/{sub_name}");
                    files.push((sub_path, rel_name, meta.len(), modified));
                }
            }
        }

        // Oldest first (by modified timestamp, then relative filename)
        files.sort_by(|a, b| a.3.cmp(&b.3).then_with(|| a.1.cmp(&b.1)));
        Ok(files)
    }
}

fn is_date_dir_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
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

/// Allows either `file.mp4` (legacy) or `YYYY-MM-DD/file.mp4` (date-nested).
fn validate_filename(filename: &str) -> AppResult<()> {
    if filename.is_empty()
        || filename.starts_with('/')
        || filename.contains('\\')
        || filename.contains("..")
        || !filename.to_ascii_lowercase().ends_with(".mp4")
    {
        return Err(AppError::Validation(
            "Nama file rekaman tidak valid".to_string(),
        ));
    }

    let parts: Vec<&str> = filename.split('/').collect();
    match parts.as_slice() {
        [file] if !file.is_empty() => Ok(()),
        [date_dir, file] if is_date_dir_name(date_dir) && !file.is_empty() => Ok(()),
        _ => Err(AppError::Validation(
            "Nama file rekaman tidak valid".to_string(),
        )),
    }
}

/// Parses start timestamp from `YYYY-MM-DD/HH-MM-SS-ffffff.mp4` or `YYYY-MM-DD_HH-MM-SS-ffffff.mp4`.
fn parse_start_time_utc(filename: &str, fallback: DateTime<Utc>) -> DateTime<Utc> {
    let stem = filename
        .strip_suffix(".mp4")
        .or_else(|| filename.strip_suffix(".MP4"))
        .unwrap_or(filename);

    let normalized = stem.replace('/', "_");
    // Strip optional fractional seconds (`-ffffff`) after `YYYY-MM-DD_HH-MM-SS` (19 chars)
    let prefix = if normalized.len() >= 19 {
        &normalized[..19]
    } else {
        normalized.as_str()
    };

    if let Ok(naive) = NaiveDateTime::parse_from_str(prefix, "%Y-%m-%d_%H-%M-%S") {
        if let Some(local_dt) = Local.from_local_datetime(&naive).earliest() {
            return local_dt.with_timezone(&Utc);
        }
        return Utc.from_utc_datetime(&naive);
    }

    fallback
}

fn cleanup_empty_parent_dir(file_path: &Path, camera_root: &Path) {
    if let Some(parent) = file_path.parent() {
        if parent != camera_root {
            let _ = std::fs::remove_dir(parent);
        }
    }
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
                    let end_dt: DateTime<Utc> = modified.into();
                    let start_dt = parse_start_time_utc(&filename, end_dt);
                    let duration_secs = (end_dt - start_dt).num_milliseconds().max(0) as f64 / 1000.0;
                    StoredSegment {
                        filename,
                        size_bytes,
                        start_time: start_dt.to_rfc3339(),
                        end_time: end_dt.to_rfc3339(),
                        duration_secs,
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
        let cam_dir = self.camera_dir(camera_id)?;
        let path = cam_dir.join(filename);
        tokio::task::spawn_blocking(move || {
            let meta = std::fs::metadata(&path)
                .map_err(|_| AppError::NotFound("File rekaman tidak ditemukan".to_string()))?;
            let size = meta.len();
            std::fs::remove_file(&path)
                .map_err(|e| AppError::Internal(format!("Gagal menghapus file rekaman: {e}")))?;
            let _ = std::fs::remove_file(path.with_extension("mp4.jpg"));
            cleanup_empty_parent_dir(&path, &cam_dir);
            Ok(size)
        })
        .await
        .map_err(|e| AppError::Internal(format!("Task hapus rekaman gagal: {e}")))?
    }

    async fn enforce_quota(
        &self,
        camera_id: &str,
        max_bytes: u64,
        pinned_filenames: &HashSet<String>,
    ) -> AppResult<CleanupReport> {
        let dir = self.camera_dir(camera_id)?;
        let cam_id = camera_id.to_string();
        let pinned = pinned_filenames.clone();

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

                // Never auto-prune pinned/protected recordings
                if pinned.contains(&name) {
                    continue;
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
                        let _ = std::fs::remove_file(path.with_extension("mp4.jpg"));
                        cleanup_empty_parent_dir(&path, &dir);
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
        let date_dir = cam_dir.join("2026-01-01");
        fs::create_dir_all(&date_dir).unwrap();

        fs::write(cam_dir.join("2026-01-01_00-00-00.mp4"), vec![1u8; 400]).unwrap();
        thread::sleep(Duration::from_millis(20));
        fs::write(date_dir.join("00-05-00-000000.mp4"), vec![2u8; 400]).unwrap();
        thread::sleep(Duration::from_millis(20));
        fs::write(date_dir.join("00-10-00-000000.mp4"), vec![3u8; 400]).unwrap();

        // Total = 1200 bytes; limit to 500 bytes -> oldest two (800 bytes) deleted, newest kept
        let report = store
            .enforce_quota("testcam1", 500, &HashSet::new())
            .await
            .unwrap();
        assert_eq!(report.deleted_files, 2);
        assert_eq!(report.freed_bytes, 800);

        let remaining = store.list_segments("testcam1").await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].filename, "2026-01-01/00-10-00-000000.mp4");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_path_traversal_filenames() {
        assert!(validate_filename("../secret.mp4").is_err());
        assert!(validate_filename("foo/bar.mp4").is_err());
        assert!(validate_filename("2026-12-24/sub/bar.mp4").is_err());
        assert!(validate_filename("clip.txt").is_err());
        assert!(validate_filename("2026-12-23_04-15-00.mp4").is_ok());
        assert!(validate_filename("2026-12-24/04-15-00-123456.mp4").is_ok());
    }
}
