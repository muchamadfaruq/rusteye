use axum::extract::{Request, State};
use axum::http::{header, HeaderValue};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, patch, post};
use axum::Router;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;

use crate::error::AppError;
use crate::handlers::{self, extract_session_cookie};
use crate::state::AppState;

async fn require_auth(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Result<Response, AppError> {
    let token = extract_session_cookie(req.headers())
        .ok_or_else(|| AppError::Unauthorized("Silakan login terlebih dahulu".to_string()))?;

    let _user = state
        .auth_service
        .verify_session_token(&token)
        .ok_or_else(|| AppError::Unauthorized("Sesi tidak valid atau sudah berakhir".to_string()))?;

    Ok(next.run(req).await)
}

async fn security_headers(req: Request, next: Next) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::X_FRAME_OPTIONS,
        HeaderValue::from_static("SAMEORIGIN"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp
}

pub fn build_router(state: AppState, static_dir: &str) -> Router {
    let protected_routes = Router::new()
        .route("/api/settings/info", get(handlers::health::settings_info))
        .route("/api/presets", get(handlers::presets::list_presets))
        .route("/api/presets/build-url", post(handlers::presets::build_url))
        .route(
            "/api/cameras",
            get(handlers::cameras::list_cameras).post(handlers::cameras::create_camera),
        )
        .route(
            "/api/cameras/probe-url",
            post(handlers::cameras::probe_raw_url),
        )
        .route("/api/cameras/sync", post(handlers::cameras::sync_cameras))
        .route(
            "/api/cameras/{id}",
            get(handlers::cameras::get_camera)
                .put(handlers::cameras::update_camera)
                .delete(handlers::cameras::delete_camera),
        )
        .route(
            "/api/cameras/{id}/probe",
            post(handlers::cameras::probe_camera),
        )
        .route(
            "/api/cameras/{id}/snapshot",
            get(handlers::cameras::snapshot_camera),
        )
        .route(
            "/api/recordings/summary",
            get(handlers::recordings::storage_summary),
        )
        .route(
            "/api/recordings/cleanup",
            post(handlers::recordings::cleanup_recordings),
        )
        .route(
            "/api/recordings/locate/{camera_id}",
            get(handlers::recordings::locate_recording),
        )
        .route(
            "/api/recordings/thumb/{camera_id}/{*filename}",
            get(handlers::recordings::serve_recording_thumbnail),
        )
        .route(
            "/api/recordings/pin/{camera_id}/{*filename}",
            patch(handlers::recordings::toggle_pin_recording),
        )
        .route(
            "/api/recordings/clip/{camera_id}/{*filename}",
            get(handlers::recordings::export_recording_clip),
        )
        .route(
            "/api/recordings/{camera_id}",
            get(handlers::recordings::list_recordings),
        )
        .route(
            "/api/recordings/{camera_id}/{*filename}",
            get(handlers::recordings::stream_recording)
                .delete(handlers::recordings::delete_recording),
        )
        .route(
            "/api/faces",
            get(handlers::faces::list_faces).delete(handlers::faces::clear_faces),
        )
        .route("/api/faces/stats", get(handlers::faces::face_stats))
        .route(
            "/api/faces/scan/{camera_id}",
            post(handlers::faces::scan_camera),
        )
        .route(
            "/api/faces/image/{camera_id}/{filename}",
            get(handlers::faces::serve_face_image),
        )
        .route("/api/faces/{id}", axum::routing::delete(handlers::faces::delete_face))
        .route(
            "/api/plates",
            get(handlers::plates::list_plates).delete(handlers::plates::clear_plates),
        )
        .route("/api/plates/stats", get(handlers::plates::plate_stats))
        .route(
            "/api/plates/scan/{camera_id}",
            post(handlers::plates::scan_camera_plates),
        )
        .route(
            "/api/plates/image/{camera_id}/{filename}",
            get(handlers::plates::serve_plate_image),
        )
        .route("/api/plates/{id}", axum::routing::delete(handlers::plates::delete_plate))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth));

    let public_routes = Router::new()
        .route("/api/health", get(handlers::health::health))
        .route("/api/auth/login", post(handlers::auth::login))
        .route("/api/auth/logout", post(handlers::auth::logout))
        .route("/api/auth/me", get(handlers::auth::me))
        .route(
            "/api/internal/mediamtx/auth",
            post(handlers::auth::mediamtx_auth),
        )
        .route(
            "/api/public/cameras",
            get(handlers::cameras::list_public_cameras),
        )
        .route(
            "/api/public/cameras/{id}/snapshot",
            get(handlers::cameras::snapshot_public_camera),
        )
        // Stream routes enforce per-camera authorization (admin OR enabled+public camera).
        .route(
            "/stream/whep/{id}/{profile}",
            post(handlers::stream::whep_offer),
        )
        .route(
            "/stream/whep/{id}/{profile}/{session_id}",
            patch(handlers::stream::whep_session).delete(handlers::stream::whep_session),
        )
        .route(
            "/stream/hls/{id}/{profile}/{*file}",
            get(handlers::stream::hls_proxy),
        );

    Router::new()
        .merge(public_routes)
        .merge(protected_routes)
        .fallback_service(ServeDir::new(static_dir))
        .layer(middleware::from_fn(security_headers))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use bytes::Bytes;
    use http_body_util::BodyExt;
    use serde_json::{json, Value};
    use tower::ServiceExt;

    use super::*;
    use crate::domain::{
        BrandPresetRegistry, Camera, CleanupReport, ClipExporter, FaceDetectionOutput,
        FaceDetector, FaceImageStore, PlateDetectionOutput, PlateDetector, PlateImageStore,
        ProbeResult, ProxiedResponse, RecordingStore, RelayProxy, RelaySync, SnapshotCapturer,
        StoredSegment, StreamProber, SyncReport, ThumbnailGenerator,
    };
    use crate::error::{AppError, AppResult};
    use crate::infra::SqliteCameraRepository;
    use crate::services::{
        CameraService, FaceService, HmacAuthService, LoginRateLimiter, PlateService,
        RecordingService, StreamService,
    };

    struct NoopRelay;

    #[async_trait]
    impl RelaySync for NoopRelay {
        async fn upsert_camera(&self, _camera: &Camera) -> AppResult<()> {
            Ok(())
        }
        async fn remove_camera(&self, _camera_id: &str) -> AppResult<()> {
            Ok(())
        }
        async fn sync_all(&self, cameras: &[Camera]) -> AppResult<SyncReport> {
            Ok(SyncReport {
                synced: cameras.len(),
                removed: 0,
                errors: Vec::new(),
            })
        }
        async fn health_check(&self) -> bool {
            true
        }
    }

    #[async_trait]
    impl RelayProxy for NoopRelay {
        async fn proxy_whep_offer(
            &self,
            _path: &str,
            _token: &str,
            _sdp_offer: Bytes,
        ) -> AppResult<ProxiedResponse> {
            Ok(ProxiedResponse {
                status: 201,
                content_type: Some("application/sdp".into()),
                location: Some("/cam_1_sub/whep/sess1".into()),
                link: None,
                cache_control: None,
                body: Bytes::from_static(b"v=0\r\n"),
            })
        }
        async fn proxy_whep_session(
            &self,
            _method: Method,
            _path: &str,
            _session_id: &str,
            _token: &str,
            _content_type: Option<String>,
            _body: Bytes,
        ) -> AppResult<ProxiedResponse> {
            Ok(ProxiedResponse {
                status: 200,
                content_type: None,
                location: None,
                link: None,
                cache_control: None,
                body: Bytes::new(),
            })
        }
        async fn proxy_hls(
            &self,
            _path: &str,
            _file: &str,
            _raw_query: Option<&str>,
            _token: &str,
        ) -> AppResult<ProxiedResponse> {
            Ok(ProxiedResponse {
                status: 200,
                content_type: Some("application/vnd.apple.mpegurl".into()),
                location: None,
                link: None,
                cache_control: None,
                body: Bytes::from_static(b"#EXTM3U\n"),
            })
        }
    }

    struct MockMediaTool;

    #[async_trait]
    impl StreamProber for MockMediaTool {
        async fn probe(&self, _rtsp_url: &str) -> AppResult<ProbeResult> {
            Ok(ProbeResult {
                online: true,
                video_codec: Some("h264".into()),
                audio_codec: Some("aac".into()),
                width: Some(1920),
                height: Some(1080),
                fps: Some(25.0),
                latency_ms: 120,
                webrtc_compatible: true,
                hint: None,
                error: None,
            })
        }
    }

    #[async_trait]
    impl SnapshotCapturer for MockMediaTool {
        async fn capture_jpeg(&self, _rtsp_url: &str) -> AppResult<Vec<u8>> {
            Ok(vec![0xFF, 0xD8, 0xFF, 0xD9])
        }
    }

    #[async_trait]
    impl ThumbnailGenerator for MockMediaTool {
        async fn generate_thumbnail(
            &self,
            _video_path: &std::path::Path,
            _output_path: &std::path::Path,
        ) -> AppResult<()> {
            Ok(())
        }
    }

    #[async_trait]
    impl ClipExporter for MockMediaTool {
        async fn export_clip(
            &self,
            _video_path: &std::path::Path,
            _start_secs: f64,
            _duration_secs: f64,
        ) -> AppResult<Vec<u8>> {
            Ok(vec![0u8; 16])
        }
    }

    struct MockRecordingStore;

    #[async_trait]
    impl RecordingStore for MockRecordingStore {
        async fn list_segments(&self, _camera_id: &str) -> AppResult<Vec<StoredSegment>> {
            Ok(Vec::new())
        }
        async fn resolve_segment_path(
            &self,
            _camera_id: &str,
            _filename: &str,
        ) -> AppResult<std::path::PathBuf> {
            Err(AppError::NotFound("not found".into()))
        }
        async fn delete_segment(&self, _camera_id: &str, _filename: &str) -> AppResult<u64> {
            Ok(0)
        }
        async fn enforce_quota(
            &self,
            _camera_id: &str,
            _max_bytes: u64,
            _pinned_filenames: &std::collections::HashSet<String>,
        ) -> AppResult<CleanupReport> {
            Ok(CleanupReport::default())
        }
    }

    struct MockFaceDetector;

    #[async_trait]
    impl FaceDetector for MockFaceDetector {
        async fn detect_faces(&self, _jpeg_bytes: &[u8]) -> AppResult<FaceDetectionOutput> {
            Ok(FaceDetectionOutput::default())
        }
        async fn is_available(&self) -> bool {
            true
        }
    }

    struct MockFaceStore;

    #[async_trait]
    impl FaceImageStore for MockFaceStore {
        async fn save_images(
            &self,
            _camera_id: &str,
            _crop_filename: &str,
            _crop_jpeg: &[u8],
            _frame_filename: &str,
            _frame_jpeg: &[u8],
        ) -> AppResult<()> {
            Ok(())
        }
        async fn resolve_image_path(
            &self,
            _camera_id: &str,
            _filename: &str,
        ) -> AppResult<std::path::PathBuf> {
            Err(AppError::NotFound("not found".into()))
        }
        async fn delete_images(&self, _camera_id: &str, _filenames: &[String]) -> AppResult<()> {
            Ok(())
        }
    }

    struct MockPlateDetector;

    #[async_trait]
    impl PlateDetector for MockPlateDetector {
        async fn detect_plates_for_camera(
            &self,
            _camera_id: &str,
            _jpeg_bytes: &[u8],
            _motion_check: bool,
        ) -> AppResult<PlateDetectionOutput> {
            Ok(PlateDetectionOutput::default())
        }
        async fn is_available(&self) -> bool {
            true
        }
    }

    struct MockPlateStore;

    #[async_trait]
    impl PlateImageStore for MockPlateStore {
        async fn save_images(
            &self,
            _camera_id: &str,
            _crop_filename: &str,
            _crop_jpeg: &[u8],
            _frame_filename: &str,
            _frame_jpeg: &[u8],
        ) -> AppResult<()> {
            Ok(())
        }
        async fn resolve_image_path(
            &self,
            _camera_id: &str,
            _filename: &str,
        ) -> AppResult<std::path::PathBuf> {
            Err(AppError::NotFound("not found".into()))
        }
        async fn delete_images(&self, _camera_id: &str, _filenames: &[String]) -> AppResult<()> {
            Ok(())
        }
    }

    async fn test_router() -> Router {
        let repo = Arc::new(
            SqliteCameraRepository::connect("sqlite::memory:")
                .await
                .unwrap(),
        );
        let relay = Arc::new(NoopRelay);
        let media = Arc::new(MockMediaTool);
        let rec_store = Arc::new(MockRecordingStore);
        let presets = Arc::new(BrandPresetRegistry::default_registry());
        let auth = Arc::new(HmacAuthService::new(
            "secret-pass",
            "session-secret",
            "internal-secret",
            3600,
        ));
        let camera_service = Arc::new(CameraService::new(
            repo.clone(),
            repo.clone(),
            relay.clone(),
            presets.clone(),
        ));
        let stream_service = Arc::new(StreamService::new(
            repo.clone(),
            relay,
            media.clone(),
            media.clone(),
            auth.clone(),
        ));
        let recording_service = Arc::new(RecordingService::new(
            repo.clone(),
            repo.clone(),
            rec_store,
            media.clone(),
            media.clone(),
        ));
        let face_service = Arc::new(FaceService::new(
            repo.clone(),
            repo.clone(),
            Arc::new(MockFaceDetector),
            Arc::new(MockFaceStore),
            media.clone(),
        ));
        let plate_service = Arc::new(PlateService::new(
            repo.clone(),
            repo,
            Arc::new(MockPlateDetector),
            Arc::new(MockPlateStore),
            media,
        ));
        let state = AppState {
            auth_service: auth,
            camera_service,
            stream_service,
            recording_service,
            face_service,
            plate_service,
            login_rate_limiter: Arc::new(LoginRateLimiter::new(10, 300)),
            preset_registry: presets,
            cookie_secure: false,
            session_ttl_secs: 3600,
        };
        build_router(state, "static")
    }

    #[tokio::test]
    async fn health_auth_cookie_and_masked_crud_flow() {
        let app = test_router().await;

        // 1. Health endpoint is public
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // 2. Unauthenticated camera access is blocked
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/cameras")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 3. Login sets HttpOnly + SameSite=Lax cookie
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "password": "secret-pass" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let set_cookie = resp
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("SameSite=Lax"));
        let cookie_pair = set_cookie.split(';').next().unwrap().to_string();

        // 4. Create camera with raw EZVIZ secret & verify response masks credentials
        let create_body = json!({
            "name": "Garasi",
            "group_name": "Rumah",
            "brand": "ezviz",
            "main_stream_url": "rtsp://admin:TOPSECRET@192.168.1.50:554/h264/ch1/main/av_stream",
            "sub_stream_url": "rtsp://admin:TOPSECRET@192.168.1.50:554/h264/ch1/sub/av_stream"
        });
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/cameras")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::from(create_body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
        let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let body_str = String::from_utf8(body_bytes.to_vec()).unwrap();
        assert!(!body_str.contains("TOPSECRET"));
        assert!(body_str.contains("admin:***"));

        let created: Value = serde_json::from_str(&body_str).unwrap();
        let cam_id = created["camera"]["id"].as_str().unwrap();

        // 5. Probe endpoint works when authenticated
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/api/cameras/{cam_id}/probe"))
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // 6. WHEP stream proxy rewrites Location header
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/stream/whep/{cam_id}/sub"))
                    .header(header::COOKIE, &cookie_pair)
                    .header(header::CONTENT_TYPE, "application/sdp")
                    .body(Body::from("v=0\r\n"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
        assert_eq!(
            resp.headers()
                .get(header::LOCATION)
                .unwrap()
                .to_str()
                .unwrap(),
            format!("/stream/whep/{cam_id}/sub/sess1")
        );

        // 7. Static manifest.json serves cleanly
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/manifest.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let manifest_bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let manifest_text = String::from_utf8(manifest_bytes.to_vec()).unwrap();
        assert!(manifest_text.contains("RustEye"));

        // 8. Private camera cannot be watched or snapshotted without login
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/stream/hls/{cam_id}/sub/index.m3u8"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/public/cameras/{cam_id}/snapshot"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 9. Mark camera public -> unauthenticated viewers can list, stream, and snapshot without seeing RTSP URLs
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PUT)
                    .uri(format!("/api/cameras/{cam_id}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::from(json!({ "is_public": true }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/public/cameras")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let pub_bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let pub_str = String::from_utf8(pub_bytes.to_vec()).unwrap();
        assert!(pub_str.contains("Garasi"));
        assert!(!pub_str.contains("rtsp://"));
        assert!(!pub_str.contains("192.168.1.50"));

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/stream/hls/{cam_id}/sub/index.m3u8"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let resp = app
            .oneshot(
                Request::builder()
                    .uri(format!("/api/public/cameras/{cam_id}/snapshot"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }
}
