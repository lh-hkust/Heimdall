//! 3.3.4-a VcsLog 框架——VcsLogFilterer（过滤两层降级 Memory → VCS）
//!
//! 两层降级触发条件（对齐 D8 决策）：
//! - Memory 阶段触发：TopCommitsCache 非空 + filter 仅含 Memory 可处理的类型（Branch/Author/Date/Hash）
//! - Memory miss → VCS：TopCommitsCache 查询无结果 OR filter 含 Text/Structure/Parent/Range
//!   OR commit 数 > TopCommitsCache 容量（1000）
//! - VCS 阶段：调 provider.get_commits_matching_filter 下推到 VCS 命令（3.4.2 实现）
//!
//! FilterKind 性能分层：Memory → Vcs（Index 后置到 3.3.4-b）。
//!
//! 过滤组合语义（对齐 D8 决策）：
//! - 多类过滤 AND 组合（Branch=main AND Author=alice）
//! - 同类多值 OR 组合（Branch=[main, dev] = main OR dev）
//! - Range filter 与其他 filter AND 组合

use std::sync::Arc;

use crate::vcslog::api::types::{CommitHash, VcsLogFilter, VcsShortCommitDetails};
use crate::vcslog::api::FilterKind;
use crate::vcslog::data::cache::TopCommitsCache;

/// 过滤执行结果（含降级路径标记）。
#[derive(Debug, Clone)]
pub struct FilterResult {
    pub matching_hashes: Vec<CommitHash>,
    pub filter_kind: FilterKind,
}

/// VcsLogFilterer：过滤执行器（两层降级 Memory → VCS）。
pub struct VcsLogFilterer {
    top_commits_cache: Arc<TopCommitsCache>,
}

impl VcsLogFilterer {
    // L4 告警清理：独占构造（生产走 new_shared 共享 AppState 缓存实例），
    // 独立实例接线时移除。
    #[allow(dead_code)]
    pub fn new(top_commits_cache: TopCommitsCache) -> Self {
        Self {
            top_commits_cache: Arc::new(top_commits_cache),
        }
    }

    /// 用 Arc 共享同一 TopCommitsCache 实例（AppState 中 filterer 与 API 写入点共享缓存）。
    pub fn new_shared(top_commits_cache: Arc<TopCommitsCache>) -> Self {
        Self { top_commits_cache }
    }

    /// 执行过滤（两层降级 Memory → VCS）。
    ///
    /// 降级触发条件（对齐 D8 决策）：
    /// - Memory 阶段触发：TopCommitsCache 非空 + filter 仅含 Memory 可处理的类型
    /// - Memory miss → VCS：TopCommitsCache 查询无结果 OR filter 含 Memory 无法处理的类型
    ///   OR commit 数 > TopCommitsCache 容量（1000）
    pub async fn filter_memory(&self, filter: &VcsLogFilter) -> FilterResult {
        // Memory 阶段触发条件检查
        if self.top_commits_cache.is_empty() {
            // TopCommitsCache 为空，直接降级到 VCS
            return FilterResult {
                matching_hashes: vec![],
                filter_kind: FilterKind::Vcs,
            };
        }

        // 检查 filter 是否含 Memory 无法处理的类型
        if Self::filter_requires_vcs(filter) {
            // filter 含 Text/Structure/Parent/Range，Memory 无法处理，降级到 VCS
            return FilterResult {
                matching_hashes: vec![],
                filter_kind: FilterKind::Vcs,
            };
        }

        // Memory 阶段：在 TopCommitsCache 中过滤
        let all_commits = self.top_commits_cache.get_all();
        if all_commits.len() > 1000 {
            // commit 数 > TopCommitsCache 容量，降级到 VCS
            return FilterResult {
                matching_hashes: vec![],
                filter_kind: FilterKind::Vcs,
            };
        }

        // 执行 Memory 阶段过滤（Branch/Author/Date/Hash）
        let matching_hashes: Vec<CommitHash> = all_commits
            .iter()
            .filter(|metadata| Self::matches_filter(&metadata.short, filter))
            .map(|metadata| metadata.short.commit.id.clone())
            .collect();

        FilterResult {
            matching_hashes,
            filter_kind: FilterKind::Memory,
        }
    }

    /// 检查 filter 是否含 Memory 无法处理的类型（Text/Structure/Parent/Range/Branch）。
    ///
    /// Branch filter Memory 无法处理（无 commit → refs 映射），降级到 VCS。
    fn filter_requires_vcs(filter: &VcsLogFilter) -> bool {
        filter.text.is_some()
            || !filter.structure.is_empty()
            || filter.parent.is_some()
            || filter.range.is_some()
            || !filter.branch.is_empty()
    }

    /// 检查 short details 是否匹配 filter（多类 AND，同类多值 OR）。
    ///
    /// 组合语义（对齐 D8 决策）：
    /// - 多类过滤 AND 组合（Branch=main AND Author=alice）
    /// - 同类多值 OR 组合（Branch=[main, dev] = main OR dev）
    fn matches_filter(details: &VcsShortCommitDetails, filter: &VcsLogFilter) -> bool {
        // Branch filter（多选 OR）：commit 的 ref 名称匹配任一 branch
        // 简化版：本提案不维护 commit → refs 映射，Branch filter 在 VCS 阶段处理
        // Memory 阶段仅处理 Author/Date/Hash
        if !filter.branch.is_empty() {
            // Branch filter 存在但 Memory 无法处理 → 不匹配（降级到 VCS）
            return false;
        }

        // Author filter（多选 OR）：author name 或 email 匹配任一
        if !filter.author.is_empty() {
            let author_matches = filter
                .author
                .iter()
                .any(|user| details.author.name == user.name || details.author.email == user.email);
            if !author_matches {
                return false;
            }
        }

        // Date filter（after/before 范围）
        if let Some(after) = filter.date_after {
            if details.commit.timestamp < after {
                return false;
            }
        }
        if let Some(before) = filter.date_before {
            if details.commit.timestamp > before {
                return false;
            }
        }

        // Hash filter（前缀匹配，OR）
        if !filter.hash.is_empty() {
            let hash_matches = filter
                .hash
                .iter()
                .any(|prefix| details.commit.id.as_str().starts_with(prefix));
            if !hash_matches {
                return false;
            }
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcslog::api::types::{
        CommitHash, TimedVcsCommit, VcsCommitMetadata, VcsLogFilter, VcsRoot,
        VcsShortCommitDetails, VcsUser,
    };

    fn make_short_details(hash: &str, timestamp: i64, author_name: &str) -> VcsShortCommitDetails {
        VcsShortCommitDetails {
            commit: TimedVcsCommit::new(CommitHash(hash.to_string()), vec![], timestamp),
            repo_id: VcsRoot("repo".to_string()),
            subject: format!("subject {}", hash),
            author: VcsUser {
                name: author_name.to_string(),
                email: format!("{}@example.com", author_name),
            },
            committer: VcsUser {
                name: author_name.to_string(),
                email: format!("{}@example.com", author_name),
            },
            author_time: timestamp,
            commit_time: timestamp,
        }
    }

    fn make_metadata(hash: &str, timestamp: i64, author_name: &str) -> VcsCommitMetadata {
        VcsCommitMetadata {
            short: make_short_details(hash, timestamp, author_name),
            full_message: format!("full message {}", hash),
        }
    }

    #[tokio::test]
    async fn filter_memory_empty_cache_degrades_to_vcs() {
        // TopCommitsCache 为空，直接降级到 VCS
        let cache = TopCommitsCache::new();
        let filterer = VcsLogFilterer::new(cache);
        let filter = VcsLogFilter::default();

        let result = filterer.filter_memory(&filter).await;
        assert_eq!(result.filter_kind, FilterKind::Vcs);
        assert!(result.matching_hashes.is_empty());
    }

    #[tokio::test]
    async fn filter_memory_text_filter_degrades_to_vcs() {
        // filter 含 Text，Memory 无法处理，降级到 VCS
        let cache = TopCommitsCache::new();
        cache.add(make_metadata("c1", 1000, "Alice"));
        let filterer = VcsLogFilterer::new(cache);

        let filter = VcsLogFilter {
            text: Some(crate::vcslog::api::types::TextFilter {
                pattern: "fix".to_string(),
                regex: false,
                case_sensitive: false,
            }),
            ..Default::default()
        };

        let result = filterer.filter_memory(&filter).await;
        assert_eq!(result.filter_kind, FilterKind::Vcs);
    }

    #[tokio::test]
    async fn filter_memory_author_filter_matches() {
        // Memory 阶段：Author filter 匹配
        let cache = TopCommitsCache::new();
        cache.add(make_metadata("c1", 1000, "Alice"));
        cache.add(make_metadata("c2", 2000, "Bob"));
        let filterer = VcsLogFilterer::new(cache);

        let filter = VcsLogFilter {
            author: vec![VcsUser {
                name: "Alice".to_string(),
                email: "alice@example.com".to_string(),
            }],
            ..Default::default()
        };

        let result = filterer.filter_memory(&filter).await;
        assert_eq!(result.filter_kind, FilterKind::Memory);
        assert_eq!(result.matching_hashes.len(), 1);
        assert_eq!(result.matching_hashes[0].as_str(), "c1");
    }

    #[tokio::test]
    async fn filter_memory_date_range_filter() {
        // Memory 阶段：Date range filter
        let cache = TopCommitsCache::new();
        cache.add(make_metadata("c1", 1000, "Alice"));
        cache.add(make_metadata("c2", 2000, "Bob"));
        cache.add(make_metadata("c3", 3000, "Alice"));
        let filterer = VcsLogFilterer::new(cache);

        let filter = VcsLogFilter {
            date_after: Some(1500),
            date_before: Some(2500),
            ..Default::default()
        };

        let result = filterer.filter_memory(&filter).await;
        assert_eq!(result.filter_kind, FilterKind::Memory);
        assert_eq!(result.matching_hashes.len(), 1);
        assert_eq!(result.matching_hashes[0].as_str(), "c2");
    }

    #[tokio::test]
    async fn filter_memory_hash_prefix_filter() {
        // Memory 阶段：Hash prefix filter（OR）
        let cache = TopCommitsCache::new();
        cache.add(make_metadata("abc123", 1000, "Alice"));
        cache.add(make_metadata("def456", 2000, "Bob"));
        cache.add(make_metadata("abc789", 3000, "Alice"));
        let filterer = VcsLogFilterer::new(cache);

        let filter = VcsLogFilter {
            hash: vec!["abc".to_string()],
            ..Default::default()
        };

        let result = filterer.filter_memory(&filter).await;
        assert_eq!(result.filter_kind, FilterKind::Memory);
        assert_eq!(result.matching_hashes.len(), 2); // abc123 + abc789
    }

    #[tokio::test]
    async fn filter_memory_branch_filter_degrades_to_vcs() {
        // Branch filter Memory 无法处理（无 commit → refs 映射），降级到 VCS
        let cache = TopCommitsCache::new();
        cache.add(make_metadata("c1", 1000, "Alice"));
        let filterer = VcsLogFilterer::new(cache);

        let filter = VcsLogFilter {
            branch: vec!["main".to_string()],
            ..Default::default()
        };

        let result = filterer.filter_memory(&filter).await;
        assert_eq!(result.filter_kind, FilterKind::Vcs);
    }

    #[tokio::test]
    async fn filter_memory_multiple_filters_and_combination() {
        // 多类过滤 AND 组合：Author=Alice AND Date range
        let cache = TopCommitsCache::new();
        cache.add(make_metadata("c1", 1000, "Alice")); // 匹配 Author 但 Date 不在范围
        cache.add(make_metadata("c2", 2000, "Alice")); // 匹配 Author + Date
        cache.add(make_metadata("c3", 2000, "Bob")); // 匹配 Date 但不匹配 Author
        let filterer = VcsLogFilterer::new(cache);

        let filter = VcsLogFilter {
            author: vec![VcsUser {
                name: "Alice".to_string(),
                email: "alice@example.com".to_string(),
            }],
            date_after: Some(1500),
            date_before: Some(2500),
            ..Default::default()
        };

        let result = filterer.filter_memory(&filter).await;
        assert_eq!(result.filter_kind, FilterKind::Memory);
        assert_eq!(result.matching_hashes.len(), 1); // 仅 c2 匹配（Author=Alice AND Date in [1500, 2500]）
        assert_eq!(result.matching_hashes[0].as_str(), "c2");
    }
}
