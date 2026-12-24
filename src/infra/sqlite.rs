use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use async_trait::async_trait;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{FromRow, SqlitePool};

use crate::domain::{Camera, FaceEvent, PlateEvent, RecordingFilter, RecordingSegmentRecord};
use crate::error::{AppError, AppResult};
use crate::repositories::{
    CameraReader, CameraWriter, FaceEventRepository, PlateEventRepository,
    RecordingSegmentRepository,
};

#[derive(Debug, FromRow)]
struct CameraRow {
    id: String,
    name: String,
    group_name: String,
    brand: String,
    main_stream_url: String,
    sub_stream_url: Option<String>,
    enabled: i64,
    is_public: i64,
    record_enabled: i64,
    record_max_mb: i64,
    face_detect_enabled: i64,
    face_detect_interval_secs: i64,
    face_detect_cooldown_secs: i64,
    face_max_events: i64,
    plate_detect_enabled: i64,
    plate_detect_interval_secs: i64,
    plate_detect_cooldown_secs: i64,
    plate_max_events: i64,
    created_at: String,
    updated_at: String,
}

impl From<CameraRow> for Camera {
    fn from(row: CameraRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            group_name: row.group_name,
            brand: row.brand,
            main_stream_url: row.main_stream_url,
            sub_stream_url: row.sub_stream_url,
            enabled: row.enabled != 0,
            is_public: row.is_public != 0,
            record_enabled: row.record_enabled != 0,
            record_max_mb: row.record_max_mb.max(50) as u64,
            face_detect_enabled: row.face_detect_enabled != 0,
            face_detect_interval_secs: row.face_detect_interval_secs.clamp(2, 60) as u64,
            face_detect_cooldown_secs: row.face_detect_cooldown_secs.clamp(3, 300) as u64,
            face_max_events: row.face_max_events.clamp(10, 5000) as u64,
            plate_detect_enabled: row.plate_detect_enabled != 0,
            plate_detect_interval_secs: row.plate_detect_interval_secs.clamp(2, 60) as u64,
            plate_detect_cooldown_secs: row.plate_detect_cooldown_secs.clamp(3, 300) as u64,
            plate_max_events: row.plate_max_events.clamp(10, 5000) as u64,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct FaceEventRow {
    id: String,
    camera_id: String,
    camera_name: String,
    face_count: i64,
    confidence: f64,
    crop_filename: String,
    frame_filename: String,
    detected_at: String,
}

impl From<FaceEventRow> for FaceEvent {
    fn from(row: FaceEventRow) -> Self {
        Self {
            id: row.id,
            camera_id: row.camera_id,
            camera_name: row.camera_name,
            face_count: row.face_count.max(1) as u32,
            confidence: row.confidence as f32,
            crop_filename: row.crop_filename,
            frame_filename: row.frame_filename,
            detected_at: row.detected_at,
        }
    }
}

#[derive(Clone)]
pub struct SqliteCameraRepository {
    pool: SqlitePool,
}

impl SqliteCameraRepository {
    pub async fn connect(database_url: &str) -> AppResult<Self> {
        ensure_sqlite_parent_dir(database_url)?;

        let options = SqliteConnectOptions::from_str(database_url)
            .map_err(|e| AppError::Internal(format!("Konfigurasi DATABASE_URL tidak valid: {e}")))?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(15));

        let max_connections = if database_url.contains(":memory:") {
            1
        } else {
            5
        };

        let pool = SqlitePoolOptions::new()
            .max_connections(max_connections)
            .connect_with(options)
            .await
            .map_err(|e| AppError::Internal(format!("Gagal terhubung ke SQLite: {e}")))?;

        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(|e| AppError::Internal(format!("Gagal menjalankan migrasi database: {e}")))?;

        Ok(Self { pool })
    }
}

fn ensure_sqlite_parent_dir(database_url: &str) -> AppResult<()> {
    if database_url.contains(":memory:") {
        return Ok(());
    }
    let without_scheme = database_url
        .strip_prefix("sqlite://")
        .or_else(|| database_url.strip_prefix("sqlite:"))
        .unwrap_or(database_url);
    let path_part = without_scheme
        .split('?')
        .next()
        .unwrap_or(without_scheme)
        .trim();
    if path_part.is_empty() {
        return Ok(());
    }
    if let Some(parent) = Path::new(path_part).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::Internal(format!("Gagal membuat folder data SQLite: {e}"))
            })?;
        }
    }
    Ok(())
}

#[async_trait]
impl CameraReader for SqliteCameraRepository {
    async fn list_all(&self) -> AppResult<Vec<Camera>> {
        let rows = sqlx::query_as::<_, CameraRow>(
            r#"
            SELECT id, name, group_name, brand, main_stream_url, sub_stream_url,
                   enabled, is_public, record_enabled, record_max_mb,
                   face_detect_enabled, face_detect_interval_secs, face_detect_cooldown_secs,
                   face_max_events, plate_detect_enabled, plate_detect_interval_secs,
                   plate_detect_cooldown_secs, plate_max_events, created_at, updated_at
            FROM cameras
            ORDER BY group_name COLLATE NOCASE ASC, name COLLATE NOCASE ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal memuat daftar kamera: {e}")))?;

        Ok(rows.into_iter().map(Camera::from).collect())
    }

    async fn find_by_id(&self, id: &str) -> AppResult<Option<Camera>> {
        let row = sqlx::query_as::<_, CameraRow>(
            r#"
            SELECT id, name, group_name, brand, main_stream_url, sub_stream_url,
                   enabled, is_public, record_enabled, record_max_mb,
                   face_detect_enabled, face_detect_interval_secs, face_detect_cooldown_secs,
                   face_max_events, plate_detect_enabled, plate_detect_interval_secs,
                   plate_detect_cooldown_secs, plate_max_events, created_at, updated_at
            FROM cameras
            WHERE id = ?
            "#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal mengambil data kamera: {e}")))?;

        Ok(row.map(Camera::from))
    }
}

#[async_trait]
impl CameraWriter for SqliteCameraRepository {
    async fn insert(&self, camera: &Camera) -> AppResult<()> {
        sqlx::query(
            r#"
            INSERT INTO cameras (
                id, name, group_name, brand, main_stream_url, sub_stream_url,
                enabled, is_public, record_enabled, record_max_mb,
                face_detect_enabled, face_detect_interval_secs, face_detect_cooldown_secs,
                face_max_events, plate_detect_enabled, plate_detect_interval_secs,
                plate_detect_cooldown_secs, plate_max_events, created_at, updated_at
            )
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&camera.id)
        .bind(&camera.name)
        .bind(&camera.group_name)
        .bind(&camera.brand)
        .bind(&camera.main_stream_url)
        .bind(&camera.sub_stream_url)
        .bind(i64::from(camera.enabled))
        .bind(i64::from(camera.is_public))
        .bind(i64::from(camera.record_enabled))
        .bind(camera.record_max_mb as i64)
        .bind(i64::from(camera.face_detect_enabled))
        .bind(camera.face_detect_interval_secs as i64)
        .bind(camera.face_detect_cooldown_secs as i64)
        .bind(camera.face_max_events as i64)
        .bind(i64::from(camera.plate_detect_enabled))
        .bind(camera.plate_detect_interval_secs as i64)
        .bind(camera.plate_detect_cooldown_secs as i64)
        .bind(camera.plate_max_events as i64)
        .bind(&camera.created_at)
        .bind(&camera.updated_at)
        .execute(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal menyimpan kamera baru: {e}")))?;

        Ok(())
    }

    async fn update(&self, camera: &Camera) -> AppResult<()> {
        let result = sqlx::query(
            r#"
            UPDATE cameras
            SET name = ?, group_name = ?, brand = ?, main_stream_url = ?,
                sub_stream_url = ?, enabled = ?, is_public = ?,
                record_enabled = ?, record_max_mb = ?,
                face_detect_enabled = ?, face_detect_interval_secs = ?,
                face_detect_cooldown_secs = ?, face_max_events = ?,
                plate_detect_enabled = ?, plate_detect_interval_secs = ?,
                plate_detect_cooldown_secs = ?, plate_max_events = ?, updated_at = ?
            WHERE id = ?
            "#,
        )
        .bind(&camera.name)
        .bind(&camera.group_name)
        .bind(&camera.brand)
        .bind(&camera.main_stream_url)
        .bind(&camera.sub_stream_url)
        .bind(i64::from(camera.enabled))
        .bind(i64::from(camera.is_public))
        .bind(i64::from(camera.record_enabled))
        .bind(camera.record_max_mb as i64)
        .bind(i64::from(camera.face_detect_enabled))
        .bind(camera.face_detect_interval_secs as i64)
        .bind(camera.face_detect_cooldown_secs as i64)
        .bind(camera.face_max_events as i64)
        .bind(i64::from(camera.plate_detect_enabled))
        .bind(camera.plate_detect_interval_secs as i64)
        .bind(camera.plate_detect_cooldown_secs as i64)
        .bind(camera.plate_max_events as i64)
        .bind(&camera.updated_at)
        .bind(&camera.id)
        .execute(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal memperbarui data kamera: {e}")))?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFound("Kamera tidak ditemukan".to_string()));
        }

        Ok(())
    }

    async fn delete(&self, id: &str) -> AppResult<bool> {
        let result = sqlx::query("DELETE FROM cameras WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| AppError::Internal(format!("Gagal menghapus kamera: {e}")))?;

        Ok(result.rows_affected() > 0)
    }
}

#[async_trait]
impl FaceEventRepository for SqliteCameraRepository {
    async fn insert(&self, event: &FaceEvent) -> AppResult<()> {
        sqlx::query(
            r#"
            INSERT INTO face_events (
                id, camera_id, camera_name, face_count, confidence,
                crop_filename, frame_filename, detected_at
            )
            VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&event.id)
        .bind(&event.camera_id)
        .bind(&event.camera_name)
        .bind(i64::from(event.face_count))
        .bind(f64::from(event.confidence))
        .bind(&event.crop_filename)
        .bind(&event.frame_filename)
        .bind(&event.detected_at)
        .execute(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal menyimpan riwayat wajah: {e}")))?;

        Ok(())
    }

    async fn list(
        &self,
        camera_id: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> AppResult<Vec<FaceEvent>> {
        let clamped_limit = limit.clamp(1, 500) as i64;
        let off = offset as i64;
        let rows = match camera_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(cid) => {
                sqlx::query_as::<_, FaceEventRow>(
                    r#"
                    SELECT id, camera_id, camera_name, face_count, confidence,
                           crop_filename, frame_filename, detected_at
                    FROM face_events
                    WHERE camera_id = ?
                    ORDER BY detected_at DESC
                    LIMIT ? OFFSET ?
                    "#,
                )
                .bind(cid)
                .bind(clamped_limit)
                .bind(off)
                .fetch_all(&self.pool)
                .await
            }
            None => {
                sqlx::query_as::<_, FaceEventRow>(
                    r#"
                    SELECT id, camera_id, camera_name, face_count, confidence,
                           crop_filename, frame_filename, detected_at
                    FROM face_events
                    ORDER BY detected_at DESC
                    LIMIT ? OFFSET ?
                    "#,
                )
                .bind(clamped_limit)
                .bind(off)
                .fetch_all(&self.pool)
                .await
            }
        }
        .map_err(|e| AppError::Internal(format!("Gagal memuat riwayat wajah: {e}")))?;

        Ok(rows.into_iter().map(FaceEvent::from).collect())
    }

    async fn find_by_id(&self, id: &str) -> AppResult<Option<FaceEvent>> {
        let row = sqlx::query_as::<_, FaceEventRow>(
            r#"
            SELECT id, camera_id, camera_name, face_count, confidence,
                   crop_filename, frame_filename, detected_at
            FROM face_events
            WHERE id = ?
            "#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal membaca event wajah: {e}")))?;

        Ok(row.map(FaceEvent::from))
    }

    async fn delete_by_id(&self, id: &str) -> AppResult<Option<FaceEvent>> {
        let existing = FaceEventRepository::find_by_id(self, id).await?;
        if existing.is_some() {
            sqlx::query("DELETE FROM face_events WHERE id = ?")
                .bind(id)
                .execute(&self.pool)
                .await
                .map_err(|e| AppError::Internal(format!("Gagal menghapus event wajah: {e}")))?;
        }
        Ok(existing)
    }

    async fn delete_all(&self, camera_id: Option<&str>) -> AppResult<Vec<FaceEvent>> {
        let rows = match camera_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(cid) => {
                let list = FaceEventRepository::list(self, Some(cid), 500, 0).await?;
                sqlx::query("DELETE FROM face_events WHERE camera_id = ?")
                    .bind(cid)
                    .execute(&self.pool)
                    .await
                    .map_err(|e| {
                        AppError::Internal(format!("Gagal menghapus riwayat wajah kamera: {e}"))
                    })?;
                list
            }
            None => {
                let list = sqlx::query_as::<_, FaceEventRow>(
                    r#"
                    SELECT id, camera_id, camera_name, face_count, confidence,
                           crop_filename, frame_filename, detected_at
                    FROM face_events
                    "#,
                )
                .fetch_all(&self.pool)
                .await
                .map_err(|e| AppError::Internal(format!("Gagal membaca riwayat wajah: {e}")))?
                .into_iter()
                .map(FaceEvent::from)
                .collect::<Vec<_>>();
                sqlx::query("DELETE FROM face_events")
                    .execute(&self.pool)
                    .await
                    .map_err(|e| {
                        AppError::Internal(format!("Gagal mengosongkan riwayat wajah: {e}"))
                    })?;
                list
            }
        };
        Ok(rows)
    }

    async fn prune_excess(&self, camera_id: &str, max_events: usize) -> AppResult<Vec<FaceEvent>> {
        let keep = max_events.max(1) as i64;
        let stale = sqlx::query_as::<_, FaceEventRow>(
            r#"
            SELECT id, camera_id, camera_name, face_count, confidence,
                   crop_filename, frame_filename, detected_at
            FROM face_events
            WHERE camera_id = ?
            ORDER BY detected_at DESC
            LIMIT -1 OFFSET ?
            "#,
        )
        .bind(camera_id)
        .bind(keep)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal memeriksa kuota riwayat wajah: {e}")))?;

        let mut removed = Vec::with_capacity(stale.len());
        for row in stale {
            sqlx::query("DELETE FROM face_events WHERE id = ?")
                .bind(&row.id)
                .execute(&self.pool)
                .await
                .map_err(|e| {
                    AppError::Internal(format!("Gagal memangkas riwayat wajah lama: {e}"))
                })?;
            removed.push(FaceEvent::from(row));
        }

        Ok(removed)
    }

    async fn count_stats(&self, today_prefix: &str) -> AppResult<(usize, usize)> {
        let total: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM face_events")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| AppError::Internal(format!("Gagal menghitung total wajah: {e}")))?;

        let like_pattern = format!("{today_prefix}%");
        let today: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM face_events WHERE detected_at LIKE ?")
                .bind(like_pattern)
                .fetch_one(&self.pool)
                .await
                .map_err(|e| AppError::Internal(format!("Gagal menghitung wajah hari ini: {e}")))?;

        Ok((total.0.max(0) as usize, today.0.max(0) as usize))
    }
}

#[derive(Debug, FromRow)]
struct RecordingSegmentRow {
    id: String,
    camera_id: String,
    filename: String,
    start_time: String,
    end_time: String,
    duration_secs: f64,
    size_bytes: i64,
    is_pinned: i64,
    thumbnail_path: Option<String>,
    created_at: String,
}

impl From<RecordingSegmentRow> for RecordingSegmentRecord {
    fn from(row: RecordingSegmentRow) -> Self {
        Self {
            id: row.id,
            camera_id: row.camera_id,
            filename: row.filename,
            start_time: row.start_time,
            end_time: row.end_time,
            duration_secs: row.duration_secs.max(0.0),
            size_bytes: row.size_bytes.max(0) as u64,
            is_pinned: row.is_pinned != 0,
            thumbnail_path: row.thumbnail_path,
            created_at: row.created_at,
        }
    }
}

#[async_trait]
impl RecordingSegmentRepository for SqliteCameraRepository {
    async fn upsert_segments_batch(&self, segments: &[RecordingSegmentRecord]) -> AppResult<()> {
        if segments.is_empty() {
            return Ok(());
        }
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| AppError::Internal(format!("Gagal memulai transaksi indeks rekaman: {e}")))?;

        for segment in segments {
            sqlx::query(
                r#"
                INSERT INTO recording_segments (
                    id, camera_id, filename, start_time, end_time,
                    duration_secs, size_bytes, is_pinned, thumbnail_path, created_at
                ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                ON CONFLICT(camera_id, filename) DO UPDATE SET
                    start_time = excluded.start_time,
                    end_time = excluded.end_time,
                    duration_secs = excluded.duration_secs,
                    size_bytes = excluded.size_bytes
                "#,
            )
            .bind(&segment.id)
            .bind(&segment.camera_id)
            .bind(&segment.filename)
            .bind(&segment.start_time)
            .bind(&segment.end_time)
            .bind(segment.duration_secs)
            .bind(segment.size_bytes as i64)
            .bind(if segment.is_pinned { 1_i64 } else { 0_i64 })
            .bind(&segment.thumbnail_path)
            .bind(&segment.created_at)
            .execute(&mut *tx)
            .await
            .map_err(|e| AppError::Internal(format!("Gagal menyimpan indeks rekaman: {e}")))?;
        }

        tx.commit()
            .await
            .map_err(|e| AppError::Internal(format!("Gagal commit indeks rekaman: {e}")))?;
        Ok(())
    }

    async fn list_segments_filtered(
        &self,
        camera_id: &str,
        filter: &RecordingFilter,
    ) -> AppResult<Vec<RecordingSegmentRecord>> {
        let limit = filter.limit.clamp(1, 500) as i64;
        let offset = filter.offset as i64;

        let rows = sqlx::query_as::<_, RecordingSegmentRow>(
            r#"
            SELECT id, camera_id, filename, start_time, end_time,
                   duration_secs, size_bytes, is_pinned, thumbnail_path, created_at
            FROM recording_segments
            WHERE camera_id = ?
              AND (? IS NULL OR end_time >= ?)
              AND (? IS NULL OR start_time <= ?)
            ORDER BY start_time DESC, filename DESC
            LIMIT ? OFFSET ?
            "#,
        )
        .bind(camera_id)
        .bind(&filter.from)
        .bind(&filter.from)
        .bind(&filter.to)
        .bind(&filter.to)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal membaca indeks rekaman: {e}")))?;

        Ok(rows.into_iter().map(RecordingSegmentRecord::from).collect())
    }

    async fn delete_by_filename(&self, camera_id: &str, filename: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM recording_segments WHERE camera_id = ? AND filename = ?")
            .bind(camera_id)
            .bind(filename)
            .execute(&self.pool)
            .await
            .map_err(|e| AppError::Internal(format!("Gagal menghapus indeks rekaman: {e}")))?;
        Ok(())
    }

    async fn prune_missing_filenames(
        &self,
        camera_id: &str,
        existing_filenames: &[String],
    ) -> AppResult<usize> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT filename FROM recording_segments WHERE camera_id = ?")
                .bind(camera_id)
                .fetch_all(&self.pool)
                .await
                .map_err(|e| {
                    AppError::Internal(format!("Gagal memeriksa sinkronisasi indeks rekaman: {e}"))
                })?;

        let existing_set: std::collections::HashSet<&str> =
            existing_filenames.iter().map(String::as_str).collect();

        let mut removed = 0usize;
        for (fname,) in rows {
            if !existing_set.contains(fname.as_str()) {
                sqlx::query("DELETE FROM recording_segments WHERE camera_id = ? AND filename = ?")
                    .bind(camera_id)
                    .bind(&fname)
                    .execute(&self.pool)
                    .await
                    .map_err(|e| {
                        AppError::Internal(format!("Gagal membersihkan indeks rekaman usang: {e}"))
                    })?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    async fn camera_storage_stats(&self, camera_id: &str) -> AppResult<(u64, usize)> {
        let row: (i64, i64) = sqlx::query_as(
            "SELECT COALESCE(SUM(size_bytes), 0), COUNT(*) FROM recording_segments WHERE camera_id = ?",
        )
        .bind(camera_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal menghitung statistik rekaman: {e}")))?;

        Ok((row.0.max(0) as u64, row.1.max(0) as usize))
    }

    async fn find_segment_at(
        &self,
        camera_id: &str,
        timestamp: &str,
    ) -> AppResult<Option<RecordingSegmentRecord>> {
        let row = sqlx::query_as::<_, RecordingSegmentRow>(
            r#"
            SELECT id, camera_id, filename, start_time, end_time,
                   duration_secs, size_bytes, is_pinned, thumbnail_path, created_at
            FROM recording_segments
            WHERE camera_id = ?
              AND start_time <= ?
              AND end_time >= ?
            ORDER BY start_time DESC
            LIMIT 1
            "#,
        )
        .bind(camera_id)
        .bind(timestamp)
        .bind(timestamp)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal mencari segmen rekaman: {e}")))?;

        Ok(row.map(RecordingSegmentRecord::from))
    }

    async fn set_pinned(&self, camera_id: &str, filename: &str, pinned: bool) -> AppResult<bool> {
        let res = sqlx::query(
            "UPDATE recording_segments SET is_pinned = ? WHERE camera_id = ? AND filename = ?",
        )
        .bind(if pinned { 1_i64 } else { 0_i64 })
        .bind(camera_id)
        .bind(filename)
        .execute(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal mengubah status pin rekaman: {e}")))?;

        Ok(res.rows_affected() > 0)
    }

    async fn list_pinned_filenames(&self, camera_id: &str) -> AppResult<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT filename FROM recording_segments WHERE camera_id = ? AND is_pinned = 1",
        )
        .bind(camera_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal membaca daftar rekaman terpin: {e}")))?;

        Ok(rows.into_iter().map(|(f,)| f).collect())
    }
}

#[derive(Debug, FromRow)]
struct PlateEventRow {
    id: String,
    camera_id: String,
    camera_name: String,
    plate_number: String,
    confidence: f64,
    crop_filename: String,
    frame_filename: String,
    detected_at: String,
}

impl From<PlateEventRow> for PlateEvent {
    fn from(row: PlateEventRow) -> Self {
        Self {
            id: row.id,
            camera_id: row.camera_id,
            camera_name: row.camera_name,
            plate_number: row.plate_number,
            confidence: row.confidence as f32,
            crop_filename: row.crop_filename,
            frame_filename: row.frame_filename,
            detected_at: row.detected_at,
        }
    }
}

#[async_trait]
impl PlateEventRepository for SqliteCameraRepository {
    async fn insert(&self, event: &PlateEvent) -> AppResult<()> {
        sqlx::query(
            r#"
            INSERT INTO plate_events (
                id, camera_id, camera_name, plate_number, confidence,
                crop_filename, frame_filename, detected_at
            )
            VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&event.id)
        .bind(&event.camera_id)
        .bind(&event.camera_name)
        .bind(&event.plate_number)
        .bind(f64::from(event.confidence))
        .bind(&event.crop_filename)
        .bind(&event.frame_filename)
        .bind(&event.detected_at)
        .execute(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal menyimpan riwayat plat nomor: {e}")))?;
        Ok(())
    }

    async fn list(
        &self,
        camera_id: Option<&str>,
        query: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> AppResult<Vec<PlateEvent>> {
        let lim = limit.clamp(1, 500) as i64;
        let off = offset as i64;
        let q_like = query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{}%", s.to_ascii_uppercase()));

        let rows = sqlx::query_as::<_, PlateEventRow>(
            r#"
            SELECT id, camera_id, camera_name, plate_number, confidence,
                   crop_filename, frame_filename, detected_at
            FROM plate_events
            WHERE (? IS NULL OR camera_id = ?)
              AND (? IS NULL OR UPPER(REPLACE(plate_number, ' ', '')) LIKE REPLACE(?, ' ', ''))
            ORDER BY detected_at DESC
            LIMIT ? OFFSET ?
            "#,
        )
        .bind(camera_id)
        .bind(camera_id)
        .bind(&q_like)
        .bind(&q_like)
        .bind(lim)
        .bind(off)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal memuat riwayat plat nomor: {e}")))?;

        Ok(rows.into_iter().map(PlateEvent::from).collect())
    }

    async fn find_by_id(&self, id: &str) -> AppResult<Option<PlateEvent>> {
        let row = sqlx::query_as::<_, PlateEventRow>(
            r#"
            SELECT id, camera_id, camera_name, plate_number, confidence,
                   crop_filename, frame_filename, detected_at
            FROM plate_events
            WHERE id = ?
            "#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal mengambil riwayat plat nomor: {e}")))?;
        Ok(row.map(PlateEvent::from))
    }

    async fn delete(&self, id: &str) -> AppResult<Option<PlateEvent>> {
        let existing = PlateEventRepository::find_by_id(self, id).await?;
        let Some(ev) = existing else {
            return Ok(None);
        };
        sqlx::query("DELETE FROM plate_events WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| AppError::Internal(format!("Gagal menghapus riwayat plat nomor: {e}")))?;
        Ok(Some(ev))
    }

    async fn clear_all(&self, camera_id: Option<&str>) -> AppResult<Vec<PlateEvent>> {
        let removed = PlateEventRepository::list(self, camera_id, None, 5000, 0).await?;
        if let Some(cid) = camera_id {
            sqlx::query("DELETE FROM plate_events WHERE camera_id = ?")
                .bind(cid)
                .execute(&self.pool)
                .await
                .map_err(|e| {
                    AppError::Internal(format!("Gagal menghapus semua riwayat plat kamera: {e}"))
                })?;
        } else {
            sqlx::query("DELETE FROM plate_events")
                .execute(&self.pool)
                .await
                .map_err(|e| {
                    AppError::Internal(format!("Gagal menghapus semua riwayat plat nomor: {e}"))
                })?;
        }
        Ok(removed)
    }

    async fn prune_excess(&self, camera_id: &str, max_events: usize) -> AppResult<Vec<PlateEvent>> {
        let keep = max_events.max(10) as i64;
        let stale = sqlx::query_as::<_, PlateEventRow>(
            r#"
            SELECT id, camera_id, camera_name, plate_number, confidence,
                   crop_filename, frame_filename, detected_at
            FROM plate_events
            WHERE camera_id = ?
            ORDER BY detected_at DESC
            LIMIT -1 OFFSET ?
            "#,
        )
        .bind(camera_id)
        .bind(keep)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal memeriksa kuota riwayat plat: {e}")))?;

        let mut removed = Vec::with_capacity(stale.len());
        for row in stale {
            sqlx::query("DELETE FROM plate_events WHERE id = ?")
                .bind(&row.id)
                .execute(&self.pool)
                .await
                .map_err(|e| AppError::Internal(format!("Gagal memangkas riwayat plat lama: {e}")))?;
            removed.push(PlateEvent::from(row));
        }
        Ok(removed)
    }

    async fn count_stats(&self, today_prefix: &str) -> AppResult<(usize, usize)> {
        let total: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM plate_events")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| AppError::Internal(format!("Gagal menghitung total plat: {e}")))?;

        let like_pattern = format!("{today_prefix}%");
        let today: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM plate_events WHERE detected_at LIKE ?")
                .bind(like_pattern)
                .fetch_one(&self.pool)
                .await
                .map_err(|e| AppError::Internal(format!("Gagal menghitung plat hari ini: {e}")))?;

        Ok((total.0.max(0) as usize, today.0.max(0) as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_repository_crud_lifecycle() {
        let repo = SqliteCameraRepository::connect("sqlite::memory:")
            .await
            .expect("connect sqlite in-memory");

        let cam = Camera {
            id: "cam123".to_string(),
            name: "Teras Depan".to_string(),
            group_name: "Luar".to_string(),
            brand: "ezviz".to_string(),
            main_stream_url: "rtsp://admin:CODE@192.168.1.50:554/h264/ch1/main/av_stream"
                .to_string(),
            sub_stream_url: Some(
                "rtsp://admin:CODE@192.168.1.50:554/h264/ch1/sub/av_stream".to_string(),
            ),
            enabled: true,
            is_public: false,
            record_enabled: true,
            record_max_mb: 2048,
            face_detect_enabled: true,
            face_detect_interval_secs: 3,
            face_detect_cooldown_secs: 15,
            face_max_events: 100,
            plate_detect_enabled: false,
            plate_detect_interval_secs: 3,
            plate_detect_cooldown_secs: 20,
            plate_max_events: 200,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        };

        CameraWriter::insert(&repo, &cam).await.unwrap();

        let list = repo.list_all().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Teras Depan");
        assert!(!list[0].is_public);
        assert!(list[0].record_enabled);
        assert_eq!(list[0].record_max_mb, 2048);
        assert!(list[0].face_detect_enabled);
        assert_eq!(list[0].face_max_events, 100);

        let mut updated = cam.clone();
        updated.name = "Gerbang".to_string();
        updated.enabled = false;
        updated.is_public = true;
        updated.record_max_mb = 512;
        repo.update(&updated).await.unwrap();

        let fetched = CameraReader::find_by_id(&repo, "cam123")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(fetched.name, "Gerbang");
        assert!(!fetched.enabled);
        assert!(fetched.is_public);
        assert_eq!(fetched.record_max_mb, 512);

        assert!(CameraWriter::delete(&repo, "cam123").await.unwrap());
        assert!(!CameraWriter::delete(&repo, "cam123").await.unwrap());
        assert!(CameraReader::find_by_id(&repo, "cam123")
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn sqlite_face_event_insert_prune_and_stats() {
        let repo = SqliteCameraRepository::connect("sqlite::memory:")
            .await
            .expect("connect sqlite in-memory");

        for i in 1..=3 {
            let ev = FaceEvent {
                id: format!("ev{i}"),
                camera_id: "cam1".to_string(),
                camera_name: "Pintu".to_string(),
                face_count: 1,
                confidence: 0.9,
                crop_filename: format!("c{i}.jpg"),
                frame_filename: format!("f{i}.jpg"),
                detected_at: format!("2026-12-23T0{i}:00:00Z"),
            };
            FaceEventRepository::insert(&repo, &ev).await.unwrap();
        }

        let (total, today) = FaceEventRepository::count_stats(&repo, "2026-12-23")
            .await
            .unwrap();
        assert_eq!((total, today), (3, 3));

        let pruned = FaceEventRepository::prune_excess(&repo, "cam1", 2)
            .await
            .unwrap();
        assert_eq!(pruned.len(), 1);
        assert_eq!(pruned[0].id, "ev1");

        let remaining = FaceEventRepository::list(&repo, Some("cam1"), 10, 0)
            .await
            .unwrap();
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].id, "ev3");
    }
}
