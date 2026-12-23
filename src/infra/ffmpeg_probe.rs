use std::process::Stdio;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde::Deserialize;
use tokio::process::Command;
use tokio::time::timeout;
use tracing::{debug, warn};

use crate::domain::{
    mask_rtsp_url, validate_rtsp_url, ClipExporter, ProbeResult, SnapshotCapturer, StreamProber,
    ThumbnailGenerator,
};
use crate::error::{AppError, AppResult};

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
}

#[derive(Clone)]
pub struct FfmpegRunner {
    probe_timeout: Duration,
    snapshot_timeout: Duration,
}

impl FfmpegRunner {
    pub fn new(probe_timeout_secs: u64, snapshot_timeout_secs: u64) -> Self {
        Self {
            probe_timeout: Duration::from_secs(probe_timeout_secs.max(2)),
            snapshot_timeout: Duration::from_secs(snapshot_timeout_secs.max(2)),
        }
    }
}

fn parse_fps(raw: Option<&str>) -> Option<f32> {
    let val = raw?.trim();
    if val.is_empty() || val == "0/0" {
        return None;
    }
    if let Some((num_s, den_s)) = val.split_once('/') {
        let num: f32 = num_s.parse().ok()?;
        let den: f32 = den_s.parse().ok()?;
        if den <= 0.0 || num <= 0.0 {
            return None;
        }
        let fps = num / den;
        if fps.is_finite() && fps > 0.0 && fps <= 240.0 {
            return Some((fps * 10.0).round() / 10.0);
        }
        None
    } else {
        val.parse::<f32>()
            .ok()
            .filter(|f| f.is_finite() && *f > 0.0 && *f <= 240.0)
            .map(|f| (f * 10.0).round() / 10.0)
    }
}

fn sanitize_error_message(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("401") || lower.contains("unauthorized") {
        return "Autentikasi ditolak oleh kamera (username/password/Verification Code salah)."
            .to_string();
    }
    if lower.contains("404") || lower.contains("not found") {
        return "Path stream RTSP tidak ditemukan di kamera (periksa brand/channel).".to_string();
    }
    if lower.contains("connection refused") {
        return "Koneksi ditolak kamera (pastikan port RTSP 554 aktif).".to_string();
    }
    if lower.contains("no route to host") || lower.contains("network is unreachable") {
        return "IP kamera tidak dapat dijangkau dari server RustEye.".to_string();
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return "Koneksi ke kamera timeout (kamera offline atau jaringan lambat).".to_string();
    }
    "Kamera tidak merespons atau format stream tidak didukung.".to_string()
}

#[async_trait]
impl StreamProber for FfmpegRunner {
    async fn probe(&self, rtsp_url: &str) -> AppResult<ProbeResult> {
        let valid_url = validate_rtsp_url(rtsp_url)?;
        let masked = mask_rtsp_url(&valid_url);
        let start = Instant::now();

        debug!(url = %masked, "Menjalankan ffprobe untuk tes koneksi kamera");

        let fut = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_streams",
                "-rtsp_transport",
                "tcp",
                "-analyzeduration",
                "3000000",
                "-probesize",
                "3000000",
                &valid_url,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output();

        let output = match timeout(self.probe_timeout, fut).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => {
                warn!(error = %e, "Gagal menjalankan binary ffprobe");
                return Ok(ProbeResult::offline(
                    start.elapsed().as_millis() as u64,
                    "Utilitas ffprobe tidak tersedia di server.".to_string(),
                ));
            }
            Err(_) => {
                return Ok(ProbeResult::offline(
                    start.elapsed().as_millis() as u64,
                    "Tes koneksi timeout. Pastikan kamera aktif dan terhubung di jaringan."
                        .to_string(),
                ));
            }
        };

        let latency_ms = start.elapsed().as_millis() as u64;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            warn!(url = %masked, latency_ms, "ffprobe gagal mengakses stream");
            return Ok(ProbeResult::offline(
                latency_ms,
                sanitize_error_message(&stderr),
            ));
        }

        let parsed: FfprobeOutput = match serde_json::from_slice(&output.stdout) {
            Ok(data) => data,
            Err(_) => {
                return Ok(ProbeResult::offline(
                    latency_ms,
                    "Output ffprobe tidak dapat dibaca.".to_string(),
                ));
            }
        };

        let video = parsed
            .streams
            .iter()
            .find(|s| s.codec_type.as_deref() == Some("video"));
        let audio = parsed
            .streams
            .iter()
            .find(|s| s.codec_type.as_deref() == Some("audio"));

        let Some(video_stream) = video else {
            return Ok(ProbeResult::offline(
                latency_ms,
                "Stream aktif namun tidak ditemukan track video.".to_string(),
            ));
        };

        let video_codec = video_stream
            .codec_name
            .as_deref()
            .map(|s| s.to_ascii_lowercase());
        let audio_codec = audio
            .and_then(|s| s.codec_name.as_deref())
            .map(|s| s.to_ascii_lowercase());
        let fps = parse_fps(video_stream.avg_frame_rate.as_deref())
            .or_else(|| parse_fps(video_stream.r_frame_rate.as_deref()));

        let webrtc_compatible = matches!(
            video_codec.as_deref(),
            Some("h264" | "vp8" | "vp9")
        );

        let hint = match video_codec.as_deref() {
            Some("hevc" | "h265") => Some(
                "Codec H.265/HEVC terdeteksi; beberapa browser akan otomatis memakai mode HLS fallback."
                    .to_string(),
            ),
            Some("h264") if matches!(audio_codec.as_deref(), Some("aac")) => Some(
                "Video H.264 kompatibel penuh dengan WebRTC. Jika audio AAC tidak berbunyi di WebRTC, gunakan mode HLS."
                    .to_string(),
            ),
            _ => None,
        };

        Ok(ProbeResult {
            online: true,
            video_codec,
            audio_codec,
            width: video_stream.width,
            height: video_stream.height,
            fps,
            latency_ms,
            webrtc_compatible,
            hint,
            error: None,
        })
    }
}

#[async_trait]
impl SnapshotCapturer for FfmpegRunner {
    async fn capture_jpeg(&self, rtsp_url: &str) -> AppResult<Vec<u8>> {
        let valid_url = validate_rtsp_url(rtsp_url)?;
        let masked = mask_rtsp_url(&valid_url);

        debug!(url = %masked, "Mengambil snapshot JPEG dari kamera");

        let fut = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-rtsp_transport",
                "tcp",
                "-i",
                &valid_url,
                "-frames:v",
                "1",
                "-f",
                "image2pipe",
                "-vcodec",
                "mjpeg",
                "-q:v",
                "4",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output();

        let output = match timeout(self.snapshot_timeout, fut).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => {
                warn!(error = %e, "Gagal menjalankan binary ffmpeg");
                return Err(AppError::Internal(
                    "Utilitas ffmpeg tidak tersedia di server.".to_string(),
                ));
            }
            Err(_) => {
                return Err(AppError::BadGateway(
                    "Pengambilan snapshot timeout.".to_string(),
                ));
            }
        };

        if !output.status.success() || output.stdout.is_empty() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            warn!(url = %masked, "ffmpeg gagal mengambil snapshot");
            return Err(AppError::BadGateway(sanitize_error_message(&stderr)));
        }

        Ok(output.stdout)
    }

    async fn capture_burst_jpegs(
        &self,
        stream_url: &str,
        max_frames: u8,
        fps: f32,
    ) -> AppResult<Vec<Vec<u8>>> {
        let count = max_frames.clamp(1, 5);
        if count == 1 {
            return Ok(vec![self.capture_jpeg(stream_url).await?]);
        }

        let is_http = stream_url.starts_with("http://") || stream_url.starts_with("https://");
        let valid_url = if is_http {
            stream_url.to_string()
        } else {
            validate_rtsp_url(stream_url)?
        };

        let fps_arg = format!("fps={:.1}", fps.clamp(1.0, 5.0));
        let count_arg = count.to_string();

        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error"]);
        if !is_http {
            cmd.args(["-rtsp_transport", "tcp"]);
        }
        cmd.args(["-i", &valid_url, "-vf", &fps_arg, "-frames:v", &count_arg])
            .args(["-f", "image2pipe", "-vcodec", "mjpeg", "-q:v", "4", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let output = match timeout(self.snapshot_timeout + Duration::from_secs(3), cmd.output()).await
        {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => {
                return Err(AppError::Internal(format!(
                    "Gagal menjalankan ffmpeg burst capture: {e}"
                )));
            }
            Err(_) => {
                return Err(AppError::BadGateway(
                    "Pengambilan burst frame AI timeout.".to_string(),
                ));
            }
        };

        let frames = split_mjpeg_frames(&output.stdout);
        if frames.is_empty() {
            return Err(AppError::BadGateway(
                "Tidak ada frame JPEG yang berhasil diambil.".to_string(),
            ));
        }
        Ok(frames)
    }
}

/// Splits concatenated MJPEG stream bytes into individual JPEG frames (`FF D8 .. FF D9`).
fn split_mjpeg_frames(data: &[u8]) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    let mut i = 0;
    while i + 1 < data.len() {
        if data[i] == 0xFF && data[i + 1] == 0xD8 {
            let start = i;
            i += 2;
            while i + 1 < data.len() {
                if data[i] == 0xFF && data[i + 1] == 0xD9 {
                    frames.push(data[start..=i + 1].to_vec());
                    i += 2;
                    break;
                }
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    frames
}

#[async_trait]
impl ThumbnailGenerator for FfmpegRunner {
    async fn generate_thumbnail(
        &self,
        video_path: &std::path::Path,
        output_path: &std::path::Path,
    ) -> AppResult<()> {
        let tmp_thumb = output_path.with_extension("tmp.jpg");
        let run_ffmpeg = |seek: &str| {
            let video = video_path.to_path_buf();
            let out = tmp_thumb.clone();
            let seek_s = seek.to_string();
            let dur = self.snapshot_timeout;
            async move {
                let fut = Command::new("ffmpeg")
                    .args([
                        "-y",
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-ss",
                        &seek_s,
                        "-i",
                    ])
                    .arg(&video)
                    .args(["-vframes", "1", "-vf", "scale=320:-1", "-q:v", "6"])
                    .arg(&out)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .status();
                timeout(dur, fut).await
            }
        };

        let ok = match run_ffmpeg("1").await {
            Ok(Ok(status)) if status.success() && tmp_thumb.is_file() => true,
            _ => matches!(run_ffmpeg("0").await, Ok(Ok(status)) if status.success() && tmp_thumb.is_file()),
        };

        if !ok {
            let _ = tokio::fs::remove_file(&tmp_thumb).await;
            return Err(AppError::NotFound(
                "Gagal membuat thumbnail rekaman".to_string(),
            ));
        }

        tokio::fs::rename(&tmp_thumb, output_path)
            .await
            .map_err(|e| AppError::Internal(format!("Gagal menyimpan thumbnail rekaman: {e}")))?;
        Ok(())
    }
}

#[async_trait]
impl ClipExporter for FfmpegRunner {
    async fn export_clip(
        &self,
        video_path: &std::path::Path,
        start_secs: f64,
        duration_secs: f64,
    ) -> AppResult<Vec<u8>> {
        let tmp_path = std::env::temp_dir().join(format!(
            "rusteye_clip_{}.mp4",
            uuid::Uuid::new_v4().simple()
        ));

        let start_arg = format!("{:.3}", start_secs.max(0.0));
        let dur_arg = format!("{:.3}", duration_secs.clamp(5.0, 300.0));

        let fut = Command::new("ffmpeg")
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-ss",
                &start_arg,
                "-i",
            ])
            .arg(video_path)
            .args(["-t", &dur_arg, "-c", "copy", "-movflags", "+faststart"])
            .arg(&tmp_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output();

        let clip_timeout = Duration::from_secs(30);
        let output = match timeout(clip_timeout, fut).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err(AppError::Internal(format!(
                    "Gagal menjalankan ffmpeg untuk potong klip: {e}"
                )));
            }
            Err(_) => {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err(AppError::BadGateway(
                    "Proses pemotongan klip timeout.".to_string(),
                ));
            }
        };

        if !output.status.success() || !tmp_path.is_file() {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(AppError::Internal(
                "FFmpeg gagal memotong klip rekaman.".to_string(),
            ));
        }

        let bytes = tokio::fs::read(&tmp_path).await.map_err(|e| {
            AppError::Internal(format!("Gagal membaca hasil klip rekaman: {e}"))
        })?;
        let _ = tokio::fs::remove_file(&tmp_path).await;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_concatenated_mjpeg_frames_cleanly() {
        let f1 = [0xFF, 0xD8, 0x01, 0x02, 0xFF, 0xD9];
        let f2 = [0xFF, 0xD8, 0x03, 0x04, 0x05, 0xFF, 0xD9];
        let mut combined = Vec::new();
        combined.extend_from_slice(&f1);
        combined.extend_from_slice(&f2);

        let split = split_mjpeg_frames(&combined);
        assert_eq!(split.len(), 2);
        assert_eq!(split[0], f1);
        assert_eq!(split[1], f2);
    }

    #[test]
    fn parses_rational_and_decimal_fps() {
        assert_eq!(parse_fps(Some("25/1")), Some(25.0));
        assert_eq!(parse_fps(Some("30000/1001")), Some(30.0));
        assert_eq!(parse_fps(Some("15")), Some(15.0));
        assert_eq!(parse_fps(Some("0/0")), None);
        assert_eq!(parse_fps(None), None);
    }

    #[test]
    fn sanitizes_ffmpeg_errors_without_leaking_url() {
        let msg = sanitize_error_message("rtsp://admin:SECRET@1.2.3.4/ch1: Server returned 401 Unauthorized");
        assert!(!msg.contains("SECRET"));
        assert!(msg.contains("Autentikasi ditolak"));
    }
}
