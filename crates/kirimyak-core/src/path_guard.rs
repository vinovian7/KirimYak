use std::path::{Component, Path, PathBuf};

use crate::error::KirimYakError;

/// Guards filesystem access so all operations stay strictly inside the canonicalized shared root.
#[derive(Debug, Clone)]
pub struct PathGuard {
    canonical_root: PathBuf,
}

impl PathGuard {
    /// Creates a new `PathGuard` for an existing directory root.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, KirimYakError> {
        let root_path = root.as_ref();
        if !root_path.exists() {
            return Err(KirimYakError::NotFound(format!(
                "Shared root does not exist: {}",
                root_path.display()
            )));
        }
        let canonical_root = std::fs::canonicalize(root_path)?;
        if !canonical_root.is_dir() {
            return Err(KirimYakError::BadRequest(format!(
                "Shared root is not a directory: {}",
                canonical_root.display()
            )));
        }
        Ok(Self { canonical_root })
    }

    /// Returns the canonicalized root directory.
    pub fn root(&self) -> &Path {
        &self.canonical_root
    }

    /// Validates and normalizes a user-supplied relative path into safe path segments.
    fn sanitize_relative_segments(rel_path: &str) -> Result<Vec<String>, KirimYakError> {
        if rel_path.contains('\0') {
            return Err(KirimYakError::PathTraversal(
                "Null byte in path".to_string(),
            ));
        }

        let normalized = rel_path.replace('\\', "/");
        let trimmed = normalized.trim_start_matches('/');
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        // Reject Windows drive letters like "C:" or UNC prefixes.
        if trimmed.as_bytes().get(1) == Some(&b':') {
            return Err(KirimYakError::PathTraversal(
                "Drive prefix is not allowed".to_string(),
            ));
        }

        let mut segments = Vec::new();
        for part in trimmed.split('/') {
            if part.is_empty() || part == "." {
                continue;
            }
            if part == ".." {
                return Err(KirimYakError::PathTraversal(
                    "Parent directory traversal ('..') is forbidden".to_string(),
                ));
            }
            // Also verify Rust's Path parser treats the segment as a normal filename.
            let mut comps = Path::new(part).components();
            match (comps.next(), comps.next()) {
                (Some(Component::Normal(_)), None) => segments.push(part.to_string()),
                _ => {
                    return Err(KirimYakError::PathTraversal(format!(
                        "Invalid path segment: {part}"
                    )))
                }
            }
        }
        Ok(segments)
    }

    /// Resolves an existing file or directory inside the shared root and verifies it does not escape via symlinks.
    pub fn resolve_existing(&self, rel_path: &str) -> Result<PathBuf, KirimYakError> {
        let segments = Self::sanitize_relative_segments(rel_path)?;
        let mut candidate = self.canonical_root.clone();
        for seg in segments {
            candidate.push(seg);
        }

        if !candidate.exists() {
            return Err(KirimYakError::NotFound(rel_path.to_string()));
        }

        let canonical_target = std::fs::canonicalize(&candidate)?;
        if !canonical_target.starts_with(&self.canonical_root) {
            return Err(KirimYakError::PathTraversal(format!(
                "Path escapes shared root: {rel_path}"
            )));
        }

        Ok(canonical_target)
    }

    /// Resolves a destination path (which may not exist yet, e.g., upload target or mkdir).
    /// Ensures all existing ancestors resolve strictly inside `canonical_root`.
    pub fn resolve_destination(&self, rel_path: &str) -> Result<PathBuf, KirimYakError> {
        let segments = Self::sanitize_relative_segments(rel_path)?;
        if segments.is_empty() {
            return Err(KirimYakError::BadRequest(
                "Destination path cannot be empty".to_string(),
            ));
        }

        let mut current = self.canonical_root.clone();
        let mut non_existing_tail: Vec<String> = Vec::new();

        for (idx, seg) in segments.iter().enumerate() {
            let next = current.join(seg);
            if next.exists() {
                let canonical = std::fs::canonicalize(&next)?;
                if !canonical.starts_with(&self.canonical_root) {
                    return Err(KirimYakError::PathTraversal(format!(
                        "Destination ancestor escapes shared root: {rel_path}"
                    )));
                }
                current = canonical;
            } else {
                non_existing_tail.extend(segments[idx..].iter().cloned());
                break;
            }
        }

        for seg in non_existing_tail {
            current.push(seg);
        }

        if !current.starts_with(&self.canonical_root) {
            return Err(KirimYakError::PathTraversal(format!(
                "Destination escapes shared root: {rel_path}"
            )));
        }

        Ok(current)
    }

    /// Converts an absolute canonical path back to a forward-slash relative path inside the shared root.
    pub fn to_relative_string(&self, path: &Path) -> Result<String, KirimYakError> {
        let rel = path.strip_prefix(&self.canonical_root).map_err(|_| {
            KirimYakError::PathTraversal("Path is outside shared root".to_string())
        })?;
        let parts: Vec<String> = rel
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        Ok(parts.join("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn allows_valid_relative_paths() {
        let dir = tempdir().unwrap();
        let sub = dir.path().join("docs");
        std::fs::create_dir_all(&sub).unwrap();
        let file = sub.join("hello.txt");
        std::fs::write(&file, b"hi").unwrap();

        let guard = PathGuard::new(dir.path()).unwrap();
        let resolved = guard.resolve_existing("docs/hello.txt").unwrap();
        assert_eq!(resolved, std::fs::canonicalize(&file).unwrap());
        assert_eq!(guard.to_relative_string(&resolved).unwrap(), "docs/hello.txt");
    }

    #[test]
    fn blocks_traversal_variants() {
        let dir = tempdir().unwrap();
        let guard = PathGuard::new(dir.path()).unwrap();

        for bad in [
            "../secret.txt",
            "docs/../../secret.txt",
            "..\\..\\Windows\\System32",
            "C:\\Windows\\System32",
            "foo\0bar",
        ] {
            let res = guard.resolve_existing(bad);
            assert!(
                matches!(res, Err(KirimYakError::PathTraversal(_))),
                "Expected PathTraversal for {bad}, got {res:?}"
            );
            let dst = guard.resolve_destination(bad);
            assert!(
                matches!(dst, Err(KirimYakError::PathTraversal(_))),
                "Expected PathTraversal destination for {bad}, got {dst:?}"
            );
        }
    }

    #[test]
    fn resolves_non_existing_upload_destination() {
        let dir = tempdir().unwrap();
        let guard = PathGuard::new(dir.path()).unwrap();
        let dst = guard.resolve_destination("uploads/2026/photo.jpg").unwrap();
        assert!(dst.starts_with(guard.root()));
        assert!(dst.ends_with("photo.jpg"));
    }
}
