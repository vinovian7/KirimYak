# KirimYak

**Zero-Friction Cross-Platform File Transfer & Manager (Wi-Fi + BLE)**  
Repository: https://github.com/vinovian7/KirimYak  
Lisensi: MIT License

---

## Ringkasan Proyek

**KirimYak** adalah perangkat lunak manajemen dan transfer file lintas platform (**Windows, Linux, macOS, Android, dan iOS**) berbasis jaringan lokal (**Wi-Fi / Hotspot**) dan **Bluetooth Low Energy (BLE)** yang dirancang dengan konsep **Single-Side Installation** (cukup dijalankan di satu perangkat saja).

Perangkat pengirim/host menjalankan aplikasi KirimYak berbasis **Rust & Tauri v2**, sedangkan perangkat lawan (iPhone, Android, atau laptop lain) cukup memindai **QR Code** (atau mengakses `kirimyak.local` via mDNS) dan langsung mengelola file melalui browser bawaan (Safari, Chrome, Edge, Firefox) **tanpa instalasi aplikasi tambahan** dan **tanpa koneksi internet**.

---

## Fitur Utama

- **Zero-Install di Perangkat Client**: Cukup scan QR Code dari kamera HP untuk membuka Web File Manager responsif.
- **Chunked Streaming & Hemat RAM**: Download (termasuk HTTP `Range` 206) dan upload multipart dialirkan secara chunked asinkron via Tokio & Axum, sehingga file berukuran multi-GB tetap ringan di RAM.
- **Auto-ZIP Streaming**: Unduh beberapa file atau folder sekaligus dalam satu arsip `.zip` yang dibuat on-the-fly tanpa buffering seluruh arsip di memori.
- **Shared Clipboard Dua Arah (Real-Time)**: Sinkronisasi teks dan tautan secara langsung antara perangkat Host dan browser Client menggunakan Server-Sent Events (SSE).
- **Keamanan Berlapis**:
  - **Ephemeral TLS / HTTPS (`rcgen` + `rustls`)**: Sertifikat ECDSA P-256 dibuat baru di memori setiap sesi.
  - **Token Sesi 128-bit & PIN 4-Digit Opsional**: Dilengkapi rate limiter per IP untuk mencegah brute-force.
  - **Path Traversal Guard**: Kanonikalisasi path ketat mencegah akses ke direktori di luar folder yang dibagikan.
  - **Verifikasi Integritas SHA-256**: Checksum dihitung real-time saat upload maupun melalui endpoint verifikasi download.
- **Discovery & Fallback (`mdns-sd` + `btleplug`)**:
  - Registrasi **mDNS / Zeroconf** (`_kirimyak._tcp.local.` / `kirimyak.local`).
  - Pemindaian & payload beacon **BLE (`btleplug`)** serta codec **OBEX Fallback** untuk transfer file kecil saat jalur Wi-Fi tidak tersedia.

---

## Arsitektur Sistem

```
[ Perangkat Host: Desktop (.exe / AppImage / .dmg) atau Mobile (.apk) ]
  +-------------------------------------------------------------------+
  |  UI Layer (Tauri v2 WebView - src/host/)                          |
  |  - Kontrol Start/Stop Server, Pemilihan Folder, QR Code SVG       |
  +-------------------------------------------------------------------+
                                   | (Tauri IPC Bridge)
                                   v
  +-------------------------------------------------------------------+
  |  Core Engine (crates/kirimyak-core - Pure Rust)                   |
  |  1. Network & HTTP/HTTPS Server (Axum + Tokio + rust-embed)       |
  |  2. Security Module (rcgen TLS, Session Token/PIN, RateLimiter,   |
  |     PathGuard canonicalization, SHA-256 integrity)                |
  |  3. Discovery & Fallback (mdns-sd + btleplug BLE + OBEX framing)  |
  +-------------------------------------------------------------------+
           | (Wi-Fi / Hotspot LAN)             | (Bluetooth / BLE)
           v                                   v
[ Perangkat Client: iPhone / Android / Laptop Lain (Tanpa Instalasi) ]
  +-------------------------------------------------------------------+
  |  Browser Bawaan (src/web/ embedded via rust-embed)                |
  |  - Web File Manager, Upload/Download, Auto-ZIP, Shared Clipboard  |
  +-------------------------------------------------------------------+
```

---

## Struktur Direktori

```text
KirimYak/
├── .github/workflows/    # Otomatisasi CI/CD (.exe, AppImage, .dmg, .apk)
├── crates/
│   └── kirimyak-core/    # Library inti Rust (Server, Security, BLE/OBEX, mDNS, ZIP, QR)
├── src-tauri/            # Konfigurasi & bridge Tauri v2 (Desktop & Android)
├── src/
│   ├── host/             # Antarmuka UI Host (Tauri v2 WebView)
│   └── web/              # Antarmuka Web File Manager (di-embed via rust-embed)
├── Cargo.toml            # Workspace Rust
├── LICENSE               # Lisensi MIT
└── README.md             # Dokumentasi utama proyek
```

---

## Cara Menjalankan & Membangun (Build)

### Prasyarat
- **Rust & Cargo** (stable, edition 2021)
- **Tauri CLI v2** (`cargo install tauri-cli --version "^2" --locked`)
- Untuk Linux: `libwebkit2gtk-4.1-dev`, `libappindicator3-dev`, `librsvg2-dev`, `libdbus-1-dev`
- Untuk Android (`.apk`): Android SDK, Android NDK, Java 17, dan target Rust Android

### Menjalankan Pengujian Core Engine
```bash
cargo test -p kirimyak-core
```

### Menjalankan Aplikasi Desktop (Development)
```bash
cargo tauri dev
```

### Build Installer Produksi
```bash
# Desktop (Windows .exe / Linux AppImage / macOS .dmg)
cargo tauri build

# Android (.apk)
cargo tauri android init
cargo tauri android build --apk
```

---

## Roadmap Pengembangan

- **Fase 1 (MVP Core)**: HTTP/HTTPS chunked streaming server di Rust, generator QR Code SVG, Web UI responsif (upload/download), SHA-256 verification, dan proteksi path traversal.
- **Fase 2 (Desktop & Mobile Packaging)**: Integrasi Tauri v2 untuk kompilasi Windows (`.exe`), Linux (`AppImage`), macOS (`.dmg`), dan Android (`.apk`).
- **Fase 3 (BLE & Smart Discovery)**: Integrasi mDNS (`mdns-sd`), BLE discovery & beacon payload (`btleplug`), serta framing transfer OBEX fallback.
- **Fase 4 (Fitur Lanjutan)**: Auto-ZIP streaming multi-folder, Shared Clipboard dua arah (SSE + OS clipboard), dan otomasi rilis biner melalui GitHub Actions.

---

## Lisensi

Proyek ini dilisensikan di bawah **MIT License** — lihat berkas [LICENSE](LICENSE).
