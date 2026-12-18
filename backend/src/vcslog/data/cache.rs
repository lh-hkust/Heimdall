//! 3.3.4-a VcsLog 框架——内存缓存（TopCommitsCache + MiniDetailsGetter + CommitDetailsGetter）
//!
//! 内存缓存策略（对齐 D14 决策）：
//! - TopCommitsCache：环形缓冲（Vec + 容量限制 N=1000），缓存最近 N 条 commit 的 metadata
//! - MiniDetailsGetter：lru crate LRU 5000 条 VcsShortCommitDetails
//! - CommitDetailsGetter：lru crate LRU 100 条 VcsFullCommitDetails
//!
//! 内存上限保护（对齐 D16 决策）：
//! - 与 IndexingService 共享 200MB 全局索引内存上限
//! - vcslog LRU 优先淘汰（CommitDetailsGetter → MiniDetailsGetter → TopCommitsCache）

use std::num::NonZeroUsize;
use std::sync::Mutex;

use lru::LruCache;

use crate::vcslog::api::types::{
    CommitId, VcsCommitMetadata, VcsFullCommitDetails, VcsShortCommitDetails,
};

/// TopCommitsCache：缓存最近 N 条 commit 的 metadata（首屏加速）。
///
/// 用环形缓冲（Vec + 容量限制）实现，N=1000（对齐 D14 决策）。
/// 超限时淘汰最旧的 commit（FIFO）。
pub struct TopCommitsCache {
    inner: Mutex<TopCommitsInner>,
}

struct TopCommitsInner {
    capacity: usize,
    commits: Vec<VcsCommitMetadata>,
}

impl TopCommitsCache {
    /// 创建 TopCommitsCache，默认容量 N=1000。
    pub fn new() -> Self {
        Self::with_capacity(1000)
    }

    /// 创建指定容量的 TopCommitsCache。
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(TopCommitsInner {
                capacity,
                commits: Vec::with_capacity(capacity),
            }),
        }
    }

    /// 添加 commit metadata（超限 FIFO 淘汰）。
    pub fn add(&self, metadata: VcsCommitMetadata) {
        let mut inner = self.inner.lock().expect("TopCommitsCache lock poisoned");
        if inner.commits.len() >= inner.capacity {
            inner.commits.remove(0); // FIFO 淘汰最旧
        }
        inner.commits.push(metadata);
    }

    /// 获取所有缓存的 commit metadata。
    pub fn get_all(&self) -> Vec<VcsCommitMetadata> {
        let inner = self.inner.lock().expect("TopCommitsCache lock poisoned");
        inner.commits.clone()
    }

    /// 缓存是否为空。
    pub fn is_empty(&self) -> bool {
        let inner = self.inner.lock().expect("TopCommitsCache lock poisoned");
        inner.commits.is_empty()
    }

    /// 缓存大小。
    pub fn len(&self) -> usize {
        let inner = self.inner.lock().expect("TopCommitsCache lock poisoned");
        inner.commits.len()
    }

    /// 缓存容量（Memory 阶段可安全处理的 commit 数上限）。
    pub fn capacity(&self) -> usize {
        let inner = self.inner.lock().expect("TopCommitsCache lock poisoned");
        inner.capacity
    }

    /// 清空缓存。
    pub fn clear(&self) {
        let mut inner = self.inner.lock().expect("TopCommitsCache lock poisoned");
        inner.commits.clear();
    }
}

impl Default for TopCommitsCache {
    fn default() -> Self {
        Self::new()
    }
}

/// MiniDetailsGetter：VcsShortCommitDetails 内存缓存（LRU 5000 条）。
///
/// 用 lru crate（轻量级，无 unsafe，current_thread tokio 友好）。
pub struct MiniDetailsGetter {
    cache: Mutex<LruCache<CommitId, VcsShortCommitDetails>>,
}

// L4 告警清理：VcsShortCommitDetails 缓存的读写路径（生产缓存接线走
// CommitDetailsGetter；mini details 数据源接线时移除）。
#[allow(dead_code)]
impl MiniDetailsGetter {
    /// 创建 MiniDetailsGetter，默认容量 5000 条。
    pub fn new() -> Self {
        Self::with_capacity(5000)
    }

    /// 创建指定容量的 MiniDetailsGetter。
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(capacity).unwrap_or(NonZeroUsize::new(1).unwrap()),
            )),
        }
    }

    /// 添加 short details（超限 LRU 淘汰）。
    pub fn add(&self, commit_id: CommitId, details: VcsShortCommitDetails) {
        let mut cache = self.cache.lock().expect("MiniDetailsGetter lock poisoned");
        cache.put(commit_id, details);
    }

    /// 获取 short details（LRU 命中）。
    pub fn get(&self, commit_id: &CommitId) -> Option<VcsShortCommitDetails> {
        let mut cache = self.cache.lock().expect("MiniDetailsGetter lock poisoned");
        cache.get(commit_id).cloned()
    }

    /// 缓存大小。
    pub fn len(&self) -> usize {
        let cache = self.cache.lock().expect("MiniDetailsGetter lock poisoned");
        cache.len()
    }

    /// 缓存是否为空。
    pub fn is_empty(&self) -> bool {
        let cache = self.cache.lock().expect("MiniDetailsGetter lock poisoned");
        cache.is_empty()
    }

    /// 清空缓存。
    pub fn clear(&self) {
        let mut cache = self.cache.lock().expect("MiniDetailsGetter lock poisoned");
        cache.clear();
    }
}

impl Default for MiniDetailsGetter {
    fn default() -> Self {
        Self::new()
    }
}

/// CommitDetailsGetter：VcsFullCommitDetails 缓存（LRU 100 条）。
///
/// 用 lru crate（轻量级，无 unsafe，current_thread tokio 友好）。
pub struct CommitDetailsGetter {
    cache: Mutex<LruCache<CommitId, VcsFullCommitDetails>>,
}

impl CommitDetailsGetter {
    /// 创建 CommitDetailsGetter，默认容量 100 条。
    pub fn new() -> Self {
        Self::with_capacity(100)
    }

    /// 创建指定容量的 CommitDetailsGetter。
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(capacity).unwrap_or(NonZeroUsize::new(1).unwrap()),
            )),
        }
    }

    /// 添加 full details（超限 LRU 淘汰）。
    pub fn add(&self, commit_id: CommitId, details: VcsFullCommitDetails) {
        let mut cache = self
            .cache
            .lock()
            .expect("CommitDetailsGetter lock poisoned");
        cache.put(commit_id, details);
    }

    /// 获取 full details（LRU 命中）。
    pub fn get(&self, commit_id: &CommitId) -> Option<VcsFullCommitDetails> {
        let mut cache = self
            .cache
            .lock()
            .expect("CommitDetailsGetter lock poisoned");
        cache.get(commit_id).cloned()
    }

    /// 缓存大小。
    pub fn len(&self) -> usize {
        let cache = self
            .cache
            .lock()
            .expect("CommitDetailsGetter lock poisoned");
        cache.len()
    }

    /// 缓存是否为空。
    // L4 告警清理：缓存观测（诊断端点接线时移除）。
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        let cache = self
            .cache
            .lock()
            .expect("CommitDetailsGetter lock poisoned");
        cache.is_empty()
    }

    /// 清空缓存。
    pub fn clear(&self) {
        let mut cache = self
            .cache
            .lock()
            .expect("CommitDetailsGetter lock poisoned");
        cache.clear();
    }
}

impl Default for CommitDetailsGetter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcslog::api::types::{
        CommitHash, TimedVcsCommit, VcsCommitMetadata, VcsFullCommitDetails, VcsRoot,
        VcsShortCommitDetails, VcsUser,
    };

    fn make_commit_id(hash: &str, repo: &str) -> CommitId {
        CommitId::new(CommitHash(hash.to_string()), VcsRoot(repo.to_string()))
    }

    fn make_short_details(hash: &str) -> VcsShortCommitDetails {
        VcsShortCommitDetails {
            commit: TimedVcsCommit::new(CommitHash(hash.to_string()), vec![], 1000),
            repo_id: VcsRoot("repo".to_string()),
            subject: format!("subject {}", hash),
            author: VcsUser {
                name: "Alice".to_string(),
                email: "alice@example.com".to_string(),
            },
            committer: VcsUser {
                name: "Alice".to_string(),
                email: "alice@example.com".to_string(),
            },
            author_time: 1000,
            commit_time: 1000,
        }
    }

    fn make_metadata(hash: &str) -> VcsCommitMetadata {
        VcsCommitMetadata {
            short: make_short_details(hash),
            full_message: format!("full message {}", hash),
        }
    }

    fn make_full_details(hash: &str) -> VcsFullCommitDetails {
        VcsFullCommitDetails {
            metadata: make_metadata(hash),
            changes: vec![],
        }
    }

    #[test]
    fn top_commits_cache_fifo_eviction() {
        // TopCommitsCache 环形缓冲 FIFO 淘汰
        let cache = TopCommitsCache::with_capacity(3);
        cache.add(make_metadata("c1"));
        cache.add(make_metadata("c2"));
        cache.add(make_metadata("c3"));
        assert_eq!(cache.len(), 3);

        // 超限淘汰 c1（FIFO）
        cache.add(make_metadata("c4"));
        assert_eq!(cache.len(), 3);
        let all = cache.get_all();
        assert_eq!(all.len(), 3);
        // c1 被淘汰，剩余 c2, c3, c4
        assert!(all.iter().all(|m| m.short.commit.id.as_str() != "c1"));
    }

    #[test]
    fn top_commits_cache_empty_and_clear() {
        let cache = TopCommitsCache::new();
        assert!(cache.is_empty());
        cache.add(make_metadata("c1"));
        assert!(!cache.is_empty());
        cache.clear();
        assert!(cache.is_empty());
    }

    #[test]
    fn mini_details_getter_lru_eviction() {
        // MiniDetailsGetter LRU 淘汰
        let getter = MiniDetailsGetter::with_capacity(2);
        let id1 = make_commit_id("c1", "repo");
        let id2 = make_commit_id("c2", "repo");
        let id3 = make_commit_id("c3", "repo");

        getter.add(id1.clone(), make_short_details("c1"));
        getter.add(id2.clone(), make_short_details("c2"));
        assert_eq!(getter.len(), 2);

        // 访问 id1（LRU 更新）
        assert!(getter.get(&id1).is_some());

        // 添加 id3，超限淘汰最久未用（id2）
        getter.add(id3.clone(), make_short_details("c3"));
        assert_eq!(getter.len(), 2);
        assert!(getter.get(&id2).is_none(), "id2 应被 LRU 淘汰");
        assert!(getter.get(&id1).is_some(), "id1 应保留（最近访问）");
        assert!(getter.get(&id3).is_some(), "id3 应保留");
    }

    #[test]
    fn commit_details_getter_lru_eviction() {
        let getter = CommitDetailsGetter::with_capacity(2);
        let id1 = make_commit_id("c1", "repo");
        let id2 = make_commit_id("c2", "repo");
        let id3 = make_commit_id("c3", "repo");

        getter.add(id1.clone(), make_full_details("c1"));
        getter.add(id2.clone(), make_full_details("c2"));

        // 添加 id3，超限淘汰 id1（LRU）
        getter.add(id3.clone(), make_full_details("c3"));
        assert_eq!(getter.len(), 2);
        assert!(getter.get(&id1).is_none(), "id1 应被 LRU 淘汰");
        assert!(getter.get(&id2).is_some());
        assert!(getter.get(&id3).is_some());
    }

    #[test]
    fn caches_clear() {
        let top = TopCommitsCache::new();
        let mini = MiniDetailsGetter::new();
        let full = CommitDetailsGetter::new();

        top.add(make_metadata("c1"));
        mini.add(make_commit_id("c1", "repo"), make_short_details("c1"));
        full.add(make_commit_id("c1", "repo"), make_full_details("c1"));

        top.clear();
        mini.clear();
        full.clear();

        assert!(top.is_empty());
        assert!(mini.is_empty());
        assert!(full.is_empty());
    }
}
