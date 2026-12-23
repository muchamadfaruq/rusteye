mod config;
mod domain;
mod error;
mod handlers;
mod infra;
mod repositories;
mod routes;
mod services;
mod state;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::net::TcpListener;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use crate::config::AppConfig;
use crate::domain::{
    AuthService, BrandPresetRegistry, ClipExporter, FaceDetector, FaceImageStore, RecordingStore,
    RelayProxy, RelaySync, SnapshotCapturer, StreamProber, ThumbnailGenerator,
};
use crate::infra::{
    FfmpegRunner, FsFaceImageStore, FsRecordingStore, MediaMtxClient, OpenCvFaceDetector,
    SqliteCameraRepository,
};
use crate::repositories::{
    CameraReader, CameraWriter, FaceEventRepository, RecordingSegmentRepository,
};
use crate::routes::build_router;
use crate::services::{
    CameraService, FaceService, HmacAuthService, LoginRateLimiter, RecordingService, StreamService,
};
use crate::state::AppState;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("rusteye=info,tower_http=info")),
        )
        .init();

    let config = match AppConfig::from_env() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Gagal memuat konfigurasi RustEye: {err}");
            std::process::exit(1);
        }
    };

    info!(
        bind_addr = %config.bind_addr,
        static_dir = %config.static_dir,
        mediamtx_api = %config.mediamtx_api_url,
        "Memulai server RustEye"
    );

    // Dependency Injection terpusat (DIP): semua layer bergantung pada abstraksi trait.
    let sqlite_repo = match SqliteCameraRepository::connect(&config.database_url).await {
        Ok(repo) => Arc::new(repo),
        Err(err) => {
            eprintln!("Gagal inisialisasi database SQLite: {err}");
            std::process::exit(1);
        }
    };
    let camera_reader: Arc<dyn CameraReader> = sqlite_repo.clone();
    let camera_writer: Arc<dyn CameraWriter> = sqlite_repo.clone();
    let recording_repo: Arc<dyn RecordingSegmentRepository> = sqlite_repo.clone();
    let face_repo: Arc<dyn FaceEventRepository> = sqlite_repo;

    let mediamtx = Arc::new(MediaMtxClient::new(
        config.mediamtx_api_url.clone(),
        config.mediamtx_whep_url.clone(),
        config.mediamtx_hls_url.clone(),
        config.mediamtx_internal_secret.clone(),
    ));
    let relay_sync: Arc<dyn RelaySync> = mediamtx.clone();
    let relay_proxy: Arc<dyn RelayProxy> = mediamtx;

    let ffmpeg = Arc::new(FfmpegRunner::new(
        config.probe_timeout_secs,
        config.snapshot_timeout_secs,
    ));
    let stream_prober: Arc<dyn StreamProber> = ffmpeg.clone();
    let snapshot_capturer: Arc<dyn SnapshotCapturer> = ffmpeg.clone();
    let thumbnail_gen: Arc<dyn ThumbnailGenerator> = ffmpeg.clone();
    let clip_exporter: Arc<dyn ClipExporter> = ffmpeg;

    let auth_service: Arc<dyn AuthService> = Arc::new(HmacAuthService::new(
        &config.admin_password,
        &config.session_secret,
        &config.mediamtx_internal_secret,
        config.session_ttl_secs,
    ));

    let preset_registry = Arc::new(BrandPresetRegistry::default_registry());

    let camera_service = Arc::new(CameraService::new(
        camera_reader.clone(),
        camera_writer,
        relay_sync,
        preset_registry.clone(),
    ));

    let stream_service = Arc::new(StreamService::new(
        camera_reader.clone(),
        relay_proxy,
        stream_prober,
        snapshot_capturer.clone(),
        auth_service.clone(),
    ));

    let recording_store: Arc<dyn RecordingStore> =
        match FsRecordingStore::new(&config.recordings_dir) {
            Ok(store) => Arc::new(store),
            Err(err) => {
                eprintln!("Gagal inisialisasi folder rekaman: {err}");
                std::process::exit(1);
            }
        };
    let recording_service = Arc::new(RecordingService::new(
        camera_reader.clone(),
        recording_repo,
        recording_store,
        thumbnail_gen,
        clip_exporter,
    ));

    let face_detector: Arc<dyn FaceDetector> = Arc::new(OpenCvFaceDetector::new(
        &config.face_script_path,
        &config.face_model_path,
        config.face_score_threshold,
    ));
    let face_store: Arc<dyn FaceImageStore> = match FsFaceImageStore::new(&config.faces_dir) {
        Ok(store) => Arc::new(store),
        Err(err) => {
            eprintln!("Gagal inisialisasi folder riwayat wajah: {err}");
            std::process::exit(1);
        }
    };
    let face_service = Arc::new(FaceService::new(
        camera_reader.clone(),
        face_repo,
        face_detector,
        face_store,
        snapshot_capturer,
    ));

    let state = AppState {
        auth_service,
        camera_service: camera_service.clone(),
        stream_service,
        recording_service: recording_service.clone(),
        face_service: face_service.clone(),
        login_rate_limiter: Arc::new(LoginRateLimiter::new(10, 300)),
        preset_registry,
        cookie_secure: config.cookie_secure,
        session_ttl_secs: config.session_ttl_secs,
    };

    // Background per-camera face detection worker (respects per-camera interval & cooldown).
    let face_worker_reader = camera_reader;
    tokio::spawn(async move {
        let mut last_checked: HashMap<String, Instant> = HashMap::new();
        let mut last_detected: HashMap<String, Instant> = HashMap::new();
        let mut interval = tokio::time::interval(Duration::from_secs(1));

        loop {
            interval.tick().await;
            let Ok(cameras) = face_worker_reader.list_all().await else {
                continue;
            };
            let now = Instant::now();
            for cam in cameras {
                if !cam.enabled || !cam.face_detect_enabled {
                    continue;
                }
                let check_every = Duration::from_secs(cam.face_detect_interval_secs.max(2));
                if let Some(prev) = last_checked.get(&cam.id) {
                    if now.duration_since(*prev) < check_every {
                        continue;
                    }
                }
                let cooldown = Duration::from_secs(cam.face_detect_cooldown_secs.max(3));
                if let Some(prev_det) = last_detected.get(&cam.id) {
                    if now.duration_since(*prev_det) < cooldown {
                        continue;
                    }
                }
                last_checked.insert(cam.id.clone(), now);
                match face_service.scan_camera_model(&cam).await {
                    Ok(Some(ev)) => {
                        info!(
                            camera = %cam.name,
                            faces = ev.face_count,
                            confidence = ev.confidence,
                            "Wajah terdeteksi dan disimpan ke riwayat"
                        );
                        last_detected.insert(cam.id.clone(), Instant::now());
                    }
                    Ok(None) => {}
                    Err(err) => {
                        warn!(camera = %cam.name, error = %err, "Gagal memindai wajah pada kamera");
                    }
                }
            }
        }
    });

    // Background per-camera recording quota enforcement (setiap 60 detik).
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            match recording_service.enforce_all_quotas().await {
                Ok(report) if report.deleted_files > 0 => {
                    info!(
                        deleted_files = report.deleted_files,
                        freed_mb = report.freed_bytes / (1024 * 1024),
                        "Pembersihan otomatis kuota rekaman selesai"
                    );
                }
                Ok(_) => {}
                Err(err) => {
                    warn!(error = %err, "Gagal menjalankan pembersihan kuota rekaman otomatis");
                }
            }
        }
    });

    // Background startup sync: tunggu MediaMTX siap lalu sinkronkan semua kamera aktif.
    tokio::spawn(async move {
        for attempt in 1..=5 {
            match camera_service.sync_all_to_relay().await {
                Ok(report) => {
                    info!(
                        attempt,
                        synced = report.synced,
                        removed = report.removed,
                        errors = report.errors.len(),
                        "Sinkronisasi awal kamera ke MediaMTX selesai"
                    );
                    if report.errors.is_empty() {
                        break;
                    }
                }
                Err(err) => {
                    warn!(attempt, error = %err, "MediaMTX belum siap untuk sinkronisasi awal");
                }
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });

    let app = build_router(state, &config.static_dir);
    let listener = match TcpListener::bind(&config.bind_addr).await {
        Ok(l) => l,
        Err(err) => {
            eprintln!("Gagal bind ke {}: {err}", config.bind_addr);
            std::process::exit(1);
        }
    };

    info!("RustEye berjalan di http://{}", config.bind_addr);

    if let Err(err) = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
    {
        eprintln!("Server RustEye berhenti dengan error: {err}");
        std::process::exit(1);
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("gagal memasang handler Ctrl+C");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("gagal memasang handler SIGTERM")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }

    info!("Menerima sinyal shutdown, menutup RustEye secara rapi...");
}
