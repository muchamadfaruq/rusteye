# AGENTS.md — Pakem Arsitektur & Pengembangan RustEye

Dokumen ini adalah panduan wajib bagi AI / developer saat membaca, mengubah, atau menambah fitur pada repository **RustEye** (*self-hosted CCTV live viewer & smart recording*).

---

## 1. Ringkasan Stack
- **Backend:** Rust (Axum, Tokio, SQLx + SQLite, Reqwest, Chrono)
- **Media Relay & Recording:** MediaMTX (WebRTC/WHEP, Low-Latency HLS, fMP4 recording)
- **Media Processing & AI:** FFmpeg/FFprobe (probe, snapshot, thumbnail), OpenCV YuNet ONNX (`scripts/detect_faces.py`)
- **Frontend:** Static Mobile-First PWA (`static/index.html`, `static/js/app.js`, Alpine.js, Tailwind CSS, tema gelap)

---

## 2. Arsitektur Layer & Batasan Ketergantungan

Kode backend menerapkan **Clean / Hexagonal Architecture** dengan **Dependency Inversion** yang ketat:

```text
handlers/ & routes/  ──▶  services/  ──▶  domain/ & repositories/ (traits)
                                                ▲
                                                │ (implements)
                                              infra/
```

1. **`src/domain/`**
   - Berisi entitas domain, DTO response, validasi domain, masking kredensial, dan trait *ports* (`ports.rs`).
   - **Batasan:** Dilarang mengimpor dari `infra/`, `services/`, `handlers/`, atau `routes/`.
2. **`src/repositories/`**
   - Berisi trait kontrak penyimpanan data (`CameraReader`, `CameraWriter`, `FaceEventRepository`, `RecordingSegmentRepository`).
   - **Batasan:** Hanya definisi trait, tanpa implementasi SQL.
3. **`src/services/`**
   - Berisi orkestrasi logika bisnis (`CameraService`, `StreamService`, `RecordingService`, `FaceService`, `HmacAuthService`).
   - **Batasan:** Hanya boleh bergantung pada `Arc<dyn Trait>`. **Dilarang** memanggil `sqlx`, `reqwest`, `std::fs`, atau mengeksekusi CLI eksternal (`ffmpeg`, `ffprobe`, `python3`) secara langsung di layer ini.
4. **`src/infra/`**
   - Implementasi konkret dari trait `repositories/` dan `domain/ports.rs` (`SqliteCameraRepository`, `MediaMtxClient`, `FfmpegRunner`, `FsRecordingStore`, `OpenCvFaceDetector`, `FsFaceImageStore`).
   - Semua operasi I/O blocking (`std::fs`) wajib dibungkus dalam `tokio::task::spawn_blocking`.
5. **`src/handlers/` & `src/routes/`**
   - HTTP layer Axum (parsing request/query/path, memanggil `services/`, mengembalikan `AppResult<Json<_>>` atau `Response`).
   - **Batasan:** Tidak boleh berisi logika bisnis kompleks atau query database langsung.
6. **`src/main.rs`**
   - *Composition Root* (Dependency Injection terpusat) + background workers (face scanner, recording quota pruning, initial MediaMTX sync).

---

## 3. Prinsip SOLID (Wajib Diterapkan)

- **S — Single Responsibility (SRP):** Setiap struct, trait, dan module hanya punya 1 tanggung jawab jelas.
- **O — Open/Closed (OCP):** Penambahan variasi baru (misal preset brand kamera di `BrandPresetRegistry`) dilakukan dengan menambah implementasi trait baru tanpa mengubah logika inti.
- **L — Liskov Substitution (LSP):** Semua implementasi trait (produksi maupun mock di unit test) wajib mematuhi kontrak `AppResult<T>` yang konsisten.
- **I — Interface Segregation (ISP):** Pecah trait menjadi kecil dan spesifik (contoh: `CameraReader` dipisah dari `CameraWriter`; `StreamProber`, `SnapshotCapturer`, dan `ThumbnailGenerator` dipisah meski sama-sama diimplementasikan oleh `FfmpegRunner`).
- **D — Dependency Inversion (DIP):** High-level module (`services/`, `handlers/`) hanya bergantung pada abstraksi trait (`Arc<dyn Trait>`), bukan struct konkret di `infra/`.

---

## 4. Batasan Keamanan & Data

- **Kredensial RTSP:** Wajib selalu di-mask menggunakan `mask_rtsp_url` pada seluruh log, respons API, dan UI. Endpoint publik (`/api/public/*`) dilarang keras membocorkan URL RTSP, IP internal, atau kredensial.
- **Autentikasi:** Seluruh endpoint manajemen, rekaman, dan wajah wajib berada di dalam `protected_routes` (`require_auth` middleware).
- **Validasi Path File:** Semua akses file dinamis (`recordings/`, `faces/`) wajib memvalidasi nama file terhadap *path traversal* (`..`, `\`, leading `/`) dan hanya mengizinkan ekstensi yang sah (`.mp4`, `.jpg`).
- **Migrasi SQLite:** File di `migrations/` bersifat *append-only*. Jangan mengedit migrasi yang sudah pernah dijalankan; buat file migrasi bernomor urut baru (`0006_...sql`).

---

## 5. Aturan Media, Rekaman & Konfigurasi

- **Format & Struktur Rekaman:** MediaMTX merekam main stream sebagai `fmp4` (segmen 5 menit, `recordPartDuration: 1s`) ke `recordings/cam_<id>_main/YYYY-MM-DD/HH-MM-SS-ffffff.mp4`. Kode pembacaan wajib tetap kompatibel dengan file lama (*flat*).
- **Auto-Pruning:** Penghapusan otomatis berbasis kuota per kamera (`record_max_mb`) wajib melewati segmen yang dikunci (`is_pinned = true`) dan segmen aktif yang baru dimodifikasi `< 15 detik`.
- **Hemat CPU:** Hindari *re-encode* video jika bisa menggunakan stream copy (`-c copy`) atau fMP4 langsung dari MediaMTX.
- **Konfigurasi Docker vs Lokal:**
  - `mediamtx.yml` khusus Docker Compose (`http://rusteye:8080`, `/recordings/...`).
  - `mediamtx.local.yml` khusus development lokal/native (`http://127.0.0.1:8080`, `./recordings/...`).

---

## 6. Standar Kualitas & Verifikasi

- Sebelum menyelesaikan perubahan kode Rust:
  1. Jalankan `cargo test` — seluruh unit test wajib lulus.
  2. Pastikan **0 compiler warning** (tidak ada *dead code* atau *unused import*).
  3. Jika menambah trait baru di `ports.rs` atau `repositories/`, tambahkan implementasi mock-nya di test `src/routes/mod.rs`.
- Untuk perubahan frontend (`static/`): pastikan tetap *mobile-first* (target sentuh minimal `40–44px`), ramah tema gelap (`color-scheme: dark` untuk input native), dan encode segmen path URL dengan benar untuk path bersarang (`YYYY-MM-DD/file.mp4`).
