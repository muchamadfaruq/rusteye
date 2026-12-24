use async_trait::async_trait;

use crate::domain::PlateEvent;
use crate::error::AppResult;

#[async_trait]
pub trait PlateEventRepository: Send + Sync {
    async fn insert(&self, event: &PlateEvent) -> AppResult<()>;
    async fn list(
        &self,
        camera_id: Option<&str>,
        query: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> AppResult<Vec<PlateEvent>>;
    async fn find_by_id(&self, id: &str) -> AppResult<Option<PlateEvent>>;
    async fn delete(&self, id: &str) -> AppResult<Option<PlateEvent>>;
    async fn clear_all(&self, camera_id: Option<&str>) -> AppResult<Vec<PlateEvent>>;
    async fn prune_excess(&self, camera_id: &str, max_events: usize) -> AppResult<Vec<PlateEvent>>;
    async fn count_stats(&self, today_prefix: &str) -> AppResult<(usize, usize)>;
}
