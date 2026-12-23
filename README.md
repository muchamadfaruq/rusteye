# RustEye — Live CCTV & Smart Recording Self-Hosted (WebRTC & HLS)

**RustEye** adalah aplikasi web *self-hosted* ringan berbasis **Rust (Axum)** dan **MediaMTX** untuk memantau banyak kamera CCTV (EZVIZ, Hikvision, Dahua, Tapo, dan semua kamera RTSP/ONVIF) langsung di browser HP maupun desktop—**tanpa YouTube Live**, dengan dukungan **tampilan publik tanpa login** untuk kamera pilihan serta **perekaman otomatis opsional per kamera** dengan batas ukuran & auto-hapus.

---

## Fitur Utama

- **Streaming Multi-Penonton Efisien:** MediaMTX menarik **1 koneksi RTSP** per kamera lalu membagikannya ke banyak perangkat sekaligus via **WebRTC (WHEP)** latensi sub-detik dengan fallback otomatis **Low-Latency HLS (`.m3u8`)**.
- **Tampilan Umum (Publik) Tanpa Login:** Admin dapat memilih kamera mana saja yang diizinkan tampil di halaman publik tanpa login (`is_public`), sementara kamera privat, rekaman, dan seluruh menu manajemen tetap terkunci. URL RTSP, kredensial, brand, dan IP internal kamera tidak pernah dikirim ke pengunjung publik.
- **Perekaman Otomatis per Kamera + Batas Ukuran & Auto-Hapus (Opsional):**
  - Default nonaktif (hemat disk & 0 koneksi saat tidak ditonton).
  - Bila diaktifkan pada kamera tertentu, MediaMTX merekam *Main Stream* menjadi segmen `.mp4` (fMP4) per 5 menit **tanpa re-encode CPU**.
  - Batas maksimal ukuran penyimpanan (`record_max_mb`, `50 MB`–`1 TB`) dapat diatur **berbeda untuk tiap kamera**; file paling lama otomatis terhapus setiap 60 detik bila melebihi kuota.
  - Dilengkapi tab **Rekaman** (khusus admin) untuk memantau kuota, memutar klip langsung di browser (*HTTP Range seeking*), mengunduh MP4, atau menghapus klip manual.
- **Deteksi Wajah Otomatis & Riwayat Wajah (Opsional per Kamera):**
  - Menggunakan model **OpenCV YuNet ONNX** (`opencv-python-headless`, ringan tanpa GUI/GTK bloat) dengan fallback Haar Cascade otomatis.
  - Scan berkala otomatis pada *Main Stream* per kamera, menyimpan crop wajah + frame ber-bounding box ke galeri tab **Wajah**, lengkap dengan auto-prune sesuai batas event.
- **Hemat Kuota & Baterai di HP:** Tampilan grid default menggunakan **Sub Stream (SD)** dan otomatis beralih ke **Main Stream (HD)** saat kamera dibuka dalam mode fokus / fullscreen.
- **Mobile-First & PWA:** Tema gelap default, *bottom navigation bar* ramah jempol di HP (`Live`, `Kamera`, `Rekaman`, `Setelan`), tombol sentuh minimal `44×44px`, swipe pindah kamera, *bottom sheet* form, *skeleton loading*, *toast notification*, dan dapat di-install ke *home screen* HP sebagai aplikasi **RustEye**.
- **Keamanan Berlapis:**
  - Login admin menggunakan `ADMIN_PASSWORD` + session cookie `HttpOnly` & `SameSite=Lax` (opsi `Secure` untuk HTTPS).
  - **Rate limiter login** (maks 10 percobaan gagal / 5 menit per IP, mendukung `X-Forwarded-For` / `X-Real-IP` dari reverse proxy) dan **Security HTTP Headers** (`X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`).
  - Seluruh stream diproxy lewat Axum dan diverifikasi token HMAC berumur pendek via callback `authHTTPAddress` MediaMTX.
  - Kredensial RTSP selalu di-mask pada UI, API, dan log.

---

## Arsitektur SOLID & Struktur Folder

RustEye menerapkan prinsip SOLID secara konsisten di backend Rust:

- **Single Responsibility (SRP):** Memisahkan HTTP layer (`handlers/`, `routes/`), orkestrasi bisnis (`services/`), kontrak data (`repositories/`), integrasi eksternal (`infra/`), dan model domain (`domain/`).
- **Open/Closed (OCP):** Registry **Preset Brand Kamera** (`BrandPresetRegistry` + trait `CameraBrandPreset`) memungkinkan penambahan merek kamera baru tanpa mengubah logika inti.
- **Liskov Substitution (LSP):** Implementasi trait (`SqliteCameraRepository` vs *in-memory mock* untuk unit test) mematuhi kontrak `AppResult<T>` yang konsisten.
- **Interface Segregation (ISP):** Trait dipisah kecil dan fokus (`CameraReader`, `CameraWriter`, `RelaySync`, `RelayProxy`, `StreamProber`, `SnapshotCapturer`, `RecordingStore`, `AuthService`).
- **Dependency Inversion (DIP):** Service dan handler hanya bergantung pada `Arc<dyn Trait>`. Perakitan dependensi dilakukan terpusat di `src/main.rs`.

```text
rusteye/
├── src/
│   ├── main.rs            # Entry point, DI terpusat & scheduler auto-hapus rekaman
│   ├── config.rs          # AppConfig (dotenvy + masked Debug)
│   ├── error.rs           # AppError -> JSON HTTP response
│   ├── state.rs           # AppState (Arc<dyn Trait>)
│   ├── domain/            # Camera, PublicCamera, Preset, Probe, Auth, Recording, Ports
│   ├── repositories/      # CameraReader, CameraWriter traits
│   ├── services/          # AuthService, CameraService, StreamService, RecordingService, LoginRateLimiter
│   ├── infra/             # SQLite, MediaMTX client, FFmpeg runner, FsRecordingStore
│   ├── handlers/          # HTTP handlers (auth, cameras, presets, stream, recordings, health)
│   └── routes/            # Axum router, require_auth & security_headers middleware
├── migrations/
│   ├── 0001_create_cameras.sql
│   ├── 0002_add_is_public.sql
│   ├── 0003_add_recording_settings.sql
│   └── 0004_add_face_detection.sql
├── scripts/               # Helper deteksi wajah OpenCV (YuNet ONNX)
├── models/                # Model ringan face_detection_yunet_2023mar.onnx
├── static/                # Mobile-first PWA UI (index.html, manifest.json, sw.js, js/, icons/)
├── .github/workflows/
│   └── docker.yml         # CI/CD build & push image ke GHCR
├── mediamtx.yml           # Konfigurasi MediaMTX untuk Docker Compose
├── mediamtx.local.yml     # Konfigurasi MediaMTX untuk mode lokal/native
├── Dockerfile
├── .dockerignore
├── docker-compose.yml
├── example.env            # Contoh konfigurasi environment
└── .env.example           # Alias contoh environment
```

---

## Cara Deploy dengan Docker Compose (Disarankan di Server Linux)

1. **Siapkan file environment & folder persisten:**
   ```bash
   cp example.env .env
   mkdir -p data recordings faces
   sudo chown -R 1000:1000 data recordings faces
   ```
   *(Penting: kedua container `rusteye-app` dan `rusteye-mediamtx` berjalan sebagai UID/GID `1000:1000` agar SQLite, auto-hapus rekaman, dan penyimpanan riwayat wajah berjalan tanpa masalah permission.)*

2. **Edit `.env` minimal pada variabel berikut:**
   - `ADMIN_PASSWORD` — password kuat untuk login dashboard admin.
   - `SESSION_SECRET` — string acak panjang (contoh: `openssl rand -hex 32`).
   - `WEBRTC_ADDITIONAL_HOSTS` — isi dengan **IP LAN** server (misal `192.168.1.100`) atau domain/IP publik agar HP menerima kandidat WebRTC ICE dengan lancar.
   - `COOKIE_SECURE=true` — aktifkan jika diakses melalui HTTPS (Nginx Proxy Manager / Caddy / Cloudflare Tunnel).

3. **Jalankan stack RustEye + MediaMTX:**
   - **Cepat (image prebuilt dari GHCR — disarankan di VPS):**
     ```bash
     docker compose pull && docker compose up -d
     ```
     *(Jika package GHCR masih privat, set ke Public di GitHub Packages atau jalankan `docker login ghcr.io` satu kali di server.)*
   - **Build langsung dari source:**
     ```bash
     docker compose up -d --build
     ```

4. **Akses aplikasi:**
   - Buka `http://<IP-SERVER>:8080` (atau domain HTTPS Anda).
   - Pengunjung tanpa login langsung melihat **Tampilan Publik** (hanya kamera yang diizinkan).
   - Klik **Login Admin** untuk masuk dengan `ADMIN_PASSWORD`, menambah kamera, memilih kamera publik, atau mengaktifkan perekaman otomatis & batas ukuran per kamera.

---

## Menjalankan Secara Native / Lokal (macOS & Linux)

Cocok untuk development atau menjalankan langsung di macOS (menghindari pembatasan *Local Network* VM Docker/OrbStack saat mengakses kamera LAN).

Pastikan **Rust**, **`ffmpeg`/`ffprobe`**, dan **MediaMTX** (`v1.11+` / `v1.23+`) sudah terpasang:

```bash
cp example.env .env
# Edit .env (isi ADMIN_PASSWORD, SESSION_SECRET, WEBRTC_ADDITIONAL_HOSTS)

# Terminal 1 — Jalankan MediaMTX lokal
MTX_WEBRTCADDITIONALHOSTS=192.168.1.100 mediamtx mediamtx.local.yml

# Terminal 2 — Build & jalankan RustEye
cargo run --release
```

Menjalankan unit & integration test serta lint:

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

---

## Contoh Format URL RTSP Kamera

### EZVIZ
- **Main Stream (HD):**
  `rtsp://admin:<VERIFICATION_CODE>@<IP_KAMERA>:554/h264/ch1/main/av_stream`
- **Sub Stream (SD):**
  `rtsp://admin:<VERIFICATION_CODE>@<IP_KAMERA>:554/h264/ch1/sub/av_stream`

**Tips penting kamera EZVIZ:**
1. **Aktifkan RTSP di kamera:** Pada firmware EZVIZ modern, port `554` mati secara default. Buka aplikasi **EZVIZ** (Wi-Fi sama) → **Profil** → **Pengaturan** → **LAN Live View (Tampilan Langsung LAN)** → pilih kamera → ikon **⚙️** → **Pengaturan Layanan Lokal (Local Service Settings)** → aktifkan **RTSP**.
2. **Karakter khusus di password:** Jika kode/password mengandung karakter seperti `@`, gunakan **Helper Rakit URL RTSP** di RustEye agar otomatis di-encode (`@` → `%40`).
3. **Codec H.265 vs H.264:** Banyak kamera EZVIZ 2K/3K memakai **H.265 (HEVC)** secara default, yang otomatis diputar RustEye melalui **HLS fallback**. Untuk latensi **WebRTC sub-detik** di semua browser, ubah encoding video di aplikasi EZVIZ ke **H.264** (*Matikan Smart H.265*).

### Hikvision / HiLook
- Main: `rtsp://admin:<PASSWORD>@<IP_KAMERA>:554/Streaming/Channels/101`
- Sub: `rtsp://admin:<PASSWORD>@<IP_KAMERA>:554/Streaming/Channels/102`

### Dahua / IMOU
- Main: `rtsp://admin:<PASSWORD>@<IP_KAMERA>:554/cam/realmonitor?channel=1&subtype=0`
- Sub: `rtsp://admin:<PASSWORD>@<IP_KAMERA>:554/cam/realmonitor?channel=1&subtype=1`

### TP-Link Tapo
- Main: `rtsp://<CAMERA_USER>:<CAMERA_PASS>@<IP_KAMERA>:554/stream1`
- Sub: `rtsp://<CAMERA_USER>:<CAMERA_PASS>@<IP_KAMERA>:554/stream2`

*(Buat akun kamera terlebih dahulu di aplikasi Tapo: **Advanced Settings → Camera Account**.)*

---

## Memasang PWA RustEye di HP

- **Android (Chrome/Edge):** Buka RustEye → menu *Pengaturan* → **Install RustEye ke Layar Utama** (atau menu `⋮` → *Add to Home screen*).
- **iOS (Safari):** Buka RustEye → tombol **Share** → *Add to Home Screen*.

---

## Kredit

Dibuat oleh **Muchamad Faruq** — Instagram [@payuq](https://instagram.com/payuq) • GitHub [github.com/muchamadfaruq](https://github.com/muchamadfaruq)
