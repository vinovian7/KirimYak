use std::{
    collections::HashMap,
    convert::Infallible,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, RwLock,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    async_trait,
    body::Body,
    extract::{ConnectInfo, DefaultBodyLimit, FromRequestParts, Multipart, Query, State},
    http::{
        header::{
            ACCEPT_RANGES, AUTHORIZATION, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH,
            CONTENT_RANGE, CONTENT_TYPE, COOKIE, RANGE, SET_COOKIE, USER_AGENT,
        },
        request::Parts,
        HeaderMap, HeaderValue, StatusCode,
    },
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use bytes::Bytes;
use futures_util::stream;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufWriter},
    sync::broadcast,
};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use tokio_util::io::ReaderStream;

use crate::{
    clipboard::{ClipboardEntry, SharedClipboard},
    discovery::{detect_local_ips, probe_ble_status, BleStatus, MdnsHandle, NetworkInterfaceInfo},
    error::KirimYakError,
    fs_ops::{
        compute_file_sha256, list_directory, stream_zip_archive, DirectoryListing,
        ZipCompressionMode,
    },
    path_guard::PathGuard,
    qr::generate_qr_svg,
    security::{EphemeralTls, RateLimiter, SessionAuth},
};

const SESSION_COOKIE_NAME: &str = "kirimyak_session";
const UPLOAD_PART_PREFIX: &str = ".kirimyak-part-";
const TRANSFER_BUFFER_SIZE: usize = 2 * 1024 * 1024;

#[derive(RustEmbed)]
#[folder = "../../src/web"]
struct WebAssets;

/// Configuration used to start a KirimYak sharing session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub shared_dir: PathBuf,
    pub port: u16,
    pub bind_ip: Option<IpAddr>,
    pub enable_tls: bool,
    pub enable_pin: bool,
    pub custom_pin: Option<String>,
    pub enable_mdns: bool,
    pub idle_timeout_secs: u64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            shared_dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            port: 8443,
            bind_ip: None,
            enable_tls: true,
            enable_pin: true,
            custom_pin: None,
            enable_mdns: true,
            idle_timeout_secs: 1800,
        }
    }
}

/// Public session details returned to the Host UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub device_name: String,
    pub url: String,
    pub mdns_url: Option<String>,
    pub qr_svg: String,
    pub ip: IpAddr,
    pub port: u16,
    pub tls_enabled: bool,
    pub tls_fingerprint_sha256: Option<String>,
    pub pin: Option<String>,
    pub token: String,
    pub shared_dir: String,
    pub idle_timeout_secs: u64,
    pub interfaces: Vec<NetworkInterfaceInfo>,
    pub ble: BleStatus,
}

/// Metadata for a Client device currently connected to this Host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectedClientInfo {
    pub id: String,
    pub ip: String,
    pub device_name: String,
    pub role: String,
    pub user_agent: String,
    pub connected_at_epoch: u64,
    pub last_seen_epoch: u64,
}

/// Real-time events emitted by the core server to the Host UI / logs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ServerEvent {
    Started {
        url: String,
        tls: bool,
    },
    AuthSucceeded {
        client_ip: String,
    },
    AuthFailed {
        client_ip: String,
    },
    ClientConnected {
        client: ConnectedClientInfo,
    },
    FileDownloaded {
        path: String,
        bytes: u64,
        client_ip: String,
    },
    ZipDownloaded {
        items: usize,
        client_ip: String,
    },
    FileUploaded {
        path: String,
        bytes: u64,
        sha256: String,
        client_ip: String,
    },
    ClipboardUpdated {
        entry: ClipboardEntry,
    },
    Stopped {
        reason: String,
    },
}

#[derive(Clone)]
pub(crate) struct AppState {
    pub device_name: String,
    pub guard: PathGuard,
    pub auth: SessionAuth,
    pub rate_limiter: Arc<RateLimiter>,
    pub clipboard: SharedClipboard,
    pub tls_enabled: bool,
    pub last_activity_epoch: Arc<AtomicU64>,
    pub connected_clients: Arc<RwLock<HashMap<String, ConnectedClientInfo>>>,
    pub events_tx: broadcast::Sender<ServerEvent>,
}

/// Returns a friendly local device hostname.
pub fn detect_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if cfg!(target_os = "android") {
                "Android KirimYak".to_string()
            } else {
                "KirimYak Host".to_string()
            }
        })
}

fn bind_tuned_listener(addr: SocketAddr) -> Result<std::net::TcpListener, KirimYakError> {
    let domain = if addr.is_ipv4() {
        socket2::Domain::IPV4
    } else {
        socket2::Domain::IPV6
    };
    let sock = socket2::Socket::new(domain, socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
    let _ = sock.set_reuse_address(true);
    let _ = sock.set_nodelay(true);
    let _ = sock.set_send_buffer_size(8 * 1024 * 1024);
    let _ = sock.set_recv_buffer_size(8 * 1024 * 1024);
    sock.bind(&addr.into())?;
    sock.listen(1024)?;
    let listener: std::net::TcpListener = sock.into();
    listener.set_nonblocking(true)?;
    Ok(listener)
}

fn infer_client_label(ua: &str, explicit_name: Option<&str>, ip: IpAddr) -> String {
    if let Some(name) = explicit_name.map(str::trim).filter(|s| !s.is_empty()) {
        return name.to_string();
    }
    let lower = ua.to_lowercase();
    if lower.contains("kirimyakapp") {
        return format!("KirimYak App ({ip})");
    }
    if lower.contains("iphone") || lower.contains("ipad") {
        return format!("iPhone / iPad ({ip})");
    }
    if lower.contains("android") {
        return format!("Browser Android ({ip})");
    }
    if lower.contains("windows") {
        return format!("Browser Windows ({ip})");
    }
    if lower.contains("macintosh") || lower.contains("mac os") {
        return format!("Browser macOS ({ip})");
    }
    if lower.contains("linux") {
        return format!("Browser Linux ({ip})");
    }
    format!("Browser Client ({ip})")
}

impl AppState {
    fn touch_activity(&self) {
        self.last_activity_epoch
            .store(now_epoch_secs(), Ordering::Relaxed);
    }

    fn record_client(
        &self,
        ip: IpAddr,
        headers: &HeaderMap,
        explicit_name: Option<&str>,
        explicit_role: Option<&str>,
    ) {
        let ua = headers
            .get(USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("Unknown")
            .to_string();
        let role = explicit_role
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                if ua.to_lowercase().contains("kirimyakapp") {
                    "app".to_string()
                } else {
                    "browser".to_string()
                }
            });
        let device_name = infer_client_label(&ua, explicit_name, ip);
        let key = format!("{ip}|{role}");
        let now = now_epoch_secs();

        if let Ok(mut guard) = self.connected_clients.write() {
            let is_new = !guard.contains_key(&key);
            let entry = guard.entry(key.clone()).or_insert_with(|| ConnectedClientInfo {
                id: key,
                ip: ip.to_string(),
                device_name: device_name.clone(),
                role: role.clone(),
                user_agent: ua.clone(),
                connected_at_epoch: now,
                last_seen_epoch: now,
            });
            entry.last_seen_epoch = now;
            if explicit_name.is_some() {
                entry.device_name = device_name;
            }
            if !ua.is_empty() && ua != "Unknown" {
                entry.user_agent = ua;
            }
            let snapshot = entry.clone();
            drop(guard);
            if is_new || explicit_name.is_some() {
                let _ = self
                    .events_tx
                    .send(ServerEvent::ClientConnected { client: snapshot });
            }
        }
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Extracts the client IP from `ConnectInfo<SocketAddr>`, falling back to localhost in unit tests.
struct ClientIp(IpAddr);

#[async_trait]
impl<S> FromRequestParts<S> for ClientIp
where
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ci| ci.0.ip())
            .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        Ok(ClientIp(ip))
    }
}

/// Handle to a running KirimYak server instance.
pub struct ServerHandle {
    pub info: SessionInfo,
    pub clipboard: SharedClipboard,
    connected_clients: Arc<RwLock<HashMap<String, ConnectedClientInfo>>>,
    events_tx: broadcast::Sender<ServerEvent>,
    shutdown_handle: axum_server::Handle,
    mdns_handle: Option<MdnsHandle>,
    idle_task: Option<tokio::task::JoinHandle<()>>,
    server_task: Option<tokio::task::JoinHandle<()>>,
}

impl ServerHandle {
    /// Subscribes to live server events (transfers, auth, clipboard, stop).
    pub fn subscribe_events(&self) -> broadcast::Receiver<ServerEvent> {
        self.events_tx.subscribe()
    }

    /// Returns the list of currently tracked client devices connected to this Host.
    pub fn connected_clients(&self) -> Vec<ConnectedClientInfo> {
        let mut list: Vec<ConnectedClientInfo> = self
            .connected_clients
            .read()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default();
        list.sort_by(|a, b| b.last_seen_epoch.cmp(&a.last_seen_epoch));
        list
    }

    /// Updates the shared clipboard from the Host side and notifies connected Web Clients.
    pub fn set_host_clipboard(&self, text: String) -> ClipboardEntry {
        let entry = self.clipboard.set(text, "host");
        let _ = self.events_tx.send(ServerEvent::ClipboardUpdated {
            entry: entry.clone(),
        });
        entry
    }

    /// Stops the server, closes ports, unregisters mDNS, and cleans up session state.
    pub async fn stop(mut self, reason: &str) {
        if let Some(task) = self.idle_task.take() {
            task.abort();
        }
        self.shutdown_handle.graceful_shutdown(Some(Duration::from_secs(2)));
        if let Some(task) = self.server_task.take() {
            let _ = task.await;
        }
        if let Some(mdns) = self.mdns_handle.take() {
            mdns.shutdown();
        }
        let _ = self.events_tx.send(ServerEvent::Stopped {
            reason: reason.to_string(),
        });
    }
}

/// Main KirimYak server launcher.
pub struct KirimYakServer;

impl KirimYakServer {
    /// Starts a new KirimYak HTTP/HTTPS file server session.
    pub async fn start(config: ServerConfig) -> Result<ServerHandle, KirimYakError> {
        let guard = PathGuard::new(&config.shared_dir)?;
        let interfaces = detect_local_ips();
        let primary_ip = config
            .bind_ip
            .unwrap_or_else(|| interfaces.first().map(|i| i.ip).unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST)));

        let auth = SessionAuth::generate(config.enable_pin, config.custom_pin.clone());
        let clipboard = SharedClipboard::new();
        let (events_tx, _) = broadcast::channel(128);
        let last_activity_epoch = Arc::new(AtomicU64::new(now_epoch_secs()));
        let connected_clients = Arc::new(RwLock::new(HashMap::new()));

        let device_name = detect_device_name();
        // Bind tuned high-throughput TCP socket on 0.0.0.0:<port>.
        let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), config.port);
        let std_listener = bind_tuned_listener(bind_addr)?;
        let actual_port = std_listener.local_addr()?.port();

        let scheme = if config.enable_tls { "https" } else { "http" };
        let url = format!("{scheme}://{primary_ip}:{actual_port}/?token={}", auth.token);
        let qr_svg = generate_qr_svg(&url)?;

        let mut san_ips: Vec<IpAddr> = interfaces.iter().map(|i| i.ip).collect();
        if !san_ips.contains(&primary_ip) {
            san_ips.push(primary_ip);
        }

        let (tls_config, tls_fingerprint) = if config.enable_tls {
            let ephemeral = EphemeralTls::generate(&san_ips)?;
            let fp = ephemeral.fingerprint_sha256.clone();
            let rustls_cfg = ephemeral.to_rustls_config().await?;
            (Some(rustls_cfg), Some(fp))
        } else {
            (None, None)
        };

        let mdns_handle = if config.enable_mdns {
            MdnsHandle::register(
                &format!("KirimYak-{actual_port}"),
                &device_name,
                primary_ip,
                actual_port,
                config.enable_tls,
                auth.pin.is_some(),
            )
            .ok()
        } else {
            None
        };

        let mdns_url = mdns_handle
            .as_ref()
            .map(|_| format!("{scheme}://kirimyak.local:{actual_port}/"));

        let ble = probe_ble_status(
            primary_ip,
            actual_port,
            config.enable_tls,
            auth.pin.is_some(),
            &auth.token,
        )
        .await;

        let state = AppState {
            device_name: device_name.clone(),
            guard,
            auth: auth.clone(),
            rate_limiter: Arc::new(RateLimiter::new()),
            clipboard: clipboard.clone(),
            tls_enabled: config.enable_tls,
            last_activity_epoch: last_activity_epoch.clone(),
            connected_clients: connected_clients.clone(),
            events_tx: events_tx.clone(),
        };

        let router = build_router(state);
        let shutdown_handle = axum_server::Handle::new();
        let server_handle_clone = shutdown_handle.clone();

        let server_task = tokio::spawn(async move {
            let make_svc = router.into_make_service_with_connect_info::<SocketAddr>();
            let res = match tls_config {
                Some(rustls_cfg) => {
                    axum_server::from_tcp_rustls(std_listener, rustls_cfg)
                        .handle(server_handle_clone)
                        .serve(make_svc)
                        .await
                }
                None => {
                    axum_server::from_tcp(std_listener)
                        .handle(server_handle_clone)
                        .serve(make_svc)
                        .await
                }
            };
            if let Err(err) = res {
                tracing::error!("KirimYak server stopped with error: {err}");
            }
        });

        let idle_task = if config.idle_timeout_secs > 0 {
            let timeout_secs = config.idle_timeout_secs;
            let handle_for_idle = shutdown_handle.clone();
            let tx_for_idle = events_tx.clone();
            Some(tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    let last = last_activity_epoch.load(Ordering::Relaxed);
                    if now_epoch_secs().saturating_sub(last) >= timeout_secs {
                        handle_for_idle.graceful_shutdown(Some(Duration::from_secs(2)));
                        let _ = tx_for_idle.send(ServerEvent::Stopped {
                            reason: "Idle timeout reached".to_string(),
                        });
                        break;
                    }
                }
            }))
        } else {
            None
        };

        let info = SessionInfo {
            device_name,
            url: url.clone(),
            mdns_url,
            qr_svg,
            ip: primary_ip,
            port: actual_port,
            tls_enabled: config.enable_tls,
            tls_fingerprint_sha256: tls_fingerprint,
            pin: auth.pin,
            token: auth.token,
            shared_dir: config.shared_dir.display().to_string(),
            idle_timeout_secs: config.idle_timeout_secs,
            interfaces,
            ble,
        };

        let _ = events_tx.send(ServerEvent::Started {
            url,
            tls: config.enable_tls,
        });

        Ok(ServerHandle {
            info,
            clipboard,
            connected_clients,
            events_tx,
            shutdown_handle,
            mdns_handle,
            idle_task,
            server_task: Some(server_task),
        })
    }
}

/// Builds the Axum router (also exposed for integration testing).
pub(crate) fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/styles.css", get(serve_styles))
        .route("/app.js", get(serve_js))
        .route("/api/health", get(api_health))
        .route("/api/auth", post(api_auth))
        .route("/api/auth/logout", post(api_logout))
        .route("/api/session", get(api_session))
        .route("/api/clients", get(api_clients))
        .route("/api/files", get(api_list_files))
        .route("/api/download", get(api_download))
        .route("/api/checksum", get(api_checksum))
        .route("/api/download-zip", post(api_download_zip))
        .route(
            "/api/upload",
            post(api_upload).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/mkdir", post(api_mkdir))
        .route("/api/speedtest/ping", get(api_speedtest_ping))
        .route("/api/speedtest/download", get(api_speedtest_download))
        .route(
            "/api/speedtest/upload",
            post(api_speedtest_upload).layer(DefaultBodyLimit::disable()),
        )
        .route(
            "/api/clipboard",
            get(api_get_clipboard).post(api_set_clipboard),
        )
        .route("/api/clipboard/events", get(api_clipboard_events))
        .with_state(state)
}

fn serve_embedded_file(path: &str) -> Response {
    match WebAssets::get(path) {
        Some(content) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            (
                [(CONTENT_TYPE, mime.as_ref())],
                content.data.into_owned(),
            )
                .into_response()
        }
        None => (StatusCode::NOT_FOUND, "Asset not found").into_response(),
    }
}

async fn serve_index() -> Response {
    serve_embedded_file("index.html")
}

async fn serve_styles() -> Response {
    serve_embedded_file("styles.css")
}

async fn serve_js() -> Response {
    serve_embedded_file("app.js")
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    app: &'static str,
    tls: bool,
    pin_required: bool,
}

async fn api_health(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        app: "KirimYak",
        tls: state.tls_enabled,
        pin_required: state.auth.pin.is_some(),
    })
}

#[derive(Deserialize)]
struct AuthRequest {
    token: Option<String>,
    pin: Option<String>,
    client_name: Option<String>,
    client_role: Option<String>,
}

#[derive(Serialize)]
struct AuthResponse {
    authenticated: bool,
    token: String,
    pin_required: bool,
}

async fn api_auth(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(payload): Json<AuthRequest>,
) -> Result<Response, KirimYakError> {
    state.touch_activity();
    state.rate_limiter.check(ip)?;

    if !state
        .auth
        .verify_login(payload.token.as_deref(), payload.pin.as_deref())
    {
        state.rate_limiter.record_failure(ip);
        let _ = state.events_tx.send(ServerEvent::AuthFailed {
            client_ip: ip.to_string(),
        });
        return Err(KirimYakError::Unauthorized);
    }

    state.rate_limiter.record_success(ip);
    state.record_client(
        ip,
        &headers,
        payload.client_name.as_deref(),
        payload.client_role.as_deref(),
    );
    let _ = state.events_tx.send(ServerEvent::AuthSucceeded {
        client_ip: ip.to_string(),
    });

    let cookie_val = if state.tls_enabled {
        format!(
            "{SESSION_COOKIE_NAME}={}; Path=/; HttpOnly; SameSite=Lax; Secure",
            state.auth.token
        )
    } else {
        format!(
            "{SESSION_COOKIE_NAME}={}; Path=/; HttpOnly; SameSite=Lax",
            state.auth.token
        )
    };

    let mut response = Json(AuthResponse {
        authenticated: true,
        token: state.auth.token.clone(),
        pin_required: state.auth.pin.is_some(),
    })
    .into_response();

    if let Ok(hv) = HeaderValue::from_str(&cookie_val) {
        response.headers_mut().insert(SET_COOKIE, hv);
    }
    Ok(response)
}

async fn api_logout(State(state): State<AppState>) -> Response {
    let cookie_val = format!("{SESSION_COOKIE_NAME}=; Path=/; HttpOnly; Max-Age=0");
    let mut response = Json(serde_json::json!({ "ok": true })).into_response();
    if let Ok(hv) = HeaderValue::from_str(&cookie_val) {
        response.headers_mut().insert(SET_COOKIE, hv);
    }
    state.touch_activity();
    response
}

fn extract_token(headers: &HeaderMap, query_token: Option<&str>) -> Option<String> {
    if let Some(auth) = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(bearer) = auth.strip_prefix("Bearer ") {
            return Some(bearer.trim().to_string());
        }
    }
    if let Some(cookie_hdr) = headers.get(COOKIE).and_then(|v| v.to_str().ok()) {
        for part in cookie_hdr.split(';') {
            let trimmed = part.trim();
            if let Some(val) = trimmed.strip_prefix(&format!("{SESSION_COOKIE_NAME}=")) {
                return Some(val.to_string());
            }
        }
    }
    query_token.map(|s| s.to_string())
}

fn require_auth(
    state: &AppState,
    headers: &HeaderMap,
    query_token: Option<&str>,
) -> Result<(), KirimYakError> {
    state.touch_activity();
    let Some(token) = extract_token(headers, query_token) else {
        return Err(KirimYakError::Unauthorized);
    };
    if !state.auth.verify_token(&token) {
        return Err(KirimYakError::Unauthorized);
    }
    Ok(())
}

#[derive(Deserialize)]
struct TokenQuery {
    token: Option<String>,
}

async fn api_session(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
) -> Result<Json<serde_json::Value>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    state.record_client(ip, &headers, None, None);
    let root_name = state
        .guard
        .root()
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Shared".to_string());
    Ok(Json(serde_json::json!({
        "app": "KirimYak",
        "device_name": state.device_name,
        "root_name": root_name,
        "tls": state.tls_enabled,
        "pin_required": state.auth.pin.is_some(),
    })))
}

async fn api_clients(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
) -> Result<Json<Vec<ConnectedClientInfo>>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    let mut list: Vec<ConnectedClientInfo> = state
        .connected_clients
        .read()
        .map(|g| g.values().cloned().collect())
        .unwrap_or_default();
    list.sort_by(|a, b| b.last_seen_epoch.cmp(&a.last_seen_epoch));
    Ok(Json(list))
}

#[derive(Deserialize)]
struct PathQuery {
    path: Option<String>,
    token: Option<String>,
}

async fn api_list_files(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PathQuery>,
) -> Result<Json<DirectoryListing>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    let listing = list_directory(&state.guard, q.path.as_deref().unwrap_or("")).await?;
    Ok(Json(listing))
}

async fn api_checksum(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PathQuery>,
) -> Result<Json<serde_json::Value>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    let rel = q.path.as_deref().unwrap_or("");
    let target = state.guard.resolve_existing(rel)?;
    if !target.is_file() {
        return Err(KirimYakError::BadRequest(
            "Checksum target must be a file".to_string(),
        ));
    }
    let sha256 = compute_file_sha256(&target).await?;
    let size = tokio::fs::metadata(&target).await?.len();
    Ok(Json(serde_json::json!({
        "path": state.guard.to_relative_string(&target)?,
        "size": size,
        "sha256": sha256,
    })))
}

fn parse_range_header(range_val: &str, total_len: u64) -> Option<(u64, u64)> {
    let spec = range_val.strip_prefix("bytes=")?;
    let (start_s, end_s) = spec.split_once('-')?;
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 || total_len == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_s.is_empty() {
        total_len - 1
    } else {
        end_s.parse::<u64>().ok()?.min(total_len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

async fn api_download(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Query(q): Query<PathQuery>,
) -> Result<Response, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    let rel = q.path.as_deref().unwrap_or("");
    let target = state.guard.resolve_existing(rel)?;
    if !target.is_file() {
        return Err(KirimYakError::BadRequest(
            "Download target must be a file".to_string(),
        ));
    }

    let meta = tokio::fs::metadata(&target).await?;
    let total_len = meta.len();
    let filename = target
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file.bin".to_string());
    let mime = mime_guess::from_path(&filename)
        .first_or_octet_stream()
        .essence_str()
        .to_string();
    let encoded_name = utf8_percent_encode(&filename, NON_ALPHANUMERIC).to_string();
    let disposition = format!("attachment; filename*=UTF-8''{encoded_name}");

    let mut file = File::open(&target).await?;
    let range_hdr = headers.get(RANGE).and_then(|v| v.to_str().ok());

    let (status, start, length, content_range) = match range_hdr.and_then(|r| parse_range_header(r, total_len)) {
        Some((s, e)) => {
            file.seek(std::io::SeekFrom::Start(s)).await?;
            let len = e - s + 1;
            (
                StatusCode::PARTIAL_CONTENT,
                s,
                len,
                Some(format!("bytes {s}-{e}/{total_len}")),
            )
        }
        None => {
            if range_hdr.is_some() && total_len > 0 {
                return Ok((
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(CONTENT_RANGE, format!("bytes */{total_len}"))],
                )
                    .into_response());
            }
            (StatusCode::OK, 0, total_len, None)
        }
    };

    let limited = file.take(length);
    let stream = ReaderStream::with_capacity(limited, TRANSFER_BUFFER_SIZE);
    let body = Body::from_stream(stream);

    if start == 0 {
        let _ = state.events_tx.send(ServerEvent::FileDownloaded {
            path: state.guard.to_relative_string(&target)?,
            bytes: total_len,
            client_ip: ip.to_string(),
        });
    }

    let mut builder = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime)
        .header(CONTENT_DISPOSITION, disposition)
        .header(CONTENT_LENGTH, length.to_string())
        .header(ACCEPT_RANGES, "bytes");

    if let Some(cr) = content_range {
        builder = builder.header(CONTENT_RANGE, cr);
    }

    builder
        .body(body)
        .map_err(|e| KirimYakError::Internal(e.to_string()))
}

#[derive(Deserialize)]
struct ZipRequest {
    paths: Vec<String>,
    compression: Option<String>,
}

async fn api_download_zip(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
    Json(payload): Json<ZipRequest>,
) -> Result<Response, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    let count = payload.paths.len();
    let mode = match payload.compression.as_deref() {
        Some("deflate") => ZipCompressionMode::CompactDeflate,
        _ => ZipCompressionMode::FastStore,
    };
    let stream = stream_zip_archive(state.guard.clone(), payload.paths, mode).await?;

    let _ = state.events_tx.send(ServerEvent::ZipDownloaded {
        items: count,
        client_ip: ip.to_string(),
    });

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/zip")
        .header(
            CONTENT_DISPOSITION,
            "attachment; filename=\"KirimYak-bundle.zip\"",
        )
        .body(Body::from_stream(stream))
        .map_err(|e| KirimYakError::Internal(e.to_string()))
}

#[derive(Deserialize)]
struct UploadQuery {
    path: Option<String>,
    token: Option<String>,
    overwrite: Option<bool>,
}

#[derive(Serialize)]
struct UploadedFileResult {
    name: String,
    path: String,
    size: u64,
    sha256: String,
}

fn next_available_path(target: &Path) -> PathBuf {
    if !target.exists() {
        return target.to_path_buf();
    }
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "upload".to_string());
    let ext = target
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();

    for idx in 1..10_000 {
        let candidate = parent.join(format!("{stem} ({idx}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}-{}{ext}", uuid::Uuid::new_v4()))
}

async fn api_upload(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Query(q): Query<UploadQuery>,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;

    let target_dir_rel = q.path.as_deref().unwrap_or("");
    let target_dir = if target_dir_rel.is_empty() {
        state.guard.root().to_path_buf()
    } else {
        state.guard.resolve_existing(target_dir_rel)?
    };
    if !target_dir.is_dir() {
        return Err(KirimYakError::BadRequest(
            "Upload destination must be a directory".to_string(),
        ));
    }

    let overwrite = q.overwrite.unwrap_or(false);
    let mut uploaded = Vec::new();
    let mut pending_relpath: Option<String> = None;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| KirimYakError::BadRequest(format!("Multipart error: {e}")))?
    {
        if field.name() == Some("relpath") {
            let text = field
                .text()
                .await
                .map_err(|e| KirimYakError::BadRequest(format!("Invalid relpath field: {e}")))?;
            let trimmed = text.trim().trim_start_matches('/').trim_start_matches('\\');
            if !trimmed.is_empty() {
                pending_relpath = Some(trimmed.to_string());
            }
            continue;
        }

        let Some(raw_name) = field.file_name().map(|s| s.to_string()) else {
            continue;
        };
        let requested_rel = pending_relpath.take().unwrap_or_else(|| {
            Path::new(&raw_name)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        if requested_rel.is_empty() {
            return Err(KirimYakError::BadRequest("Invalid uploaded filename".to_string()));
        }

        let rel_dest = if target_dir_rel.is_empty() {
            requested_rel.clone()
        } else {
            format!("{}/{}", target_dir_rel.trim_end_matches('/'), requested_rel)
        };

        let validated_dest = state.guard.resolve_destination(&rel_dest)?;
        let final_dest = if overwrite {
            validated_dest
        } else {
            next_available_path(&validated_dest)
        };

        if let Some(parent) = final_dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        let temp_name = format!("{UPLOAD_PART_PREFIX}{}", uuid::Uuid::new_v4());
        let temp_path = final_dest
            .parent()
            .unwrap_or(state.guard.root())
            .join(temp_name);

        let file = File::create(&temp_path).await?;
        let mut writer = BufWriter::with_capacity(TRANSFER_BUFFER_SIZE, file);
        let mut hasher = Sha256::new();
        let mut total_bytes: u64 = 0;

        let write_result: Result<(), KirimYakError> = async {
            while let Some(chunk) = field
                .chunk()
                .await
                .map_err(|e| KirimYakError::BadRequest(format!("Upload chunk error: {e}")))?
            {
                state.touch_activity();
                hasher.update(&chunk);
                total_bytes += chunk.len() as u64;
                writer.write_all(&chunk).await?;
            }
            writer.flush().await?;
            drop(writer);
            Ok(())
        }
        .await;

        if let Err(err) = write_result {
            let _ = tokio::fs::remove_file(&temp_path).await;
            return Err(err);
        }

        tokio::fs::rename(&temp_path, &final_dest).await?;
        let sha256 = hex::encode(hasher.finalize());
        let rel_saved = state.guard.to_relative_string(&final_dest)?;
        let saved_name = final_dest
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or(requested_rel);

        let _ = state.events_tx.send(ServerEvent::FileUploaded {
            path: rel_saved.clone(),
            bytes: total_bytes,
            sha256: sha256.clone(),
            client_ip: ip.to_string(),
        });

        uploaded.push(UploadedFileResult {
            name: saved_name,
            path: rel_saved,
            size: total_bytes,
            sha256,
        });
    }

    Ok(Json(serde_json::json!({
        "uploaded": uploaded,
    })))
}

#[derive(Deserialize)]
struct MkdirRequest {
    path: String,
}

async fn api_mkdir(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
    Json(payload): Json<MkdirRequest>,
) -> Result<Json<serde_json::Value>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    let dest = state.guard.resolve_destination(&payload.path)?;
    tokio::fs::create_dir_all(&dest).await?;
    let rel = state.guard.to_relative_string(&dest)?;
    Ok(Json(serde_json::json!({ "created": rel })))
}

#[derive(Deserialize)]
struct SpeedTestQuery {
    mb: Option<u64>,
    token: Option<String>,
}

async fn api_speedtest_ping(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
) -> Result<Json<serde_json::Value>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    Ok(Json(serde_json::json!({ "ok": true, "server_ts_ms": ts_ms })))
}

async fn api_speedtest_download(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SpeedTestQuery>,
) -> Result<Response, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    let mb = q.mb.unwrap_or(32).clamp(1, 512);
    let total_bytes = mb * 1024 * 1024;
    let chunk = Bytes::from(vec![0xA5u8; TRANSFER_BUFFER_SIZE]);
    let body_stream = stream::iter((0..mb as usize).map(move |_| {
        Ok::<Bytes, std::io::Error>(chunk.clone())
    }));

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/octet-stream")
        .header(CONTENT_LENGTH, total_bytes.to_string())
        .header(CACHE_CONTROL, "no-store")
        .body(Body::from_stream(body_stream))
        .map_err(|e| KirimYakError::Internal(e.to_string()))
}

async fn api_speedtest_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
    body: Body,
) -> Result<Json<serde_json::Value>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    let started = std::time::Instant::now();
    let mut data_stream = body.into_data_stream();
    let mut total_bytes: u64 = 0;

    while let Some(chunk_res) = data_stream.next().await {
        let chunk = chunk_res
            .map_err(|e| KirimYakError::BadRequest(format!("Speedtest stream error: {e}")))?;
        state.touch_activity();
        total_bytes += chunk.len() as u64;
    }

    let elapsed = started.elapsed();
    let secs = elapsed.as_secs_f64().max(0.001);
    let mbps = (total_bytes as f64 * 8.0) / (secs * 1_000_000.0);
    let mib_per_sec = (total_bytes as f64) / (secs * 1024.0 * 1024.0);

    Ok(Json(serde_json::json!({
        "bytes": total_bytes,
        "duration_ms": elapsed.as_millis() as u64,
        "mbps": mbps,
        "mib_per_sec": mib_per_sec,
    })))
}

async fn api_get_clipboard(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
) -> Result<Json<ClipboardEntry>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    Ok(Json(state.clipboard.get()))
}

#[derive(Deserialize)]
struct ClipboardRequest {
    text: String,
}

async fn api_set_clipboard(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
    Json(payload): Json<ClipboardRequest>,
) -> Result<Json<ClipboardEntry>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;
    let entry = state.clipboard.set(payload.text, "client");
    let _ = state.events_tx.send(ServerEvent::ClipboardUpdated {
        entry: entry.clone(),
    });
    Ok(Json(entry))
}

async fn api_clipboard_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
) -> Result<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>, KirimYakError> {
    require_auth(&state, &headers, q.token.as_deref())?;

    let initial = state.clipboard.get();
    let initial_stream = stream::once(async move {
        let data = serde_json::to_string(&initial).unwrap_or_default();
        Ok::<Event, Infallible>(Event::default().event("clipboard").data(data))
    });

    let rx = state.clipboard.subscribe();
    let live_stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(entry) => {
            let data = serde_json::to_string(&entry).unwrap_or_default();
            Some(Ok::<Event, Infallible>(
                Event::default().event("clipboard").data(data),
            ))
        }
        Err(_) => None,
    });

    Ok(Sse::new(initial_stream.chain(live_stream)).keep_alive(KeepAlive::default()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[tokio::test]
    async fn end_to_end_http_auth_upload_download_zip_and_clipboard() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sample.txt"), b"Hello KirimYak World!").unwrap();

        let cfg = ServerConfig {
            shared_dir: dir.path().to_path_buf(),
            port: 0,
            bind_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            enable_tls: false,
            enable_pin: true,
            custom_pin: Some("1234".into()),
            enable_mdns: false,
            idle_timeout_secs: 60,
        };

        let handle = KirimYakServer::start(cfg).await.unwrap();
        let base = format!("http://127.0.0.1:{}", handle.info.port);
        let client = reqwest::Client::new();

        // 1. Health check works without auth
        let health: serde_json::Value = client
            .get(format!("{base}/api/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(health["status"], "ok");
        assert_eq!(health["pin_required"], true);

        // 2. Unauthenticated list returns 401
        let unauth = client
            .get(format!("{base}/api/files"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // 3. Login with valid PIN + token succeeds
        let auth_res = client
            .post(format!("{base}/api/auth"))
            .json(&serde_json::json!({
                "token": handle.info.token,
                "pin": "1234"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(auth_res.status(), StatusCode::OK);

        // 4. List files & download with Range + SHA-256 verification
        let list: serde_json::Value = client
            .get(format!("{base}/api/files"))
            .bearer_auth(&handle.info.token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(list["entries"][0]["name"], "sample.txt");

        let dl = client
            .get(format!("{base}/api/download?path=sample.txt"))
            .bearer_auth(&handle.info.token)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(&dl[..], b"Hello KirimYak World!");

        let checksum: serde_json::Value = client
            .get(format!("{base}/api/checksum?path=sample.txt"))
            .bearer_auth(&handle.info.token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            checksum["sha256"],
            hex::encode(Sha256::digest(b"Hello KirimYak World!"))
        );

        // 5. Path traversal attempt is blocked with 403
        let traversal = client
            .get(format!("{base}/api/download?path=../etc/passwd"))
            .bearer_auth(&handle.info.token)
            .send()
            .await
            .unwrap();
        assert_eq!(traversal.status(), StatusCode::FORBIDDEN);

        // 6. Multipart upload + SHA-256 verification
        let form = reqwest::multipart::Form::new().part(
            "file",
            reqwest::multipart::Part::bytes(b"uploaded-bytes".to_vec()).file_name("up.bin"),
        );
        let up_res: serde_json::Value = client
            .post(format!("{base}/api/upload"))
            .bearer_auth(&handle.info.token)
            .multipart(form)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            up_res["uploaded"][0]["sha256"],
            hex::encode(Sha256::digest(b"uploaded-bytes"))
        );
        assert_eq!(std::fs::read(dir.path().join("up.bin")).unwrap(), b"uploaded-bytes");

        // 7. Auto-ZIP download
        let zip_res = client
            .post(format!("{base}/api/download-zip"))
            .bearer_auth(&handle.info.token)
            .json(&serde_json::json!({ "paths": ["sample.txt", "up.bin"] }))
            .send()
            .await
            .unwrap();
        assert_eq!(zip_res.status(), StatusCode::OK);
        assert!(!zip_res.bytes().await.unwrap().is_empty());

        // 8. Shared clipboard two-way sync
        let cb_res: serde_json::Value = client
            .post(format!("{base}/api/clipboard"))
            .bearer_auth(&handle.info.token)
            .json(&serde_json::json!({ "text": "https://kirimyak.local" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(cb_res["text"], "https://kirimyak.local");
        assert_eq!(handle.clipboard.get().text, "https://kirimyak.local");

        handle.stop("test complete").await;
    }

    #[tokio::test]
    async fn end_to_end_ephemeral_https_tls_session() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tls.txt"), b"encrypted").unwrap();

        let cfg = ServerConfig {
            shared_dir: dir.path().to_path_buf(),
            port: 0,
            bind_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            enable_tls: true,
            enable_pin: false,
            custom_pin: None,
            enable_mdns: false,
            idle_timeout_secs: 60,
        };

        let handle = KirimYakServer::start(cfg).await.unwrap();
        assert!(handle.info.tls_enabled);
        assert!(handle.info.tls_fingerprint_sha256.is_some());

        let base = format!("https://127.0.0.1:{}", handle.info.port);
        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap();

        let health: serde_json::Value = client
            .get(format!("{base}/api/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(health["tls"], true);

        let dl = client
            .get(format!("{base}/api/download?path=tls.txt"))
            .bearer_auth(&handle.info.token)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(&dl[..], b"encrypted");

        handle.stop("tls test complete").await;
    }

    #[tokio::test]
    async fn p2p_client_storage_access_and_speedtest() {
        let host_dir = tempfile::tempdir().unwrap();
        let peer_dir = tempfile::tempdir().unwrap();
        // 9 MiB file exercises the 4-stream parallel HTTP Range download path (>= 8 MiB).
        let big_payload = vec![7u8; 9 * 1024 * 1024 + 123];
        std::fs::write(host_dir.path().join("movie.bin"), &big_payload).unwrap();
        std::fs::write(peer_dir.path().join("send_me.txt"), b"p2p upload payload").unwrap();

        let cfg = ServerConfig {
            shared_dir: host_dir.path().to_path_buf(),
            port: 0,
            bind_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            enable_tls: false,
            enable_pin: true,
            custom_pin: Some("5678".into()),
            enable_mdns: false,
            idle_timeout_secs: 60,
        };

        let handle = KirimYakServer::start(cfg).await.unwrap();
        let conn = crate::peer::PeerConnection::connect(&handle.info.url, Some("5678"))
            .await
            .unwrap();

        // Host must detect the connected client device.
        let clients = handle.connected_clients();
        assert!(!clients.is_empty());
        assert_eq!(clients[0].role, "app");

        let listing = conn.list_files("").await.unwrap();
        assert!(listing.entries.iter().any(|e| e.name == "movie.bin"));

        let dl_res = conn
            .download_file("movie.bin", peer_dir.path(), false)
            .await
            .unwrap();
        assert_eq!(dl_res.bytes, big_payload.len() as u64);
        assert_eq!(
            std::fs::read(peer_dir.path().join("movie.bin")).unwrap(),
            big_payload
        );

        let ul_res = conn
            .upload_file(&peer_dir.path().join("send_me.txt"), "")
            .await
            .unwrap();
        assert_eq!(ul_res.bytes, b"p2p upload payload".len() as u64);
        assert_eq!(
            std::fs::read(host_dir.path().join("send_me.txt")).unwrap(),
            b"p2p upload payload"
        );

        let bench = conn.run_speedtest(8).await.unwrap();
        assert_eq!(bench.download_bytes, 8 * 1024 * 1024);
        assert_eq!(bench.upload_bytes, 8 * 1024 * 1024);
        assert!(bench.download_mbps > 0.0);
        assert!(bench.upload_mbps > 0.0);

        handle.stop("p2p test complete").await;
    }
}
