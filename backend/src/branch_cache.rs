//! 3.4.20 分支列表缓存
//!
//! 背景：分支列表原先每次请求都全量 `git for-each-ref`（1000 分支时数百 ms，
//! 前端刷新/状态栏轮询会反复触发）。本模块提供按 `(repo_id, refs_version)` 失效的
//! 进程内缓存：
//!
//! - **版本探测**：`refs_version()` 只 stat 少量文件（`HEAD` / `packed-refs` /
//!   `refs/heads` / `refs/remotes` / `refs/tags` 的 mtime + 大小），无子进程；
//! - **TTL 兜底 1s**：即便版本探测因文件系统时间粒度/非常规布局漏检（如手工
//!   `git update-ref` 后短时间内连续请求），1s 后也强制重新读取，避免永久陈旧；
//! - **写操作主动失效**：`invalidate()` 在 checkout/branch/tag/remote 等写操作
//!   完成后立即清空对应仓库缓存，保证 UI「操作后立即更新」；
//! - **linked worktree**：`HEAD` 在 worktree gitdir，refs/packed-refs 在 common dir
//!   （`commondir` 文件指向），版本探测对两者都 stat，避免 worktree 场景漏检。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::model::BranchInfo;

/// 缓存 TTL 兜底（提案 §3.4：TTL 1s + 写操作主动失效）。
pub const DEFAULT_TTL: Duration = Duration::from_millis(1000);

struct Entry {
    version: u64,
    at: Instant,
    rows: Arc<Vec<BranchInfo>>,
}

/// 按 repo_id 分片的分支列表缓存。
pub struct BranchListCache {
    ttl: Duration,
    entries: Mutex<HashMap<String, Entry>>,
}

impl Default for BranchListCache {
    fn default() -> Self {
        Self::new()
    }
}

impl BranchListCache {
    pub fn new() -> Self {
        Self::with_ttl(DEFAULT_TTL)
    }

    pub fn with_ttl(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// 版本一致且未超过 TTL 时返回缓存快照。
    pub fn get(&self, repo_id: &str, version: u64) -> Option<Arc<Vec<BranchInfo>>> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let entry = entries.get(repo_id)?;
        if entry.version != version || entry.at.elapsed() > self.ttl {
            return None;
        }
        Some(entry.rows.clone())
    }

    /// 写入缓存（同一 repo 覆盖旧条目，内存有界 = 打开仓库数）。
    pub fn put(&self, repo_id: &str, version: u64, rows: Vec<BranchInfo>) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.insert(
            repo_id.to_string(),
            Entry {
                version,
                at: Instant::now(),
                rows: Arc::new(rows),
            },
        );
    }

    /// 写操作后主动失效。
    pub fn invalidate(&self, repo_id: &str) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.remove(repo_id);
    }

    /// 项目关闭时清理全部条目。
    pub fn invalidate_all(&self) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.clear();
    }

    /// 当前缓存仓库数（测试/诊断用）。
    // L4 告警清理：缓存观测方法（len/is_empty/ttl），缓存观测端点或
    // 诊断端点接线时移除。
    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[allow(dead_code)]
    pub fn ttl(&self) -> Duration {
        self.ttl
    }
}

/// 计算 refs 版本号（纯 stat，无子进程）。
///
/// 覆盖场景：
/// - `HEAD` 内容变化（checkout / detached）→ mtime；
/// - 新建/删除/重命名分支 → `refs/heads` 目录 mtime；
/// - 远程分支变化（fetch/push）→ `refs/remotes` 目录 mtime；
/// - tag 变化 → `refs/tags` 目录 mtime；
/// - packed refs 重写 → `packed-refs` mtime；
/// - linked worktree → worktree gitdir 的 `HEAD` + common dir 的 refs。
pub fn refs_version(repo_root: &Path) -> u64 {
    let worktree_dir =
        crate::git::worktree_gitdir(repo_root).unwrap_or_else(|| repo_root.join(".git"));
    let common_dir = common_git_dir(&worktree_dir);
    let mut hash = FNV_OFFSET;
    for path in [
        worktree_dir.join("HEAD"),
        common_dir.join("packed-refs"),
        common_dir.join("refs").join("heads"),
        common_dir.join("refs").join("remotes"),
        common_dir.join("refs").join("tags"),
        worktree_dir.join("refs").join("heads"),
        worktree_dir.join("refs").join("remotes"),
    ] {
        mix_path_metadata(&mut hash, &path);
    }
    hash
}

/// linked worktree 的 common dir：`<worktree>/commondir`（内容可为相对路径）。
fn common_git_dir(worktree_dir: &Path) -> PathBuf {
    let marker = worktree_dir.join("commondir");
    if let Ok(raw) = std::fs::read_to_string(&marker) {
        let raw = raw.trim();
        if !raw.is_empty() {
            let p = PathBuf::from(raw);
            return if p.is_absolute() {
                normalize(p)
            } else {
                normalize(worktree_dir.join(p))
            };
        }
    }
    worktree_dir.to_path_buf()
}

/// 词法规范化（处理 `a/../b`），不触碰文件系统。
fn normalize(path: PathBuf) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv_mix(hash: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *hash ^= *b as u64;
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

fn mix_path_metadata(hash: &mut u64, path: &Path) {
    fnv_mix(hash, path.to_string_lossy().as_bytes());
    match std::fs::metadata(path) {
        Ok(meta) => {
            // mtime（Windows 精度 ~100ns）足够区分人工/命令触发的 ref 变化。
            if let Ok(modified) = meta.modified() {
                if let Ok(d) = modified.duration_since(std::time::UNIX_EPOCH) {
                    fnv_mix(hash, &d.as_nanos().to_le_bytes());
                }
            }
            fnv_mix(hash, &meta.len().to_le_bytes());
        }
        Err(_) => fnv_mix(hash, b"missing"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "heimdall-bc-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join(".git").join("refs").join("heads")).unwrap();
        std::fs::create_dir_all(dir.join(".git").join("refs").join("remotes")).unwrap();
        std::fs::create_dir_all(dir.join(".git").join("refs").join("tags")).unwrap();
        std::fs::write(dir.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        dir
    }

    fn row(name: &str) -> BranchInfo {
        BranchInfo {
            name: name.to_string(),
            current: false,
            remote: None,
            last_commit: None,
            last_author: None,
            last_date: None,
            kind: Some("local".to_string()),
        }
    }

    #[test]
    fn get_returns_none_for_unknown_or_stale_version() {
        let cache = BranchListCache::with_ttl(Duration::from_secs(60));
        assert!(cache.get("r", 1).is_none());
        cache.put("r", 1, vec![row("main")]);
        assert!(cache.get("r", 1).is_some());
        assert!(cache.get("r", 2).is_none(), "版本变化必须失效");
        cache.invalidate("r");
        assert!(cache.get("r", 1).is_none(), "主动失效必须清空");
        assert!(cache.is_empty());
    }

    #[test]
    fn ttl_expiry_invalidates_even_with_same_version() {
        let cache = BranchListCache::with_ttl(Duration::from_millis(1));
        cache.put("r", 7, vec![row("main")]);
        std::thread::sleep(Duration::from_millis(5));
        assert!(cache.get("r", 7).is_none(), "TTL 兜底必须生效");
    }

    #[test]
    fn refs_version_changes_when_head_or_branch_dir_changes() {
        let dir = tempdir("ver");
        let v1 = refs_version(&dir);
        std::thread::sleep(Duration::from_millis(2));
        std::fs::write(
            dir.join(".git").join("refs").join("heads").join("feat"),
            "abc\n",
        )
        .unwrap();
        let v2 = refs_version(&dir);
        assert_ne!(v1, v2, "refs/heads 变化必须改变版本");
        std::thread::sleep(Duration::from_millis(2));
        std::fs::write(dir.join(".git").join("HEAD"), "ref: refs/heads/feat\n").unwrap();
        let v3 = refs_version(&dir);
        assert_ne!(v2, v3, "HEAD 变化必须改变版本");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn cache_bounded_by_repo_count() {
        let cache = BranchListCache::new();
        for i in 0..32 {
            cache.put(&format!("r{i}"), i as u64, vec![row("main")]);
        }
        assert_eq!(cache.len(), 32);
        cache.invalidate_all();
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn linked_worktree_common_dir_is_used() {
        let dir = tempdir("wt");
        let common = dir.join(".git");
        let wt = dir.join(".git").join("worktrees").join("x");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join("commondir"), "../..\n").unwrap();
        assert_eq!(common_git_dir(&wt), common);
        std::fs::remove_dir_all(dir).ok();
    }
}
