use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tokio::sync::{Mutex, RwLock, Semaphore};
use tokio::time::Instant;

use crate::error::{AppError, AppResult};
use crate::model::StatusResponse;

const STALE_LOCK_THRESHOLD: Duration = Duration::from_secs(240);
const LOCK_RETRY_LIMIT: u32 = 5;
/// Base backoff (ms) for stale-lock cleanup retries: 50, 100, 150, ...
const LOCK_RETRY_BASE_MS: u64 = 50;

/// Per-repo state: lock coordination + singleflight status cache.
pub struct RepoGuard {
    /// Process-internal read/write lock (async-compatible).
    pub rw_lock: RwLock<()>,
    /// singleflight status cache: last result + timestamp.
    pub cache: RwLock<Option<StatusCacheEntry>>,
    /// In-flight status future sharing.
    pub inflight: Mutex<Option<Arc<tokio::sync::OnceCell<AppResult<StatusResponse>>>>>,
}

pub struct StatusCacheEntry {
    pub result: Arc<AppResult<StatusResponse>>,
    pub at: Instant,
    pub dirty: bool,
}

/// Global lock registry keyed by repo id.
pub struct LockRegistry {
    guards: RwLock<HashMap<String, Arc<RepoGuard>>>,
    /// Semaphore limiting concurrent git processes (default 4).
    pub semaphore: Arc<Semaphore>,
}

impl Default for LockRegistry {
    fn default() -> Self {
        Self::new(4)
    }
}

impl LockRegistry {
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            guards: RwLock::new(HashMap::new()),
            semaphore: Arc::new(Semaphore::new(max_concurrent)),
        }
    }

    pub async fn guard(&self, repo_id: &str) -> Arc<RepoGuard> {
        let read = self.guards.read().await;
        if let Some(g) = read.get(repo_id) {
            return g.clone();
        }
        drop(read);
        let mut write = self.guards.write().await;
        write
            .entry(repo_id.to_string())
            .or_insert_with(|| {
                Arc::new(RepoGuard {
                    rw_lock: RwLock::new(()),
                    cache: RwLock::new(None),
                    inflight: Mutex::new(None),
                })
            })
            .clone()
    }
}

// Lock acquisition is done inline by handlers using `guard.rw_lock.write().await`
// (permit-first ordering documented in the spec). These helpers are intentionally
// omitted to avoid lifetime complications with guard borrowing.

/// Heimdall's own inter-process lock file (git never touches it).
pub struct InterProcessLock {
    path: PathBuf,
}

impl InterProcessLock {
    pub fn new(_repo_root: &Path, repo_id: &str) -> Self {
        let dir = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".heimdall")
            .join("locks");
        let _ = std::fs::create_dir_all(&dir);
        Self {
            path: dir.join(format!("{}.lock", repo_id)),
        }
    }

    /// Atomically create the lock file with create_new; retry on stale races.
    pub async fn acquire(&self) -> AppResult<()> {
        let mut attempt = 0;
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&self.path)
            {
                Ok(file) => {
                    // Write PID + timestamp for manual diagnostics.
                    let _ = std::io::Write::write_all(
                        &mut std::io::BufWriter::new(file),
                        format!("pid={}\n", std::process::id()).as_bytes(),
                    );
                    return Ok(());
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = self.is_stale();
                    if stale {
                        // Remove stale lock and retry (bounded).
                        let _ = tokio::fs::remove_file(&self.path).await;
                        attempt += 1;
                        if attempt >= LOCK_RETRY_LIMIT {
                            return Err(AppError::index_locked("锁文件清理竞态，请重试"));
                        }
                        tokio::time::sleep(Duration::from_millis(
                            LOCK_RETRY_BASE_MS * attempt as u64,
                        ))
                        .await;
                        continue;
                    }
                    return Err(AppError::index_locked("另一个 Heimdall 实例正在操作该仓库"));
                }
                Err(_) => return Err(AppError::internal("无法创建锁文件")),
            }
        }
    }

    fn is_stale(&self) -> bool {
        // mtime probe is lightweight; keep std::fs::metadata here.
        match std::fs::metadata(&self.path) {
            Ok(m) => match m.modified() {
                Ok(modified) => SystemTime::now()
                    .duration_since(modified)
                    .map(|d| d > STALE_LOCK_THRESHOLD)
                    .unwrap_or(false),
                Err(_) => false,
            },
            Err(_) => false,
        }
    }

    pub async fn release(&self) {
        let _ = tokio::fs::remove_file(&self.path).await;
    }
}

/// Probe `.git/index.lock`: if present and fresh (<120s), external git is active.
pub fn probe_index_lock(repo_root: &Path) -> AppResult<()> {
    let lock_path = repo_root.join(".git").join("index.lock");
    // mtime probe is lightweight; keep std::fs::metadata here.
    match std::fs::metadata(&lock_path) {
        Ok(m) => {
            let fresh = m
                .modified()
                .map(|t| {
                    SystemTime::now()
                        .duration_since(t)
                        .map(|d| d < STALE_LOCK_THRESHOLD)
                        .unwrap_or(false)
                })
                .unwrap_or(true);
            if fresh {
                Err(AppError::index_locked(
                    "外部 git 进程正在操作该仓库（index.lock 活跃）",
                ))
            } else {
                // Stale lock: do NOT delete git's lock; surface a warning.
                Err(AppError::index_locked(
                    "检测到 stale index.lock，请人工确认无 git 进程后手动清理",
                ))
            }
        }
        Err(_) => Ok(()),
    }
}

/// Shared convenience: mark a repo's status cache dirty.
pub async fn mark_dirty(registry: &LockRegistry, repo_id: &str) {
    let guard = registry.guard(repo_id).await;
    let mut cache = guard.cache.write().await;
    if let Some(entry) = cache.as_mut() {
        entry.dirty = true;
    }
}
