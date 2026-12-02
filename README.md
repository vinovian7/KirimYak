<div align="center">

# ⚡ KirimYak

**Zero-Friction Cross-Platform File Transfer & Manager (Wi-Fi + BLE)**

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg?style=for-the-badge)](LICENSE)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-orange.svg?style=for-the-badge&logo=rust)](https://www.rust-lang.org/)
[![Tauri v2](https://img.shields.io/badge/Framework-Tauri%20v2-24C8DB.svg?style=for-the-badge&logo=tauri)](https://v2.tauri.app/)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux%20%7C%20macOS%20%7C%20Android%20%7C%20iOS-lightgrey.svg?style=for-the-badge)](#)

[Ringkasan](#-ringkasan-proyek) •
[Fitur Utama](#-fitur-utama) •
[Arsitektur](#-arsitektur-sistem) •
[Instalasi & Build](#-cara-menjalankan--membangun-build) •
[Roadmap](#-roadmap-pengembangan)

</div>

---

## 📖 Ringkasan Proyek

**KirimYak** adalah perangkat lunak manajemen dan transfer file lintas platform (**Windows, Linux, macOS, Android, dan iOS**) berbasis jaringan lokal (**Wi-Fi / Hotspot**) dan **Bluetooth Low Energy (BLE)** yang dirancang dengan konsep **Single-Side Installation** (cukup dijalankan di satu perangkat saja).

> 💡 **Cara Kerja:** Perangkat pengirim (Host) menjalankan aplikasi KirimYak berbasis **Rust & Tauri v2**. Perangkat penerima (Client seperti iPhone, Android, atau laptop lain) cukup memindai **QR Code** atau membuka `http://kirimyak.local` untuk langsung mengelola file melalui browser bawaan **tanpa instalasi aplikasi tambahan** dan **tanpa koneksi internet**.

---

## ✨ Fitur Utama

| Kategori | Fitur & Keunggulan |
| :--- | :--- |
| 📱 **Zero-Install Client** | Cukup scan QR Code dari kamera HP untuk membuka *Web File Manager* responsif di Safari, Chrome, Edge, atau Firefox. |
| 🚀 **Chunked Streaming & Hemat RAM** | Download (termasuk HTTP `Range` 206) dan upload multipart dialirkan secara chunked asinkron via **Tokio & Axum**, menjaga file multi-GB tetap ringan di RAM. |
| 📦 **Auto-ZIP Streaming** | Unduh banyak file atau seluruh folder sekaligus dalam satu arsip `.zip` yang dibuat *on-the-fly* tanpa buffering seluruh arsip di memori. |
| 📋 **Shared Clipboard Real-Time** | Sinkronisasi teks dan tautan dua arah secara langsung antara Host dan browser Client menggunakan **Server-Sent Events (SSE)**. |
| 📡 **Smart Discovery & BLE Fallback** | Registrasi **mDNS / Zeroconf** (`kirimyak.local`), pemindaian beacon **BLE (`btleplug`)**, serta codec **OBEX Fallback** untuk transfer file kecil saat Wi-Fi tidak tersedia. |

### 🛡️ Keamanan Berlapis
* **Ephemeral TLS / HTTPS (`rcgen` + `rustls`):** Sertifikat ECDSA P-256 dibuat baru di memori setiap sesi.
* **Autentikasi & Rate Limiter:** Token sesi 128-bit & PIN 4-digit opsional dengan pembatasan request per IP untuk mencegah *brute-force*.
* **Path Traversal Guard:** Kanonikalisasi path ketat mencegah akses ke direktori di luar folder yang dibagikan.
* **Verifikasi Integritas SHA-256:** Checksum dihitung *real-time* saat upload maupun melalui endpoint verifikasi download.

---

## 🏗️ Arsitektur Sistem

```text
┌─────────────────────────────────────────────────────────────────────┐
│  🖥️  PERANGKAT HOST: Desktop (.exe / AppImage / .dmg) / Mobile (.apk)│
│  ┌───────────────────────────────────────────────────────────────┐  │
│  │  UI Layer (Tauri v2 WebView - src/host/)                      │  │
│  │  • Kontrol Start/Stop Server, Pemilihan Folder, QR Code SVG   │  │
│  └───────────────────────────────┬───────────────────────────────┘  │
│                                  │ (Tauri IPC Bridge)               │
│                                  ▼                                  │
│  ┌───────────────────────────────────────────────────────────────┐  │
│  │  Core Engine (crates/kirimyak-core - Pure Rust)               │  │
│  │  1. Network & HTTP/HTTPS Server (Axum + Tokio + rust-embed)   │  │
│  │  2. Security Module (rcgen TLS, Token/PIN, PathGuard, SHA256) │  │
│  │  3. Discovery & Fallback (mdns-sd + btleplug BLE + OBEX)      │  │
│  └───────────────┬───────────────────────────────┬───────────────┘  │
└──────────────────┼───────────────────────────────┼──────────────────┘
                   │ (Wi-Fi / Hotspot LAN)         │ (Bluetooth / BLE)
                   ▼                               ▼
┌─────────────────────────────────────────────────────────────────────┐
│  📱  PERANGKAT CLIENT: iPhone / Android / Laptop (Tanpa Instalasi)  │
│  ┌───────────────────────────────────────────────────────────────┐  │
│  │  Browser Bawaan (src/web/ embedded via rust-embed)            │  │
│  │  • Web File Manager, Upload/Download, Auto-ZIP, Clipboard     │  │
│  └───────────────────────────────────────────────────────────────┘  │
└─────────────────────────────────────────────────────────────────────┘
