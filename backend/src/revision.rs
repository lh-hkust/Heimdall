//! 3.4.17 GitRevision / RevisionContent 内容模型 + 内容缓存
//!
//! 四态 revision：
//! - `WorkingTree`：工作区文件（按内容哈希缓存，写后自然命中新键，不会陈旧）
//! - `Index`：暂存区 stage 0（`git show :0:<path>`，禁止直接解析 `.git/index`）
//! - `Head`：当前 HEAD（语义独立，解析为 `HEAD` 引用）
//! - `Commit(<sha>)`：任意提交（`git show <sha>:<path>`）
//!
//! 缓存：内容寻址（key = sha256(bytes)），内存 LRU（32MB），二进制/文本共用；
//! 响应头 `X-Revision-Cache: hit|miss` 可观测；写操作后内容变化 → 新哈希 → 自然 miss，
//! 不存在陈旧数据（显式 `invalidate_all` 用于项目关闭/诊断）。
//!
//! 大文件/二进制：>2MB 或含 NUL 的 revision 返回 `Binary`（带 size/hash/mime_hint），
//! 不在内存中解码为 String；缺失侧返回 `Missing`。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::git::GitExecutor;

/// 3.4.17：内容 revision 四态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitRevision {
    WorkingTree,
    Index,
    Head,
    Commit(String),
}

impl GitRevision {
    /// 解析查询参数：`worktree|workingtree|index|head|commit:<sha>|<40/64hex>`。
    pub fn parse(raw: &str) -> AppResult<Self> {
        let value = raw.trim();
        if value.is_empty() {
            return Err(AppError::bad_request("revision 参数必填"));
        }
        let lower = value.to_ascii_lowercase();
        match lower.as_str() {
            "worktree" | "workingtree" | "working_tree" => Ok(GitRevision::WorkingTree),
            "index" | "staged" => Ok(GitRevision::Index),
            "head" => Ok(GitRevision::Head),
            _ => {
                if let Some(sha) = value.strip_prefix("commit:") {
                    if crate::diff::is_full_sha(sha) {
                        return Ok(GitRevision::Commit(sha.to_string()));
                    }
                }
                if crate::diff::is_full_sha(value) {
                    return Ok(GitRevision::Commit(value.to_string()));
                }
                Err(AppError::bad_request(format!(
                    "无法解析 revision: {value}（支持 worktree|index|head|commit:<sha>）"
                )))
            }
        }
    }

    // L4 告警清理：序列化辅助（API 侧由 serde/字符串解析覆盖），诊断端点
    // 接线时移除。
    #[allow(dead_code)]
    pub fn as_str(&self) -> String {
        match self {
            GitRevision::WorkingTree => "worktree".to_string(),
            GitRevision::Index => "index".to_string(),
            GitRevision::Head => "head".to_string(),
            GitRevision::Commit(sha) => format!("commit:{sha}"),
        }
    }
}

/// 3.4.17：revision 内容（文本/二进制/缺失）。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RevisionContent {
    Text {
        content: String,
        /// `lf` | `crlf`
        eol: String,
        truncated: bool,
    },
    Binary {
        size: u64,
        hash: String,
        mime_hint: Option<String>,
    },
    Missing {},
}

/// 内容大小阈值：超过即按 Binary 返回（不把 >2MB 内容转 String）。
pub const REVISION_TEXT_LIMIT: usize = 2 * 1024 * 1024;
/// 缓存内存上限（32MB）。
pub const REVISION_CACHE_LIMIT: usize = 32 * 1024 * 1024;

struct CacheEntry {
    value: RevisionContent,
    bytes: usize,
    tick: u64,
}

/// 内容寻址 LRU 缓存（key = sha256(bytes)）。
pub struct RevisionContentCache {
    entries: Mutex<HashMap<String, CacheEntry>>,
    total_bytes: Mutex<usize>,
    tick: Mutex<u64>,
    limit: usize,
    hits: Mutex<u64>,
    misses: Mutex<u64>,
    /// revision 级快速索引：key 含内容指纹（worktree mtime/size、index mtime、
    /// HEAD ref mtime、commit sha），命中时无需读文件/跑 git（<5ms）。
    fast: Mutex<HashMap<String, (RevisionContent, Instant)>>,
}

impl Default for RevisionContentCache {
    fn default() -> Self {
        Self::new()
    }
}

impl RevisionContentCache {
    pub fn new() -> Self {
        Self::with_limit(REVISION_CACHE_LIMIT)
    }

    pub fn with_limit(limit: usize) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            total_bytes: Mutex::new(0),
            tick: Mutex::new(0),
            limit,
            hits: Mutex::new(0),
            misses: Mutex::new(0),
            fast: Mutex::new(HashMap::new()),
        }
    }

    pub fn get(&self, key: &str) -> Option<RevisionContent> {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let mut tick = self.tick.lock().unwrap_or_else(|e| e.into_inner());
        *tick += 1;
        let now = *tick;
        let hit = entries.get_mut(key).map(|entry| {
            entry.tick = now;
            entry.value.clone()
        });
        let mut hits = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        if hit.is_some() {
            *hits += 1;
        } else {
            let mut misses = self.misses.lock().unwrap_or_else(|e| e.into_inner());
            *misses += 1;
        }
        hit
    }

    pub fn put(&self, key: String, value: RevisionContent) {
        let bytes = match &value {
            RevisionContent::Text { content, .. } => content.len(),
            RevisionContent::Binary { .. } => 64,
            RevisionContent::Missing {} => return,
        };
        if bytes > self.limit {
            return;
        }
        let mut tick = self.tick.lock().unwrap_or_else(|e| e.into_inner());
        *tick += 1;
        let now = *tick;
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if entries.contains_key(&key) {
            if let Some(old) = entries.remove(&key) {
                let mut total = self.total_bytes.lock().unwrap_or_else(|e| e.into_inner());
                *total = total.saturating_sub(old.bytes);
            }
        }
        let mut total = self.total_bytes.lock().unwrap_or_else(|e| e.into_inner());
        *total += bytes;
        entries.insert(
            key,
            CacheEntry {
                value,
                bytes,
                tick: now,
            },
        );
        // LRU 淘汰
        while *total > self.limit && !entries.is_empty() {
            let oldest = entries
                .iter()
                .min_by_key(|(_, entry)| entry.tick)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                if let Some(entry) = entries.remove(&k) {
                    *total = total.saturating_sub(entry.bytes);
                }
            } else {
                break;
            }
        }
    }

    // L4 告警清理：缓存命中率观测（诊断端点接线时移除）。
    #[allow(dead_code)]
    pub fn stats(&self) -> (u64, u64, usize) {
        let hits = *self.hits.lock().unwrap_or_else(|e| e.into_inner());
        let misses = *self.misses.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = *self.total_bytes.lock().unwrap_or_else(|e| e.into_inner());
        (hits, misses, bytes)
    }

    pub fn invalidate_all(&self) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.clear();
        let mut total = self.total_bytes.lock().unwrap_or_else(|e| e.into_inner());
        *total = 0;
        let mut fast = self.fast.lock().unwrap_or_else(|e| e.into_inner());
        fast.clear();
    }
}

fn mime_hint(path: &str) -> Option<String> {
    let ext = Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let m = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "exe" | "dll" => "application/octet-stream",
        "woff" | "woff2" | "ttf" | "otf" => "font/octet-stream",
        "mp3" | "wav" | "ogg" => "audio/octet-stream",
        "mp4" | "webm" => "video/octet-stream",
        _ => return None,
    };
    Some(m.to_string())
}

fn digest(bytes: &[u8]) -> String {
    crate::diff::sha256_hex(bytes)
}

fn detect_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8192).any(|b| *b == 0)
}

fn detect_eol(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "crlf"
    } else {
        "lf"
    }
}

fn bytes_to_content(path: &str, bytes: Vec<u8>) -> RevisionContent {
    let size = bytes.len() as u64;
    if detect_binary(&bytes) || bytes.len() > REVISION_TEXT_LIMIT {
        return RevisionContent::Binary {
            size,
            hash: digest(&bytes),
            mime_hint: mime_hint(path),
        };
    }
    let text = String::from_utf8_lossy(&bytes).to_string();
    let eol = detect_eol(&text).to_string();
    RevisionContent::Text {
        content: text,
        eol,
        truncated: false,
    }
}

/// revision 级指纹（不跑 git 的廉价 stat；commit 不可变）。
fn revision_fingerprint(repo_root: &Path, path: &str, revision: &GitRevision) -> String {
    let gitdir = crate::git::worktree_gitdir(repo_root).unwrap_or_else(|| repo_root.join(".git"));
    match revision {
        GitRevision::Commit(sha) => format!("c:{sha}:{path}"),
        GitRevision::WorkingTree => {
            let fp = std::fs::metadata(repo_root.join(path))
                .ok()
                .and_then(|m| {
                    m.modified().ok().map(|t| {
                        t.duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_nanos())
                            .unwrap_or(0)
                    })
                })
                .map(|n| n.to_string())
                .unwrap_or_else(|| "absent".to_string());
            let size = std::fs::metadata(repo_root.join(path))
                .map(|m| m.len())
                .unwrap_or(0);
            format!("w:{path}:{fp}:{size}")
        }
        GitRevision::Index => {
            let fp = std::fs::metadata(gitdir.join("index"))
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            format!("i:{path}:{fp}")
        }
        GitRevision::Head => {
            // HEAD 指向的分支 ref 文件 mtime（或 packed-refs）变化即失效。
            let mut fp = String::new();
            if let Ok(head) = std::fs::read_to_string(gitdir.join("HEAD")) {
                let head = head.trim();
                if let Some(refname) = head.strip_prefix("ref: ") {
                    let ref_path = gitdir.join(refname);
                    if let Ok(meta) = std::fs::metadata(&ref_path) {
                        if let Ok(t) = meta.modified() {
                            if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                                fp = format!("{refname}:{}:{}", d.as_nanos(), meta.len());
                            }
                        }
                    }
                } else {
                    fp = format!("detached:{}", &head[..head.len().min(40)]);
                }
            }
            if let Ok(meta) = std::fs::metadata(gitdir.join("packed-refs")) {
                if let Ok(t) = meta.modified() {
                    if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                        fp.push_str(&format!("|packed:{}:{}", d.as_nanos(), meta.len()));
                    }
                }
            }
            format!("h:{path}:{fp}")
        }
    }
}

impl RevisionContentCache {
    fn fast_get(&self, key: &str) -> Option<RevisionContent> {
        let mut fast = self.fast.lock().unwrap_or_else(|e| e.into_inner());
        let entry = fast.get(key)?;
        if entry.1.elapsed() > Duration::from_secs(120) {
            fast.remove(key);
            return None;
        }
        Some(entry.0.clone())
    }

    fn fast_put(&self, key: String, value: RevisionContent) {
        let mut fast = self.fast.lock().unwrap_or_else(|e| e.into_inner());
        if fast.len() > 512 {
            // 简单淘汰：清空过期条目；仍超限则清空（重建成本低）
            let now = Instant::now();
            fast.retain(|_, (_, at)| now.duration_since(*at) <= Duration::from_secs(120));
            if fast.len() > 512 {
                fast.clear();
            }
        }
        fast.insert(key, (value, Instant::now()));
    }

    /// 读取 revision 内容（revision 级指纹命中 <5ms；否则内容哈希缓存/1-2 次 git 子进程）。
    pub async fn read(
        &self,
        git: &GitExecutor,
        repo_root: &Path,
        path: &str,
        revision: &GitRevision,
    ) -> AppResult<(RevisionContent, bool)> {
        let _ = crate::sanitize_path(path)?;
        if Path::new(path).is_absolute() {
            return Err(AppError::invalid_path("path 必须是项目内相对路径"));
        }
        let full = repo_root.join(path);
        // Missing 语义：路径不存在时不 canonicalize（ensure_within 会返回 404）。
        if full.exists() {
            crate::ensure_within(repo_root, &full)?;
        }
        let fast_key = revision_fingerprint(repo_root, path, revision);
        if let Some(hit) = self.fast_get(&fast_key) {
            return Ok((hit, true));
        }

        let bytes: Option<Vec<u8>> = match revision {
            GitRevision::WorkingTree => match tokio::fs::read(&full).await {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => {
                    return Err(AppError::internal(format!(
                        "读取工作区文件失败: {path}: {e}"
                    )))
                }
            },
            GitRevision::Index => {
                let out = git
                    .run_raw(
                        repo_root,
                        &["show", &format!(":0:{path}")],
                        None,
                        crate::process::SIMPLE_OP_TIMEOUT,
                    )
                    .await?;
                if out.success {
                    Some(out.stdout)
                } else {
                    None
                }
            }
            GitRevision::Head => {
                let out = git
                    .run_raw(
                        repo_root,
                        &["show", &format!("HEAD:{path}")],
                        None,
                        crate::process::SIMPLE_OP_TIMEOUT,
                    )
                    .await?;
                if out.success {
                    Some(out.stdout)
                } else {
                    None
                }
            }
            GitRevision::Commit(sha) => {
                let out = git
                    .run_raw(
                        repo_root,
                        &["show", &format!("{sha}:{path}")],
                        None,
                        crate::process::SIMPLE_OP_TIMEOUT,
                    )
                    .await?;
                if out.success {
                    Some(out.stdout)
                } else {
                    None
                }
            }
        };

        match bytes {
            None => Ok((RevisionContent::Missing {}, false)),
            Some(bytes) => {
                let key = digest(&bytes);
                if let Some(cached) = self.get(&key) {
                    return Ok((cached, true));
                }
                let content = bytes_to_content(path, bytes);
                self.put(key, content.clone());
                self.fast_put(fast_key, content.clone());
                Ok((content, false))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_revisions() {
        assert_eq!(
            GitRevision::parse("worktree").unwrap(),
            GitRevision::WorkingTree
        );
        assert_eq!(GitRevision::parse("index").unwrap(), GitRevision::Index);
        assert_eq!(GitRevision::parse("head").unwrap(), GitRevision::Head);
        let sha = "a".repeat(40);
        assert_eq!(
            GitRevision::parse(&format!("commit:{sha}")).unwrap(),
            GitRevision::Commit(sha.clone())
        );
        assert_eq!(GitRevision::parse(&sha).unwrap(), GitRevision::Commit(sha));
        assert!(GitRevision::parse("origin/main").is_err());
    }

    #[test]
    fn content_classifies_binary_and_text() {
        let text = bytes_to_content("a.txt", b"hello\nworld\n".to_vec());
        match text {
            RevisionContent::Text { eol, content, .. } => {
                assert_eq!(eol, "lf");
                assert!(content.contains("hello"));
            }
            _ => panic!("text expected"),
        }
        let bin = bytes_to_content("a.bin", vec![1, 0, 2]);
        match bin {
            RevisionContent::Binary {
                size, mime_hint, ..
            } => {
                assert_eq!(size, 3);
                assert!(mime_hint.is_none());
            }
            _ => panic!("binary expected"),
        }
        assert!(matches!(
            bytes_to_content("x", vec![b'a'; REVISION_TEXT_LIMIT + 1]),
            RevisionContent::Binary { .. }
        ));
    }

    #[test]
    fn cache_hits_and_evicts() {
        let cache = RevisionContentCache::with_limit(64);
        let value = RevisionContent::Text {
            content: "x".repeat(40),
            eol: "lf".into(),
            truncated: false,
        };
        cache.put("k".into(), value.clone());
        assert_eq!(cache.get("k"), Some(value));
        cache.put(
            "big".into(),
            RevisionContent::Text {
                content: "y".repeat(50),
                eol: "lf".into(),
                truncated: false,
            },
        );
        cartesian_evicted(&cache);
    }

    fn cartesian_evicted(cache: &RevisionContentCache) {
        let (_, _, bytes) = cache.stats();
        assert!(bytes <= 64, "cache bytes {bytes} must stay bounded");
    }

    #[test]
    fn crlf_detected() {
        assert_eq!(detect_eol("a\r\nb"), "crlf");
        assert_eq!(detect_eol("a\nb"), "lf");
    }
}
