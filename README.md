# RustEye — Live CCTV Self-Hosted (WebRTC & HLS)

**RustEye** adalah aplikasi web *self-hosted* ringan berbasis **Rust (Axum)** dan **MediaMTX** untuk memantau banyak kamera CCTV (EZVIZ, Hikvision, Dahua, Tapo, dan semua kamera RTSP/ONVIF) langsung di browser HP maupun desktop—**tanpa YouTube Live** dan **tanpa perekaman lokal** (rekaman tetap mengandalkan microSD bawaan kamera).

---

## Fitur Utama

- **Streaming Multi-Penonton Efisien:** MediaMTX menarik **1 koneksi RTSP on-demand** per kamera lalu membagikannya ke banyak perangkat secara bersamaan melalui **WebRTC (WHEP)** latensi sub-detik dengan fallback otomatis **Low-Latency HLS (`.m3u8`)**.
- **Tampilan Umum (Publik) Tanpa Login:** Admin dapat memilih kamera mana saja yang diizinkan tampil di halaman publik tanpa login (`is_public`), sementara kamera privat dan seluruh menu manajemen tetap terkunci. Pada tampilan publik, URL RTSP, kredensial, brand, maupun IP internal kamera tidak pernah dikirim ke browser.
- **Hemat Kuota & Baterai di HP:** Tampilan grid default menggunakan **Sub Stream (SD)** dan otomatis beralih ke **Main Stream (HD)** saat kamera dibuka dalam mode fokus / fullscreen.
- **Mobile-First & PWA:** Tema gelap default, *bottom navigation bar* ramah jempol di HP (`Live View`, `Kamera`, `Pengaturan`), tombol sentuh minimal `44×44px`, swipe pindah kamera, *bottom sheet* form, *skeleton loading*, *toast notification*, dan dapat di-install ke *home screen* HP sebagai aplikasi **RustEye**.
- **Keamanan Berlapis:**
  - Login admin menggunakan `ADMIN_PASSWORD` + session cookie `HttpOnly` & `SameSite=Lax` (dengan opsi `Secure` untuk HTTPS).
  - Seluruh stream diproxy lewat Axum dan diverifikasi token HMAC berumur pendek melalui callback `authHTTPAddress` MediaMTX.
  - Password/Verification Code RTSP selalu di-mask pada UI, respons API, dan log.
- **Manajemen Kamera Lengkap:** CRUD kamera, filter lokasi/grup, helper perakit URL RTSP otomatis per brand (otomatis percent-encode karakter khusus seperti `@` → `%40`), sinkronisasi dinamis ke MediaMTX tanpa restart container, tombol **Tes Koneksi** (`ffprobe`), dan **Snapshot** JPEG.

---

## Arsitektur SOLID & Struktur Folder

RustEye menerapkan prinsip SOLID secara konsisten di backend Rust:

- **Single Responsibility (SRP):** Memisahkan HTTP layer (`handlers/`, `routes/`), orkestrasi bisnis (`services/`), kontrak data (`repositories/`), integrasi eksternal (`infra/`), dan model domain (`domain/`).
- **Open/Closed (OCP):** Registry **Preset Brand Kamera** (`BrandPresetRegistry` + trait `CameraBrandPreset`) memungkinkan penambahan merek kamera baru tanpa mengubah logika inti.
- **Liskov Substitution (LSP):** Implementasi trait (`SqliteCameraRepository` vs *in-memory mock* untuk unit test) mematuhi kontrak `AppResult<T>` yang konsisten.
- **Interface Segregation (ISP):** Trait dipisah kecil dan fokus (`CameraReader`, `CameraWriter`, `RelaySync`, `RelayProxy`, `StreamProber`, `SnapshotCapturer`, `AuthService`).
- **Dependency Inversion (DIP):** Service dan handler hanya bergantung pada `Arc<dyn Trait>`. Perakitan dependensi dilakukan terpusat di `src/main.rs`.

```text
rusteye/
├── src/
│   ├── main.rs            # Entry point & dependency injection terpusat
│   ├── config.rs          # AppConfig (dotenvy + masked Debug)
│   ├── error.rs           # AppError -> JSON HTTP response
│   ├── state.rs           # AppState (Arc<dyn Trait>)
│   ├── domain/            # Camera, PublicCamera, Preset, Probe, Auth, Ports
│   ├── repositories/      # CameraReader, CameraWriter traits
│   ├── services/          # AuthService, CameraService, StreamService
│   ├── infra/             # SQLite, MediaMTX client, FFmpeg runner
│   ├── handlers/          # HTTP handlers (auth, cameras, presets, stream, health)
│   └── routes/            # Axum router + middleware require_auth
├── migrations/
│   ├── 0001_create_cameras.sql
│   └── 0002_add_is_public.sql
├── static/                # Mobile-first PWA UI (index.html, manifest.json, sw.js, js/, icons/)
├── mediamtx.yml           # Konfigurasi MediaMTX untuk Docker Compose
├── mediamtx.local.yml     # Konfigurasi MediaMTX untuk mode lokal/native
├── Dockerfile
├── docker-compose.yml
├── example.env            # Contoh konfigurasi environment
└── .env.example           # Alias contoh environment
```

---

## Cara Deploy dengan Docker Compose (Disarankan di Server Linux)

1. **Siapkan file environment:**
   ```bash
   cp example.env .env
   ```
   Edit `.env` dan isi minimal:
   - `ADMIN_PASSWORD` — password kuat untuk login dashboard admin.
   - `SESSION_SECRET` — string acak panjang (contoh: `openssl rand -hex 32`).
   - `WEBRTC_ADDITIONAL_HOSTS` — isi dengan **IP LAN** server (misal `192.168.1.100`) atau domain/IP publik agar HP menerima kandidat WebRTC ICE dengan lancar.
   - `COOKIE_SECURE=true` — aktifkan jika diakses melalui HTTPS (Caddy / Nginx / Cloudflare Tunnel).

2. **Build dan jalankan stack RustEye + MediaMTX:**
   ```bash
   docker compose up -d --build
   ```

3. **Akses aplikasi:**
   - Buka `http://<IP-SERVER>:8080` di browser HP atau desktop.
   - Pengunjung tanpa login akan melihat **Tampilan Publik** (hanya kamera yang diizinkan).
   - Klik **Login Admin** di pojok kanan atas untuk masuk dengan `ADMIN_PASSWORD`, menambahkan kamera, dan mengatur kamera mana saja yang dibuka ke publik.

4. **Data persisten:**
   Database SQLite disimpan pada volume `./data/rusteye.db` di host sehingga konfigurasi kamera tetap aman saat update/rebuild container.

---

## Menjalankan Secara Native / Lokal (macOS & Linux)

Cocok untuk development atau jika menjalankan langsung di macOS (menghindari pembatasan *Local Network* VM Docker/OrbStack saat mengakses kamera LAN).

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
4. **Rekaman microSD:** RTSP pada kamera EZVIZ/Tapo hanya menyediakan live stream; pemutaran rekaman microSD tetap menggunakan aplikasi bawaan kamera.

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

## Catatan Keamanan Sebelum Ekspos ke Internet Publik

- Pastikan `ADMIN_PASSWORD` kuat dan `SESSION_SECRET` acak (`openssl rand -hex 32`).
- Jalankan di belakang reverse proxy **HTTPS** (Caddy, Nginx, atau Cloudflare Tunnel) dan set `COOKIE_SECURE=true`.
- Jangan pernah mem-commit file `.env`, folder `data/`, atau file `auto.key`/`auto.crt` ke Git (sudah masuk di `.gitignore`).
