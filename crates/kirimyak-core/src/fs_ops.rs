use std::{
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::{
    fs::File,
    io::AsyncReadExt,
};
use tokio_util::io::ReaderStream;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

use crate::{error::KirimYakError, path_guard::PathGuard};

const STREAM_CHUNK_SIZE: usize = 2 * 1024 * 1024;

/// Compression strategy for Auto-ZIP bundles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZipCompressionMode {
    /// Zero-CPU wire-speed ZIP packaging (`CompressionMethod::Stored`).
    FastStore,
    /// Smaller archive size using Deflate compression.
    CompactDeflate,
}

/// Metadata for a file or directory entry returned to the Web Client.
#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
    pub mime_type: String,
}

/// Directory listing payload.
#[derive(Debug, Clone, Serialize)]
pub struct DirectoryListing {
    pub current_path: String,
    pub root_name: String,
    pub entries: Vec<FileEntry>,
}

/// Lists entries inside a validated directory within `PathGuard`.
pub async fn list_directory(
    guard: &PathGuard,
    rel_path: &str,
) -> Result<DirectoryListing, KirimYakError> {
    let target = guard.resolve_existing(rel_path)?;
    if !target.is_dir() {
        return Err(KirimYakError::BadRequest(format!(
            "Target is not a directory: {rel_path}"
        )));
    }

    let current_path = guard.to_relative_string(&target)?;
    let root_name = guard
        .root()
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Shared".to_string());

    let mut read_dir = tokio::fs::read_dir(&target).await?;
    let mut entries = Vec::new();

    while let Some(entry) = read_dir.next_entry().await? {
        let entry_path = entry.path();
        let file_type = match entry.file_type().await {
            Ok(ft) => ft,
            Err(_) => continue,
        };

        // Only canonicalize symlinks to verify they don't escape shared root;
        // `target` is already canonicalized inside `guard.root()`.
        let resolved_path = if file_type.is_symlink() {
            let Ok(canonical) = std::fs::canonicalize(&entry_path) else {
                continue;
            };
            if !canonical.starts_with(guard.root()) {
                continue;
            }
            canonical
        } else {
            target.join(entry.file_name())
        };

        let meta = tokio::fs::metadata(&resolved_path).await.ok();
        let is_dir = meta
            .as_ref()
            .map(|m| m.is_dir())
            .unwrap_or_else(|| file_type.is_dir());
        let name = entry.file_name().to_string_lossy().into_owned();
        let entry_rel = guard.to_relative_string(&resolved_path)?;
        let modified = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(DateTime::<Utc>::from);
        let size = if is_dir {
            0
        } else {
            meta.as_ref().map(|m| m.len()).unwrap_or(0)
        };
        let mime_type = if is_dir {
            "inode/directory".to_string()
        } else {
            mime_guess::from_path(&name)
                .first_or_octet_stream()
                .essence_str()
                .to_string()
        };

        entries.push(FileEntry {
            name,
            path: entry_rel,
            is_dir,
            size,
            modified,
            mime_type,
        });
    }

    // Directories first, then case-insensitive alphabetical sort.
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok(DirectoryListing {
        current_path,
        root_name,
        entries,
    })
}

/// Computes SHA-256 checksum for a file using chunked async streaming (constant RAM).
pub async fn compute_file_sha256(path: &Path) -> Result<String, KirimYakError> {
    let mut file = File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_CHUNK_SIZE];

    loop {
        let read = file.read(&mut buf).await?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }

    Ok(hex::encode(hasher.finalize()))
}

/// Builds a ZIP archive in an unlinked delete-on-close temporary file and streams it in 1 MiB chunks
/// so memory usage remains constant regardless of total archive size.
pub async fn stream_zip_archive(
    guard: PathGuard,
    rel_paths: Vec<String>,
    mode: ZipCompressionMode,
) -> Result<ReaderStream<File>, KirimYakError> {
    if rel_paths.is_empty() {
        return Err(KirimYakError::BadRequest(
            "At least one path is required for ZIP download".to_string(),
        ));
    }

    let mut targets: Vec<(PathBuf, String)> = Vec::with_capacity(rel_paths.len());
    for rel in rel_paths {
        let resolved = guard.resolve_existing(&rel)?;
        let archive_base = resolved
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "KirimYak-Files".to_string());
        targets.push((resolved, archive_base));
    }

    let std_file = tokio::task::spawn_blocking(move || -> Result<std::fs::File, KirimYakError> {
        let temp_file = tempfile::tempfile()?;
        let mut zip = ZipWriter::new(temp_file);
        let method = match mode {
            ZipCompressionMode::FastStore => CompressionMethod::Stored,
            ZipCompressionMode::CompactDeflate => CompressionMethod::Deflated,
        };
        let options = SimpleFileOptions::default().compression_method(method);
        let mut buf = vec![0u8; STREAM_CHUNK_SIZE];

        for (abs_path, base_name) in targets {
            add_path_to_zip(&mut zip, &guard, &abs_path, &base_name, options, &mut buf)?;
        }

        let mut finished = zip
            .finish()
            .map_err(|e| KirimYakError::Archive(e.to_string()))?;
        finished.flush()?;
        finished.seek(SeekFrom::Start(0))?;
        Ok(finished)
    })
    .await
    .map_err(|e| KirimYakError::Archive(format!("ZIP task panicked: {e}")))??;

    let tokio_file = File::from_std(std_file);
    Ok(ReaderStream::with_capacity(tokio_file, STREAM_CHUNK_SIZE))
}

fn add_path_to_zip<W: Write + Seek>(
    zip: &mut ZipWriter<W>,
    guard: &PathGuard,
    abs_path: &Path,
    archive_path: &str,
    options: SimpleFileOptions,
    buf: &mut [u8],
) -> std::io::Result<()> {
    let canonical = std::fs::canonicalize(abs_path)?;
    if !canonical.starts_with(guard.root()) {
        return Ok(());
    }

    if canonical.is_dir() {
        let dir_name = if archive_path.ends_with('/') {
            archive_path.to_string()
        } else {
            format!("{archive_path}/")
        };
        zip.add_directory(&dir_name, options)
            .map_err(std::io::Error::other)?;

        for entry in std::fs::read_dir(&canonical)? {
            let entry = entry?;
            let child_path = entry.path();
            let child_name = entry.file_name().to_string_lossy().into_owned();
            let next_archive = format!("{dir_name}{child_name}");
            add_path_to_zip(zip, guard, &child_path, &next_archive, options, buf)?;
        }
    } else if canonical.is_file() {
        zip.start_file(archive_path, options)
            .map_err(std::io::Error::other)?;
        let mut file = std::fs::File::open(&canonical)?;
        loop {
            let n = std::io::Read::read(&mut file, buf)?;
            if n == 0 {
                break;
            }
            zip.write_all(&buf[..n])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use futures_util::StreamExt;
    use std::io::Cursor;
    use tempfile::tempdir;
    use zip::ZipArchive;

    #[tokio::test]
    async fn computes_sha256_and_streams_zip() {
        let dir = tempdir().unwrap();
        let sub = dir.path().join("folder");
        std::fs::create_dir_all(&sub).unwrap();
        let file_a = sub.join("a.txt");
        std::fs::write(&file_a, b"hello kirimyak").unwrap();

        let hash = compute_file_sha256(&file_a).await.unwrap();
        let expected = hex::encode(Sha256::digest(b"hello kirimyak"));
        assert_eq!(hash, expected);

        let guard = PathGuard::new(dir.path()).unwrap();
        let mut stream = stream_zip_archive(
            guard,
            vec!["folder".into()],
            ZipCompressionMode::FastStore,
        )
        .await
        .unwrap();
        let mut zip_bytes = Vec::new();
        while let Some(chunk) = stream.next().await {
            let b: Bytes = chunk.unwrap();
            zip_bytes.extend_from_slice(&b);
        }

        let mut archive = ZipArchive::new(Cursor::new(zip_bytes)).unwrap();
        let mut found = archive.by_name("folder/a.txt").unwrap();
        let mut content = String::new();
        std::io::Read::read_to_string(&mut found, &mut content).unwrap();
        assert_eq!(content, "hello kirimyak");
    }
}
