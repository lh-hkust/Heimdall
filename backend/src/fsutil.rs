use std::path::Path;

use serde::Serialize;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BrowseResponse {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<DirEntry>,
}

/// List the immediate subdirectories (and optionally files) of a directory.
pub fn browse(path: &str, show_files: bool) -> AppResult<BrowseResponse> {
    let p = Path::new(path);
    let canonical = dunce::canonicalize(p).map_err(|_| AppError::invalid_path("目录无法解析"))?;
    if !canonical.is_dir() {
        return Err(AppError::invalid_path("路径不是目录"));
    }
    let mut entries = Vec::new();
    let read = std::fs::read_dir(&canonical).map_err(|_| AppError::internal("读取目录失败"))?;
    for entry in read.flatten() {
        let file_type = entry.file_type().ok();
        let is_dir = file_type.map(|t| t.is_dir()).unwrap_or(false);
        let is_file = file_type.map(|t| t.is_file()).unwrap_or(false);
        if is_dir || (show_files && is_file) {
            entries.push(DirEntry {
                name: entry.file_name().to_string_lossy().to_string(),
                path: entry.path().to_string_lossy().to_string(),
                is_dir,
            });
        }
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let parent = canonical
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().to_string());
    Ok(BrowseResponse {
        path: canonical.to_string_lossy().to_string(),
        parent,
        entries,
    })
}

/// Windows drive list; on Unix return root "/".
pub fn drives() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        let mut result = Vec::new();
        for letter in b'A'..=b'Z' {
            let drive = format!("{}:\\", letter as char);
            if Path::new(&drive).exists() {
                result.push(drive);
            }
        }
        result
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec!["/".to_string()]
    }
}

/// Canonicalize a path (UNC-safe).
pub fn canonical(path: &str) -> AppResult<String> {
    let p =
        dunce::canonicalize(Path::new(path)).map_err(|_| AppError::invalid_path("路径无法解析"))?;
    Ok(p.to_string_lossy().to_string())
}

/// Canonicalize a path without error (None on failure). Used for comparing
/// paths like the main worktree vs repo root where the path may not exist yet.
pub fn canonicalize_quiet(path: &Path) -> Option<String> {
    dunce::canonicalize(path)
        .map(|p| p.to_string_lossy().to_string())
        .ok()
}

/// Compute the SHA-256 project id: first 32 hex chars of the normalized path.
pub fn project_id(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let normalized = dunce::canonicalize(path)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string_lossy().to_string());
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    let digest = hasher.finalize();
    hex::encode(digest)[..32].to_string()
}
