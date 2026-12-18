//! 3.4.2 Git Log 集成——GitLogIndexer（仅内存缓存，D4 决策）
//!
//! GitLogIndexer 实现"全量 hash 流式加载 + 内存缓存"（复用 vcslog TopCommitsCache），
//! 不实现持久化索引（D4 决策：持久化推迟到 3.3.4-b SQLite 子 change）。
//!
//! # 职责
//!
//! - `read_all_hashes`：`git log --all --format=%H` **非流式（后置）**读取全部 hash，回调 consumer
//! - 增量基准点：比对已缓存 hash 集合，只处理新增
//!
//! # 实现现状（审计 L-13 修正）
//!
//! **当前实现是非流式的**：`run_utf8` 一次性 `read_to_end`，10 万 commit ≈ 4.1MB 单次字符串驻留。
//! 文档历史上写"流式读取"与实现不符（A9 验收失真）。流式改造（复用 `spawn_log_stream` 的
//! 字节流模式）随后台索引（D4 后置 / A18 blocked）一并推迟，不在本 change 范围内。
//!
//! # D4 决策
//!
//! - 仅内存缓存（复用 vcslog `TopCommitsCache`），不持久化
//! - Heimdall 目标用户非 Linux kernel 级仓库，流式加载 + 内存缓存已覆盖 95% 场景
//! - 持久化索引（SQLite）推迟到 3.3.4-b 后置子 change
//!
//! # P0 约束
//!
//! - **所有 spawn 路径设 `CREATE_NO_WINDOW`**（Windows）
//! - **`run_utf8` 须读 `out.success`** 而非假设 exit 0
//! - **stderr 与 stdout 分离**：只解析 stdout
//! - **空仓库返回空 Vec（非 error）**：识别 stderr "does not have any commits yet"

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use crate::error::{AppError, AppResult};
use crate::process::GitExecutor;
use crate::vcslog::api::types::CommitHash;
use crate::vcslog::TopCommitsCache;

/// GitLogIndexer：全量 hash 加载 + 内存缓存（D4 决策）。
///
/// # 设计
///
/// - `read_all_hashes`：`git log --all --format=%H` **非流式（后置）**读取全部 hash，回调 consumer
/// - 内存缓存：复用 `TopCommitsCache`（环形缓冲 N=1000），不持久化
/// - 增量基准点：比对已缓存 hash 集合，只处理新增
pub struct GitLogIndexer {
    /// 命令执行器（具体类型：log --all --format=%H 用 run_utf8 固有方法）
    runner: Arc<GitExecutor>,
    /// 内存缓存（复用 vcslog TopCommitsCache，D4 决策）
    // L4 告警清理：仅 cached_hashes（观测/测试路径）读取；生产 read_all_hashes
    // 直读 git。增量基准接线时移除。
    #[allow(dead_code)]
    top_commits_cache: Arc<TopCommitsCache>,
}

impl GitLogIndexer {
    /// 创建 GitLogIndexer。
    pub fn new(runner: Arc<GitExecutor>, top_commits_cache: Arc<TopCommitsCache>) -> Self {
        Self {
            runner,
            top_commits_cache,
        }
    }

    /// 全量 hash 流式读取（`git log --all --format=%H`），回调 consumer。
    ///
    /// # P0 约束
    ///
    /// - **空仓库返回空 Vec（非 error）**：识别 stderr "does not have any commits yet"
    /// - **`run_utf8` 须读 `out.success`**：非零退出码 + stderr "does not have any commits yet" 返回空
    /// - **stderr 与 stdout 分离**：只解析 stdout
    pub async fn read_all_hashes(
        &self,
        repo_root: &Path,
        mut consumer: Box<dyn FnMut(CommitHash) + Send + Sync>,
    ) -> AppResult<()> {
        let out = self
            .runner
            .run_utf8(repo_root, &["log", "--all", "--format=%H"], false)
            .await?;
        // 审计 R2-04：截断的全量 hash 列表会静默丢 commit，必须显式失败。
        if out.stdout_truncated {
            return Err(AppError::payload_too_large(
                "git log --all 输出超过 32MB 上限，已截断，无法构建完整索引",
            ));
        }
        // P0 约束：空仓库返回空 Vec（非 error）
        // git log 在无 commit 仓库返回非零退出码 + stderr "does not have any commits yet"
        if !out.success {
            if out.stderr.contains("does not have any commits yet")
                || out.stderr.contains("unknown revision")
            {
                return Ok(());
            }
            return Err(AppError::git_error(format!(
                "git log --all 失败: {}",
                out.stderr
            )));
        }
        // 只解析 stdout（stderr 与 stdout 分离）
        for line in out.stdout.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            consumer(CommitHash(line.to_string()));
        }
        Ok(())
    }

    /// 增量更新：比对已缓存 hash 集合，只处理新增。
    ///
    /// 获取已缓存 hash 集合（从 TopCommitsCache 提取）。
    // L4 告警清理：增量基准观测（仅单测消费），增量索引接线时移除。
    #[allow(dead_code)]
    pub fn cached_hashes(&self) -> HashSet<String> {
        self.top_commits_cache
            .get_all()
            .into_iter()
            .map(|m| m.short.commit.id.0.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cached_hashes_empty() {
        let runner = Arc::new(GitExecutor::new());
        let cache = Arc::new(TopCommitsCache::new());
        let indexer = GitLogIndexer::new(runner, cache);
        let hashes = indexer.cached_hashes();
        assert!(hashes.is_empty(), "空缓存应返回空 HashSet");
    }

    #[test]
    fn test_cached_hashes_non_empty() {
        use crate::vcslog::api::types::{
            TimedVcsCommit, VcsCommitMetadata, VcsRoot, VcsShortCommitDetails, VcsUser,
        };
        let runner = Arc::new(GitExecutor::new());
        let cache = Arc::new(TopCommitsCache::new());
        let user = VcsUser {
            name: "Alice".to_string(),
            email: "alice@example.com".to_string(),
        };
        cache.add(VcsCommitMetadata {
            short: VcsShortCommitDetails {
                commit: TimedVcsCommit::new(CommitHash("abc123".to_string()), vec![], 1000),
                repo_id: VcsRoot("repo".to_string()),
                subject: "subject".to_string(),
                author: user.clone(),
                committer: user,
                author_time: 1000,
                commit_time: 1000,
            },
            full_message: "full".to_string(),
        });
        let indexer = GitLogIndexer::new(runner, cache);
        let hashes = indexer.cached_hashes();
        assert_eq!(hashes.len(), 1);
        assert!(hashes.contains("abc123"));
    }

    // 审计 L-12：原 `test_incremental_hashes_filtering` 在测试内手写过滤逻辑、
    // 生产端没有对应函数，属恒真断言（剥离生产代码仍全绿），已删除。
    // 增量索引随后台索引（A18 blocked / D4 后置）一并推迟，届时需抽生产函数再补测试。
}
