use async_trait::async_trait;

use crate::domain::FaceEvent;
use crate::error::AppResult;

/// Persistence contract for detected face events (ISP).
#[async_trait]
pub trait FaceEventRepository: Send + Sync {
    async fn insert(&self, event: &FaceEvent) -> AppResult<()>;
    async fn list(
        &self,
        camera_id: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> AppResult<Vec<FaceEvent>>;
    async fn find_by_id(&self, id: &str) -> AppResult<Option<FaceEvent>>;
    async fn delete_by_id(&self, id: &str) -> AppResult<Option<FaceEvent>>;
    async fn delete_all(&self, camera_id: Option<&str>) -> AppResult<Vec<FaceEvent>>;
    async fn prune_excess(&self, camera_id: &str, max_events: usize) -> AppResult<Vec<FaceEvent>>;
    async fn count_stats(&self, today_prefix: &str) -> AppResult<(usize, usize)>;
}
