//! KirimYak Core Engine
//!
//! Pure Rust backend implementing:
//! - Chunked async HTTP/HTTPS file server (`axum` + `tokio`)
//! - Embedded Web File Manager UI (`rust-embed`)
//! - Ephemeral self-signed TLS (`rcgen` + `rustls`), session token, 4-digit PIN & IP rate limiting
//! - Path canonicalization traversal guard & real-time SHA-256 verification
//! - Auto-ZIP streaming archives and two-way Shared Clipboard (SSE)
//! - mDNS/Zeroconf (`mdns-sd`) + BLE discovery & OBEX fallback (`btleplug`)

pub mod clipboard;
pub mod discovery;
pub mod error;
pub mod fs_ops;
pub mod path_guard;
pub mod qr;
pub mod security;
pub mod server;

pub use clipboard::{ClipboardEntry, SharedClipboard};
pub use discovery::{
    detect_local_ips, probe_ble_status, scan_ble_devices, BleAdvertisementPayload, BleStatus,
    DiscoveredBleDevice, NetworkInterfaceInfo, ObexOpcode, ObexPacket,
};
pub use error::KirimYakError;
pub use fs_ops::{DirectoryListing, FileEntry};
pub use qr::generate_qr_svg;
pub use server::{KirimYakServer, ServerConfig, ServerEvent, ServerHandle, SessionInfo};
