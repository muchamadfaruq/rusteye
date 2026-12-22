mod config;
mod domain;
mod error;
mod handlers;
mod infra;
mod repositories;
mod routes;
mod services;
mod state;

use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use crate::config::AppConfig;
use crate::domain::{
    AuthService, BrandPresetRegistry, RelayProxy, RelaySync, SnapshotCapturer, StreamProber,
};
use crate::infra::{FfmpegRunner, MediaMtxClient, SqliteCameraRepository};
use crate::repositories::{CameraReader, CameraWriter};
use crate::routes::build_router;
use crate::services::{CameraService, HmacAuthService, StreamService};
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
    let camera_writer: Arc<dyn CameraWriter> = sqlite_repo;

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
    let snapshot_capturer: Arc<dyn SnapshotCapturer> = ffmpeg;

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
        camera_reader,
        relay_proxy,
        stream_prober,
        snapshot_capturer,
        auth_service.clone(),
    ));

    let state = AppState {
        auth_service,
        camera_service: camera_service.clone(),
        stream_service,
        preset_registry,
        cookie_secure: config.cookie_secure,
        session_ttl_secs: config.session_ttl_secs,
    };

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
