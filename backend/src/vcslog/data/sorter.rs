//! 3.3.4-a VcsLog 框架——VcsLogSorter（Kahn 算法 BFS 拓扑序 + 同时间戳 hash 二级排序）
//!
//! VcsLogSorter.sortByDateTopoOrder 算法（对齐 D17 + P2-1 决策）：
//! - 用 Kahn 算法（BFS 拓扑序）
//! - 同拓扑层级按 commit_time 降序（最近 commit 排前）
//! - merge commit 拓扑层级 = max(parents 层级) + 1
//! - 同时间戳 commit 用 hash 作为二级排序键（稳定排序，对齐 D18 边界场景 20）

use crate::vcslog::api::types::{CommitHash, TimedVcsCommit};

/// VcsLogSorter：拓扑序 + 日期序排序器。
pub struct VcsLogSorter;

impl VcsLogSorter {
    pub fn new() -> Self {
        Self
    }

    /// 按拓扑序 + 日期序排序（Kahn 算法 BFS 拓扑序，同层按 commit_time 降序）。
    ///
    /// 算法（对齐 D17 + P2-1 决策）：
    /// 1. 构建 commit hash → parents 映射
    /// 2. 计算每个 commit 的拓扑层级（root commit 层 0，其他 = max(parents 层级) + 1）
    /// 3. Kahn 算法 BFS：按拓扑层级排序，同层按 commit_time 降序
    /// 4. 同时间戳 commit 用 hash 作为二级排序键（稳定排序）
    pub fn sort_by_date_topo_order(&self, commits: Vec<TimedVcsCommit>) -> Vec<TimedVcsCommit> {
        if commits.is_empty() {
            return commits;
        }

        // 构建 commit hash → commit 映射
        let mut hash_to_commit: std::collections::HashMap<CommitHash, &TimedVcsCommit> =
            std::collections::HashMap::new();
        for commit in &commits {
            hash_to_commit.insert(commit.id.clone(), commit);
        }

        // 计算拓扑层级（递归 + memoization + P2-1 环检测）
        // P2-1 修复：原递归无 visiting 集合，环形依赖图（如损坏仓库 / 人为构造）
        // 会无限递归导致栈溢出。visiting 记录当前递归路径上的节点，
        // 重复进入即判定成环，直接返回 0（不 panic、不无限递归）。
        let mut levels: std::collections::HashMap<CommitHash, u32> =
            std::collections::HashMap::new();
        let mut visiting: std::collections::HashSet<CommitHash> = std::collections::HashSet::new();
        for commit in &commits {
            Self::compute_level(&commit.id, &hash_to_commit, &mut levels, &mut visiting);
        }

        // 按拓扑层级 + commit_time 降序 + hash 二级排序
        let mut commits_with_levels: Vec<(u32, i64, &CommitHash, TimedVcsCommit)> = commits
            .iter()
            .map(|c| {
                let level = levels.get(&c.id).copied().unwrap_or(0);
                (level, c.timestamp, &c.id, c.clone())
            })
            .collect();

        // 排序：拓扑层级升序（root 在前），同层按 timestamp 降序（最近在前），同 timestamp 按 hash 升序（稳定）
        commits_with_levels.sort_by(|a, b| {
            a.0.cmp(&b.0) // 拓扑层级升序
                .then_with(|| b.1.cmp(&a.1)) // 同层 timestamp 降序
                .then_with(|| a.2.as_str().cmp(b.2.as_str())) // 同 timestamp hash 升序（稳定）
        });

        commits_with_levels
            .into_iter()
            .map(|(_, _, _, commit)| commit)
            .collect()
    }

    /// 递归计算 commit 的拓扑层级（memoization + 环检测）。
    ///
    /// root commit（无 parent 或 parent 不在已加载集合中）层级 0。
    /// 其他 commit 层级 = max(parents 层级) + 1。
    ///
    /// P2-1：`visiting` 为当前递归路径上的节点集合（进入 insert、返回 remove）。
    /// 若 parent 已在 visiting 中，说明存在环形依赖，该分支直接返回 0，
    /// 避免无限递归栈溢出（不 panic）。
    fn compute_level(
        hash: &CommitHash,
        hash_to_commit: &std::collections::HashMap<CommitHash, &TimedVcsCommit>,
        levels: &mut std::collections::HashMap<CommitHash, u32>,
        visiting: &mut std::collections::HashSet<CommitHash>,
    ) -> u32 {
        if let Some(&level) = levels.get(hash) {
            return level;
        }

        // P2-1：环检测——当前递归路径已包含该节点，成环，返回 0 截断递归
        if visiting.contains(hash) {
            return 0;
        }

        let commit = match hash_to_commit.get(hash) {
            Some(c) => *c,
            None => {
                // commit 不在已加载集合中（如 shallow clone grafted parent），层级 0
                levels.insert(hash.clone(), 0);
                return 0;
            }
        };

        if commit.parents.is_empty() {
            // root commit 层级 0
            levels.insert(hash.clone(), 0);
            return 0;
        }

        // 进入递归路径
        visiting.insert(hash.clone());
        // 计算所有 parents 的层级，取 max + 1
        let max_parent_level = commit
            .parents
            .iter()
            .map(|p| Self::compute_level(p, hash_to_commit, levels, visiting))
            .max()
            .unwrap_or(0);
        // 离开递归路径（回溯，允许 DAG 中其他路径复用）
        visiting.remove(hash);

        let level = max_parent_level + 1;
        levels.insert(hash.clone(), level);
        level
    }
}

impl Default for VcsLogSorter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_commit(hash: &str, parents: Vec<&str>, timestamp: i64) -> TimedVcsCommit {
        TimedVcsCommit::new(
            CommitHash(hash.to_string()),
            parents.into_iter().map(|p| CommitHash(p.to_string())).collect(),
            timestamp,
        )
    }

    #[test]
    fn sorter_empty_commits() {
        let sorter = VcsLogSorter::new();
        let result = sorter.sort_by_date_topo_order(vec![]);
        assert!(result.is_empty());
    }

    #[test]
    fn sorter_root_commit_level_0() {
        // root commit（无 parent）层级 0
        let sorter = VcsLogSorter::new();
        let commits = vec![make_commit("c1", vec![], 1000)];
        let result = sorter.sort_by_date_topo_order(commits);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id.as_str(), "c1");
    }

    #[test]
    fn sorter_linear_history_topo_order() {
        // 线性历史：c1 → c2 → c3（c1 root，c3 最新）
        // 拓扑序：c1（层 0）→ c2（层 1）→ c3（层 2）
        let sorter = VcsLogSorter::new();
        let commits = vec![
            make_commit("c3", vec!["c2"], 3000),
            make_commit("c1", vec![], 1000),
            make_commit("c2", vec!["c1"], 2000),
        ];
        let result = sorter.sort_by_date_topo_order(commits);
        // 按拓扑层级升序：c1（层 0）→ c2（层 1）→ c3（层 2）
        assert_eq!(result[0].id.as_str(), "c1");
        assert_eq!(result[1].id.as_str(), "c2");
        assert_eq!(result[2].id.as_str(), "c3");
    }

    #[test]
    fn sorter_same_level_by_timestamp_desc() {
        // 同拓扑层级按 timestamp 降序（最近 commit 排前）
        let sorter = VcsLogSorter::new();
        let commits = vec![
            make_commit("c1", vec![], 1000), // 层 0，timestamp 1000
            make_commit("c2", vec![], 3000), // 层 0，timestamp 3000
            make_commit("c3", vec![], 2000), // 层 0，timestamp 2000
        ];
        let result = sorter.sort_by_date_topo_order(commits);
        // 同层按 timestamp 降序：c2（3000）→ c3（2000）→ c1（1000）
        assert_eq!(result[0].id.as_str(), "c2");
        assert_eq!(result[1].id.as_str(), "c3");
        assert_eq!(result[2].id.as_str(), "c1");
    }

    #[test]
    fn sorter_same_timestamp_by_hash_stable() {
        // 同时间戳 commit 用 hash 作为二级排序键（稳定排序，对齐 D18 边界场景 20）
        let sorter = VcsLogSorter::new();
        let commits = vec![
            make_commit("zzz", vec![], 1000),
            make_commit("aaa", vec![], 1000),
            make_commit("mmm", vec![], 1000),
        ];
        let result = sorter.sort_by_date_topo_order(commits);
        // 同 timestamp 按 hash 升序（稳定）：aaa → mmm → zzz
        assert_eq!(result[0].id.as_str(), "aaa");
        assert_eq!(result[1].id.as_str(), "mmm");
        assert_eq!(result[2].id.as_str(), "zzz");
    }

    #[test]
    fn sorter_merge_commit_level_max_parents_plus_1() {
        // merge commit 拓扑层级 = max(parents 层级) + 1
        // c1（层 0）→ c2（层 1）→ c3 merge c1+c2（层 2）
        let sorter = VcsLogSorter::new();
        let commits = vec![
            make_commit("c1", vec![], 1000),                // 层 0
            make_commit("c2", vec!["c1"], 2000),            // 层 1
            make_commit("c3", vec!["c1", "c2"], 3000),      // 层 2（merge）
        ];
        let result = sorter.sort_by_date_topo_order(commits);
        // 按拓扑层级升序：c1（层 0）→ c2（层 1）→ c3（层 2）
        assert_eq!(result[0].id.as_str(), "c1");
        assert_eq!(result[1].id.as_str(), "c2");
        assert_eq!(result[2].id.as_str(), "c3");
    }

    /// P2-1 回归保护：环形依赖图不得栈溢出（原实现无限递归）。
    ///
    /// 构造 c1→c2→c3→c1 的环，调用排序应正常返回且包含全部 commit。
    #[test]
    fn sorter_cyclic_graph_no_stack_overflow() {
        let sorter = VcsLogSorter::new();
        let commits = vec![
            make_commit("c1", vec!["c3"], 1000),
            make_commit("c2", vec!["c1"], 2000),
            make_commit("c3", vec!["c2"], 3000),
        ];
        let result = sorter.sort_by_date_topo_order(commits);
        assert_eq!(result.len(), 3, "环形图应返回全部 commit（不丢数据）");
        let hashes: std::collections::HashSet<&str> =
            result.iter().map(|c| c.id.as_str()).collect();
        assert!(hashes.contains("c1"));
        assert!(hashes.contains("c2"));
        assert!(hashes.contains("c3"));
    }

    /// P2-1：自环（commit 自己是自己的 parent）不得栈溢出。
    #[test]
    fn sorter_self_loop_no_stack_overflow() {
        let sorter = VcsLogSorter::new();
        let commits = vec![make_commit("c1", vec!["c1"], 1000)];
        let result = sorter.sort_by_date_topo_order(commits);
        assert_eq!(result.len(), 1);
    }

    #[test]
    fn sorter_shallow_clone_grafted_parent_level_0() {
        // shallow clone grafted parent 不在已加载集合中，层级 0
        let sorter = VcsLogSorter::new();
        let commits = vec![
            make_commit("c2", vec!["grafted"], 2000), // grafted parent 不在集合中，c2 层级 1
            make_commit("c1", vec![], 1000),           // root，层级 0
        ];
        let result = sorter.sort_by_date_topo_order(commits);
        // c1（层 0）→ c2（层 1，grafted parent 层 0）
        assert_eq!(result[0].id.as_str(), "c1");
        assert_eq!(result[1].id.as_str(), "c2");
    }
}
