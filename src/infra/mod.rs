pub mod face_detector;
pub mod ffmpeg_probe;
pub mod mediamtx;
pub mod plate_detector;
pub mod recording_store;
pub mod sqlite;

pub use face_detector::{FsFaceImageStore, OpenCvFaceDetector};
pub use ffmpeg_probe::FfmpegRunner;
pub use mediamtx::MediaMtxClient;
pub use plate_detector::{FsPlateImageStore, OpenCvPlateDetector};
pub use recording_store::FsRecordingStore;
pub use sqlite::SqliteCameraRepository;
