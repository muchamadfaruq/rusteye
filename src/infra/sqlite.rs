use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use async_trait::async_trait;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{FromRow, SqlitePool};

use crate::domain::Camera;
use crate::error::{AppError, AppResult};
use crate::repositories::{CameraReader, CameraWriter};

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
            created_at: row.created_at,
            updated_at: row.updated_at,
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
            .busy_timeout(Duration::from_secs(5));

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
                   enabled, is_public, record_enabled, record_max_mb, created_at, updated_at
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
                   enabled, is_public, record_enabled, record_max_mb, created_at, updated_at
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
                enabled, is_public, record_enabled, record_max_mb, created_at, updated_at
            )
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
                record_enabled = ?, record_max_mb = ?, updated_at = ?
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
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        };

        repo.insert(&cam).await.unwrap();

        let list = repo.list_all().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Teras Depan");
        assert!(!list[0].is_public);
        assert!(list[0].record_enabled);
        assert_eq!(list[0].record_max_mb, 2048);

        let mut updated = cam.clone();
        updated.name = "Gerbang".to_string();
        updated.enabled = false;
        updated.is_public = true;
        updated.record_max_mb = 512;
        repo.update(&updated).await.unwrap();

        let fetched = repo.find_by_id("cam123").await.unwrap().unwrap();
        assert_eq!(fetched.name, "Gerbang");
        assert!(!fetched.enabled);
        assert!(fetched.is_public);
        assert_eq!(fetched.record_max_mb, 512);

        assert!(repo.delete("cam123").await.unwrap());
        assert!(!repo.delete("cam123").await.unwrap());
        assert!(repo.find_by_id("cam123").await.unwrap().is_none());
    }
}
