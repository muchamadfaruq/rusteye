use async_trait::async_trait;

use crate::domain::Camera;
use crate::error::AppResult;

/// Read-only camera persistence contract (ISP).
#[async_trait]
pub trait CameraReader: Send + Sync {
    async fn list_all(&self) -> AppResult<Vec<Camera>>;
    async fn find_by_id(&self, id: &str) -> AppResult<Option<Camera>>;
}

/// Write-only camera persistence contract (ISP).
#[async_trait]
pub trait CameraWriter: Send + Sync {
    async fn insert(&self, camera: &Camera) -> AppResult<()>;
    async fn update(&self, camera: &Camera) -> AppResult<()>;
    async fn delete(&self, id: &str) -> AppResult<bool>;
}

/// Combined camera repository trait for implementations that support both read and write.
#[allow(dead_code)]
pub trait CameraRepository: CameraReader + CameraWriter {}

impl<T> CameraRepository for T where T: CameraReader + CameraWriter {}
