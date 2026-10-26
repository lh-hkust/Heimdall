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
/// ```
///
/// 每个 worktree 条目以 `worktree <path>` 开头，以空行结尾。
pub fn parse_worktree_list_porcelain(stdout: &str) -> Vec<GitWorktree> {
    let mut worktrees = Vec::new();
    let mut current_path: Option<String> = None;
    let mut current_head = String::new();
    let mut current_branch: Option<String> = None;
    let mut current_detached = false;
    let mut current_bare = false;

    let flush = |path: &Option<String>,
                 head: &str,
                 branch: &Option<String>,
                 detached: bool,
                 bare: bool,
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
                &mut worktrees,
            );
            current_path = None;
            current_head.clear();
            current_branch = None;
            current_detached = false;
            current_bare = false;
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
        }
        // 忽略 locked / prunable 等其他字段（spec A7 不识别 lock 状态）
    }
    // 处理最后一个 worktree（无空行结尾）
    flush(
        &current_path,
        &current_head,
        &current_branch,
        current_detached,
        current_bare,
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
    fn ignores_locked_prunable_fields() {
        let stdout = "worktree /home/user/locked\nHEAD abc1234567890abcdef1234567890abcdef1234\nbranch refs/heads/main\nlocked\nprunable\n";
        let worktrees = parse_worktree_list_porcelain(stdout);
        assert_eq!(worktrees.len(), 1);
        assert_eq!(worktrees[0].path, "/home/user/locked");
    }
}
