use std::collections::HashSet;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use http::{header, Method};
use serde::Deserialize;
use serde_json::json;
use tracing::{debug, warn};

use crate::domain::{mask_rtsp_url, Camera, ProxiedResponse, RelayProxy, RelaySync, SyncReport};
use crate::error::{AppError, AppResult};

pub const MEDIAMTX_INTERNAL_USER: &str = "rusteye-internal";

#[derive(Debug, Deserialize)]
struct PathListResponse {
    #[serde(default)]
    items: Vec<PathListItem>,
}

#[derive(Debug, Deserialize)]
struct PathListItem {
    name: String,
}

#[derive(Clone)]
pub struct MediaMtxClient {
    http: reqwest::Client,
    api_url: String,
    whep_url: String,
    hls_url: String,
    internal_secret: String,
}

impl MediaMtxClient {
    pub fn new(
        api_url: String,
        whep_url: String,
        hls_url: String,
        internal_secret: String,
    ) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            http,
            api_url: api_url.trim_end_matches('/').to_string(),
            whep_url: whep_url.trim_end_matches('/').to_string(),
            hls_url: hls_url.trim_end_matches('/').to_string(),
            internal_secret,
        }
    }

    async fn upsert_path(&self, path_name: &str, source_url: &str, record: bool) -> AppResult<()> {
        let body = json!({
            "source": source_url,
            "sourceOnDemand": !record,
            "sourceOnDemandStartTimeout": "10s",
            "sourceOnDemandCloseAfter": "30s",
            "rtspTransport": "tcp",
            "record": record,
            "recordFormat": "fmp4",
            "recordSegmentDuration": "5m",
            "recordPartDuration": "1s",
            "recordDeleteAfter": "0s"
        });

        let add_url = format!("{}/v3/config/paths/add/{path_name}", self.api_url);
        let resp = self
            .http
            .post(&add_url)
            .basic_auth(MEDIAMTX_INTERNAL_USER, Some(&self.internal_secret))
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                AppError::BadGateway(format!(
                    "Tidak dapat terhubung ke MediaMTX API saat menambah path '{path_name}': {e}"
                ))
            })?;

        if resp.status().is_success() {
            debug!(
                path = path_name,
                source = %mask_rtsp_url(source_url),
                "Path MediaMTX berhasil ditambahkan"
            );
            return Ok(());
        }

        // MediaMTX returns 400 when path already exists; fall back to replace.
        if resp.status() == reqwest::StatusCode::BAD_REQUEST {
            let replace_url = format!("{}/v3/config/paths/replace/{path_name}", self.api_url);
            let replace_resp = self
                .http
                .post(&replace_url)
                .basic_auth(MEDIAMTX_INTERNAL_USER, Some(&self.internal_secret))
                .json(&body)
                .send()
                .await
                .map_err(|e| {
                    AppError::BadGateway(format!(
                        "Tidak dapat terhubung ke MediaMTX API saat memperbarui path '{path_name}': {e}"
                    ))
                })?;

            if replace_resp.status().is_success() {
                debug!(
                    path = path_name,
                    source = %mask_rtsp_url(source_url),
                    "Path MediaMTX berhasil diperbarui"
                );
                return Ok(());
            }

            let status = replace_resp.status();
            let err_text = replace_resp.text().await.unwrap_or_default();
            return Err(AppError::BadGateway(format!(
                "MediaMTX menolak update path '{path_name}' ({status}): {err_text}"
            )));
        }

        let status = resp.status();
        let err_text = resp.text().await.unwrap_or_default();
        Err(AppError::BadGateway(format!(
            "MediaMTX menolak tambah path '{path_name}' ({status}): {err_text}"
        )))
    }

    async fn delete_path(&self, path_name: &str) -> AppResult<()> {
        let url = format!("{}/v3/config/paths/delete/{path_name}", self.api_url);
        let resp = self
            .http
            .delete(&url)
            .basic_auth(MEDIAMTX_INTERNAL_USER, Some(&self.internal_secret))
            .send()
            .await
            .map_err(|e| {
                AppError::BadGateway(format!(
                    "Tidak dapat terhubung ke MediaMTX API saat menghapus path '{path_name}': {e}"
                ))
            })?;

        if resp.status().is_success() || resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(());
        }

        let status = resp.status();
        let err_text = resp.text().await.unwrap_or_default();
        Err(AppError::BadGateway(format!(
            "MediaMTX gagal menghapus path '{path_name}' ({status}): {err_text}"
        )))
    }

    async fn list_paths(&self) -> AppResult<Vec<String>> {
        let url = format!("{}/v3/config/paths/list?itemsPerPage=1000", self.api_url);
        let resp = self
            .http
            .get(&url)
            .basic_auth(MEDIAMTX_INTERNAL_USER, Some(&self.internal_secret))
            .send()
            .await
            .map_err(|e| {
                AppError::BadGateway(format!("Tidak dapat terhubung ke MediaMTX API: {e}"))
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err_text = resp.text().await.unwrap_or_default();
            return Err(AppError::BadGateway(format!(
                "MediaMTX gagal membaca daftar path ({status}): {err_text}"
            )));
        }

        let parsed: PathListResponse = resp
            .json()
            .await
            .map_err(|e| AppError::BadGateway(format!("Respons MediaMTX tidak valid: {e}")))?;
        Ok(parsed.items.into_iter().map(|i| i.name).collect())
    }
}

#[async_trait]
impl RelaySync for MediaMtxClient {
    async fn upsert_camera(&self, camera: &Camera) -> AppResult<()> {
        if !camera.enabled {
            return self.remove_camera(&camera.id).await;
        }

        self.upsert_path(
            &camera.main_path_name(),
            &camera.main_stream_url,
            camera.record_enabled,
        )
        .await?;

        if let Some(sub_url) = camera
            .sub_stream_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.upsert_path(&camera.sub_path_name(), sub_url, false)
                .await?;
        } else if let Err(err) = self.delete_path(&camera.sub_path_name()).await {
            warn!(camera_id = %camera.id, error = %err, "Gagal membersihkan path sub stream lama");
        }

        Ok(())
    }

    async fn remove_camera(&self, camera_id: &str) -> AppResult<()> {
        let main_path = format!("cam_{camera_id}_main");
        let sub_path = format!("cam_{camera_id}_sub");
        let mut last_err = None;
        if let Err(e) = self.delete_path(&main_path).await {
            last_err = Some(e);
        }
        if let Err(e) = self.delete_path(&sub_path).await {
            last_err = Some(e);
        }
        match last_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    async fn sync_all(&self, cameras: &[Camera]) -> AppResult<SyncReport> {
        let mut report = SyncReport::default();

        let existing = self.list_paths().await?;
        let mut desired_paths: HashSet<String> = HashSet::new();

        for cam in cameras {
            if !cam.enabled {
                continue;
            }
            desired_paths.insert(cam.main_path_name());
            if cam.has_sub_stream() {
                desired_paths.insert(cam.sub_path_name());
            }
        }

        for path_name in existing {
            if path_name.starts_with("cam_") && !desired_paths.contains(&path_name) {
                match self.delete_path(&path_name).await {
                    Ok(()) => report.removed += 1,
                    Err(e) => report.errors.push(format!("{path_name}: {e}")),
                }
            }
        }

        for cam in cameras {
            if !cam.enabled {
                continue;
            }
            match self.upsert_camera(cam).await {
                Ok(()) => report.synced += 1,
                Err(e) => report.errors.push(format!("{}: {e}", cam.name)),
            }
        }

        Ok(report)
    }

    async fn health_check(&self) -> bool {
        let url = format!("{}/v3/config/paths/list?itemsPerPage=1", self.api_url);
        let Ok(resp) = self
            .http
            .get(&url)
            .basic_auth(MEDIAMTX_INTERNAL_USER, Some(&self.internal_secret))
            .timeout(Duration::from_secs(3))
            .send()
            .await
        else {
            return false;
        };
        resp.status().is_success()
    }
}

fn validate_safe_segment(segment: &str, label: &str) -> AppResult<()> {
    if segment.is_empty()
        || segment.starts_with('/')
        || segment.contains("..")
        || segment.contains('\\')
    {
        return Err(AppError::Validation(format!("{label} tidak valid")));
    }
    Ok(())
}

async fn to_proxied_response(resp: reqwest::Response) -> AppResult<ProxiedResponse> {
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let body = resp
        .bytes()
        .await
        .map_err(|e| AppError::BadGateway(format!("Gagal membaca respons stream: {e}")))?;

    Ok(ProxiedResponse {
        status,
        content_type: header_value_str(&headers, header::CONTENT_TYPE),
        location: header_value_str(&headers, header::LOCATION),
        link: header_value_str(&headers, header::LINK),
        cache_control: header_value_str(&headers, header::CACHE_CONTROL),
        body,
    })
}

fn header_value_str(headers: &http::HeaderMap, name: header::HeaderName) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string)
}

#[async_trait]
impl RelayProxy for MediaMtxClient {
    async fn proxy_whep_offer(
        &self,
        path: &str,
        token: &str,
        sdp_offer: Bytes,
    ) -> AppResult<ProxiedResponse> {
        let mut url = reqwest::Url::parse(&format!("{}/{path}/whep", self.whep_url))
            .map_err(|e| AppError::Internal(format!("URL WHEP tidak valid: {e}")))?;
        url.query_pairs_mut().append_pair("token", token);

        let resp = self
            .http
            .post(url)
            .header(header::CONTENT_TYPE, "application/sdp")
            .body(sdp_offer)
            .send()
            .await
            .map_err(|e| {
                AppError::BadGateway(format!("Gagal meneruskan offer WebRTC ke MediaMTX: {e}"))
            })?;

        to_proxied_response(resp).await
    }

    async fn proxy_whep_session(
        &self,
        method: Method,
        path: &str,
        session_id: &str,
        token: &str,
        content_type: Option<String>,
        body: Bytes,
    ) -> AppResult<ProxiedResponse> {
        validate_safe_segment(session_id, "Session ID WebRTC")?;
        if session_id.contains('/') {
            return Err(AppError::Validation(
                "Session ID WebRTC tidak valid".to_string(),
            ));
        }

        let mut url = reqwest::Url::parse(&format!("{}/{path}/whep/{session_id}", self.whep_url))
            .map_err(|e| AppError::Internal(format!("URL sesi WHEP tidak valid: {e}")))?;
        url.query_pairs_mut().append_pair("token", token);

        let req_method = reqwest::Method::from_bytes(method.as_str().as_bytes())
            .map_err(|_| AppError::Validation("Metode HTTP tidak didukung".to_string()))?;

        let mut req = self.http.request(req_method, url);
        if let Some(ct) = content_type {
            req = req.header(header::CONTENT_TYPE, ct);
        }
        if !body.is_empty() {
            req = req.body(body);
        }

        let resp = req.send().await.map_err(|e| {
            AppError::BadGateway(format!("Gagal meneruskan sesi WebRTC ke MediaMTX: {e}"))
        })?;

        to_proxied_response(resp).await
    }

    async fn proxy_hls(
        &self,
        path: &str,
        file: &str,
        raw_query: Option<&str>,
        token: &str,
    ) -> AppResult<ProxiedResponse> {
        validate_safe_segment(file, "Path file HLS")?;

        let mut url = reqwest::Url::parse(&format!("{}/{path}/{file}", self.hls_url))
            .map_err(|e| AppError::Internal(format!("URL HLS tidak valid: {e}")))?;
        {
            let mut pairs = url.query_pairs_mut();
            if let Some(q) = raw_query {
                for (k, v) in url::form_urlencoded::parse(q.as_bytes()) {
                    if k != "token" {
                        pairs.append_pair(&k, &v);
                    }
                }
            }
            pairs.append_pair("token", token);
        }

        let resp = self.http.get(url).send().await.map_err(|e| {
            AppError::BadGateway(format!("Gagal meneruskan stream HLS dari MediaMTX: {e}"))
        })?;

        to_proxied_response(resp).await
    }
}
