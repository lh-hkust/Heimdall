//! GitWorktree 识别（git-repo-model change §Requirement: Worktree Recognition）
//!
//! 对齐 Rebased `GitWorktree` / `GitWorktreeManager`（git4idea/README.md §2.1.4）。
//! 仅识别既有 worktree（通过 `git worktree list --porcelain` 解析），
//! 不实现 add/remove 操作（spec A7.1：操作 UI 留给 3.4.4）。
//!
//! ## 设计约束
//!
//! - **纯数据模型 + 解析函数**（spec §Crate 间依赖）：不依赖 `git-repo` /
//!   `git-discovery` / `git-remote`，避免循环依赖。
//! - **零外部 git 命令调用**：本 crate 仅做字符串解析，不 fork git 子进程；
//!   git 子进程调用由 `GitExecutor`（backend crate）负责，本 crate 提供
//!   `parse_worktree_list_porcelain(stdout)` 解析函数供 backend 调用（D9）。

use serde::{Deserialize, Serialize};

/// Git worktree 条目（对齐 Rebased `GitWorktree`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitWorktree {
    /// worktree 工作目录（canonical 路径）
    pub path: String,
    /// 当前 HEAD commit hash
    pub head: String,
    /// 分支名（detached HEAD 时为 None）
    pub branch: Option<String>,
    /// 是否为 bare 仓库
    pub bare: bool,
    /// 是否已锁定（`git worktree lock`，porcelain 输出 `locked` 或 `locked <reason>`）
    pub locked: bool,
    /// 是否为 prune 候选（porcelain 输出 `prunable` 或 `prunable <reason>`）
    pub prunable: bool,
}

/// 解析 `git worktree list --porcelain` 输出为 `Vec<GitWorktree>`。
///
/// # 输入格式（`git worktree list --porcelain`）
///
/// ```text
/// worktree /path/to/main
/// HEAD abc1234567890abcdef1234567890abcdef1234
/// branch refs/heads/main
///
/// worktree /path/to/linked
/// HEAD def1234567890abcdef1234567890abcdef1234
/// branch refs/heads/feature
///
/// worktree /path/to/detached
/// HEAD 1234567890abcdef1234567890abcdef1234567
/// detached
///
/// worktree /path/to/locked
/// HEAD 1234567890abcdef1234567890abcdef1234567
/// branch refs/heads/locked-branch
/// locked
///
/// worktree /path/to/prunable
/// HEAD 1234567890abcdef1234567890abcdef1234567
/// branch refs/heads/gone
/// prunable gitdir file points to non-existent location
/// ```
///
/// 每个 worktree 条目以 `worktree <path>` 开头，以空行结尾。
///
/// `locked` / `prunable` 行均可能带原因后缀（`locked <reason>` / `prunable <reason>`），
/// R3 D-R3-2 起两者都被解析并置位（旧实现仅注释「忽略」导致前端锁定状态恒 false）。
pub fn parse_worktree_list_porcelain(stdout: &str) -> Vec<GitWorktree> {
    let mut worktrees = Vec::new();
    let mut current_path: Option<String> = None;
    let mut current_head = String::new();
    let mut current_branch: Option<String> = None;
    let mut current_detached = false;
    let mut current_bare = false;
    let mut current_locked = false;
    let mut current_prunable = false;

    let flush = |path: &Option<String>,
                 head: &str,
                 branch: &Option<String>,
                 detached: bool,
                 bare: bool,
                 locked: bool,
                 prunable: bool,
                 worktrees: &mut Vec<GitWorktree>| {
        if let Some(p) = path {
            worktrees.push(GitWorktree {
                path: p.clone(),
                head: head.to_string(),
                branch: if detached {
                    None
                } else {
                    branch.clone()
                },
                bare,
                locked,
                prunable,
            });
        }
    };

    for line in stdout.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            // worktree 条目结束
            flush(
                &current_path,
                &current_head,
                &current_branch,
                current_detached,
                current_bare,
                current_locked,
                current_prunable,
                &mut worktrees,
            );
            current_path = None;
            current_head.clear();
            current_branch = None;
            current_detached = false;
            current_bare = false;
            current_locked = false;
            current_prunable = false;
            continue;
        }
        if let Some(p) = line.strip_prefix("worktree ") {
            current_path = Some(p.to_string());
        } else if let Some(h) = line.strip_prefix("HEAD ") {
            current_head = h.to_string();
        } else if let Some(b) = line.strip_prefix("branch ") {
            // branch refs/heads/main → main
            current_branch = b
                .strip_prefix("refs/heads/")
                .map(|s| s.to_string())
                .or_else(|| Some(b.to_string()));
        } else if line == "detached" {
            current_detached = true;
        } else if line == "bare" {
            current_bare = true;
        } else if line == "locked" || line.starts_with("locked ") {
            // porcelain: `locked`（无原因）或 `locked <reason>`
            current_locked = true;
        } else if line == "prunable" || line.starts_with("prunable ") {
            // porcelain: `prunable`（无原因）或 `prunable <reason>`
            current_prunable = true;
        }
    }
    // 处理最后一个 worktree（无空行结尾）
    flush(
        &current_path,
        &current_head,
        &current_branch,
        current_detached,
        current_bare,
        current_locked,
        current_prunable,
        &mut worktrees,
    );

    worktrees
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_worktree() {
        let stdout = "worktree /home/user/main\nHEAD abc1234567890abcdef1234567890abcdef1234\nbranch refs/heads/main\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 1);
        assert_eq!(worktrees[0].path, "/home/user/main");
        assert_eq!(worktrees[0].head, "abc1234567890abcdef1234567890abcdef1234");
        assert_eq!(worktrees[0].branch, Some("main".to_string()));
        assert!(!worktrees[0].bare);
    }

    #[test]
    fn parses_detached_worktree() {
        let stdout = "worktree /home/user/detached\nHEAD 1234567890abcdef1234567890abcdef1234567\ndetached\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 1);
        assert_eq!(worktrees[0].branch, None);
    }

    #[test]
    fn parses_bare_worktree() {
        let stdout = "worktree /home/user/bare.git\nbare\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 1);
        assert!(worktrees[0].bare);
    }

    #[test]
    fn parses_multiple_worktrees() {
        let stdout = "worktree /home/user/main\nHEAD abc1234567890abcdef1234567890abcdef1234\nbranch refs/heads/main\n\nworktree /home/user/linked\nHEAD def1234567890abcdef1234567890abcdef1234\nbranch refs/heads/feature\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 2);
        assert_eq!(worktrees[0].path, "/home/user/main");
        assert_eq!(worktrees[1].path, "/home/user/linked");
    }

    #[test]
    fn parses_empty_output() {
        let worktrees = parse_worktree_list_porcelain("");
        assert!(worktrees.is_empty());
    }

    #[test]
    fn parses_locked_worktree() {
        let stdout = "worktree /home/user/locked\nHEAD abc1234567890abcdef1234567890abcdef1234\nbranch refs/heads/main\nlocked\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 1);
        assert!(worktrees[0].locked, "R3 D-R3-2: `locked` 行应置 locked=true");
        assert!(!worktrees[0].prunable);
    }

    #[test]
    fn parses_prunable_worktree() {
        let stdout = "worktree /home/user/prunable\nHEAD abc1234567890abcdef1234567890abcdef1234\nbranch refs/heads/main\nprunable\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 1);
        assert!(worktrees[0].prunable, "R3 D-R3-2: `prunable` 行应置 prunable=true");
        assert!(!worktrees[0].locked);
    }

    #[test]
    fn parses_locked_with_reason() {
        let stdout = "worktree /home/user/locked\nHEAD abc1234567890abcdef1234567890abcdef1234\nbranch refs/heads/main\nlocked reason\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 1);
        assert!(
            worktrees[0].locked,
            "R3 D-R3-2: `locked <reason>` 行应置 locked=true"
        );
    }

    #[test]
    fn parses_prunable_with_reason() {
        let stdout = "worktree /home/user/prunable\nHEAD abc1234567890abcdef1234567890abcdef1234\nbranch refs/heads/main\nprunable gitdir file points to non-existent location\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 1);
        assert!(
            worktrees[0].prunable,
            "R3 D-R3-2: `prunable <reason>` 行应置 prunable=true"
        );
    }

    #[test]
    fn locked_prunable_do_not_leak_across_entries() {
        let stdout = "worktree /home/user/locked\nHEAD abc1234567890abcdef1234567890abcdef1234\nbranch refs/heads/main\nlocked\n\nworktree /home/user/normal\nHEAD def1234567890abcdef1234567890abcdef1234\nbranch refs/heads/feature\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 2);
        assert!(worktrees[0].locked);
        assert!(
            !worktrees[1].locked && !worktrees[1].prunable,
            "R3 D-R3-2: locked/prunable 状态不应跨条目泄漏"
        );
    }

    #[test]
    fn parses_bare_and_detached_flags() {
        // R3 D-R3-3: bare 条目不应同时表现为 detached（porcelain 中 bare 条目不输出 branch）
        let stdout = "worktree /home/user/bare.git\nHEAD abc1234567890abcdef1234567890abcdef1234\nbare\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 1);
        assert!(worktrees[0].bare);
        assert!(!worktrees[0].locked);
        assert!(!worktrees[0].prunable);
    }
}
