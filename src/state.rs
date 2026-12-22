use std::sync::Arc;

use crate::domain::{AuthService, BrandPresetRegistry};
use crate::services::{CameraService, StreamService};

#[derive(Clone)]
pub struct AppState {
    pub auth_service: Arc<dyn AuthService>,
    pub camera_service: Arc<CameraService>,
    pub stream_service: Arc<StreamService>,
    pub preset_registry: Arc<BrandPresetRegistry>,
    pub cookie_secure: bool,
    pub session_ttl_secs: u64,
}
