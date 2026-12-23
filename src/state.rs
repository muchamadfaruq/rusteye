use std::sync::Arc;

use crate::domain::{AuthService, BrandPresetRegistry};
use crate::services::{
    CameraService, FaceService, LoginRateLimiter, PlateService, RecordingService, StreamService,
};

#[derive(Clone)]
pub struct AppState {
    pub auth_service: Arc<dyn AuthService>,
    pub camera_service: Arc<CameraService>,
    pub stream_service: Arc<StreamService>,
    pub recording_service: Arc<RecordingService>,
    pub face_service: Arc<FaceService>,
    pub plate_service: Arc<PlateService>,
    pub login_rate_limiter: Arc<LoginRateLimiter>,
    pub preset_registry: Arc<BrandPresetRegistry>,
    pub cookie_secure: bool,
    pub session_ttl_secs: u64,
}
