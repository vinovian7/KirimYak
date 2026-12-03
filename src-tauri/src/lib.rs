use std::{net::IpAddr, path::PathBuf};

use kirimyak_core::{
    detect_local_ips, probe_ble_status, scan_ble_devices, DiscoveredBleDevice, KirimYakServer,
    NetworkInterfaceInfo, ServerConfig, ServerHandle, SessionInfo,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;

struct HostState {
    active_server: Mutex<Option<ServerHandle>>,
}

#[derive(Serialize)]
struct HostDefaults {
    default_dir: String,
    interfaces: Vec<NetworkInterfaceInfo>,
    ble_info: String,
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

#[tauri::command]
async fn get_host_defaults(app: AppHandle) -> Result<HostDefaults, String> {
    let default_dir = app
        .path()
        .download_dir()
        .or_else(|_| app.path().document_dir())
        .or_else(|_| app.path().app_local_data_dir())
        .or_else(|_| app.path().app_data_dir())
        .or_else(|_| std::env::current_dir())
        .unwrap_or_else(|_| PathBuf::from("."))
        .display()
        .to_string();

    let interfaces = detect_local_ips();
    let primary_ip = interfaces
        .first()
        .map(|i| i.ip)
        .unwrap_or_else(|| IpAddr::from([127, 0, 0, 1]));
    let ble = probe_ble_status(primary_ip, 8443, true, true, "0000").await;

    Ok(HostDefaults {
        default_dir,
        interfaces,
        ble_info: format!("{} ({})", ble.adapter_info, ble.mode),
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

    // Forward live core server events to the Tauri WebView.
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
    Ok(())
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

/// Entry point shared across Desktop (Windows/Linux/macOS) and Mobile (Android/iOS).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(HostState {
            active_server: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            get_host_defaults,
            start_sharing,
            stop_sharing,
            set_shared_clipboard,
            scan_ble_peers
        ])
        .run(tauri::generate_context!());

    if let Err(err) = result {
        eprintln!("KirimYak Tauri runtime error: {err}");
    }
}
