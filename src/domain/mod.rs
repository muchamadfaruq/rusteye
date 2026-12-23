pub mod auth;
pub mod camera;
pub mod face;
pub mod plate;
pub mod ports;
pub mod preset;
pub mod probe;
pub mod recording;

pub use auth::{MediaMtxAuthRequest, SessionUser};
pub use camera::{
    mask_rtsp_url, validate_rtsp_url, Camera, CameraResponse, CreateCameraInput,
    PublicCameraResponse, StreamProfile, UpdateCameraInput,
};
pub use face::{
    DetectedFace, FaceDetectionOutput, FaceEvent, FaceEventResponse, FaceScanResponse,
    FaceStatsResponse,
};
pub use plate::{
    DetectedPlate, PlateDetectionOutput, PlateEvent, PlateEventResponse, PlateScanResponse,
    PlateStatsResponse,
};
pub use ports::{
    AuthService, ClipExporter, FaceDetector, FaceImageStore, PlateDetector, PlateImageStore,
    ProxiedResponse, RecordingStore, RelayProxy, RelaySync, SnapshotCapturer, StreamProber,
    SyncReport, ThumbnailGenerator,
};
pub use preset::{BrandPresetRegistry, BuiltStreamUrls, PresetMetadata, PresetUrlParams};
pub use probe::ProbeResult;
pub use recording::{
    CameraStorageSummary, CleanupReport, RecordingFilter, RecordingMatch, RecordingSegment,
    RecordingSegmentRecord, StoredSegment,
};
