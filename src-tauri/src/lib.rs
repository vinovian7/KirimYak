use std::{net::IpAddr, path::PathBuf, sync::Arc};

use kirimyak_core::{
    detect_adb_devices, detect_device_name, detect_local_ips, discover_kirimyak_peers,
    probe_ble_status, scan_ble_devices, setup_adb_cable_bridge, AdbDeviceInfo, CableBridgeInfo,
    ConnectedClientInfo, DirectoryListing, DiscoveredBleDevice, DiscoveredPeer, KirimYakServer,
    NetworkInterfaceInfo, PeerConnection, PeerPresenceService, PeerSessionInfo, PeerTransferResult,
    ServerConfig, ServerHandle, SessionInfo, SpeedTestResult,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;

struct HostState {
    active_server: Mutex<Option<ServerHandle>>,
    active_peer: Mutex<Option<PeerConnection>>,
    presence: Arc<PeerPresenceService>,
}

#[derive(Serialize)]
struct HostDefaults {
    default_dir: String,
    interfaces: Vec<NetworkInterfaceInfo>,
    ble_info: String,
    is_android: bool,
    adb_available: bool,
    adb_devices: Vec<AdbDeviceInfo>,
}

#[derive(Serialize)]
struct QuickDirectory {
    label: String,
    path: String,
}

#[derive(Serialize)]
struct DirectoryOption {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
}

#[derive(Serialize)]
struct HostDirectoryListing {
    current_path: String,
    parent_path: Option<String>,
    subdirs: Vec<DirectoryOption>,
    files: Vec<DirectoryOption>,
    file_count: usize,
    quick_paths: Vec<QuickDirectory>,
}

#[derive(Deserialize)]
struct StartSharingRequest {
    shared_dir: String,
    bind_ip: Option<String>,
    port: u16,
    enable_tls: bool,
    enable_pin: bool,
    custom_pin: Option<String>,
    enable_mdns: bool,
    idle_timeout_secs: u64,
}

fn resolve_default_share_dir(app: &AppHandle) -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let public_download = PathBuf::from("/storage/emulated/0/Download");
        if public_download.is_dir() {
            return public_download;
        }
        if let Ok(home) = app.path().home_dir() {
            let home_dl = home.join("Download");
            if home_dl.is_dir() {
                return home_dl;
            }
            if home.is_dir() {
                return home;
            }
        }
    }

    app.path()
        .download_dir()
        .or_else(|_| app.path().document_dir())
        .or_else(|_| app.path().app_local_data_dir())
        .or_else(|_| app.path().app_data_dir())
        .or_else(|_| std::env::current_dir())
        .unwrap_or_else(|_| PathBuf::from("."))
}

fn build_quick_paths(app: &AppHandle) -> Vec<QuickDirectory> {
    let mut items = Vec::new();
    let mut push_if_exists = |label: &str, path: PathBuf| {
        if path.is_dir() {
            let p_str = path.display().to_string();
            if !items.iter().any(|existing: &QuickDirectory| existing.path == p_str) {
                items.push(QuickDirectory {
                    label: label.to_string(),
                    path: p_str,
                });
            }
        }
    };

    #[cfg(target_os = "android")]
    {
        push_if_exists("Download", PathBuf::from("/storage/emulated/0/Download"));
        push_if_exists("Documents", PathBuf::from("/storage/emulated/0/Documents"));
        push_if_exists("Pictures", PathBuf::from("/storage/emulated/0/Pictures"));
        push_if_exists("DCIM", PathBuf::from("/storage/emulated/0/DCIM"));
        push_if_exists("Penyimpanan Internal", PathBuf::from("/storage/emulated/0"));
        if let Ok(home) = app.path().home_dir() {
            push_if_exists("Home Storage", home);
        }
        if let Ok(dl) = app.path().download_dir() {
            push_if_exists("Folder Aplikasi", dl);
        }
    }

    #[cfg(not(target_os = "android"))]
    {
        if let Ok(dl) = app.path().download_dir() {
            push_if_exists("Downloads", dl);
        }
        if let Ok(doc) = app.path().document_dir() {
            push_if_exists("Documents", doc);
        }
        if let Ok(desk) = app.path().desktop_dir() {
            push_if_exists("Desktop", desk);
        }
        if let Ok(home) = app.path().home_dir() {
            push_if_exists("Home", home);
        }
    }

    items
}

#[tauri::command]
async fn get_host_defaults(app: AppHandle) -> Result<HostDefaults, String> {
    let default_dir = resolve_default_share_dir(&app).display().to_string();

    let interfaces = detect_local_ips();
    let primary_ip = interfaces
        .first()
        .map(|i| i.ip)
        .unwrap_or_else(|| IpAddr::from([127, 0, 0, 1]));
    let ble = probe_ble_status(primary_ip, 8443, true, true, "0000").await;
    let (adb_available, adb_devices) = detect_adb_devices().await.unwrap_or((false, Vec::new()));

    Ok(HostDefaults {
        default_dir,
        interfaces,
        ble_info: format!("{} ({})", ble.adapter_info, ble.mode),
        is_android: cfg!(target_os = "android"),
        adb_available,
        adb_devices,
    })
}

#[tauri::command]
async fn refresh_network_and_cable() -> Result<(Vec<NetworkInterfaceInfo>, bool, Vec<AdbDeviceInfo>), String> {
    let interfaces = detect_local_ips();
    let (adb_available, adb_devices) = detect_adb_devices().await.unwrap_or((false, Vec::new()));
    Ok((interfaces, adb_available, adb_devices))
}

#[tauri::command]
async fn list_host_directories(
    app: AppHandle,
    path: Option<String>,
) -> Result<HostDirectoryListing, String> {
    let target = match path {
        Some(ref s) if !s.trim().is_empty() => PathBuf::from(s.trim()),
        _ => resolve_default_share_dir(&app),
    };

    if !target.is_dir() {
        return Err(format!("Folder tidak ditemukan: {}", target.display()));
    }

    let mut subdirs = Vec::new();
    let mut files = Vec::new();

    let mut entries = tokio::fs::read_dir(&target)
        .await
        .map_err(|e| format!("Tidak dapat membuka folder {}: {e}", target.display()))?;

    while let Some(entry) = entries.next_entry().await.map_err(|e| e.to_string())? {
        let Ok(ft) = entry.file_type().await else {
            continue;
        };
        let entry_path = entry.path();
        let meta = tokio::fs::metadata(&entry_path).await.ok();
        let is_dir = if ft.is_symlink() {
            meta.as_ref().map(|m| m.is_dir()).unwrap_or(false)
        } else {
            ft.is_dir()
        };

        let item = DirectoryOption {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: entry_path.display().to_string(),
            is_dir,
            size: if is_dir {
                0
            } else {
                meta.as_ref().map(|m| m.len()).unwrap_or(0)
            },
        };

        if is_dir {
            subdirs.push(item);
        } else {
            files.push(item);
        }
    }

    subdirs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    files.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    let file_count = files.len();

    let parent_path = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.display().to_string());

    Ok(HostDirectoryListing {
        current_path: target.display().to_string(),
        parent_path,
        subdirs,
        files,
        file_count,
        quick_paths: build_quick_paths(&app),
    })
}

#[tauri::command]
async fn start_sharing(
    app: AppHandle,
    state: State<'_, HostState>,
    req: StartSharingRequest,
) -> Result<SessionInfo, String> {
    let mut guard = state.active_server.lock().await;
    if let Some(existing) = guard.take() {
        existing.stop("Restarting session").await;
    }

    let bind_ip = match req.bind_ip {
        Some(ref s) if !s.trim().is_empty() => {
            Some(s.trim().parse::<IpAddr>().map_err(|e| e.to_string())?)
        }
        _ => None,
    };

    let cfg = ServerConfig {
        shared_dir: PathBuf::from(req.shared_dir),
        port: req.port,
        bind_ip,
        enable_tls: req.enable_tls,
        enable_pin: req.enable_pin,
        custom_pin: req.custom_pin,
        enable_mdns: req.enable_mdns,
        idle_timeout_secs: req.idle_timeout_secs,
    };

    let handle = KirimYakServer::start(cfg).await.map_err(|e| e.to_string())?;
    let info = handle.info.clone();

    let transport = info
        .interfaces
        .iter()
        .find(|i| i.ip == info.ip)
        .map(|i| i.transport.clone())
        .unwrap_or_else(|| "wifi".to_string());
    state.presence.set_host_mode(
        info.ip,
        info.port,
        info.tls_enabled,
        info.pin.is_some(),
        info.url.clone(),
        transport,
    );

    let mut rx = handle.subscribe_events();
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Ok(ev) = rx.recv().await {
            let _ = app_clone.emit("kirimyak://event", &ev);
        }
    });

    *guard = Some(handle);
    Ok(info)
}

#[tauri::command]
async fn stop_sharing(state: State<'_, HostState>) -> Result<(), String> {
    let mut guard = state.active_server.lock().await;
    if let Some(handle) = guard.take() {
        handle.stop("Stopped by Host user").await;
    }
    state.presence.set_client_mode();
    Ok(())
}

#[tauri::command]
async fn get_connected_clients(state: State<'_, HostState>) -> Result<Vec<ConnectedClientInfo>, String> {
    let guard = state.active_server.lock().await;
    Ok(guard
        .as_ref()
        .map(|h| h.connected_clients())
        .unwrap_or_default())
}

#[tauri::command]
async fn set_shared_clipboard(state: State<'_, HostState>, text: String) -> Result<(), String> {
    let guard = state.active_server.lock().await;
    let Some(handle) = guard.as_ref() else {
        return Err("Server belum aktif".to_string());
    };
    handle.set_host_clipboard(text);
    Ok(())
}

#[tauri::command]
async fn scan_ble_peers(duration_ms: Option<u64>) -> Result<Vec<DiscoveredBleDevice>, String> {
    scan_ble_devices(duration_ms.unwrap_or(2500))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn discover_peers(
    state: State<'_, HostState>,
    timeout_ms: Option<u64>,
) -> Result<Vec<DiscoveredPeer>, String> {
    discover_kirimyak_peers(timeout_ms.unwrap_or(2200), Some(state.presence.node_id()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn enable_usb_cable_bridge(
    serial: Option<String>,
    mode: String,
    local_port: u16,
    remote_port: u16,
    tls: bool,
    token: Option<String>,
) -> Result<CableBridgeInfo, String> {
    setup_adb_cable_bridge(serial, mode, local_port, remote_port, tls, token)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn connect_peer(
    state: State<'_, HostState>,
    url: String,
    pin: Option<String>,
) -> Result<PeerSessionInfo, String> {
    let conn = PeerConnection::connect(&url, pin.as_deref())
        .await
        .map_err(|e| e.to_string())?;
    let info = conn.info.clone();
    let mut guard = state.active_peer.lock().await;
    *guard = Some(conn);
    Ok(info)
}

#[tauri::command]
async fn disconnect_peer(state: State<'_, HostState>) -> Result<(), String> {
    let mut guard = state.active_peer.lock().await;
    *guard = None;
    Ok(())
}

#[tauri::command]
async fn peer_list_files(
    state: State<'_, HostState>,
    path: Option<String>,
) -> Result<DirectoryListing, String> {
    let conn = {
        let guard = state.active_peer.lock().await;
        guard
            .clone()
            .ok_or_else(|| "Belum terhubung ke Peer.".to_string())?
    };
    conn.list_files(path.as_deref().unwrap_or(""))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn peer_download_file(
    app: AppHandle,
    state: State<'_, HostState>,
    remote_path: String,
    local_dest_dir: Option<String>,
) -> Result<PeerTransferResult, String> {
    let conn = {
        let guard = state.active_peer.lock().await;
        guard
            .clone()
            .ok_or_else(|| "Belum terhubung ke Peer.".to_string())?
    };
    let dest = local_dest_dir
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| resolve_default_share_dir(&app));

    conn.download_file(&remote_path, &dest, false)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn peer_upload_file(
    state: State<'_, HostState>,
    local_file_path: String,
    remote_dir: Option<String>,
) -> Result<PeerTransferResult, String> {
    let conn = {
        let guard = state.active_peer.lock().await;
        guard
            .clone()
            .ok_or_else(|| "Belum terhubung ke Peer.".to_string())?
    };
    conn.upload_file(&PathBuf::from(local_file_path), remote_dir.as_deref().unwrap_or(""))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn run_speedtest_benchmark(
    state: State<'_, HostState>,
    target_url: Option<String>,
    pin: Option<String>,
    payload_mb: Option<u64>,
) -> Result<SpeedTestResult, String> {
    let mb = payload_mb.unwrap_or(32);

    if let Some(url) = target_url.filter(|s| !s.trim().is_empty()) {
        let conn = PeerConnection::connect(&url, pin.as_deref())
            .await
            .map_err(|e| e.to_string())?;
        return conn.run_speedtest(mb).await.map_err(|e| e.to_string());
    }

    let peer_conn = {
        let guard = state.active_peer.lock().await;
        guard.clone()
    };
    if let Some(conn) = peer_conn {
        return conn.run_speedtest(mb).await.map_err(|e| e.to_string());
    }

    // Fallback: benchmark against our own active Host session (if running) as loopback baseline.
    let self_session = {
        let guard = state.active_server.lock().await;
        guard.as_ref().map(|h| (h.info.url.clone(), h.info.pin.clone()))
    };
    if let Some((url, host_pin)) = self_session {
        let conn = PeerConnection::connect(&url, host_pin.as_deref())
            .await
            .map_err(|e| e.to_string())?;
        return conn.run_speedtest(mb).await.map_err(|e| e.to_string());
    }

    Err("Masukkan URL Peer atau hubungkan Peer / jalankan Host terlebih dahulu untuk menguji kecepatan.".to_string())
}

/// Entry point shared across Desktop (Windows/Linux/macOS) and Mobile (Android/iOS).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let node_id = format!(
        "ky-{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let presence = PeerPresenceService::start(node_id, detect_device_name());

    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(HostState {
            active_server: Mutex::new(None),
            active_peer: Mutex::new(None),
            presence,
        })
        .invoke_handler(tauri::generate_handler![
            get_host_defaults,
            refresh_network_and_cable,
            list_host_directories,
            start_sharing,
            stop_sharing,
            get_connected_clients,
            set_shared_clipboard,
            scan_ble_peers,
            discover_peers,
            enable_usb_cable_bridge,
            connect_peer,
            disconnect_peer,
            peer_list_files,
            peer_download_file,
            peer_upload_file,
            run_speedtest_benchmark
        ])
        .run(tauri::generate_context!());

    if let Err(err) = result {
        eprintln!("KirimYak Tauri runtime error: {err}");
    }
}
