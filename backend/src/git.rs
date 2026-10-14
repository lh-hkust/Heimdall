use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::time::timeout;

use crate::error::{AppError, AppResult};
use crate::model::{
    BranchInfo, ChangeEntry, CommitEntry, DiffLine, DiffResponse, RemoteInfo, StashEntry,
    StatusResponse,
};
use crate::state::AppState;

const SIMPLE_OP_TIMEOUT: Duration = Duration::from_secs(15);
const COMPLEX_OP_TIMEOUT: Duration = Duration::from_secs(120);
/// Prefix length sniffed to detect binary files (NUL byte presence).
const BINARY_SNIFF_SIZE: usize = 8192;
/// Substrings that indicate a merge/stash/apply conflict in git stderr.
/// Union of the signals historically checked in stash_pop / pull / merge.
const CONFLICT_SIGNALS: &[&str] = &[
    "CONFLICT",
    "conflict",
    "fix conflicts",
    "Merge conflict",
    "Automatic merge failed",
    "merge failed",
    "Index was not unstashed",
    "already exists",
    "would be overwritten",
    "Pull is not possible",
];

/// Single git invocation result.
pub struct GitOutput {
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

/// Git command executor: parameter-array mode, no shell string interpolation.
pub struct GitExecutor {
    pub state: Arc<AppState>,
}

impl GitExecutor {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }

    /// Run git with args in the repo dir, with timeout and env hardening.
    pub async fn run(
        &self,
        repo_root: &Path,
        args: &[&str],
        complex: bool,
    ) -> AppResult<GitOutput> {
        let budget = if complex {
            COMPLEX_OP_TIMEOUT
        } else {
            SIMPLE_OP_TIMEOUT
        };
        self.run_with_stdin(repo_root, args, None, budget).await
    }

    /// Run git with optional stdin input.
    pub async fn run_with_stdin(
        &self,
        repo_root: &Path,
        args: &[&str],
        stdin_data: Option<&[u8]>,
        budget: Duration,
    ) -> AppResult<GitOutput> {
        // Acquire a concurrency permit so we never spawn more than the
        // configured number of git processes at once.
        let _permit = self
            .state
            .locks
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| AppError::internal("信号量已关闭"))?;

        let mut cmd = Command::new("git");
        cmd.args(args)
            .current_dir(repo_root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env(
                "GIT_SSH_COMMAND",
                "ssh -o BatchMode=yes -o ConnectTimeout=5",
            )
            .stdin(if stdin_data.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        // spawn() is sync (returns Result), so time-bounding the whole
        // invocation below is what matters; wrap the spawn error here.
        let mut child = cmd
            .spawn()
            .map_err(|e| AppError::git_error(format!("git 进程启动失败: {e}")))?;

        if let Some(data) = stdin_data {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(data).await;
                let _ = stdin.flush().await;
            }
        }

        // Take stdout/stderr handles and drain them CONCURRENTLY with waiting
        // for the child to exit. This is mandatory: if output exceeds the pipe
        // buffer (64KB on Windows), git blocks writing to the full pipe and
        // never exits — a classic pipe deadlock that previously surfaced as a
        // spurious 120s GIT_TIMEOUT on large diffs/logs. `tokio::join!` polls
        // wait + both reads together so all make progress; once the child exits
        // the write ends close and the reads hit EOF. This mirrors tokio's own
        // Child::wait_with_output() semantics but keeps `child` borrowable so
        // the timeout branch can still kill and reap the process.
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let mut stdout_buf = Vec::new();
        let mut stderr_buf = Vec::new();

        let drain_and_wait = async {
            let read_stdout = async {
                if let Some(out) = stdout.as_mut() {
                    let _ = out.read_to_end(&mut stdout_buf).await;
                }
            };
            let read_stderr = async {
                if let Some(err) = stderr.as_mut() {
                    let _ = err.read_to_end(&mut stderr_buf).await;
                }
            };
            let wait = child.wait();
            tokio::join!(read_stdout, read_stderr, wait)
        };

        let (_, _, status_res) = match timeout(budget, drain_and_wait).await {
            Ok(res) => res,
            Err(_) => {
                // Timeout: explicitly kill the child and reap it so we do not
                // leak a runaway git process. The drain futures are dropped
                // (cancelled) together with the timed-out future, so no further
                // output is read; kill_on_drop(true) is set on spawn as a
                // backstop.
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Err(AppError::git_timeout(format!("git 命令超时: {args:?}")));
            }
        };
        let status =
            status_res.map_err(|e| AppError::git_error(format!("git 输出读取失败: {e}")))?;

        Ok(GitOutput {
            stdout: String::from_utf8_lossy(&stdout_buf).to_string(),
            stderr: String::from_utf8_lossy(&stderr_buf).to_string(),
            success: status.success(),
        })
    }

    /// Run a git command with `-c` prefix (UTF-8 paths + LF-safe byte-exact
    /// semantics). Pinning `core.autocrlf=false` keeps write commands such as
    /// `git restore` byte-exact: on machines with system/global
    /// `core.autocrlf=true`, a checkout/restore would otherwise rewrite LF
    /// blobs to CRLF, leaving the working tree "modified" after a discard.
    pub async fn run_utf8(
        &self,
        repo_root: &Path,
        args: &[&str],
        complex: bool,
    ) -> AppResult<GitOutput> {
        let prefixed: Vec<&str> = ["-c", "core.quotepath=false", "-c", "core.autocrlf=false"]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        self.run(repo_root, &prefixed, complex).await
    }

    // ---- status ----

    /// `git status --porcelain=v1 -M` with UTF-8 paths.
    pub async fn status(&self, repo_root: &Path) -> AppResult<StatusResponse> {
        let out = self
            .run_utf8(
                repo_root,
                &["status", "--porcelain=v1", "-M", "--untracked-files=all"],
                false,
            )
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git status 失败: {}",
                out.stderr.trim()
            )));
        }
        parse_status(&out.stdout, repo_root).await
    }

    /// `git status` with branch info (for merge/rebase in-progress detection).
    pub async fn status_with_branch(&self, repo_root: &Path) -> AppResult<StatusResponse> {
        let mut resp = self.status(repo_root).await?;
        // Merge/rebase in progress: check MERGE_HEAD / rebase-merge dirs.
        resp.merge_in_progress = is_merge_or_rebase_in_progress(repo_root);
        resp.rebase_in_progress = is_rebase_in_progress(repo_root);
        // Current branch.
        if let Ok(head) = self
            .run_utf8(repo_root, &["symbolic-ref", "--short", "HEAD"], false)
            .await
        {
            let branch = head.stdout.trim();
            if !branch.is_empty() && branch != "HEAD" {
                resp.branch = Some(branch.to_string());
                resp.detached = false;
            } else {
                resp.detached = true;
            }
        }
        resp.clean = resp.staged.is_empty()
            && resp.unstaged.is_empty()
            && resp.untracked.is_empty()
            && resp.conflicted.is_empty();
        Ok(resp)
    }

    // ---- branches ----

    pub async fn branches(&self, repo_root: &Path) -> AppResult<Vec<BranchInfo>> {
        let out = self
            .run_utf8(
                repo_root,
                &[
                    "for-each-ref",
                    "--format=%(refname:short)%09%(HEAD)%09%(upstream:short)",
                    "refs/heads",
                ],
                false,
            )
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git branch 失败: {}",
                out.stderr.trim()
            )));
        }
        let mut branches = Vec::new();
        for line in out.stdout.lines() {
            let mut parts = line.split('\t');
            let name = parts.next().unwrap_or("").to_string();
            let is_current = parts.next().unwrap_or("") == "*";
            let remote = parts
                .next()
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            branches.push(BranchInfo {
                name,
                current: is_current,
                remote,
                last_commit: None,
                last_author: None,
                last_date: None,
            });
        }
        Ok(branches)
    }

    pub async fn current_branch(&self, repo_root: &Path) -> AppResult<String> {
        let out = self
            .run_utf8(repo_root, &["symbolic-ref", "--short", "HEAD"], false)
            .await?;
        Ok(out.stdout.trim().to_string())
    }

    // ---- staging / commit ----

    pub async fn stage_files(&self, repo_root: &Path, files: &[String]) -> AppResult<()> {
        let mut args = vec!["add", "--"];
        args.extend(files.iter().map(|s| s.as_str()));
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git add 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn unstage_files(&self, repo_root: &Path, files: &[String]) -> AppResult<()> {
        let mut args = vec!["reset", "--"];
        args.extend(files.iter().map(|s| s.as_str()));
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git reset 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn commit(
        &self,
        repo_root: &Path,
        message: &str,
        description: Option<&str>,
    ) -> AppResult<()> {
        let mut args = vec!["commit", "-m", message];
        if let Some(desc) = description {
            args.push("-m");
            args.push(desc);
        }
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            let stderr = out.stderr.trim();
            return Err(AppError::git_error(format!("git commit 失败: {stderr}")));
        }
        Ok(())
    }

    // ---- discard ----

    pub async fn discard(&self, repo_root: &Path, files: &[String]) -> AppResult<()> {
        // Only unstaged tracked files: restore from HEAD.
        let mut args = vec!["restore", "--source=HEAD", "--worktree", "--"];
        args.extend(files.iter().map(|s| s.as_str()));
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git restore 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn discard_untracked(&self, repo_root: &Path, files: &[String]) -> AppResult<()> {
        for f in files {
            let path = repo_root.join(f);
            if path.is_dir() {
                tokio::fs::remove_dir_all(&path)
                    .await
                    .map_err(|e| AppError::git_error(format!("删除目录失败: {e}")))?;
            } else if path.exists() {
                tokio::fs::remove_file(&path)
                    .await
                    .map_err(|e| AppError::git_error(format!("删除文件失败: {e}")))?;
            }
        }
        Ok(())
    }

    // ---- diff ----

    pub async fn diff_unstaged(&self, repo_root: &Path, path: &str) -> AppResult<DiffResponse> {
        // complex=true (120s): large-file diffs (e.g. 5000-line files) can
        // exceed the 15s simple budget and return a spurious GIT_TIMEOUT.
        let out = self
            .run_utf8(repo_root, &["diff", "--no-color", "--", path], true)
            .await?;
        parse_diff(path, &out.stdout)
    }

    pub async fn diff_staged(&self, repo_root: &Path, path: &str) -> AppResult<DiffResponse> {
        // complex=true (120s): see diff_unstaged.
        let out = self
            .run_utf8(
                repo_root,
                &["diff", "--cached", "--no-color", "--", path],
                true,
            )
            .await?;
        parse_diff(path, &out.stdout)
    }

    // ---- log ----

    pub async fn log(
        &self,
        repo_root: &Path,
        page: u32,
        per_page: u32,
    ) -> AppResult<Vec<CommitEntry>> {
        let skip = (page.saturating_sub(1)) * per_page;
        let args = [
            "log",
            "--pretty=format:%H%x09%an%x09%ar%x09%s",
            "--skip",
            &skip.to_string(),
            "--max-count",
            &per_page.to_string(),
        ];
        let out = self.run_utf8(repo_root, &args, false).await?;
        let mut commits = Vec::new();
        for line in out.stdout.lines().filter(|l| !l.trim().is_empty()) {
            let mut parts = line.split('\t');
            let hash = parts.next().unwrap_or("").to_string();
            let author = parts.next().unwrap_or("").to_string();
            let relative = parts.next().unwrap_or("").to_string();
            let message = parts.next().unwrap_or("").to_string();
            if hash.is_empty() {
                continue;
            }
            commits.push(CommitEntry {
                hash: hash.clone(),
                short_hash: hash.chars().take(7).collect(),
                author,
                date: relative.clone(),
                relative_date: relative,
                message,
            });
        }
        Ok(commits)
    }

    // ---- remotes ----

    pub async fn remotes(&self, repo_root: &Path) -> AppResult<Vec<RemoteInfo>> {
        let out = self.run_utf8(repo_root, &["remote", "-v"], false).await?;
        let mut remotes = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for line in out.stdout.lines() {
            let mut parts = line.split_whitespace();
            let name = parts.next().unwrap_or("").to_string();
            let url = parts.next().unwrap_or("").to_string();
            if !seen.insert(name.clone()) {
                continue;
            }
            remotes.push(RemoteInfo { name, url });
        }
        Ok(remotes)
    }

    // ---- stash ----

    pub async fn stash_list(&self, repo_root: &Path) -> AppResult<Vec<StashEntry>> {
        let out = self
            .run_utf8(
                repo_root,
                &["stash", "list", "--pretty=format:%gd%x09%ar%x09%s"],
                false,
            )
            .await?;
        let mut stashes = Vec::new();
        for line in out.stdout.lines().filter(|l| !l.trim().is_empty()) {
            // Format like: stash@{0}  2 hours ago  message
            let first_tab = line.find('\t').unwrap_or(line.len());
            let id_text = &line[..first_tab]; // stash@{0}
                                              // Strip the leading tab so splitn's first element is the relative
                                              // time (previously the leading '\t' produced an empty first part,
                                              // leaving `message` empty and `date` holding the relative time).
            let rest = line[first_tab..].trim_start_matches('\t');
            let mut rest_parts = rest.splitn(3, '\t');
            let relative = rest_parts.next().unwrap_or("").trim().to_string();
            let message = rest_parts.next().unwrap_or("").trim().to_string();
            let num = id_text
                .trim_start_matches("stash@{")
                .trim_end_matches('}')
                .parse::<u32>()
                .unwrap_or(0);
            stashes.push(StashEntry {
                id: num,
                message,
                date: Some(relative),
            });
        }
        Ok(stashes)
    }

    pub async fn stash_push(
        &self,
        repo_root: &Path,
        message: Option<&str>,
        include_untracked: bool,
    ) -> AppResult<()> {
        let mut args = vec!["stash", "push"];
        if include_untracked {
            args.push("-u");
        }
        if let Some(msg) = message {
            args.push("-m");
            args.push(msg);
        }
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            // "No local changes to save" is not an error.
            if !out.stderr.contains("No local changes to save") {
                return Err(AppError::git_error(format!(
                    "git stash 失败: {}",
                    out.stderr.trim()
                )));
            }
        }
        Ok(())
    }

    pub async fn stash_pop(&self, repo_root: &Path) -> AppResult<()> {
        let out = self
            .run_utf8(repo_root, &["stash", "pop", "--index"], false)
            .await?;
        if !out.success && !out.stderr.contains("No stash entries found") {
            let stderr = out.stderr.trim();
            if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
                return Err(AppError::conflict(format!("stash pop 冲突: {stderr}")));
            }
            return Err(AppError::git_error(format!("git stash pop 失败: {stderr}")));
        }
        Ok(())
    }

    pub async fn stash_apply(&self, repo_root: &Path, id: u32, drop: bool) -> AppResult<()> {
        let stash_ref = format!("stash@{{{}}}", id);
        let mut args = vec!["stash"];
        if drop {
            args.push("pop");
        } else {
            args.push("apply");
        }
        args.push("--index");
        args.push(&stash_ref);
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git stash 应用失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn stash_drop(&self, repo_root: &Path, id: u32) -> AppResult<()> {
        let stash_ref = format!("stash@{{{}}}", id);
        let out = self
            .run_utf8(repo_root, &["stash", "drop", &stash_ref], false)
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git stash drop 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    // ---- checkout ----

    pub async fn checkout(&self, repo_root: &Path, branch: &str, force: bool) -> AppResult<()> {
        let mut args = vec!["checkout"];
        if force {
            args.push("--force");
        }
        args.push(branch);
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git checkout 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn create_branch(
        &self,
        repo_root: &Path,
        name: &str,
        start: Option<&str>,
        checkout: bool,
    ) -> AppResult<()> {
        if checkout {
            // `git checkout -b <name> [start]` creates and switches in one step.
            let mut args = vec!["checkout", "-b", name];
            if let Some(s) = start {
                args.push(s);
            }
            let out = self.run_utf8(repo_root, &args, false).await?;
            if !out.success {
                return Err(AppError::git_error(format!(
                    "git checkout -b 失败: {}",
                    out.stderr.trim()
                )));
            }
        } else {
            // `git branch <name> [start]` creates without switching.
            let mut args = vec!["branch", name];
            if let Some(s) = start {
                args.push(s);
            }
            let out = self.run_utf8(repo_root, &args, false).await?;
            if !out.success {
                return Err(AppError::git_error(format!(
                    "git branch 失败: {}",
                    out.stderr.trim()
                )));
            }
        }
        Ok(())
    }

    // ---- fetch/pull/push ----

    pub async fn fetch(&self, repo_root: &Path, remote: &str) -> AppResult<()> {
        let out = self.run_utf8(repo_root, &["fetch", remote], true).await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git fetch 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn pull(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        strategy: Option<&str>,
    ) -> AppResult<()> {
        let mut args = vec!["pull"];
        match strategy.unwrap_or("") {
            "rebase" => args.push("--rebase"),
            "ff_only" => args.push("--ff-only"),
            _ => {}
        }
        args.push(remote);
        args.push(branch);
        let out = self.run_utf8(repo_root, &args, true).await?;
        if !out.success {
            let stderr = out.stderr.trim();
            let combined = format!("{} {}", stderr, out.stdout.trim());
            // git pull conflict: exit code 1 and MERGE_HEAD is created.
            let merge_in_progress = repo_root.join(".git").join("MERGE_HEAD").exists();
            if merge_in_progress || CONFLICT_SIGNALS.iter().any(|s| combined.contains(s)) {
                return Err(AppError::conflict(format!("pull 冲突: {stderr}")));
            }
            return Err(AppError::git_error(format!("git pull 失败: {stderr}")));
        }
        Ok(())
    }

    pub async fn push(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        force: bool,
        force_with_lease: bool,
    ) -> AppResult<()> {
        let mut args = vec!["push"];
        if force_with_lease {
            args.push("--force-with-lease");
        } else if force {
            args.push("--force");
        }
        args.push(remote);
        args.push(branch);
        // Only set upstream on first push: if the branch already has an
        // upstream configured, `--set-upstream` is redundant and can fail in
        // some server configurations. Probe `@{u}` first.
        let has_upstream = self
            .run_utf8(
                repo_root,
                &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
                false,
            )
            .await
            .map(|o| o.success && !o.stdout.trim().is_empty())
            .unwrap_or(false);
        if !has_upstream {
            args.push("--set-upstream");
        }
        let out = self.run_utf8(repo_root, &args, true).await?;
        if !out.success {
            let stderr = out.stderr.trim();
            if stderr.contains("non-fast-forward") || stderr.contains("rejected") {
                return Err(AppError::push_rejected(
                    "推送被拒绝，远程有新提交，请先 pull",
                ));
            }
            return Err(AppError::git_error(format!("git push 失败: {stderr}")));
        }
        Ok(())
    }

    // ---- merge/reset ----

    pub async fn merge(&self, repo_root: &Path, branch: &str, mode: Option<&str>) -> AppResult<()> {
        let mut args = vec!["merge"];
        match mode.unwrap_or("no_ff") {
            "ff" => {}
            "ff_only" => args.push("--ff-only"),
            _ => args.push("--no-ff"),
        }
        args.push(branch);
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            let stderr = out.stderr.trim();
            let combined = format!("{} {}", stderr, out.stdout.trim());
            if CONFLICT_SIGNALS.iter().any(|s| combined.contains(s)) {
                return Err(AppError::conflict(format!("合并冲突: {stderr}")));
            }
            return Err(AppError::git_error(format!("git merge 失败: {stderr}")));
        }
        Ok(())
    }

    pub async fn merge_abort(&self, repo_root: &Path) -> AppResult<()> {
        let out = self
            .run_utf8(repo_root, &["merge", "--abort"], false)
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git merge --abort 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn reset(&self, repo_root: &Path, mode: &str, reference: &str) -> AppResult<()> {
        let flag = match mode {
            "soft" => "--soft",
            _ => "--mixed",
        };
        let out = self
            .run_utf8(repo_root, &["reset", flag, reference], false)
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git reset 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    // ---- init/clone ----

    pub async fn init(&self, repo_root: &Path) -> AppResult<()> {
        let out = self.run_utf8(repo_root, &["init"], false).await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git init 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn clone(&self, url: &str, path: &Path) -> AppResult<()> {
        // Defense-in-depth: the API layer also validates, but enforce here too
        // so any internal caller is protected. Reject dangerous transports
        // (e.g. `ext::` which executes arbitrary commands) before spawning git.
        if !is_allowed_clone_url(url) {
            return Err(AppError::bad_request(
                "仅允许 http://、https://、git@、file://、ssh:// 协议的克隆地址",
            ));
        }
        let out = self
            .run_utf8(
                Path::new("."),
                &["clone", url, path.to_str().unwrap_or("")],
                true,
            )
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git clone 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    /// Check whether a directory is a git repo.
    pub async fn is_git_repo(&self, path: &Path) -> bool {
        path.join(".git").exists()
    }
}

// ---- helpers ----

/// True while a merge or rebase operation is in progress (detected via
/// git's on-disk state markers under `.git`).
pub(crate) fn is_merge_or_rebase_in_progress(root: &Path) -> bool {
    root.join(".git").join("MERGE_HEAD").exists() || is_rebase_in_progress(root)
}

/// True while a rebase operation is in progress.
pub(crate) fn is_rebase_in_progress(root: &Path) -> bool {
    root.join(".git").join("rebase-merge").exists()
        || root.join(".git").join("rebase-apply").exists()
}

// ---- parsers ----

async fn parse_status(raw: &str, repo_root: &Path) -> AppResult<StatusResponse> {
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();
    let mut conflicted = Vec::new();

    for line in raw.lines() {
        if line.is_empty() {
            continue;
        }
        // porcelain v1: XY PATH
        let bytes = line.as_bytes();
        if bytes.len() < 3 {
            continue;
        }
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        let path = &line[3..];
        // Handle rename: "R  old -> new"
        let path = if path.contains(" -> ") {
            path.split(" -> ").last().unwrap_or(path).to_string()
        } else {
            path.to_string()
        };
        // Strip surrounding quotes (porcelain v1 quotes paths with spaces).
        let path = path.trim_matches('"').to_string();

        let conflicted_flag = x == 'U'
            || y == 'U'
            || (x == 'D' && y == 'D')
            || (x == 'A' && y == 'A')
            || (x == 'C' && y == 'C');
        let binary = is_binary(repo_root, &path).await;

        let entry = ChangeEntry {
            path: path.clone(),
            status: String::from(if x == '?' {
                'U'
            } else if x == 'R' {
                'R'
            } else if x == 'D' {
                'D'
            } else if x == 'A' {
                'A'
            } else {
                'M'
            }),
            staged: x != ' ' && x != '?',
            conflicted: conflicted_flag,
            binary,
        };

        if conflicted_flag {
            conflicted.push(entry);
        } else if x == '?' {
            untracked.push(entry);
        } else if x != ' ' && y == ' ' {
            staged.push(entry);
        } else if x != ' ' && y != ' ' {
            // Porcelain "XY" with both bits set (e.g. "MM"): the file is staged
            // AND has further worktree modifications. Per spec (A12), it must
            // appear in BOTH the staged and unstaged lists.
            staged.push(entry.clone());
            unstaged.push(entry);
        } else if y != ' ' {
            unstaged.push(entry);
        }
    }

    Ok(StatusResponse {
        branch: None,
        detached: false,
        merge_in_progress: false,
        rebase_in_progress: false,
        staged,
        unstaged,
        untracked,
        conflicted,
        clean: false,
    })
}

async fn is_binary(repo_root: &Path, path: &str) -> bool {
    // P1-4: only read the first 8KB to detect a NUL byte, instead of slurping
    // the entire (potentially huge) file into memory. Uses tokio::fs so the
    // read is async and never blocks the current_thread Tokio event loop.
    let full = repo_root.join(path);
    let mut file = match tokio::fs::File::open(&full).await {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut buf = [0u8; BINARY_SNIFF_SIZE];
    match file.read(&mut buf).await {
        Ok(0) => false,
        Ok(n) => buf[..n].contains(&0),
        Err(_) => false,
    }
}

/// Whitelist clone URL protocols: http(s)://, git@, file://, ssh://.
/// Rejects dangerous transports like `ext::` that execute arbitrary commands.
pub(crate) fn is_allowed_clone_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with("//") || trimmed.starts_with('\\') {
        return false;
    }
    // Reject ext:: protocol (command execution risk).
    if trimmed.to_ascii_lowercase().starts_with("ext::") {
        return false;
    }
    if trimmed.starts_with("git@") || trimmed.starts_with("ssh://") {
        return true;
    }
    if let Some((scheme, rest)) = trimmed.split_once(':') {
        let scheme = scheme.to_ascii_lowercase();
        match scheme.as_str() {
            "http" | "https" | "file" | "ssh" => return true,
            _ => {
                // Windows drive letter (e.g. "D:\repos\foo" or "D:/repos/foo")
                // — allow as local path
                if scheme.len() == 1
                    && scheme.chars().next().unwrap().is_ascii_alphabetic()
                    && (rest.starts_with('/') || rest.starts_with('\\'))
                {
                    return true;
                }
                return false;
            }
        }
    }
    // No colon — Unix absolute path or relative path; allow as local path
    trimmed.starts_with('/')
}

fn parse_diff(path: &str, raw: &str) -> AppResult<DiffResponse> {
    if raw.contains("Binary files differ") || raw.contains("GIT binary patch") {
        return Ok(DiffResponse {
            path: path.to_string(),
            binary: true,
            left_lines: vec![],
            right_lines: vec![],
        });
    }
    let mut left_lines = Vec::new();
    let mut right_lines = Vec::new();
    let mut left_no = 0u32;
    let mut right_no = 0u32;
    let mut in_hunk = false;

    for line in raw.lines() {
        if line.starts_with("@@") {
            // @@ -l,count +r,count @@
            in_hunk = true;
            if let Some(hunk) = parse_hunk_header(line) {
                left_no = hunk.0;
                right_no = hunk.1;
            }
            continue;
        }
        if !in_hunk {
            continue;
        }
        let (kind, text) = if let Some(rest) = line.strip_prefix('+') {
            if line.starts_with("+++") {
                continue;
            }
            ('+', rest)
        } else if let Some(rest) = line.strip_prefix('-') {
            if line.starts_with("---") {
                continue;
            }
            ('-', rest)
        } else if let Some(rest) = line.strip_prefix(' ') {
            (' ', rest)
        } else {
            continue;
        };
        match kind {
            '-' => {
                left_lines.push(DiffLine {
                    kind,
                    left_number: Some(left_no),
                    right_number: None,
                    text: text.to_string(),
                });
                left_no += 1;
            }
            '+' => {
                right_lines.push(DiffLine {
                    kind,
                    left_number: None,
                    right_number: Some(right_no),
                    text: text.to_string(),
                });
                right_no += 1;
            }
            _ => {
                left_lines.push(DiffLine {
                    kind,
                    left_number: Some(left_no),
                    right_number: None,
                    text: text.to_string(),
                });
                right_lines.push(DiffLine {
                    kind,
                    left_number: None,
                    right_number: Some(right_no),
                    text: text.to_string(),
                });
                left_no += 1;
                right_no += 1;
            }
        }
    }
    Ok(DiffResponse {
        path: path.to_string(),
        binary: false,
        left_lines,
        right_lines,
    })
}

fn parse_hunk_header(line: &str) -> Option<(u32, u32)> {
    // Format: @@ -12,5 +30,3 @@ optional
    let rest = line.trim_start_matches("@@").trim();
    let parts: Vec<&str> = rest
        .split(" @@")
        .next()
        .unwrap_or(rest)
        .split_whitespace()
        .collect();
    let left = parse_count(parts.first().copied().unwrap_or(""));
    let right = parse_count(parts.get(1).copied().unwrap_or(""));
    Some((left, right))
}

fn parse_count(part: &str) -> u32 {
    let p = part.trim_start_matches(['-', '+']);
    p.split(',').next().unwrap_or("0").parse().unwrap_or(0)
}
