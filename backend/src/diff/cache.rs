//! Diff 内容缓存（3.3.3 Diff Framework）
//!
//! 对应 Rebased `ContentRevisionCache` 与 `SoftHardCacheMap`：
//! - 内存 LRU（5 soft + 5 hard）
//! - 磁盘持久化（`.heimdall/diff-cache/<sha>`，完整 SHA-256 持久化）
//! - HEAD/分支名等动态引用不缓存

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use sha2::{Digest, Sha256};

use super::model::DiffRequest;

/// 缓存子目录名（相对工作区根目录）。
pub const DIFF_CACHE_DIR: &str = ".heimdall/diff-cache";

/// Soft / Hard LRU 容量（对齐 Rebased `SoftHardCacheMap` 5+5 设计）。
const SOFT_CAPACITY: usize = 5;
const HARD_CAPACITY: usize = 5;

/// SoftHardCacheMap（对应 Rebased `SoftHardCacheMap`）。
///
/// - `soft`：5 个 LRU slot，访问后提升到 hard
/// - `hard`：5 个 LRU slot，最稳定缓存
pub struct SoftHardCacheMap<K: Clone + Eq + std::hash::Hash, V: Clone> {
    soft: VecDeque<(K, V)>,
    hard: VecDeque<(K, V)>,
}

impl<K: Clone + Eq + std::hash::Hash, V: Clone> SoftHardCacheMap<K, V> {
    pub fn new() -> Self {
        Self {
            soft: VecDeque::with_capacity(SOFT_CAPACITY),
            hard: VecDeque::with_capacity(HARD_CAPACITY),
        }
    }

    /// 写入条目（先入 soft，soft 满则淘汰最旧）。
    pub fn insert(&mut self, key: K, value: V) {
        // If already in hard, update value
        if let Some(idx) = self.hard.iter().position(|(k, _)| *k == key) {
            self.hard[idx].1 = value;
            return;
        }
        // If already in soft, update value
        if let Some(idx) = self.soft.iter().position(|(k, _)| *k == key) {
            self.soft[idx].1 = value;
            return;
        }
        // New entry: insert into soft
        if self.soft.len() >= SOFT_CAPACITY {
            self.soft.pop_back();
        }
        self.soft.push_front((key, value));
    }

    /// 查询：命中 soft 则提升到 hard（如 hard 满则淘汰 hard 最旧）。
    pub fn get(&mut self, key: &K) -> Option<V> {
        // Check hard first
        if let Some(idx) = self.hard.iter().position(|(k, _)| k == key) {
            return Some(self.hard[idx].1.clone());
        }
        // Check soft
        if let Some(idx) = self.soft.iter().position(|(k, _)| k == key) {
            let (k, v) = self.soft.remove(idx).unwrap();
            // Promote to hard
            if self.hard.len() >= HARD_CAPACITY {
                self.hard.pop_back();
            }
            self.hard.push_front((k, v.clone()));
            return Some(v);
        }
        None
    }

    pub fn soft_len(&self) -> usize {
        self.soft.len()
    }

    pub fn hard_len(&self) -> usize {
        self.hard.len()
    }

    pub fn clear(&mut self) {
        self.soft.clear();
        self.hard.clear();
    }
}

impl<K: Clone + Eq + std::hash::Hash, V: Clone> Default for SoftHardCacheMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

/// 校验是否为完整 commit hash（40 字符 SHA-1 或 64 字符 SHA-256，十六进制）。
///
/// HEAD / 分支名等动态引用不可缓存。
/// P1-5：支持 SHA-256 仓库（64 字符），与 vcslog 的 `CommitHash::is_full` 保持一致。
pub fn is_full_sha(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// ContentRevisionCache（对应 Rebased `ContentRevisionCache`）。
///
/// 提供内存 LRU + 磁盘持久化双层缓存：
/// - `get_or_load_as_bytes(repo_root, sha, path)`：内存命中则返回，否则从磁盘读，再否则调用 git show 拉取并写入。
/// - `get_from_cache(sha)`：仅内存查询，未命中返回 None。
/// - `load_as_bytes(repo_root, sha, path)`：仅加载（强制调用 git）。
pub struct ContentRevisionCache {
    inner: Mutex<SoftHardCacheMap<String, Vec<u8>>>,
    /// 工作区根目录（决定磁盘缓存目录位置）
    repo_root: PathBuf,
}

impl std::fmt::Debug for ContentRevisionCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContentRevisionCache")
            .field("repo_root", &self.repo_root)
            .finish()
    }
}

impl ContentRevisionCache {
    pub fn new(repo_root: impl Into<PathBuf>) -> Self {
        Self {
            inner: Mutex::new(SoftHardCacheMap::new()),
            repo_root: repo_root.into(),
        }
    }

    /// 内存缓存查询（对应 Rebased `ContentRevisionCache.getFromCache`）。
    pub fn get_from_cache(&self, sha: &str) -> Option<Vec<u8>> {
        if !is_full_sha(sha) {
            return None;
        }
        self.inner.lock().unwrap().get(&sha.to_string())
    }

    /// 仅加载（不查询缓存，对应 Rebased `ContentRevisionCache.loadAsBytes`）。
    ///
    /// `loader` 由调用方提供实际内容拉取逻辑（`DiffManager` 注入 git 调用），
    /// 本模块只负责缓存读写，保持与 git 层解耦。
    pub fn load_as_bytes<F>(
        &self,
        sha: &str,
        loader: F,
    ) -> Result<Vec<u8>, ContentCacheError>
    where
        F: FnOnce() -> Result<Vec<u8>, ContentCacheError>,
    {
        if !is_full_sha(sha) {
            return Err(ContentCacheError::DynamicReference(sha.to_string()));
        }
        loader()
    }

    /// 内存 → 磁盘 → loader 三级查找（对应 Rebased `ContentRevisionCache.getOrLoadAsBytes`）。
    ///
    /// 命中内存直接返回；否则尝试磁盘（命中则回填内存）；最后调用 `loader`
    /// 拉取并写入内存 + 磁盘。
    ///
    /// 返回 `(bytes, from_cache)`，`from_cache` 用于 E2E 观测缓存命中率。
    pub fn get_or_load_as_bytes<F>(
        &self,
        sha: &str,
        loader: F,
    ) -> Result<(Vec<u8>, bool), ContentCacheError>
    where
        F: FnOnce() -> Result<Vec<u8>, ContentCacheError>,
    {
        if !is_full_sha(sha) {
            return Err(ContentCacheError::DynamicReference(sha.to_string()));
        }
        // 1) 内存 LRU
        if let Some(bytes) = self.get_from_cache(sha) {
            return Ok((bytes, true));
        }
        // 2) 磁盘持久化（命中后回填内存）
        if let Some(bytes) = self.load_from_disk_to_memory(sha) {
            return Ok((bytes, true));
        }
        // 3) 调用方拉取 + 写缓存
        let bytes = loader()?;
        // 写缓存失败不阻塞返回（缓存是优化，不是正确性前提）
        let _ = self.insert(sha, bytes.clone());
        Ok((bytes, false))
    }

    /// 内部：从磁盘读取缓存（对应 Rebased 磁盘持久化层）。
    fn read_from_disk(&self, sha: &str) -> Option<Vec<u8>> {
        if !is_full_sha(sha) {
            return None;
        }
        let path = self.disk_path(sha);
        std::fs::read(&path).ok()
    }

    /// 内部：写入磁盘缓存。
    fn write_to_disk(&self, sha: &str, bytes: &[u8]) -> Result<(), ContentCacheError> {
        if !is_full_sha(sha) {
            return Err(ContentCacheError::DynamicReference(sha.to_string()));
        }
        let path = self.disk_path(sha);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ContentCacheError::Io(e.to_string()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| ContentCacheError::Io(e.to_string()))
    }

    fn disk_path(&self, sha: &str) -> PathBuf {
        self.repo_root.join(DIFF_CACHE_DIR).join(sha)
    }

    /// 写入缓存（同时写入内存 + 磁盘）。
    pub fn insert(&self, sha: &str, bytes: Vec<u8>) -> Result<(), ContentCacheError> {
        if !is_full_sha(sha) {
            return Err(ContentCacheError::DynamicReference(sha.to_string()));
        }
        self.write_to_disk(sha, &bytes)?;
        self.inner.lock().unwrap().insert(sha.to_string(), bytes);
        Ok(())
    }

    /// 从磁盘加载到内存（进程重启后首次访问时）。
    pub fn load_from_disk_to_memory(&self, sha: &str) -> Option<Vec<u8>> {
        if !is_full_sha(sha) {
            return None;
        }
        let bytes = self.read_from_disk(sha)?;
        self.inner.lock().unwrap().insert(sha.to_string(), bytes.clone());
        Some(bytes)
    }

    /// 是否已缓存（内存或磁盘任一命中）。
    pub fn contains(&self, sha: &str) -> bool {
        if !is_full_sha(sha) {
            return false;
        }
        if self.get_from_cache(sha).is_some() {
            return true;
        }
        self.disk_path(sha).exists()
    }

    /// 清空内存缓存（不清除磁盘）。
    pub fn clear_memory(&self) {
        self.inner.lock().unwrap().clear();
    }

    /// 清空磁盘缓存（同时清空内存缓存，保证 contains 不残留）。
    pub fn clear_disk(&self) -> Result<(), ContentCacheError> {
        // 清内存（避免 contains 仍命中内存）
        self.inner.lock().unwrap().clear();
        let dir = self.repo_root.join(DIFF_CACHE_DIR);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| ContentCacheError::Io(e.to_string()))?;
        }
        Ok(())
    }
}

/// ContentRevisionCache 错误。
#[derive(Debug)]
pub enum ContentCacheError {
    DynamicReference(String),
    Io(String),
    NotImplemented(String),
}

impl std::fmt::Display for ContentCacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContentCacheError::DynamicReference(s) => write!(
                f,
                "动态引用不可缓存，必须使用完整 SHA-256: {}",
                s
            ),
            ContentCacheError::Io(s) => write!(f, "缓存 IO 错误: {}", s),
            ContentCacheError::NotImplemented(s) => write!(f, "未实现: {}", s),
        }
    }
}

impl std::error::Error for ContentCacheError {}

/// 计算 SHA-256（用于内容指纹）。
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let result = hasher.finalize();
    hex::encode(result)
}

/// 全局 DiffRequest LRU 缓存（按 chain title 索引）。
///
/// 对应 Rebased `DiffRequest` 缓存层，避免重复构造同一 chain。
/// 实际使用由 `DiffManager` 持有。
pub struct DiffRequestCache {
    inner: Mutex<SoftHardCacheMap<String, DiffRequest>>,
}

impl DiffRequestCache {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(SoftHardCacheMap::new()),
        }
    }

    pub fn get(&self, key: &str) -> Option<DiffRequest> {
        self.inner.lock().unwrap().get(&key.to_string())
    }

    pub fn insert(&self, key: String, request: DiffRequest) {
        self.inner.lock().unwrap().insert(key, request);
    }

    pub fn clear(&self) {
        self.inner.lock().unwrap().clear();
    }
}

impl Default for DiffRequestCache {
    fn default() -> Self {
        Self::new()
    }
}

/// 全局 DiffRequest 缓存单例（进程级共享）。
static DIFF_REQUEST_CACHE: OnceLock<DiffRequestCache> = OnceLock::new();

pub fn global_diff_request_cache() -> &'static DiffRequestCache {
    DIFF_REQUEST_CACHE.get_or_init(DiffRequestCache::default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir() -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "heimdall-diff-test-{}-{}",
            std::process::id(),
            rand::random::<u32>()
        ));
        fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn soft_hard_cache_insert_and_get() {
        let mut cache: SoftHardCacheMap<u32, String> = SoftHardCacheMap::new();
        cache.insert(1, "a".to_string());
        cache.insert(2, "b".to_string());
        assert_eq!(cache.get(&1), Some("a".to_string()));
        assert_eq!(cache.get(&2), Some("b".to_string()));
        assert_eq!(cache.get(&3), None);
    }

    #[test]
    fn soft_hard_cache_promotes_to_hard_on_access() {
        let mut cache: SoftHardCacheMap<u32, String> = SoftHardCacheMap::new();
        cache.insert(1, "a".to_string());
        // Access promotes to hard
        let _ = cache.get(&1);
        assert_eq!(cache.hard_len(), 1);
        assert_eq!(cache.soft_len(), 0);
    }

    #[test]
    fn soft_hard_cache_soft_eviction() {
        let mut cache: SoftHardCacheMap<u32, String> = SoftHardCacheMap::new();
        for i in 0..(SOFT_CAPACITY as u32 + 2) {
            cache.insert(i, format!("v{}", i));
        }
        // soft capacity is 5, so 2 oldest should be evicted
        assert!(cache.get(&0).is_none());
        assert!(cache.get(&1).is_none());
        // 2,3,4,5,6 should still be in soft
        assert!(cache.get(&6).is_some());
    }

    #[test]
    fn soft_hard_cache_hard_eviction_on_promote() {
        let mut cache: SoftHardCacheMap<u32, String> = SoftHardCacheMap::new();
        // Fill soft
        for i in 0..(SOFT_CAPACITY as u32) {
            cache.insert(i, format!("v{}", i));
        }
        // Promote all to hard
        for i in 0..(SOFT_CAPACITY as u32) {
            let _ = cache.get(&i);
        }
        // Hard is full. Insert new entries to soft and promote.
        for i in SOFT_CAPACITY as u32..(SOFT_CAPACITY as u32 + HARD_CAPACITY as u32 + 1) {
            cache.insert(i, format!("v{}", i));
            let _ = cache.get(&i);
        }
        // Hard capacity is 5, oldest entry (0) should have been evicted
        assert!(cache.get(&0).is_none(), "oldest hard entry should be evicted");
    }

    #[test]
    fn is_full_sha_valid_40_hex() {
        assert!(is_full_sha("0123456789abcdef0123456789abcdef01234567"));
        assert!(!is_full_sha("HEAD"));
        assert!(!is_full_sha("main"));
        assert!(!is_full_sha("abc123"));
        assert!(!is_full_sha(""));
    }

    #[test]
    fn content_revision_cache_rejects_dynamic_reference() {
        let dir = temp_dir();
        let cache = ContentRevisionCache::new(&dir);
        let result = cache.insert("HEAD", b"hello".to_vec());
        assert!(matches!(result, Err(ContentCacheError::DynamicReference(_))));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_revision_cache_disk_persistence() {
        let dir = temp_dir();
        let sha = "0123456789abcdef0123456789abcdef01234567";
        // Write to cache
        {
            let cache = ContentRevisionCache::new(&dir);
            cache.insert(sha, b"hello".to_vec()).unwrap();
            assert!(cache.contains(sha));
        }
        // New cache instance loads from disk
        {
            let cache = ContentRevisionCache::new(&dir);
            assert!(cache.contains(sha));
            let bytes = cache.load_from_disk_to_memory(sha);
            assert_eq!(bytes, Some(b"hello".to_vec()));
            // Subsequent memory hit
            assert_eq!(cache.get_from_cache(sha), Some(b"hello".to_vec()));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_revision_cache_memory_lru() {
        let dir = temp_dir();
        let cache = ContentRevisionCache::new(&dir);
        let sha1 = "0123456789abcdef0123456789abcdef01234560";
        let sha2 = "0123456789abcdef0123456789abcdef01234561";
        cache.insert(sha1, b"a".to_vec()).unwrap();
        cache.insert(sha2, b"b".to_vec()).unwrap();
        assert_eq!(cache.get_from_cache(sha1), Some(b"a".to_vec()));
        assert_eq!(cache.get_from_cache(sha2), Some(b"b".to_vec()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sha256_hex_known_value() {
        let result = sha256_hex(b"hello");
        assert_eq!(result, "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824");
    }

    #[test]
    fn diff_request_cache_get_and_insert() {
        let cache = DiffRequestCache::new();
        let req = DiffRequest::NoDiff { title: "test".to_string() };
        cache.insert("key1".to_string(), req);
        let got = cache.get("key1");
        assert!(got.is_some());
    }

    #[test]
    fn content_revision_cache_clear_disk() {
        let dir = temp_dir();
        let cache = ContentRevisionCache::new(&dir);
        let sha = "0123456789abcdef0123456789abcdef01234567";
        cache.insert(sha, b"hello".to_vec()).unwrap();
        assert!(cache.contains(sha));
        cache.clear_disk().unwrap();
        assert!(!cache.contains(sha));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn global_diff_request_cache_singleton() {
        let c1 = global_diff_request_cache();
        let c2 = global_diff_request_cache();
        // Same singleton
        assert!(std::ptr::eq(c1, c2));
    }
}
