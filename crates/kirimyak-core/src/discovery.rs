use std::net::{IpAddr, Ipv4Addr};

#[cfg(not(target_os = "android"))]
use btleplug::api::{Central, Manager as _, Peripheral as _, ScanFilter};
#[cfg(not(target_os = "android"))]
use btleplug::platform::Manager;
use mdns_sd::{ServiceDaemon, ServiceInfo};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::KirimYakError;

/// Custom 128-bit UUID representing the KirimYak BLE Service.
pub const KIRIMYAK_BLE_SERVICE_UUID: &str = "7b8f0001-4b69-7269-6d59-616b-000000000001";
pub const KIRIMYAK_MDNS_SERVICE_TYPE: &str = "_kirimyak._tcp.local.";

/// Active local network interface discovered on the Host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkInterfaceInfo {
    pub name: String,
    pub ip: IpAddr,
    pub is_preferred_lan: bool,
}

/// Detects active local IPv4 addresses, prioritizing Wi-Fi/Hotspot private LAN subnets.
pub fn detect_local_ips() -> Vec<NetworkInterfaceInfo> {
    let Ok(ifas) = local_ip_address::list_afinet_netifas() else {
        return vec![NetworkInterfaceInfo {
            name: "loopback".to_string(),
            ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            is_preferred_lan: false,
        }];
    };

    let mut list: Vec<NetworkInterfaceInfo> = ifas
        .into_iter()
        .filter_map(|(name, ip)| match ip {
            IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_link_local() => {
                let is_private = v4.is_private();
                let lower = name.to_lowercase();
                let virtual_penalty = lower.contains("vethernet")
                    || lower.contains("virtual")
                    || lower.contains("vmware")
                    || lower.contains("vbox")
                    || lower.contains("docker")
                    || lower.contains("wsl")
                    || lower.contains("tailscale");
                Some(NetworkInterfaceInfo {
                    name,
                    ip: IpAddr::V4(v4),
                    is_preferred_lan: is_private && !virtual_penalty,
                })
            }
            _ => None,
        })
        .collect();

    list.sort_by(|a, b| b.is_preferred_lan.cmp(&a.is_preferred_lan));

    if list.is_empty() {
        list.push(NetworkInterfaceInfo {
            name: "loopback".to_string(),
            ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            is_preferred_lan: false,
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
    /// Registers KirimYak via mDNS on the local network.
    pub fn register(
        instance_name: &str,
        ip: IpAddr,
        port: u16,
        tls: bool,
        pin_required: bool,
    ) -> Result<Self, KirimYakError> {
        let daemon =
            ServiceDaemon::new().map_err(|e| KirimYakError::Discovery(e.to_string()))?;

        let properties = [
            ("app", "KirimYak"),
            ("tls", if tls { "1" } else { "0" }),
            ("pin", if pin_required { "1" } else { "0" }),
            ("proto", "http-file-manager"),
        ];

        let service_info = ServiceInfo::new(
            KIRIMYAK_MDNS_SERVICE_TYPE,
            instance_name,
            "kirimyak.local.",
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
}
