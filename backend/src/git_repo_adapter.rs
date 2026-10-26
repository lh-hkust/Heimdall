//! GitCommandRunner adapter —— 将 backend 的 `GitExecutor` 适配为
//! `git_repo::GitCommandRunner` trait（D9：避免循环依赖）。
//!
//! `git-repo` crate 不能依赖 `backend`（backend 依赖 git-repo，会循环），
//! 通过 trait 抽象解耦：`GitRepository` 持有 `Arc<dyn GitCommandRunner>`，
//! backend 实现 `impl GitCommandRunner for GitExecutor`。

use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::error::AppResult;
use crate::process::GitExecutor;

#[async_trait]
impl git_repo::GitCommandRunner for GitExecutor {
    async fn rev_parse_show_toplevel(&self, cwd: &Path) -> Result<PathBuf, String> {
        let out = self
            .run_utf8(cwd, &["rev-parse", "--show-toplevel"], false)
            .await
            .map_err(|e| e.message().to_string())?;
        if !out.success {
            return Err(format!(
                "git rev-parse --show-toplevel 失败: {}",
                out.stderr.trim()
            ));
        }
        let p = out.stdout.trim();
        if p.is_empty() {
            return Err("git rev-parse --show-toplevel 返回空".to_string());
        }
        Ok(PathBuf::from(p))
    }

    async fn rev_parse_absolute_gitdir(&self, cwd: &Path) -> Result<PathBuf, String> {
        let out = self
            .run_utf8(cwd, &["rev-parse", "--absolute-git-dir"], false)
            .await
            .map_err(|e| e.message().to_string())?;
        if !out.success {
            return Err(format!(
                "git rev-parse --absolute-git-dir 失败: {}",
                out.stderr.trim()
            ));
        }
        let p = out.stdout.trim();
        if p.is_empty() {
            return Err("git rev-parse --absolute-git-dir 返回空".to_string());
        }
        Ok(PathBuf::from(p))
    }

    async fn symbolic_ref_short_head(&self, cwd: &Path) -> Result<String, String> {
        let out = self
            .run_utf8(cwd, &["symbolic-ref", "--short", "HEAD"], false)
            .await
            .map_err(|e| e.message().to_string())?;
        if !out.success {
            return Err(format!(
                "git symbolic-ref --short HEAD 失败（可能 detached HEAD）: {}",
                out.stderr.trim()
            ));
        }
        let branch = out.stdout.trim().to_string();
        if branch.is_empty() || branch == "HEAD" {
            return Err("detached HEAD（无当前分支）".to_string());
        }
        Ok(branch)
    }

    async fn rev_parse_head(&self, cwd: &Path) -> Result<String, String> {
        let out = self
            .run_utf8(cwd, &["rev-parse", "HEAD"], false)
            .await
            .map_err(|e| e.message().to_string())?;
        if !out.success {
            return Err(format!("git rev-parse HEAD 失败: {}", out.stderr.trim()));
        }
        let h = out.stdout.trim().to_string();
        if h.is_empty() {
            return Err("git rev-parse HEAD 返回空".to_string());
        }
        Ok(h)
    }

    async fn remote_v(&self, cwd: &Path) -> Result<String, String> {
        let out = self
            .run_utf8(cwd, &["remote", "-v"], false)
            .await
            .map_err(|e| e.message().to_string())?;
        if !out.success {
            return Err(format!("git remote -v 失败: {}", out.stderr.trim()));
        }
        Ok(out.stdout)
    }

    async fn worktree_list_porcelain(&self, cwd: &Path) -> Result<String, String> {
        let out = self
            .run_utf8(cwd, &["worktree", "list", "--porcelain"], false)
            .await
            .map_err(|e| e.message().to_string())?;
        if !out.success {
            return Err(format!(
                "git worktree list --porcelain 失败: {}",
                out.stderr.trim()
            ));
        }
        Ok(out.stdout)
    }
}

/// 刷新单个 GitRepository 的状态（D8：失败不重试 + 保留旧 state）。
///
/// 调用 `GitRepository::refresh_state`，失败时记录 warning 日志，
/// 不向上传播错误（best-effort 刷新）。
pub async fn refresh_repo_state(
    repo: &std::sync::Arc<tokio::sync::Mutex<git_repo::GitRepository>>,
    runner: &dyn git_repo::GitCommandRunner,
) {
    let mut guard = match repo.lock().await {
        g => g,
    };
    if let Err(e) = guard.refresh_state(runner).await {
        eprintln!(
            "warning: refresh_repo_state 失败: {}（D8 保留旧 state，定期刷新兜底）",
            e
        );
    }
}
