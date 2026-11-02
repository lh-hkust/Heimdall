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

    async fn symbolic_ref_short_head(&self, cwd: &Path) -> Result<Option<String>, String> {
        // P1-7 修复：区分 detached HEAD 与其他错误（超时/git 不存在/权限错误等）
        // - detached HEAD → Ok(None)：git 退出码 128 + stderr 含 "HEAD is detached"
        //   （或 stdout 为空/"HEAD"）
        // - 其他失败 → Err：非 128 退出码，或 128 但 stderr 不含 detached 标记
        // - 成功 → Ok(Some(name))
        let out = self
            .run_utf8(cwd, &["symbolic-ref", "--short", "HEAD"], false)
            .await
            .map_err(|e| e.message().to_string())?;
        if !out.success {
            // git symbolic-ref 在 detached HEAD 时退出码 128，stderr 含 "ref HEAD is not a symbolic ref"
            // 或 "fatal: ref HEAD is not a symbolic ref"。
            // 其他 128 错误（如仓库损坏、权限错误）不应误判为 detached HEAD。
            let stderr = out.stderr.trim();
            let is_detached = stderr.contains("not a symbolic ref")
                || stderr.contains("HEAD is detached")
                || stderr.contains("detached HEAD");
            if is_detached {
                return Ok(None);
            }
            return Err(format!(
                "git symbolic-ref --short HEAD 失败: {}",
                stderr
            ));
        }
        let branch = out.stdout.trim().to_string();
        if branch.is_empty() || branch == "HEAD" {
            // stdout 为空或 "HEAD" 也视为 detached HEAD
            return Ok(None);
        }
        Ok(Some(branch))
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

    /// `git for-each-ref --format='%(refname) %(objectname)' refs/heads refs/remotes`
    /// → 返回本地 + 远程分支列表（每行 "refname hash"，refname 含 `refs/heads/` 或 `refs/remotes/` 前缀），
    ///   供 `git_repo::parse_branches` 解析。
    ///
    /// # R2 N-4 修复：用完整 refname 替代 refname:short
    ///
    /// 原实现用 `%(refname:short)` 输出短名（如 `main` / `origin/main`），`parse_branches`
    /// 用 `name.contains('/')` 判定本地/远程。但本地分支允许含 `/`（如 `feature/foo`），
    /// 短名 `feature/foo` 含 `/` 会被误判为远程分支。
    ///
    /// 改用 `%(refname)` 输出完整 refname（`refs/heads/main` / `refs/remotes/origin/main`），
    /// `parse_branches` 用前缀 `refs/heads/` / `refs/remotes/` 精确分类，本地分支 `feature/foo`
    /// 输出 `refs/heads/feature/foo` 正确判为本地。
    async fn for_each_ref_branches(&self, cwd: &Path) -> Result<String, String> {
        let out = self
            .run_utf8(
                cwd,
                &[
                    "for-each-ref",
                    "--format=%(refname) %(objectname)",
                    "refs/heads",
                    "refs/remotes",
                ],
                false,
            )
            .await
            .map_err(|e| e.message().to_string())?;
        if !out.success {
            return Err(format!(
                "git for-each-ref 失败: {}",
                out.stderr.trim()
            ));
        }
        Ok(out.stdout)
    }

    /// `git status --porcelain=v1 -z -M --untracked-files=all` → 原始字节流。
    ///
    /// 3.3.2 git-change-track：复用既有 `GitExecutor::run_raw`，返回 NUL 分隔的原始字节，
    /// 供 `git_changes::parse_status` 解析。沿用 `SIMPLE_OP_TIMEOUT`（15s）。
    ///
    /// P1-1 修复：注入 `GIT_OPTIONAL_LOCKS=0`，避免与测试侧 `git add` 竞争 index.lock
    /// 导致 A2 flaky。`run_raw` 内部已合并 `GIT_ENV_SETS` + ASKPASS，此处通过
    /// `run_raw_with_env` 追加 caller env（优先级最高），并保持 byte-exact stdout。
    async fn status_porcelain_z(&self, cwd: &Path) -> Result<Vec<u8>, String> {
        // GIT_OPTIONAL_LOCKS=0 让 `git status` 不获取 index.lock，避免与并发 `git add`
        // 竞争（P1-1：A2 flaky index.lock 竞争）。
        let envs: [(&str, String); 1] = [("GIT_OPTIONAL_LOCKS", "0".to_string())];
        let out = self
            .run_raw_with_env(
                cwd,
                &["status", "--porcelain=v1", "-z", "-M", "--untracked-files=all"],
                None,
                crate::process::SIMPLE_OP_TIMEOUT,
                &envs,
            )
            .await
            .map_err(|e| e.message().to_string())?;
        if !out.success {
            return Err(format!(
                "git status --porcelain=v1 -z 失败: {}",
                out.stderr.trim()
            ));
        }
        Ok(out.stdout)
    }

    /// `git show <ref>:<path>` → 原始字节流。
    ///
    /// 3.3.2 git-change-track：用于 `GitStageLineStatusTracker` 读取 HEAD/Staged/Local 三方内容。
    /// `<ref_spec>` 已含完整路径（如 `HEAD:src/main.rs` 或 `:src/main.rs`），直接传给 git。
    async fn show_blob(&self, cwd: &Path, ref_spec: &str) -> Result<Vec<u8>, String> {
        let out = self
            .run_raw(
                cwd,
                &["show", ref_spec],
                None,
                crate::process::SIMPLE_OP_TIMEOUT,
            )
            .await
            .map_err(|e| e.message().to_string())?;
        if !out.success {
            return Err(format!("git show {} 失败: {}", ref_spec, out.stderr.trim()));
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
