use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
};

#[cfg(not(target_os = "android"))]
use btleplug::api::{Central, Manager as _, Peripheral as _, ScanFilter};
#[cfg(not(target_os = "android"))]
use btleplug::platform::Manager;
use mdns_sd::{ServiceDaemon, ServiceEvent as MdnsServiceEvent, ServiceInfo};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::KirimYakError;

/// Custom 128-bit UUID representing the KirimYak BLE Service.
pub const KIRIMYAK_BLE_SERVICE_UUID: &str = "7b8f0001-4b69-7269-6d59-616b-000000000001";
pub const KIRIMYAK_MDNS_SERVICE_TYPE: &str = "_kirimyak._tcp.local.";
pub const KIRIMYAK_DISCOVERY_PORT: u16 = 45454;
const DISCOVERY_PROBE_MAGIC: &[u8] = b"KIRIMYAK_DISCOVER_V1";

/// Active local network interface discovered on the Host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkInterfaceInfo {
    pub name: String,
    pub ip: IpAddr,
    pub is_preferred_lan: bool,
    pub transport: String,
}

/// Nearby KirimYak peer (Host or Client) discovered automatically on LAN / Cable / Hotspot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredPeer {
    pub node_id: String,
    pub instance_name: String,
    pub device_name: String,
    pub role: String,
    pub ip: IpAddr,
    pub port: u16,
    pub tls: bool,
    pub pin_required: bool,
    pub url: String,
    pub transport: String,
    pub discovery_source: String,
}

/// Live presence state advertised by every KirimYak instance (both Host and Client).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresenceAnnouncement {
    pub app: String,
    pub node_id: String,
    pub device_name: String,
    pub role: String,
    pub ip: IpAddr,
    pub port: u16,
    pub tls: bool,
    pub pin_required: bool,
    pub url: String,
    pub transport: String,
}

/// Keeps KirimYak discoverable on the local network even when acting only as a Client.
pub struct PeerPresenceService {
    state: Arc<RwLock<PresenceAnnouncement>>,
    running: Arc<AtomicBool>,
    mdns_daemon: Option<ServiceDaemon>,
    mdns_fullname: RwLock<Option<String>>,
}

impl PeerPresenceService {
    /// Starts the background UDP discovery responder (port 45454) and optional mDNS client presence.
    pub fn start(node_id: String, device_name: String) -> Arc<Self> {
        let interfaces = detect_local_ips();
        let primary = interfaces.first();
        let primary_ip = primary
            .map(|i| i.ip)
            .unwrap_or_else(|| IpAddr::V4(Ipv4Addr::LOCALHOST));
        let transport = primary
            .map(|i| i.transport.clone())
            .unwrap_or_else(|| "wifi".to_string());

        let initial = PresenceAnnouncement {
            app: "KirimYak".to_string(),
            node_id: node_id.clone(),
            device_name,
            role: "client".to_string(),
            ip: primary_ip,
            port: 0,
            tls: false,
            pin_required: false,
            url: String::new(),
            transport,
        };

        let state = Arc::new(RwLock::new(initial));
        let running = Arc::new(AtomicBool::new(true));
        let mdns_daemon = ServiceDaemon::new().ok();

        let service = Arc::new(Self {
            state: state.clone(),
            running: running.clone(),
            mdns_daemon,
            mdns_fullname: RwLock::new(None),
        });

        // Register initial client presence via mDNS (with unique node hostname so peers don't collide).
        service.refresh_mdns();

        // Spawn lightweight UDP responder on 0.0.0.0:45454 for instant LAN/Hotspot discovery.
        let udp_state = state.clone();
        let udp_running = running.clone();
        std::thread::spawn(move || {
            let Ok(sock) = bind_udp_discovery_socket(KIRIMYAK_DISCOVERY_PORT) else {
                return;
            };
            let _ = sock.set_read_timeout(Some(std::time::Duration::from_millis(400)));
            let mut buf = [0u8; 2048];
            while udp_running.load(Ordering::Relaxed) {
                if let Ok((len, src)) = sock.recv_from(&mut buf) {
                    if &buf[..len] == DISCOVERY_PROBE_MAGIC {
                        let snapshot = udp_state
                            .read()
                            .map(|g| g.clone())
                            .ok();
                        if let Some(mut ann) = snapshot {
                            let ips = detect_local_ips();
                            if ann.port == 0 {
                                if let Some(first) = ips.first() {
                                    ann.ip = first.ip;
                                    ann.transport = first.transport.clone();
                                }
                            }
                            if let Ok(payload) = serde_json::to_vec(&ann) {
                                let _ = sock.send_to(&payload, src);
                            }
                        }
                    }
                }
            }
        });

        service
    }

    pub fn node_id(&self) -> String {
        self.state
            .read()
            .map(|g| g.node_id.clone())
            .unwrap_or_default()
    }

    /// Updates advertised presence when Host starts or stops sharing.
    pub fn set_host_mode(
        &self,
        ip: IpAddr,
        port: u16,
        tls: bool,
        pin_required: bool,
        url: String,
        transport: String,
    ) {
        if let Ok(mut guard) = self.state.write() {
            guard.role = "host".to_string();
            guard.ip = ip;
            guard.port = port;
            guard.tls = tls;
            guard.pin_required = pin_required;
            guard.url = url;
            guard.transport = transport;
        }
        self.refresh_mdns();
    }

    /// Reverts advertised presence back to Client mode when Host stops.
    pub fn set_client_mode(&self) {
        let interfaces = detect_local_ips();
        let primary = interfaces.first();
        if let Ok(mut guard) = self.state.write() {
            guard.role = "client".to_string();
            guard.port = 0;
            guard.tls = false;
            guard.pin_required = false;
            guard.url.clear();
            if let Some(p) = primary {
                guard.ip = p.ip;
                guard.transport = p.transport.clone();
            }
        }
        self.refresh_mdns();
    }

    fn refresh_mdns(&self) {
        let Some(ref daemon) = self.mdns_daemon else {
            return;
        };
        if let Ok(mut prev) = self.mdns_fullname.write() {
            if let Some(old_name) = prev.take() {
                let _ = daemon.unregister(&old_name);
            }
            if let Ok(ann) = self.state.read() {
                let short_id: String = ann.node_id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
                let instance = format!("KirimYak-{short_id}-{}", ann.role);
                let host_fqdn = format!("kirimyak-{short_id}.local.");
                let port_str = ann.port.to_string();
                let props = [
                    ("app", "KirimYak"),
                    ("node_id", ann.node_id.as_str()),
                    ("device", ann.device_name.as_str()),
                    ("role", ann.role.as_str()),
                    ("transport", ann.transport.as_str()),
                    ("tls", if ann.tls { "1" } else { "0" }),
                    ("pin", if ann.pin_required { "1" } else { "0" }),
                    ("host_port", port_str.as_str()),
                ];
                let mdns_port = if ann.port > 0 { ann.port } else { KIRIMYAK_DISCOVERY_PORT };
                if let Ok(info) = ServiceInfo::new(
                    KIRIMYAK_MDNS_SERVICE_TYPE,
                    &instance,
                    &host_fqdn,
                    ann.ip,
                    mdns_port,
                    &props[..],
                ) {
                    let full = info.get_fullname().to_string();
                    if daemon.register(info).is_ok() {
                        *prev = Some(full);
                    }
                }
            }
        }
    }
}

impl Drop for PeerPresenceService {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(ref daemon) = self.mdns_daemon {
            if let Ok(mut prev) = self.mdns_fullname.write() {
                if let Some(full) = prev.take() {
                    let _ = daemon.unregister(&full);
                }
            }
            let _ = daemon.shutdown();
        }
    }
}

fn bind_udp_discovery_socket(port: u16) -> Result<UdpSocket, KirimYakError> {
    let sock = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    let _ = sock.set_reuse_address(true);
    let _ = sock.set_broadcast(true);
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port);
    sock.bind(&addr.into())?;
    Ok(sock.into())
}

/// Connected Android USB device detected via ADB for high-speed wired cable transfer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdbDeviceInfo {
    pub serial: String,
    pub model: String,
    pub state: String,
}

/// Result of setting up a USB cable ADB bridge (`reverse` or `forward`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CableBridgeInfo {
    pub adb_available: bool,
    pub mode: String,
    pub serial: String,
    pub local_port: u16,
    pub remote_port: u16,
    pub url: String,
    pub message: String,
}

fn classify_interface(name: &str, v4: Ipv4Addr) -> (String, bool, u8) {
    let lower = name.to_lowercase();
    let is_virtual = lower.contains("vethernet")
        || lower.contains("virtual")
        || lower.contains("vmware")
        || lower.contains("vbox")
        || lower.contains("docker")
        || lower.contains("wsl")
        || lower.contains("tailscale")
        || lower.contains("hyper-v")
        || lower.contains("loopback");

    if is_virtual {
        return ("virtual".to_string(), false, 1);
    }

    let is_cable = lower.contains("ethernet")
        || lower.starts_with("eth")
        || lower.starts_with("enp")
        || lower.starts_with("enx")
        || lower.contains("usb")
        || lower.contains("rndis")
        || lower.contains("ncm")
        || lower.contains("tether")
        || lower.contains("lan");

    if is_cable && v4.is_private() {
        return ("cable".to_string(), true, 4);
    }

    let is_wifi = lower.contains("wi-fi")
        || lower.contains("wifi")
        || lower.contains("wlan")
        || lower.contains("wireless")
        || lower.starts_with("wlp")
        || lower.contains("ap")
        || lower == "en0";

    if is_wifi && v4.is_private() {
        return ("wifi".to_string(), true, 3);
    }

    if v4.is_private() {
        return ("lan".to_string(), true, 2);
    }

    ("other".to_string(), false, 1)
}

/// Detects active local IPv4 addresses, prioritizing Wired/USB Cable and Wi-Fi/Hotspot LAN subnets.
pub fn detect_local_ips() -> Vec<NetworkInterfaceInfo> {
    let Ok(ifas) = local_ip_address::list_afinet_netifas() else {
        return vec![NetworkInterfaceInfo {
            name: "loopback".to_string(),
            ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            is_preferred_lan: false,
            transport: "loopback".to_string(),
        }];
    };

    let mut ranked: Vec<(u8, NetworkInterfaceInfo)> = ifas
        .into_iter()
        .filter_map(|(name, ip)| match ip {
            IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_link_local() => {
                let (transport, is_preferred_lan, priority) = classify_interface(&name, v4);
                Some((
                    priority,
                    NetworkInterfaceInfo {
                        name,
                        ip: IpAddr::V4(v4),
                        is_preferred_lan,
                        transport,
                    },
                ))
            }
            _ => None,
        })
        .collect();

    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    let mut list: Vec<NetworkInterfaceInfo> = ranked.into_iter().map(|(_, info)| info).collect();

    if list.is_empty() {
        list.push(NetworkInterfaceInfo {
            name: "loopback".to_string(),
            ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            is_preferred_lan: false,
            transport: "loopback".to_string(),
        });
    }

    list
}

/// Manages mDNS / Zeroconf service registration (`http(s)://kirimyak.local:<port>`).
pub struct MdnsHandle {
    daemon: ServiceDaemon,
    fullname: String,
}

impl MdnsHandle {
    /// Registers KirimYak via mDNS on the local network with a unique instance hostname.
    pub fn register(
        instance_name: &str,
        device_name: &str,
        ip: IpAddr,
        port: u16,
        tls: bool,
        pin_required: bool,
    ) -> Result<Self, KirimYakError> {
        let daemon =
            ServiceDaemon::new().map_err(|e| KirimYakError::Discovery(e.to_string()))?;

        let safe_host: String = instance_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        let host_fqdn = if safe_host.is_empty() {
            format!("kirimyak-{port}.local.")
        } else {
            format!("{safe_host}.local.")
        };

        let properties = [
            ("app", "KirimYak"),
            ("device", device_name),
            ("role", "host"),
            ("tls", if tls { "1" } else { "0" }),
            ("pin", if pin_required { "1" } else { "0" }),
            ("proto", "http-file-manager"),
        ];

        let service_info = ServiceInfo::new(
            KIRIMYAK_MDNS_SERVICE_TYPE,
            instance_name,
            &host_fqdn,
            ip,
            port,
            &properties[..],
        )
        .map_err(|e| KirimYakError::Discovery(e.to_string()))?;

        let fullname = service_info.get_fullname().to_string();
        daemon
            .register(service_info)
            .map_err(|e| KirimYakError::Discovery(e.to_string()))?;

        Ok(Self { daemon, fullname })
    }

    /// Unregisters the mDNS service and shuts down the daemon.
    pub fn shutdown(self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

fn udp_probe_peers(wait_ms: u64, ignore_node_id: Option<&str>) -> Vec<DiscoveredPeer> {
    let Ok(sock) = bind_udp_discovery_socket(0) else {
        return Vec::new();
    };
    let _ = sock.set_read_timeout(Some(std::time::Duration::from_millis(180)));

    let mut targets: Vec<SocketAddr> = vec![
        SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), KIRIMYAK_DISCOVERY_PORT),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), KIRIMYAK_DISCOVERY_PORT),
    ];
    for iface in detect_local_ips() {
        if let IpAddr::V4(v4) = iface.ip {
            let [a, b, c, _] = v4.octets();
            let subnet_bcast = IpAddr::V4(Ipv4Addr::new(a, b, c, 255));
            let addr = SocketAddr::new(subnet_bcast, KIRIMYAK_DISCOVERY_PORT);
            if !targets.contains(&addr) {
                targets.push(addr);
            }
        }
    }

    for target in &targets {
        let _ = sock.send_to(DISCOVERY_PROBE_MAGIC, target);
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait_ms.min(1200));
    let mut found: Vec<DiscoveredPeer> = Vec::new();
    let mut buf = [0u8; 2048];

    while std::time::Instant::now() < deadline {
        match sock.recv_from(&mut buf) {
            Ok((len, src)) => {
                let Ok(ann) = serde_json::from_slice::<PresenceAnnouncement>(&buf[..len]) else {
                    continue;
                };
                if ann.app != "KirimYak" {
                    continue;
                }
                if let Some(self_id) = ignore_node_id {
                    if ann.node_id == self_id {
                        continue;
                    }
                }
                let effective_ip = if ann.ip.is_loopback() || ann.ip.is_unspecified() {
                    src.ip()
                } else {
                    ann.ip
                };
                let scheme = if ann.tls { "https" } else { "http" };
                let url = if ann.port > 0 {
                    format!("{scheme}://{effective_ip}:{}/", ann.port)
                } else {
                    String::new()
                };
                if !found.iter().any(|p| p.node_id == ann.node_id || (p.ip == effective_ip && p.port == ann.port && p.role == ann.role)) {
                    found.push(DiscoveredPeer {
                        node_id: ann.node_id,
                        instance_name: format!("{} ({})", ann.device_name, ann.role),
                        device_name: ann.device_name,
                        role: ann.role,
                        ip: effective_ip,
                        port: ann.port,
                        tls: ann.tls,
                        pin_required: ann.pin_required,
                        url,
                        transport: ann.transport,
                        discovery_source: "udp".to_string(),
                    });
                }
            }
            Err(_) => break,
        }
    }

    found
}

/// Discovers nearby KirimYak devices (both Host and Client) via simultaneous UDP broadcast + mDNS.
pub async fn discover_kirimyak_peers(
    timeout_ms: u64,
    ignore_node_id: Option<String>,
) -> Result<Vec<DiscoveredPeer>, KirimYakError> {
    let wait_ms = timeout_ms.clamp(400, 6000);
    let ignore_for_udp = ignore_node_id.clone();

    let udp_task = tokio::task::spawn_blocking(move || udp_probe_peers(wait_ms, ignore_for_udp.as_deref()));

    let mdns_task = tokio::task::spawn_blocking(move || -> Vec<DiscoveredPeer> {
        let Ok(daemon) = ServiceDaemon::new() else {
            return Vec::new();
        };
        let Ok(receiver) = daemon.browse(KIRIMYAK_MDNS_SERVICE_TYPE) else {
            let _ = daemon.shutdown();
            return Vec::new();
        };

        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait_ms);
        let mut peers: Vec<DiscoveredPeer> = Vec::new();

        while let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) {
            match receiver.recv_timeout(remaining.min(std::time::Duration::from_millis(200))) {
                Ok(MdnsServiceEvent::ServiceResolved(info)) => {
                    let node_id = info
                        .get_property_val_str("node_id")
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    if let Some(ref self_id) = ignore_node_id {
                        if !node_id.is_empty() && &node_id == self_id {
                            continue;
                        }
                    }

                    let ip = info
                        .get_addresses_v4()
                        .into_iter()
                        .next()
                        .map(|ip| IpAddr::V4(*ip))
                        .or_else(|| info.get_addresses().iter().next().copied());
                    let Some(ip) = ip else {
                        continue;
                    };

                    let role = info
                        .get_property_val_str("role")
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "host".to_string());
                    let host_port = info
                        .get_property_val_str("host_port")
                        .and_then(|s| s.parse::<u16>().ok())
                        .unwrap_or_else(|| if role == "client" { 0 } else { info.get_port() });
                    let tls = info
                        .get_property_val_str("tls")
                        .map(|v| v == "1")
                        .unwrap_or(false);
                    let pin_required = info
                        .get_property_val_str("pin")
                        .map(|v| v == "1")
                        .unwrap_or(true);
                    let device_name = info
                        .get_property_val_str("device")
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| info.get_hostname().trim_end_matches('.').to_string());
                    let transport = info
                        .get_property_val_str("transport")
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "wifi".to_string());
                    let scheme = if tls { "https" } else { "http" };
                    let url = if host_port > 0 {
                        format!("{scheme}://{ip}:{host_port}/")
                    } else {
                        String::new()
                    };
                    let instance_name = info
                        .get_fullname()
                        .split('.')
                        .next()
                        .unwrap_or("KirimYak")
                        .to_string();

                    if !peers.iter().any(|p| p.ip == ip && p.port == host_port && p.role == role) {
                        peers.push(DiscoveredPeer {
                            node_id,
                            instance_name,
                            device_name,
                            role,
                            ip,
                            port: host_port,
                            tls,
                            pin_required,
                            url,
                            transport,
                            discovery_source: "mdns".to_string(),
                        });
                    }
                }
                Ok(_) => {}
                Err(flume::RecvTimeoutError::Timeout) => {
                    if std::time::Instant::now() >= deadline {
                        break;
                    }
                }
                Err(_) => break,
            }
        }

        let _ = daemon.stop_browse(KIRIMYAK_MDNS_SERVICE_TYPE);
        let _ = daemon.shutdown();
        peers
    });

    let (udp_res, mdns_res) = tokio::join!(udp_task, mdns_task);
    let mut merged = udp_res.unwrap_or_default();
    for peer in mdns_res.unwrap_or_default() {
        if let Some(existing) = merged.iter_mut().find(|p| {
            (!p.node_id.is_empty() && p.node_id == peer.node_id)
                || (p.ip == peer.ip && p.port == peer.port && p.role == peer.role)
        }) {
            existing.discovery_source = "udp+mdns".to_string();
        } else {
            merged.push(peer);
        }
    }

    // Prioritize active hosts first, then client devices.
    merged.sort_by(|a, b| {
        let a_host = a.role == "host";
        let b_host = b.role == "host";
        b_host.cmp(&a_host).then_with(|| a.device_name.cmp(&b.device_name))
    });

    Ok(merged)
}

/// Resolves the `adb` binary path on Desktop platforms.
#[cfg(not(target_os = "android"))]
fn find_adb_binary() -> Option<std::path::PathBuf> {
    if let Ok(output) = std::process::Command::new("adb").arg("version").output() {
        if output.status.success() {
            return Some(std::path::PathBuf::from("adb"));
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let candidate = std::path::PathBuf::from(local_app)
            .join("Android")
            .join("Sdk")
            .join("platform-tools")
            .join("adb.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    #[cfg(not(target_os = "windows"))]
    if let Ok(home) = std::env::var("HOME") {
        let candidate = std::path::PathBuf::from(home)
            .join("Android")
            .join("Sdk")
            .join("platform-tools")
            .join("adb");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Lists connected Android devices over USB cable via ADB (Desktop only).
#[cfg(not(target_os = "android"))]
pub async fn detect_adb_devices() -> Result<(bool, Vec<AdbDeviceInfo>), KirimYakError> {
    tokio::task::spawn_blocking(|| -> Result<(bool, Vec<AdbDeviceInfo>), KirimYakError> {
        let Some(adb) = find_adb_binary() else {
            return Ok((false, Vec::new()));
        };
        let out = std::process::Command::new(&adb)
            .args(["devices", "-l"])
            .output()
            .map_err(|e| KirimYakError::Discovery(format!("ADB execution failed: {e}")))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut devices = Vec::new();
        for line in text.lines().skip(1) {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let mut parts = trimmed.split_whitespace();
            let Some(serial) = parts.next() else { continue };
            let Some(state) = parts.next() else { continue };
            let model = parts
                .find_map(|tok| tok.strip_prefix("model:"))
                .unwrap_or("Android USB")
                .replace('_', " ");
            devices.push(AdbDeviceInfo {
                serial: serial.to_string(),
                model,
                state: state.to_string(),
            });
        }
        Ok((true, devices))
    })
    .await
    .map_err(|e| KirimYakError::Discovery(e.to_string()))?
}

#[cfg(target_os = "android")]
pub async fn detect_adb_devices() -> Result<(bool, Vec<AdbDeviceInfo>), KirimYakError> {
    Ok((false, Vec::new()))
}

/// Configures a high-speed USB cable tunnel (`adb reverse` or `adb forward`) between Desktop and Android.
#[cfg(not(target_os = "android"))]
pub async fn setup_adb_cable_bridge(
    serial: Option<String>,
    mode: String,
    local_port: u16,
    remote_port: u16,
    tls: bool,
    token: Option<String>,
) -> Result<CableBridgeInfo, KirimYakError> {
    tokio::task::spawn_blocking(move || -> Result<CableBridgeInfo, KirimYakError> {
        let Some(adb) = find_adb_binary() else {
            return Ok(CableBridgeInfo {
                adb_available: false,
                mode,
                serial: String::new(),
                local_port,
                remote_port,
                url: String::new(),
                message: "ADB tidak ditemukan. Gunakan USB Tethering / LAN kabel, atau pasang Android platform-tools.".to_string(),
            });
        };

        let target_serial = match serial.filter(|s| !s.trim().is_empty()) {
            Some(s) => s,
            None => {
                let out = std::process::Command::new(&adb)
                    .arg("devices")
                    .output()
                    .map_err(|e| KirimYakError::Discovery(e.to_string()))?;
                let text = String::from_utf8_lossy(&out.stdout);
                text.lines()
                    .skip(1)
                    .filter_map(|l| {
                        let mut p = l.split_whitespace();
                        let s = p.next()?;
                        let st = p.next()?;
                        if st == "device" {
                            Some(s.to_string())
                        } else {
                            None
                        }
                    })
                    .next()
                    .ok_or_else(|| {
                        KirimYakError::Discovery(
                            "Tidak ada perangkat Android USB aktif (aktifkan USB Debugging).".into(),
                        )
                    })?
            }
        };

        let scheme = if tls { "https" } else { "http" };
        let arg_mode = if mode == "forward" { "forward" } else { "reverse" };
        let spec_a = format!("tcp:{local_port}");
        let spec_b = format!("tcp:{remote_port}");

        let output = std::process::Command::new(&adb)
            .args(["-s", &target_serial, arg_mode, &spec_a, &spec_b])
            .output()
            .map_err(|e| KirimYakError::Discovery(format!("Gagal menjalankan ADB {arg_mode}: {e}")))?;

        if !output.status.success() {
            let err_msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(KirimYakError::Discovery(format!(
                "ADB {arg_mode} gagal: {err_msg}"
            )));
        }

        let url = match (arg_mode, token) {
            ("reverse", Some(tok)) if !tok.is_empty() => {
                format!("{scheme}://127.0.0.1:{remote_port}/?token={tok}")
            }
            ("reverse", _) => format!("{scheme}://127.0.0.1:{remote_port}/"),
            _ => format!("{scheme}://127.0.0.1:{local_port}/"),
        };

        let message = if arg_mode == "reverse" {
            format!("Tunnel kabel USB aktif! Buka {url} di browser HP Android.")
        } else {
            format!("Tunnel kabel USB aktif! Hubungkan ke Peer Android di {url}.")
        };

        Ok(CableBridgeInfo {
            adb_available: true,
            mode: arg_mode.to_string(),
            serial: target_serial,
            local_port,
            remote_port,
            url,
            message,
        })
    })
    .await
    .map_err(|e| KirimYakError::Discovery(e.to_string()))?
}

#[cfg(target_os = "android")]
pub async fn setup_adb_cable_bridge(
    _serial: Option<String>,
    mode: String,
    local_port: u16,
    remote_port: u16,
    _tls: bool,
    _token: Option<String>,
) -> Result<CableBridgeInfo, KirimYakError> {
    Ok(CableBridgeInfo {
        adb_available: false,
        mode,
        serial: String::new(),
        local_port,
        remote_port,
        url: String::new(),
        message: "Kontrol ADB dijalankan dari sisi Desktop; untuk kabel langsung di HP gunakan USB Tethering.".to_string(),
    })
}

/// Compact BLE Advertisement payload advertised by KirimYak for zero-QR discovery.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BleAdvertisementPayload {
    pub version: u8,
    pub tls: bool,
    pub pin_required: bool,
    pub port: u16,
    pub ip_v4: [u8; 4],
    pub token_hint: [u8; 4],
}

impl BleAdvertisementPayload {
    /// Encodes into a compact 14-byte BLE manufacturer/service data frame (`"KY"` magic header).
    pub fn encode(&self) -> Vec<u8> {
        let flags = (u8::from(self.tls) & 0x01) | ((u8::from(self.pin_required) & 0x01) << 1);
        let mut out = Vec::with_capacity(14);
        out.extend_from_slice(b"KY");
        out.push(self.version);
        out.push(flags);
        out.extend_from_slice(&self.port.to_be_bytes());
        out.extend_from_slice(&self.ip_v4);
        out.extend_from_slice(&self.token_hint);
        out
    }

    /// Decodes a 14-byte BLE advertisement frame back into `BleAdvertisementPayload`.
    pub fn decode(data: &[u8]) -> Result<Self, KirimYakError> {
        if data.len() != 14 || &data[0..2] != b"KY" {
            return Err(KirimYakError::Ble(
                "Invalid KirimYak BLE advertisement frame".to_string(),
            ));
        }
        let version = data[2];
        let flags = data[3];
        let port = u16::from_be_bytes([data[4], data[5]]);
        let ip_v4 = [data[6], data[7], data[8], data[9]];
        let token_hint = [data[10], data[11], data[12], data[13]];

        Ok(Self {
            version,
            tls: (flags & 0x01) != 0,
            pin_required: (flags & 0x02) != 0,
            port,
            ip_v4,
            token_hint,
        })
    }
}

/// Status of the BLE adapter & discovery subsystem.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BleStatus {
    pub adapter_available: bool,
    pub adapter_info: String,
    pub advertising_payload_hex: String,
    pub service_uuid: String,
    pub mode: String,
}

/// Discovered nearby BLE peripheral returned by `scan_ble_devices`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredBleDevice {
    pub id: String,
    pub name: Option<String>,
    pub rssi: Option<i16>,
    pub is_kirimyak_peer: bool,
}

/// Probes the local Bluetooth Low Energy adapter via `btleplug` and prepares the KirimYak beacon payload.
pub async fn probe_ble_status(
    ip: IpAddr,
    port: u16,
    tls: bool,
    pin_required: bool,
    token: &str,
) -> BleStatus {
    let ip_v4 = match ip {
        IpAddr::V4(v4) => v4.octets(),
        IpAddr::V6(_) => [127, 0, 0, 1],
    };
    let mut hint = [0u8; 4];
    let token_bytes = token.as_bytes();
    for (i, b) in token_bytes.iter().take(4).enumerate() {
        hint[i] = *b;
    }

    let payload = BleAdvertisementPayload {
        version: 1,
        tls,
        pin_required,
        port,
        ip_v4,
        token_hint: hint,
    };
    let payload_hex = hex::encode(payload.encode());

    let (adapter_available, adapter_info, mode) = probe_platform_ble().await;

    BleStatus {
        adapter_available,
        adapter_info,
        advertising_payload_hex: payload_hex,
        service_uuid: KIRIMYAK_BLE_SERVICE_UUID.to_string(),
        mode,
    }
}

#[cfg(not(target_os = "android"))]
async fn probe_platform_ble() -> (bool, String, String) {
    match Manager::new().await {
        Ok(manager) => match manager.adapters().await {
            Ok(adapters) if !adapters.is_empty() => {
                let info = adapters[0]
                    .adapter_info()
                    .await
                    .unwrap_or_else(|_| "BLE Adapter Ready".to_string());
                (true, info, "btleplug-central+beacon-ready".to_string())
            }
            Ok(_) => (
                false,
                "No Bluetooth Low Energy adapter detected".to_string(),
                "wifi-only-fallback".to_string(),
            ),
            Err(err) => (
                false,
                format!("BLE adapter query failed: {err}"),
                "unavailable".to_string(),
            ),
        },
        Err(err) => (
            false,
            format!("BLE manager init failed: {err}"),
            "unavailable".to_string(),
        ),
    }
}

#[cfg(target_os = "android")]
async fn probe_platform_ble() -> (bool, String, String) {
    (
        false,
        "Android Wi-Fi / QR mode (BLE central requires native Android permission bridge)".to_string(),
        "android-wifi-primary".to_string(),
    )
}

/// Scans nearby Bluetooth Low Energy devices using `btleplug` for smart peer discovery.
#[cfg(not(target_os = "android"))]
pub async fn scan_ble_devices(duration_ms: u64) -> Result<Vec<DiscoveredBleDevice>, KirimYakError> {
    let manager = Manager::new()
        .await
        .map_err(|e| KirimYakError::Ble(e.to_string()))?;
    let adapters = manager
        .adapters()
        .await
        .map_err(|e| KirimYakError::Ble(e.to_string()))?;

    let central = adapters
        .into_iter()
        .next()
        .ok_or_else(|| KirimYakError::Ble("No BLE adapter available".to_string()))?;

    central
        .start_scan(ScanFilter::default())
        .await
        .map_err(|e| KirimYakError::Ble(e.to_string()))?;

    tokio::time::sleep(std::time::Duration::from_millis(duration_ms.clamp(250, 10_000))).await;
    let _ = central.stop_scan().await;

    let peripherals = central
        .peripherals()
        .await
        .map_err(|e| KirimYakError::Ble(e.to_string()))?;

    let mut devices = Vec::with_capacity(peripherals.len());
    for p in peripherals {
        let props = p.properties().await.ok().flatten();
        let name = props.as_ref().and_then(|pr| pr.local_name.clone());
        let rssi = props.as_ref().and_then(|pr| pr.rssi);
        let is_kirimyak_peer = props
            .as_ref()
            .map(|pr| {
                pr.services
                    .iter()
                    .any(|uuid| uuid.to_string().eq_ignore_ascii_case(KIRIMYAK_BLE_SERVICE_UUID))
                    || pr
                        .local_name
                        .as_deref()
                        .map(|n| n.contains("KirimYak"))
                        .unwrap_or(false)
            })
            .unwrap_or(false);

        devices.push(DiscoveredBleDevice {
            id: p.id().to_string(),
            name,
            rssi,
            is_kirimyak_peer,
        });
    }

    Ok(devices)
}

/// Android fallback for BLE scanning when native `droidplug` JNI bridge is not bundled.
#[cfg(target_os = "android")]
pub async fn scan_ble_devices(_duration_ms: u64) -> Result<Vec<DiscoveredBleDevice>, KirimYakError> {
    Err(KirimYakError::Ble(
        "Pemindaian BLE tidak aktif di Android tanpa native Bluetooth bridge; gunakan QR Code atau mDNS di Wi-Fi/Hotspot.".to_string(),
    ))
}

/// OBEX (Object Exchange) fallback opcodes for transferring small files when Wi-Fi LAN is unavailable.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObexOpcode {
    Put = 0x02,
    PutFinal = 0x82,
    Get = 0x03,
    GetFinal = 0x83,
    Success = 0xA0,
    Continue = 0x90,
}

impl ObexOpcode {
    fn from_byte(b: u8) -> Result<Self, KirimYakError> {
        match b {
            0x02 => Ok(Self::Put),
            0x82 => Ok(Self::PutFinal),
            0x03 => Ok(Self::Get),
            0x83 => Ok(Self::GetFinal),
            0xA0 => Ok(Self::Success),
            0x90 => Ok(Self::Continue),
            other => Err(KirimYakError::Ble(format!("Unsupported OBEX opcode: {other:#x}"))),
        }
    }
}

/// An OBEX fallback packet carrying filename, size, SHA-256 digest, and chunked body payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObexPacket {
    pub opcode: ObexOpcode,
    pub file_name: Option<String>,
    pub total_length: Option<u32>,
    pub sha256_hex: Option<String>,
    pub body: Vec<u8>,
    pub is_end_of_body: bool,
}

impl ObexPacket {
    /// Serializes the OBEX packet with big-endian length framing.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut headers = Vec::new();

        if let Some(name) = &self.file_name {
            let mut utf16: Vec<u8> = name
                .encode_utf16()
                .flat_map(|u| u.to_be_bytes())
                .collect();
            utf16.extend_from_slice(&[0x00, 0x00]); // null terminator
            let len = (3 + utf16.len()) as u16;
            headers.push(0x01); // Name header
            headers.extend_from_slice(&len.to_be_bytes());
            headers.extend_from_slice(&utf16);
        }

        if let Some(total) = self.total_length {
            headers.push(0xC3); // Length header (4-byte int)
            headers.extend_from_slice(&total.to_be_bytes());
        }

        if let Some(digest) = &self.sha256_hex {
            let bytes = digest.as_bytes();
            let len = (3 + bytes.len()) as u16;
            headers.push(0x4C); // App Parameters carrying SHA-256 hex
            headers.extend_from_slice(&len.to_be_bytes());
            headers.extend_from_slice(bytes);
        }

        if !self.body.is_empty() || self.is_end_of_body {
            let header_id = if self.is_end_of_body { 0x49 } else { 0x48 };
            let len = (3 + self.body.len()) as u16;
            headers.push(header_id);
            headers.extend_from_slice(&len.to_be_bytes());
            headers.extend_from_slice(&self.body);
        }

        let packet_len = (3 + headers.len()) as u16;
        let mut packet = Vec::with_capacity(packet_len as usize);
        packet.push(self.opcode as u8);
        packet.extend_from_slice(&packet_len.to_be_bytes());
        packet.extend_from_slice(&headers);
        packet
    }

    /// Parses an OBEX packet from raw bytes.
    pub fn from_bytes(data: &[u8]) -> Result<Self, KirimYakError> {
        if data.len() < 3 {
            return Err(KirimYakError::Ble("OBEX packet too short".into()));
        }
        let opcode = ObexOpcode::from_byte(data[0])?;
        let packet_len = u16::from_be_bytes([data[1], data[2]]) as usize;
        if packet_len != data.len() {
            return Err(KirimYakError::Ble("OBEX length mismatch".into()));
        }

        let mut cursor = 3usize;
        let mut file_name = None;
        let mut total_length = None;
        let mut sha256_hex = None;
        let mut body = Vec::new();
        let mut is_end_of_body = false;

        while cursor < data.len() {
            let hid = data[cursor];
            match hid {
                0xC3 => {
                    if cursor + 5 > data.len() {
                        return Err(KirimYakError::Ble("Truncated OBEX Length header".into()));
                    }
                    total_length = Some(u32::from_be_bytes([
                        data[cursor + 1],
                        data[cursor + 2],
                        data[cursor + 3],
                        data[cursor + 4],
                    ]));
                    cursor += 5;
                }
                0x01 | 0x4C | 0x48 | 0x49 => {
                    if cursor + 3 > data.len() {
                        return Err(KirimYakError::Ble("Truncated OBEX variable header".into()));
                    }
                    let hlen = u16::from_be_bytes([data[cursor + 1], data[cursor + 2]]) as usize;
                    if hlen < 3 || cursor + hlen > data.len() {
                        return Err(KirimYakError::Ble("Invalid OBEX header length".into()));
                    }
                    let payload = &data[cursor + 3..cursor + hlen];
                    match hid {
                        0x01 => {
                            let u16s: Vec<u16> = payload
                                .chunks_exact(2)
                                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                                .take_while(|&u| u != 0)
                                .collect();
                            file_name = Some(String::from_utf16_lossy(&u16s));
                        }
                        0x4C => {
                            sha256_hex = Some(String::from_utf8_lossy(payload).into_owned());
                        }
                        0x48 => {
                            body.extend_from_slice(payload);
                        }
                        0x49 => {
                            body.extend_from_slice(payload);
                            is_end_of_body = true;
                        }
                        _ => {}
                    }
                    cursor += hlen;
                }
                other => {
                    return Err(KirimYakError::Ble(format!(
                        "Unknown OBEX header ID: {other:#x}"
                    )))
                }
            }
        }

        Ok(Self {
            opcode,
            file_name,
            total_length,
            sha256_hex,
            body,
            is_end_of_body,
        })
    }

    /// Splits a small file (< 2 MB) into chunked OBEX PUT packets with SHA-256 integrity metadata.
    pub fn chunk_file_for_obex(
        file_name: &str,
        bytes: &[u8],
        max_chunk_size: usize,
    ) -> Result<Vec<Self>, KirimYakError> {
        const MAX_OBEX_FALLBACK_BYTES: usize = 2 * 1024 * 1024;
        if bytes.len() > MAX_OBEX_FALLBACK_BYTES {
            return Err(KirimYakError::Ble(
                "File exceeds 2 MB OBEX BLE fallback limit; use Wi-Fi channel".into(),
            ));
        }

        let chunk_sz = max_chunk_size.clamp(64, 32 * 1024);
        let digest = hex::encode(Sha256::digest(bytes));
        let chunks: Vec<&[u8]> = if bytes.is_empty() {
            vec![&[]]
        } else {
            bytes.chunks(chunk_sz).collect()
        };

        let last_idx = chunks.len() - 1;
        Ok(chunks
            .into_iter()
            .enumerate()
            .map(|(i, chunk)| Self {
                opcode: if i == last_idx {
                    ObexOpcode::PutFinal
                } else {
                    ObexOpcode::Put
                },
                file_name: if i == 0 {
                    Some(file_name.to_string())
                } else {
                    None
                },
                total_length: if i == 0 {
                    Some(bytes.len() as u32)
                } else {
                    None
                },
                sha256_hex: if i == 0 { Some(digest.clone()) } else { None },
                body: chunk.to_vec(),
                is_end_of_body: i == last_idx,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ble_payload_roundtrip() {
        let payload = BleAdvertisementPayload {
            version: 1,
            tls: true,
            pin_required: true,
            port: 8443,
            ip_v4: [192, 168, 1, 42],
            token_hint: [b'a', b'b', b'c', b'd'],
        };
        let encoded = payload.encode();
        assert_eq!(encoded.len(), 14);
        let decoded = BleAdvertisementPayload::decode(&encoded).unwrap();
        assert_eq!(decoded, payload);
    }

    #[test]
    fn obex_chunk_and_reassemble_with_sha256() {
        let original = b"KirimYak BLE OBEX fallback payload test data!".repeat(20);
        let packets = ObexPacket::chunk_file_for_obex("note.txt", &original, 128).unwrap();
        assert!(packets.len() > 1);

        let mut reassembled = Vec::new();
        let mut expected_hash = None;
        let mut seen_name = None;

        for pkt in &packets {
            let wire = pkt.to_bytes();
            let parsed = ObexPacket::from_bytes(&wire).unwrap();
            if parsed.file_name.is_some() {
                seen_name = parsed.file_name;
                expected_hash = parsed.sha256_hex;
            }
            reassembled.extend_from_slice(&parsed.body);
        }

        assert_eq!(seen_name.as_deref(), Some("note.txt"));
        assert_eq!(reassembled, original);
        assert_eq!(
            expected_hash.unwrap(),
            hex::encode(Sha256::digest(&reassembled))
        );
    }

    #[test]
    fn unique_mdns_registration_and_client_presence_state() {
        let presence = PeerPresenceService::start("node-test-1".into(), "TestPhone".into());
        assert_eq!(presence.node_id(), "node-test-1");
        presence.set_host_mode(
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)),
            8443,
            false,
            true,
            "http://192.168.1.20:8443/".into(),
            "wifi".into(),
        );
        presence.set_client_mode();
    }
}
