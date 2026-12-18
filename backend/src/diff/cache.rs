//! Diff 内容缓存（3.3.3 Diff Framework）
//!
//! 对应 Rebased `ContentRevisionCache` 与 `SoftHardCacheMap`：
//! - 内存 LRU（5 soft + 5 hard）
//! - 磁盘持久化（`.heimdall/diff-cache/<sha>`，完整 SHA-256 持久化）
//! - HEAD/分支名等动态引用不缓存

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;

use sha2::{Digest, Sha256};

/// 磁盘缓存总容量上限（字节）。P1-D：超出后按最旧文件淘汰。
pub const DIFF_CACHE_MAX_BYTES: u64 = 64 * 1024 * 1024; // 64 MiB

/// Soft / Hard LRU 容量（对齐 Rebased `SoftHardCacheMap` 5+5 设计）。
const SOFT_CAPACITY: usize = 5;
const HARD_CAPACITY: usize = 5;

/// 磁盘缓存容量淘汰（P1-D）：超出 `max_bytes` 时按 mtime 最旧优先删除。
///
/// 独立函数以便同步 `insert` 与异步 `insert_async`（生产唯一入口）共用。
fn enforce_disk_limit_at(dir: &std::path::Path, max_bytes: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let size = meta.len();
        let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        total += size;
        files.push((mtime, size, entry.path()));
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(t, _, _)| *t);
    for (_, size, path) in files {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

/// SoftHardCacheMap（对应 Rebased `SoftHardCacheMap`）。
///
/// - `soft`：5 个 LRU slot，访问后提升到 hard
/// - `hard`：5 个 LRU slot，最稳定缓存
pub struct SoftHardCacheMap<K: Clone + Eq + std::hash::Hash, V: Clone> {
    soft: VecDeque<(K, V)>,
    hard: VecDeque<(K, V)>,
}

// L4 告警清理：soft_len/hard_len 为缓存观测方法（仅单测消费），Diff 缓存
// 观测端点接线时移除。
#[allow(dead_code)]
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
    /// 磁盘缓存基目录。
    ///
    /// 审计 R7：构造时从 `AppConfig::diff_cache_dir()` 解析一次并固定，而不是每次
    /// 读写都读进程环境变量——避免运行期 `HEIMDALL_CONFIG_PATH` 变化（测试并行设置）
    /// 导致同一实例的读写指向不同目录。
    cache_base: PathBuf,
}

impl std::fmt::Debug for ContentRevisionCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContentRevisionCache")
            .field("repo_root", &self.repo_root)
            .finish()
    }
}

// L4 告警清理：get_from_cache/load_as_bytes/get_or_load_as_bytes/insert/
// load_from_disk_to_memory*/contains/clear_memory/clear_disk 为 Rebased 对齐的
// 缓存 API 面（生产仅用 new/get_cached_or_disk_async/insert_async），Diff 缓存
// 观测/预热端点接线时移除。
#[allow(dead_code)]
impl ContentRevisionCache {
    /// 生产构造：磁盘缓存基目录 = `AppConfig::diff_cache_dir()`（`<config_dir>/diff-cache`）。
    pub fn new(repo_root: impl Into<PathBuf>) -> Self {
        Self::with_base_dir(repo_root, crate::config::AppConfig::diff_cache_dir())
    }

    /// 指定磁盘缓存基目录（测试/embedding 用；不读环境变量，实例生命周期内稳定）。
    pub fn with_base_dir(repo_root: impl Into<PathBuf>, cache_base: impl Into<PathBuf>) -> Self {
        Self {
            inner: Mutex::new(SoftHardCacheMap::new()),
            repo_root: repo_root.into(),
            cache_base: cache_base.into(),
        }
    }

    /// 内存缓存查询（对应 Rebased `ContentRevisionCache.getFromCache`）。
    pub fn get_from_cache(&self, sha: &str) -> Option<Vec<u8>> {
        if !is_full_sha(sha) {
            return None;
        }
        self.inner.lock().unwrap().get(&sha.to_string())
    }

    /// 内存 → 磁盘两级查询（P1-A：磁盘读路径真正接线）。
    ///
    /// 内存未命中时读磁盘并回填内存。返回 `(bytes, hit)`。
    pub fn get_cached_or_disk(&self, sha: &str) -> Option<Vec<u8>> {
        if !is_full_sha(sha) {
            return None;
        }
        if let Some(bytes) = self.get_from_cache(sha) {
            return Some(bytes);
        }
        self.load_from_disk_to_memory(sha)
    }

    /// 异步版两级查询（P2 修复：读路径不再用 `std::fs::read` 阻塞
    /// `current_thread` reactor——实测重 diff 期间并发 `/system` 出现 128/204ms 尖峰）。
    pub async fn get_cached_or_disk_async(&self, sha: &str) -> Option<Vec<u8>> {
        if !is_full_sha(sha) {
            return None;
        }
        if let Some(bytes) = self.get_from_cache(sha) {
            return Some(bytes);
        }
        self.load_from_disk_to_memory_async(sha).await
    }

    /// 仅加载（不查询缓存，对应 Rebased `ContentRevisionCache.loadAsBytes`）。
    ///
    /// `loader` 由调用方提供实际内容拉取逻辑（`DiffManager` 注入 git 调用），
    /// 本模块只负责缓存读写，保持与 git 层解耦。
    pub fn load_as_bytes<F>(&self, sha: &str, loader: F) -> Result<Vec<u8>, ContentCacheError>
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

    /// 内部：写入磁盘缓存 + 容量淘汰（P1-D）。
    fn write_to_disk(&self, sha: &str, bytes: &[u8]) -> Result<(), ContentCacheError> {
        if !is_full_sha(sha) {
            return Err(ContentCacheError::DynamicReference(sha.to_string()));
        }
        let path = self.disk_path(sha);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ContentCacheError::Io(e.to_string()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| ContentCacheError::Io(e.to_string()))?;
        self.enforce_disk_limit();
        Ok(())
    }

    /// 磁盘缓存容量淘汰（P1-D）：超出 `DIFF_CACHE_MAX_BYTES` 时按 mtime 最旧优先删除。
    fn enforce_disk_limit(&self) {
        enforce_disk_limit_at(&self.cache_root(), DIFF_CACHE_MAX_BYTES);
    }

    /// 缓存根目录：`<config_dir>/diff-cache/<repo-id>/`（P1-C：不写入用户工作区）。
    ///
    /// 审计 R7：根目录随 `AppConfig::dirs()` 派生（尊重 `HEIMDALL_CONFIG_PATH`），
    /// 不再硬编码 `~/.heimdall`——测试与多实例缓存互不串用。
    fn cache_root(&self) -> PathBuf {
        let repo_id = crate::fsutil::project_id(&self.repo_root);
        self.cache_base.join(repo_id)
    }

    fn disk_path(&self, sha: &str) -> PathBuf {
        self.cache_root().join(sha)
    }

    /// 写入缓存（同时写入内存 + 磁盘）。
    ///
    /// P2-G：磁盘写失败**不阻止**内存缓存写入（缓存是优化，不是正确性前提）。
    pub fn insert(&self, sha: &str, bytes: Vec<u8>) -> Result<(), ContentCacheError> {
        if !is_full_sha(sha) {
            return Err(ContentCacheError::DynamicReference(sha.to_string()));
        }
        // 先写内存（保证本进程命中）
        self.inner
            .lock()
            .unwrap()
            .insert(sha.to_string(), bytes.clone());
        // 再写磁盘（失败仅记录，不回滚内存）
        self.write_to_disk(sha, &bytes)
    }

    /// 异步写入缓存（P1：async 路径不阻塞 current_thread reactor）。
    pub async fn insert_async(&self, sha: &str, bytes: Vec<u8>) -> Result<(), ContentCacheError> {
        if !is_full_sha(sha) {
            return Err(ContentCacheError::DynamicReference(sha.to_string()));
        }
        self.inner
            .lock()
            .unwrap()
            .insert(sha.to_string(), bytes.clone());
        let path = self.disk_path(sha);
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| ContentCacheError::Io(e.to_string()))?;
        }
        tokio::fs::write(&path, &bytes)
            .await
            .map_err(|e| ContentCacheError::Io(e.to_string()))?;
        // P1-D 修复（R3 独立验收发现）：insert_async 才是生产唯一入口，
        // 必须在此执行容量淘汰，否则 DIFF_CACHE_MAX_BYTES 形同虚设。
        // 目录扫描是阻塞 IO，放到 spawn_blocking 避免冻结 current_thread reactor。
        let cache_root = self.cache_root();
        let max = DIFF_CACHE_MAX_BYTES;
        let _ = tokio::task::spawn_blocking(move || {
            enforce_disk_limit_at(&cache_root, max);
        })
        .await;
        Ok(())
    }

    /// 异步从磁盘加载到内存（P1：避免 async 路径同步 IO 冻结 reactor）。
    pub async fn load_from_disk_to_memory_async(&self, sha: &str) -> Option<Vec<u8>> {
        if !is_full_sha(sha) {
            return None;
        }
        let path = self.disk_path(sha);
        let bytes = tokio::fs::read(&path).await.ok()?;
        self.inner
            .lock()
            .unwrap()
            .insert(sha.to_string(), bytes.clone());
        Some(bytes)
    }

    /// 从磁盘加载到内存（进程重启后首次访问时）。
    pub fn load_from_disk_to_memory(&self, sha: &str) -> Option<Vec<u8>> {
        if !is_full_sha(sha) {
            return None;
        }
        let bytes = self.read_from_disk(sha)?;
        self.inner
            .lock()
            .unwrap()
            .insert(sha.to_string(), bytes.clone());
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
        let dir = self.cache_root();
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
}

impl std::fmt::Display for ContentCacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContentCacheError::DynamicReference(s) => {
                write!(f, "动态引用不可缓存，必须使用完整 SHA-256: {}", s)
            }
            ContentCacheError::Io(s) => write!(f, "缓存 IO 错误: {}", s),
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
        assert!(
            cache.get(&0).is_none(),
            "oldest hard entry should be evicted"
        );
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
        assert!(matches!(
            result,
            Err(ContentCacheError::DynamicReference(_))
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_revision_cache_disk_persistence() {
        let dir = temp_dir();
        let sha = "0123456789abcdef0123456789abcdef01234567";
        // 显式基目录：不依赖进程环境变量（并行测试会改动 HEIMDALL_CONFIG_PATH）
        let base = dir.join("cache-base");
        // Write to cache
        {
            let cache = ContentRevisionCache::with_base_dir(&dir, &base);
            cache.insert(sha, b"hello".to_vec()).unwrap();
            assert!(cache.contains(sha));
        }
        // New cache instance loads from disk（P1-A：磁盘读路径）
        {
            let cache = ContentRevisionCache::with_base_dir(&dir, &base);
            assert!(cache.contains(sha));
            // 新实例内存为空，get_from_cache 必 miss
            assert!(cache.get_from_cache(sha).is_none());
            // get_cached_or_disk 必须从磁盘读到（P1-A 修复验证）
            let bytes = cache.get_cached_or_disk(sha);
            assert_eq!(bytes, Some(b"hello".to_vec()), "必须从磁盘读回");
            // 回填内存后 get_from_cache 命中
            assert_eq!(cache.get_from_cache(sha), Some(b"hello".to_vec()));
            cache.clear_disk().unwrap();
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_revision_cache_memory_lru() {
        let dir = temp_dir();
        let cache = ContentRevisionCache::with_base_dir(&dir, dir.join("cache-base"));
        let sha1 = "0123456789abcdef0123456789abcdef01234560";
        let sha2 = "0123456789abcdef0123456789abcdef01234561";
        cache.insert(sha1, b"a".to_vec()).unwrap();
        cache.insert(sha2, b"b".to_vec()).unwrap();
        assert_eq!(cache.get_from_cache(sha1), Some(b"a".to_vec()));
        assert_eq!(cache.get_from_cache(sha2), Some(b"b".to_vec()));
        cache.clear_disk().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    /// P1-C：缓存目录必须位于用户配置目录，而非用户工作区。
    #[test]
    fn cache_dir_not_in_user_workspace() {
        let dir = temp_dir();
        let cache = ContentRevisionCache::with_base_dir(&dir, dir.join("cache-base"));
        let sha = "0123456789abcdef0123456789abcdef01234567";
        cache.insert(sha, b"x".to_vec()).unwrap();
        // 用户工作区不应出现 .heimdall
        assert!(
            !dir.join(".heimdall").exists(),
            "缓存不得写入用户工作区（P1-C）"
        );
        cache.clear_disk().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_root_uses_configured_base() {
        // 审计 R7：磁盘缓存根 = 基目录（默认 <config_dir>/diff-cache）/ <repo-id>；
        // 基目录在构造时固定，实例生命周期内不受环境变量变动影响。
        let dir = temp_dir();
        let base = dir.join("explicit-base");
        let cache = ContentRevisionCache::with_base_dir(&dir, &base);
        let sha = "0123456789abcdef0123456789abcdef01234567";
        cache.insert(sha, b"x".to_vec()).unwrap();
        let expected_root = base.join(crate::fsutil::project_id(&dir));
        assert_eq!(cache.cache_root(), expected_root);
        assert!(
            expected_root.join(sha).is_file(),
            "磁盘缓存文件必须落在指定基目录下"
        );
        cache.clear_disk().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sha256_hex_known_value() {
        let result = sha256_hex(b"hello");
        assert_eq!(
            result,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn content_revision_cache_clear_disk() {
        let dir = temp_dir();
        let cache = ContentRevisionCache::with_base_dir(&dir, dir.join("cache-base"));
        let sha = "0123456789abcdef0123456789abcdef01234567";
        cache.insert(sha, b"hello".to_vec()).unwrap();
        assert!(cache.contains(sha));
        cache.clear_disk().unwrap();
        assert!(!cache.contains(sha));
        let _ = fs::remove_dir_all(&dir);
    }
}
