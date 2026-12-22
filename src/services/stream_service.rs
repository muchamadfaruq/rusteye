use std::sync::Arc;

use bytes::Bytes;
use http::Method;

use crate::domain::{
    AuthService, ProbeResult, ProxiedResponse, RelayProxy, SnapshotCapturer, StreamProber,
    StreamProfile,
};
use crate::error::{AppError, AppResult};
use crate::repositories::CameraReader;

const STREAM_TOKEN_TTL_SECS: u64 = 120;

/// Handles probing, snapshots, and authenticated WHEP/HLS stream proxying.
#[derive(Clone)]
pub struct StreamService {
    reader: Arc<dyn CameraReader>,
    proxy: Arc<dyn RelayProxy>,
    prober: Arc<dyn StreamProber>,
    snapshot: Arc<dyn SnapshotCapturer>,
    auth: Arc<dyn AuthService>,
}

impl StreamService {
    pub fn new(
        reader: Arc<dyn CameraReader>,
        proxy: Arc<dyn RelayProxy>,
        prober: Arc<dyn StreamProber>,
        snapshot: Arc<dyn SnapshotCapturer>,
        auth: Arc<dyn AuthService>,
    ) -> Self {
        Self {
            reader,
            proxy,
            prober,
            snapshot,
            auth,
        }
    }

    pub async fn probe_camera(&self, id: &str, profile: StreamProfile) -> AppResult<ProbeResult> {
        let camera = self
            .reader
            .find_by_id(id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;
        let url = camera.stream_url_for(profile);
        self.prober.probe(url).await
    }

    pub async fn probe_raw_url(&self, rtsp_url: &str) -> AppResult<ProbeResult> {
        self.prober.probe(rtsp_url).await
    }

    pub async fn capture_camera_snapshot(
        &self,
        id: &str,
        profile: StreamProfile,
        is_admin: bool,
    ) -> AppResult<Vec<u8>> {
        let camera = self.require_streamable_camera(id, is_admin).await?;
        let url = camera.stream_url_for(profile);
        self.snapshot.capture_jpeg(url).await
    }

    pub async fn proxy_whep_offer(
        &self,
        id: &str,
        profile: StreamProfile,
        sdp_offer: Bytes,
        is_admin: bool,
    ) -> AppResult<ProxiedResponse> {
        let camera = self.require_streamable_camera(id, is_admin).await?;
        let path = camera.mediamtx_path(profile);
        let token = self.auth.create_stream_token(&path, STREAM_TOKEN_TTL_SECS)?;
        let mut resp = self.proxy.proxy_whep_offer(&path, &token, sdp_offer).await?;

        if let Some(location) = resp.location.take() {
            resp.location = Some(rewrite_whep_location(id, profile, &location));
        }

        Ok(resp)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn proxy_whep_session(
        &self,
        method: Method,
        id: &str,
        profile: StreamProfile,
        session_id: &str,
        content_type: Option<String>,
        body: Bytes,
        is_admin: bool,
    ) -> AppResult<ProxiedResponse> {
        let camera = self.require_streamable_camera(id, is_admin).await?;
        let path = camera.mediamtx_path(profile);
        let token = self.auth.create_stream_token(&path, STREAM_TOKEN_TTL_SECS)?;
        self.proxy
            .proxy_whep_session(method, &path, session_id, &token, content_type, body)
            .await
    }

    pub async fn proxy_hls(
        &self,
        id: &str,
        profile: StreamProfile,
        file: &str,
        raw_query: Option<&str>,
        is_admin: bool,
    ) -> AppResult<ProxiedResponse> {
        let camera = self.require_streamable_camera(id, is_admin).await?;
        let path = camera.mediamtx_path(profile);
        let token = self.auth.create_stream_token(&path, STREAM_TOKEN_TTL_SECS)?;
        self.proxy.proxy_hls(&path, file, raw_query, &token).await
    }

    async fn require_streamable_camera(
        &self,
        id: &str,
        is_admin: bool,
    ) -> AppResult<crate::domain::Camera> {
        let camera = self
            .reader
            .find_by_id(id)
            .await?
            .ok_or_else(|| AppError::NotFound("Kamera tidak ditemukan".to_string()))?;
        if !camera.enabled {
            return Err(AppError::Forbidden(
                "Kamera ini sedang dinonaktifkan".to_string(),
            ));
        }
        if !is_admin && !camera.is_public {
            return Err(AppError::Unauthorized(
                "Kamera ini hanya dapat diakses setelah login admin".to_string(),
            ));
        }
        Ok(camera)
    }
}

fn rewrite_whep_location(camera_id: &str, profile: StreamProfile, location: &str) -> String {
    let without_query = location.split('?').next().unwrap_or(location);
    if let Some(idx) = without_query.rfind('/') {
        let session_id = &without_query[idx + 1..];
        if !session_id.is_empty() {
            return format!("/stream/whep/{camera_id}/{}/{session_id}", profile.as_str());
        }
    }
    location.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_mediamtx_whep_location_header() {
        let rewritten = rewrite_whep_location(
            "abc123",
            StreamProfile::Sub,
            "/cam_abc123_sub/whep/6d2c1b0e-1234",
        );
        assert_eq!(rewritten, "/stream/whep/abc123/sub/6d2c1b0e-1234");
    }
}
