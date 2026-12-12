use std::{
    path::Path,
    time::Instant,
};

use bytes::Bytes;
use futures_util::{stream, StreamExt};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use reqwest::{multipart, Body, Client};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{
    fs::File,
    io::{AsyncWriteExt, BufWriter},
};
use tokio_util::io::ReaderStream;

use crate::{error::KirimYakError, fs_ops::DirectoryListing};

const PEER_BUFFER_SIZE: usize = 1024 * 1024;

/// Remote peer session metadata returned after connecting.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerSessionInfo {
    pub base_url: String,
    pub device_name: String,
    pub root_name: String,
    pub tls: bool,
    pub token: String,
}

/// Result of a peer-to-peer file download or upload with speed metrics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerTransferResult {
    pub file_name: String,
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub duration_ms: u64,
    pub mbps: f64,
    pub mib_per_sec: f64,
}

/// Comprehensive transfer benchmark metrics against a connected peer or host server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeedTestResult {
    pub target_url: String,
    pub payload_mb: u64,
    pub ping_ms: f64,
    pub jitter_ms: f64,
    pub download_bytes: u64,
    pub download_ms: u64,
    pub download_mbps: f64,
    pub download_mib_s: f64,
    pub upload_bytes: u64,
    pub upload_ms: u64,
    pub upload_mbps: f64,
    pub upload_mib_s: f64,
}

/// Active Peer-to-Peer client session connected to another KirimYak device.
#[derive(Clone)]
pub struct PeerConnection {
    pub info: PeerSessionInfo,
    client: Client,
}

fn build_high_speed_client() -> Result<Client, KirimYakError> {
    Client::builder()
        .danger_accept_invalid_certs(true)
        .tcp_nodelay(true)
        .pool_max_idle_per_host(8)
        .build()
        .map_err(|e| KirimYakError::Internal(format!("Failed to build HTTP client: {e}")))
}

fn parse_peer_input(raw_url: &str) -> Result<(String, Option<String>), KirimYakError> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(KirimYakError::BadRequest("URL peer tidak boleh kosong".into()));
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };

    let parsed = reqwest::Url::parse(&with_scheme)
        .map_err(|e| KirimYakError::BadRequest(format!("Format URL peer tidak valid: {e}")))?;

    let token = parsed
        .query_pairs()
        .find(|(k, _)| k == "token")
        .map(|(_, v)| v.into_owned())
        .filter(|s| !s.is_empty());

    let host = parsed
        .host_str()
        .ok_or_else(|| KirimYakError::BadRequest("Host URL tidak ditemukan".into()))?;
    let port_part = parsed
        .port()
        .map(|p| format!(":{p}"))
        .unwrap_or_default();
    let base_url = format!("{}://{}{}", parsed.scheme(), host, port_part);

    Ok((base_url, token))
}

fn compute_speed(bytes: u64, elapsed_secs: f64) -> (f64, f64) {
    let secs = elapsed_secs.max(0.001);
    let mbps = (bytes as f64 * 8.0) / (secs * 1_000_000.0);
    let mib_s = (bytes as f64) / (secs * 1024.0 * 1024.0);
    (mbps, mib_s)
}

#[derive(Deserialize)]
struct AuthResponseBody {
    token: String,
}

#[derive(Deserialize)]
struct SessionResponseBody {
    root_name: Option<String>,
    device_name: Option<String>,
    tls: Option<bool>,
}

#[derive(Deserialize)]
struct UploadResponseBody {
    uploaded: Vec<UploadedItem>,
}

#[derive(Deserialize)]
struct UploadedItem {
    name: String,
    path: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct SpeedUploadBody {
    bytes: u64,
    duration_ms: u64,
    mbps: f64,
    mib_per_sec: f64,
}

#[derive(Deserialize)]
struct DirectoryListingWire {
    current_path: String,
    root_name: String,
    entries: Vec<FileEntryWire>,
}

#[derive(Deserialize)]
struct FileEntryWire {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
    modified: Option<chrono::DateTime<chrono::Utc>>,
    mime_type: String,
}

impl From<DirectoryListingWire> for DirectoryListing {
    fn from(w: DirectoryListingWire) -> Self {
        Self {
            current_path: w.current_path,
            root_name: w.root_name,
            entries: w
                .entries
                .into_iter()
                .map(|e| crate::fs_ops::FileEntry {
                    name: e.name,
                    path: e.path,
                    is_dir: e.is_dir,
                    size: e.size,
                    modified: e.modified,
                    mime_type: e.mime_type,
                })
                .collect(),
        }
    }
}

impl PeerConnection {
    /// Connects and authenticates to a remote KirimYak Host using either a full QR URL or `base_url` + PIN.
    pub async fn connect(raw_url: &str, pin: Option<&str>) -> Result<Self, KirimYakError> {
        let (base_url, url_token) = parse_peer_input(raw_url)?;
        let client = build_high_speed_client()?;

        let pin_clean = pin.map(str::trim).filter(|s| !s.is_empty());
        let auth_res = client
            .post(format!("{base_url}/api/auth"))
            .json(&serde_json::json!({
                "token": url_token,
                "pin": pin_clean,
            }))
            .send()
            .await
            .map_err(|e| KirimYakError::Discovery(format!("Gagal terhubung ke peer: {e}")))?;

        if !auth_res.status().is_success() {
            return Err(if auth_res.status().as_u16() == 401 {
                KirimYakError::Unauthorized
            } else {
                KirimYakError::Discovery(format!(
                    "Autentikasi peer gagal (HTTP {})",
                    auth_res.status()
                ))
            });
        }

        let auth_body: AuthResponseBody = auth_res
            .json()
            .await
            .map_err(|e| KirimYakError::Internal(format!("Invalid auth response: {e}")))?;

        let session_res = client
            .get(format!("{base_url}/api/session"))
            .bearer_auth(&auth_body.token)
            .send()
            .await
            .map_err(|e| KirimYakError::Discovery(format!("Gagal mengambil sesi peer: {e}")))?;

        let sess: SessionResponseBody = session_res
            .json()
            .await
            .map_err(|e| KirimYakError::Internal(format!("Invalid session response: {e}")))?;

        Ok(Self {
            info: PeerSessionInfo {
                base_url,
                device_name: sess.device_name.unwrap_or_else(|| "KirimYak Peer".into()),
                root_name: sess.root_name.unwrap_or_else(|| "Shared".into()),
                tls: sess.tls.unwrap_or(false),
                token: auth_body.token,
            },
            client,
        })
    }

    /// Lists files and directories on the connected remote peer's storage.
    pub async fn list_files(&self, rel_path: &str) -> Result<DirectoryListing, KirimYakError> {
        let encoded = utf8_percent_encode(rel_path, NON_ALPHANUMERIC).to_string();
        let res = self
            .client
            .get(format!("{}/api/files?path={encoded}", self.info.base_url))
            .bearer_auth(&self.info.token)
            .send()
            .await
            .map_err(|e| KirimYakError::Discovery(format!("Peer request error: {e}")))?;

        if !res.status().is_success() {
            return Err(KirimYakError::Discovery(format!(
                "Gagal membaca folder peer (HTTP {})",
                res.status()
            )));
        }

        let wire: DirectoryListingWire = res
            .json()
            .await
            .map_err(|e| KirimYakError::Internal(format!("Invalid peer listing: {e}")))?;
        Ok(wire.into())
    }

    /// Streams a file from the remote peer directly into `local_dest_dir` with 1 MiB buffered I/O.
    pub async fn download_file(
        &self,
        remote_path: &str,
        local_dest_dir: &Path,
        overwrite: bool,
    ) -> Result<PeerTransferResult, KirimYakError> {
        if !local_dest_dir.is_dir() {
            tokio::fs::create_dir_all(local_dest_dir).await?;
        }

        let file_name = Path::new(remote_path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| KirimYakError::BadRequest("Nama file tidak valid".into()))?;

        let mut target_path = local_dest_dir.join(&file_name);
        if !overwrite && target_path.exists() {
            let stem = target_path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".into());
            let ext = target_path
                .extension()
                .map(|s| format!(".{}", s.to_string_lossy()))
                .unwrap_or_default();
            for i in 1..10_000 {
                let cand = local_dest_dir.join(format!("{stem} ({i}){ext}"));
                if !cand.exists() {
                    target_path = cand;
                    break;
                }
            }
        }

        let temp_path = local_dest_dir.join(format!(".kirimyak-dl-{}", uuid::Uuid::new_v4()));
        let encoded = utf8_percent_encode(remote_path, NON_ALPHANUMERIC).to_string();

        let started = Instant::now();
        let res = self
            .client
            .get(format!(
                "{}/api/download?path={encoded}",
                self.info.base_url
            ))
            .bearer_auth(&self.info.token)
            .send()
            .await
            .map_err(|e| KirimYakError::Discovery(format!("Download peer gagal: {e}")))?;

        if !res.status().is_success() {
            return Err(KirimYakError::Discovery(format!(
                "Download peer gagal (HTTP {})",
                res.status()
            )));
        }

        let file = File::create(&temp_path).await?;
        let mut writer = BufWriter::with_capacity(PEER_BUFFER_SIZE, file);
        let mut hasher = Sha256::new();
        let mut total_bytes: u64 = 0;
        let mut stream = res.bytes_stream();

        let copy_res: Result<(), KirimYakError> = async {
            while let Some(chunk_res) = stream.next().await {
                let chunk = chunk_res.map_err(|e| {
                    KirimYakError::Discovery(format!("Koneksi terputus saat mengunduh: {e}"))
                })?;
                hasher.update(&chunk);
                total_bytes += chunk.len() as u64;
                writer.write_all(&chunk).await?;
            }
            writer.flush().await?;
            drop(writer);
            Ok(())
        }
        .await;

        if let Err(err) = copy_res {
            let _ = tokio::fs::remove_file(&temp_path).await;
            return Err(err);
        }

        tokio::fs::rename(&temp_path, &target_path).await?;
        let elapsed = started.elapsed();
        let (mbps, mib_per_sec) = compute_speed(total_bytes, elapsed.as_secs_f64());
        let sha256 = hex::encode(hasher.finalize());

        Ok(PeerTransferResult {
            file_name: target_path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or(file_name),
            path: target_path.display().to_string(),
            bytes: total_bytes,
            sha256,
            duration_ms: elapsed.as_millis() as u64,
            mbps,
            mib_per_sec,
        })
    }

    /// Streams a local file directly into the remote peer's shared folder at high speed.
    pub async fn upload_file(
        &self,
        local_file: &Path,
        remote_dir: &str,
    ) -> Result<PeerTransferResult, KirimYakError> {
        if !local_file.is_file() {
            return Err(KirimYakError::NotFound(local_file.display().to_string()));
        }

        let file_name = local_file
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "upload.bin".into());
        let file_len = tokio::fs::metadata(local_file).await?.len();
        let file = File::open(local_file).await?;
        let stream = ReaderStream::with_capacity(file, PEER_BUFFER_SIZE);
        let body = Body::wrap_stream(stream);

        let part = multipart::Part::stream_with_length(body, file_len).file_name(file_name.clone());
        let form = multipart::Form::new().part("file", part);
        let encoded_dir = utf8_percent_encode(remote_dir, NON_ALPHANUMERIC).to_string();

        let started = Instant::now();
        let res = self
            .client
            .post(format!(
                "{}/api/upload?path={encoded_dir}",
                self.info.base_url
            ))
            .bearer_auth(&self.info.token)
            .multipart(form)
            .send()
            .await
            .map_err(|e| KirimYakError::Discovery(format!("Upload ke peer gagal: {e}")))?;

        if !res.status().is_success() {
            return Err(KirimYakError::Discovery(format!(
                "Upload ke peer gagal (HTTP {})",
                res.status()
            )));
        }

        let elapsed = started.elapsed();
        let body: UploadResponseBody = res
            .json()
            .await
            .map_err(|e| KirimYakError::Internal(format!("Invalid upload response: {e}")))?;

        let first = body.uploaded.into_iter().next().ok_or_else(|| {
            KirimYakError::Internal("Peer tidak mengembalikan metadata file upload".into())
        })?;

        let (mbps, mib_per_sec) = compute_speed(first.size, elapsed.as_secs_f64());
        Ok(PeerTransferResult {
            file_name: first.name,
            path: first.path,
            bytes: first.size,
            sha256: first.sha256,
            duration_ms: elapsed.as_millis() as u64,
            mbps,
            mib_per_sec,
        })
    }

    /// Runs a live network throughput & latency benchmark (Ping, Download, Upload) against the peer.
    pub async fn run_speedtest(&self, payload_mb: u64) -> Result<SpeedTestResult, KirimYakError> {
        let mb = payload_mb.clamp(4, 256);

        // 1. Ping & Jitter (5 samples)
        let mut rtts = Vec::with_capacity(5);
        for _ in 0..5 {
            let t0 = Instant::now();
            let res = self
                .client
                .get(format!("{}/api/speedtest/ping", self.info.base_url))
                .bearer_auth(&self.info.token)
                .send()
                .await
                .map_err(|e| KirimYakError::Discovery(format!("Speedtest ping failed: {e}")))?;
            if !res.status().is_success() {
                return Err(KirimYakError::Discovery(format!(
                    "Speedtest ping failed (HTTP {})",
                    res.status()
                )));
            }
            let _ = res.bytes().await;
            rtts.push(t0.elapsed().as_secs_f64() * 1000.0);
        }

        let ping_ms = rtts.iter().sum::<f64>() / rtts.len() as f64;
        let jitter_ms = if rtts.len() > 1 {
            rtts.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .sum::<f64>()
                / (rtts.len() - 1) as f64
        } else {
            0.0
        };

        // 2. Download Throughput
        let dl_t0 = Instant::now();
        let dl_res = self
            .client
            .get(format!(
                "{}/api/speedtest/download?mb={mb}",
                self.info.base_url
            ))
            .bearer_auth(&self.info.token)
            .send()
            .await
            .map_err(|e| KirimYakError::Discovery(format!("Speedtest download failed: {e}")))?;
        let mut dl_bytes: u64 = 0;
        let mut dl_stream = dl_res.bytes_stream();
        while let Some(chunk) = dl_stream.next().await {
            let b = chunk
                .map_err(|e| KirimYakError::Discovery(format!("Speedtest download stream error: {e}")))?;
            dl_bytes += b.len() as u64;
        }
        let dl_elapsed = dl_t0.elapsed();
        let (download_mbps, download_mib_s) = compute_speed(dl_bytes, dl_elapsed.as_secs_f64());

        // 3. Upload Throughput (streaming pre-allocated 1 MiB zero-copy chunks)
        let chunk_block = Bytes::from(vec![0x5Au8; PEER_BUFFER_SIZE]);
        let chunks_remaining = mb as usize;
        let upload_stream = stream::iter((0..chunks_remaining).map(move |_| {
            Ok::<Bytes, std::io::Error>(chunk_block.clone())
        }));
        let ul_t0 = Instant::now();
        let ul_res = self
            .client
            .post(format!("{}/api/speedtest/upload", self.info.base_url))
            .bearer_auth(&self.info.token)
            .body(Body::wrap_stream(upload_stream))
            .send()
            .await
            .map_err(|e| KirimYakError::Discovery(format!("Speedtest upload failed: {e}")))?;
        let ul_elapsed = ul_t0.elapsed();

        let ul_body: SpeedUploadBody = ul_res
            .json()
            .await
            .map_err(|e| KirimYakError::Internal(format!("Invalid speedtest upload response: {e}")))?;

        let (upload_mbps, upload_mib_s) = if ul_elapsed.as_secs_f64() > 0.001 {
            compute_speed(ul_body.bytes, ul_elapsed.as_secs_f64())
        } else {
            (ul_body.mbps, ul_body.mib_per_sec)
        };
        let _ = ul_body.duration_ms;

        Ok(SpeedTestResult {
            target_url: self.info.base_url.clone(),
            payload_mb: mb,
            ping_ms,
            jitter_ms,
            download_bytes: dl_bytes,
            download_ms: dl_elapsed.as_millis() as u64,
            download_mbps,
            download_mib_s,
            upload_bytes: ul_body.bytes,
            upload_ms: ul_elapsed.as_millis() as u64,
            upload_mbps,
            upload_mib_s,
        })
    }
}
