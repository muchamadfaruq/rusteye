pub mod auth;
pub mod camera;
pub mod ports;
pub mod preset;
pub mod probe;

pub use auth::{MediaMtxAuthRequest, SessionUser};
pub use camera::{
    mask_rtsp_url, validate_rtsp_url, Camera, CameraResponse, CreateCameraInput,
    PublicCameraResponse, StreamProfile, UpdateCameraInput,
};
pub use ports::{
    AuthService, ProxiedResponse, RelayProxy, RelaySync, SnapshotCapturer, StreamProber, SyncReport,
};
pub use preset::{BrandPresetRegistry, BuiltStreamUrls, PresetMetadata, PresetUrlParams};
pub use probe::ProbeResult;
