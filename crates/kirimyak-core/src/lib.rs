//! KirimYak Core Engine
//!
//! Pure Rust backend implementing:
//! - High-throughput chunked async HTTP/HTTPS file server (`axum` + `tokio` + `socket2`)
//! - Bidirectional Peer-to-Peer client & multi-stream speed benchmark engine (`peer`)
//! - Always-on P2P presence discovery (mDNS + UDP broadcast) & connected client tracking
//! - Embedded Web File Manager UI (`rust-embed`)
//! - Ephemeral self-signed TLS (`rcgen` + `rustls`), session token, 4-digit PIN & IP rate limiting
//! - Path canonicalization traversal guard & real-time SHA-256 verification
//! - Auto-ZIP streaming archives (`Stored` wire-speed & `Deflate`) and two-way Shared Clipboard (SSE)
//! - USB Cable ADB bridge and BLE discovery & OBEX fallback

pub mod clipboard;
pub mod discovery;
pub mod error;
pub mod fs_ops;
pub mod path_guard;
pub mod peer;
pub mod qr;
pub mod security;
pub mod server;

pub use clipboard::{ClipboardEntry, SharedClipboard};
pub use discovery::{
    detect_adb_devices, detect_local_ips, discover_kirimyak_peers, probe_ble_status,
    scan_ble_devices, setup_adb_cable_bridge, AdbDeviceInfo, BleAdvertisementPayload, BleStatus,
    CableBridgeInfo, DiscoveredBleDevice, DiscoveredPeer, NetworkInterfaceInfo, ObexOpcode,
    ObexPacket, PeerPresenceService, PresenceAnnouncement, KIRIMYAK_DISCOVERY_PORT,
};
pub use error::KirimYakError;
pub use fs_ops::{DirectoryListing, FileEntry, ZipCompressionMode};
pub use peer::{PeerConnection, PeerSessionInfo, PeerTransferResult, SpeedTestResult};
pub use qr::generate_qr_svg;
pub use server::{
    detect_device_name, ConnectedClientInfo, KirimYakServer, ServerConfig, ServerEvent,
    ServerHandle, SessionInfo,
};
