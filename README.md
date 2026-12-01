<div align="center">

# ⚡ KirimYak
**Zero-Friction Cross-Platform File Transfer & Manager (Wi-Fi + BLE)**

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg?style=for-the-badge)](https://opensource.org/licenses/MIT)
[![Built With Rust](https://img.shields.io/badge/Built%20With-Rust-orange.svg?style=for-the-badge&logo=rust)](https://www.rust-lang.org/)
[![Tauri v2](https://img.shields.io/badge/Framework-Tauri%20v2-24C8DB.svg?style=for-the-badge&logo=tauri)](https://v2.tauri.app/)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux%20%7C%20macOS%20%7C%20Android%20%7C%20iOS-success.svg?style=for-the-badge)](#)

*Kirim & kelola file antar perangkat tanpa kabel, tanpa kuota internet, dan cukup instal di **satu perangkat** saja.*

[Deskripsi](#-deskripsi-project) • [Tujuan & Manfaat](#-tujuan--manfaat) • [Arsitektur](#-arsitektur-sistem) • [Cara Kerja](#-cara-kerja-workflow) • [Keamanan](#-keamanan--performa) • [Roadmap](#-roadmap-pengembangan)

</div>

---

## 📖 Deskripsi Project

**KirimYak** adalah perangkat lunak manajemen dan transfer file lintas platform (**Windows, Linux, macOS, Android, dan iOS**) berbasis jaringan lokal (**Wi-Fi / Hotspot**) serta **Bluetooth Low Energy (BLE)** yang dirancang dengan konsep ***Single-Side Installation*** (cukup dijalankan di satu perangkat saja).

Perangkat utama (*Host*) menjalankan aplikasi **KirimYak** yang ditenagai oleh **Rust & Tauri v2**, sementara perangkat lawan (*Client* — baik HP maupun laptop) cukup memindai **QR Code** dan mengakses antarmuka pengelola file langsung melalui *browser* bawaan (**Chrome, Safari, Edge**) tanpa perlu menginstal aplikasi tambahan apa pun.

---

## 🎯 Tujuan & Manfaat

### Latar Belakang Masalah
Berbagi file antara *smartphone* (Android/iPhone) dan laptop sering kali terhambat oleh:
* Ketergantungan pada kabel data fisik yang merepotkan.
* Batasan ekosistem OS (seperti AirDrop yang eksklusif hanya untuk perangkat Apple).
* Keharusan menginstal aplikasi yang sama di kedua perangkat sebelum bisa berkirim file.
* Penggunaan layanan *cloud* atau aplikasi *chat* yang memakan kuota internet, lambat, dan sering mengompresi kualitas foto/video.

### Tujuan Utama
1. **Bebas Kabel & Kuota:** Menghilangkan ketergantungan pada kabel fisik dan koneksi internet untuk transfer file harian.
2. **Universal Lintas OS:** Mewujudkan komunikasi mulus antara `Android ↔ Windows/Linux`, `iPhone ↔ Windows/Linux`, maupun antar HP hanya dengan aplikasi di satu sisi.
3. **Performa Tinggi & Ringan:** Memaksimalkan *bandwidth* penuh jaringan lokal dengan konsumsi RAM dan CPU yang sangat rendah.
4. **Privasi Lokal 100%:** Seluruh pertukaran data berlangsung secara *peer-to-peer* di jaringan lokal tanpa melewati server eksternal.

### Manfaat Bagi Pengguna
| Keunggulan | Dampak Praktis |
| :--- | :--- |
| **Zero-Install di Perangkat Lawan** | Praktis saat berbagi file ke HP teman atau laptop rekan kerja tanpa menyuruh mereka mengunduh aplikasi. |
| **Kecepatan Maksimal (LAN Speed)** | Transfer file ukuran besar (video 4K, ISO, folder proyek) berjalan tanpa kompresi pada kecepatan penuh Wi-Fi. |
| **Two-Way File Manager** | Bisa menjelajahi folder, mengunduh banyak file sekaligus (*auto-ZIP*), mengunggah dari galeri HP, hingga sinkronisasi teks (*Shared Clipboard*). |
| **Ukuran Aplikasi Super Ringan** | Berkat arsitektur Rust + Tauri v2, file installer `.exe` maupun `.apk` hanya berukuran **~5–15 MB**. |

---

## 🏗️ Arsitektur Sistem

**KirimYak** mengombinasikan arsitektur **Hybrid Dual-Channel** (Wi-Fi untuk jalur transfer data berkecepatan tinggi dan BLE untuk *auto-discovery* / *fallback*) dengan memisahkan logika inti ke dalam *library* Rust murni (`kirimyak-core`).

```text
┌─────────────────────────────────────────────────────────────────────────┐
│               PERANGKAT HOST: Laptop (.exe/.AppImage) / HP (.apk)       │
│                                                                         │
│  ┌───────────────────────────────────────────────────────────────────┐  │
│  │  UI Layer (Tauri v2 WebView - HTML / CSS / JS)                    │  │
│  │  • Kontrol Start/Stop Server   • Pemilih Folder   • Layar QR Code │  │
│  └─────────────────────────────────┬─────────────────────────────────┘  │
│                                    │ (Tauri IPC Bridge)                 │
│                                    ▼                                    │
│  ┌───────────────────────────────────────────────────────────────────┐  │
│  │  Core Engine (`kirimyak-core` - Pure Rust)                        │  │
│  │                                                                   │  │
│  │  [1] Network & HTTP/HTTPS Server (Axum + Tokio Async Runtime)     │  │
│  │      ├── Chunked File Streaming (hemat RAM untuk file puluhan GB) │  │
│  │      └── Embedded Web UI (`rust-embed`)                           │  │
│  │                                                                   │  │
│  │  [2] Security & Integrity Module                                  │  │
│  │      ├── Ephemeral TLS / Self-Signed HTTPS (`rcgen`)              │  │
│  │      ├── Session Token 128-bit & PIN Guard                        │  │
│  │      └── Path Traversal Protection & SHA-256 Checksum             │  │
│  │                                                                   │  │
│  │  [3] Discovery & Fallback Module                                  │  │
│  │      ├── mDNS / Zeroconf (akses instan via `kirimyak.local`)      │  │
│  │      └── BLE Advertisement & OBEX Fallback (`btleplug`)           │  │
│  └─────────────────────────────────┬─────────────────────────────────┘  │
└────────────────────────────────────┼────────────────────────────────────┘
                                     │
              ┌──────────────────────┴──────────────────────┐
              │ (Wi-Fi / Hotspot LAN)                       │ (Bluetooth / BLE)
              ▼                                             ▼
┌─────────────────────────────────────────────────────────────────────────┐
│          PERANGKAT CLIENT: iPhone / Android / Laptop (Tanpa App)        │
│                                                                         │
│  ┌───────────────────────────────────────────────────────────────────┐  │
│  │  Browser Bawaan (Safari / Chrome / Edge / Firefox)                │  │
│  │  • Web File Manager (Upload & Download)   • Shared Clipboard      │  │
│  └───────────────────────────────────────────────────────────────────┘  │
└─────────────────────────────────────────────────────────────────────────┘
