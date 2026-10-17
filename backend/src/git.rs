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

        // On Windows, prevent child console windows from flashing when the
        // parent is a GUI-subsystem binary (windows_subsystem = "windows").
        // CREATE_NO_WINDOW (0x08000000) suppresses the implicit console that
        // a console-subsystem child (git.exe) would otherwise allocate.
        // tokio::process::Command inherits std's CommandExt on Windows, so
        // creation_flags is available without an explicit trait import.
        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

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

    /// Like `run_utf8` but passes stdin data (used by `git apply` for line staging).
    pub async fn run_utf8_with_stdin(
        &self,
        repo_root: &Path,
        args: &[&str],
        stdin_data: &[u8],
        complex: bool,
    ) -> AppResult<GitOutput> {
        let prefixed: Vec<&str> = ["-c", "core.quotepath=false", "-c", "core.autocrlf=false"]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        let budget = if complex {
            COMPLEX_OP_TIMEOUT
        } else {
            SIMPLE_OP_TIMEOUT
        };
        self.run_with_stdin(repo_root, &prefixed, Some(stdin_data), budget)
            .await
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

    // ---- line staging (Phase 2) ----

    /// Generate an unidiff-zero patch for the given absolute line ranges, then
    /// apply it. Direction per action:
    /// - stage:   old = index (:0:), new = worktree, `git apply --cached`.
    ///   Patch describes index→worktree so the selected worktree lines are
    ///   added to / removed from the index. Basing the old side on the current
    ///   index (not HEAD) keeps partially-staged index and worktree consistent
    ///   (P0 fix #1): added lines (side=right) become pure insertions, deleted
    ///   lines (side=left) pure deletions, so trailing context lines are never
    ///   consumed by a positional replace hunk.
    /// - unstage: old = index (:0:), new = HEAD, `git apply --cached` (no -R).
    ///   Patch describes index→HEAD: the staged lines in the range are replaced
    ///   by their HEAD content instead of reversing an add-patch (P0 fix #2),
    ///   which used to duplicate the line.
    /// - revert:  old = HEAD, new = worktree, `git apply -R` (worktree).
    pub async fn line_stage(
        &self,
        repo_root: &Path,
        path: &str,
        action: &str,
        ranges: &[crate::model::LineRange],
    ) -> AppResult<()> {
        if path.is_empty() || ranges.is_empty() {
            return Err(AppError::bad_request("缺少 path 或行范围"));
        }
        // Reject binary files: detect via git diff --numstat (binary shows "-\t-\t").
        let full_path = repo_root.join(path);
        if full_path.exists() {
            let bin_check = self
                .run_utf8(
                    repo_root,
                    &["diff", "--numstat", "--cached", "HEAD", "--", path],
                    false,
                )
                .await;
            if let Ok(o) = &bin_check {
                // numstat for binary: "-\t-\tpath"
                if o.success && o.stdout.lines().any(|l| l.starts_with("-\t-\t")) {
                    return Err(AppError::bad_request("二进制文件不支持行级操作"));
                }
            }
            // Also check worktree binary via file content
            let bytes = tokio::fs::read(&full_path).await.unwrap_or_default();
            if bytes.contains(&0u8) {
                return Err(AppError::bad_request("二进制文件不支持行级操作"));
            }
        }
        // Reject untracked files: git ls-files --error-unmatch <path> fails for untracked
        let tracked = self
            .run_utf8(repo_root, &["ls-files", "--error-unmatch", path], false)
            .await;
        if !tracked.map(|o| o.success).unwrap_or(false) {
            return Err(AppError::bad_request("未跟踪文件不支持行级操作"));
        }
        // Build the patch from the appropriate side content.
        let (patch, apply_args): (Vec<u8>, Vec<&str>) = match action {
            "stage" => {
                let patch = self.build_unidiff_patch(repo_root, path, ranges, "stage").await?;
                (patch, vec!["apply", "--cached", "--unidiff-zero", "--whitespace=nowarn", "-"])
            }
            "unstage" => {
                // index → HEAD direction, applied forward (no -R): the staged
                // lines are replaced by their HEAD content rather than
                // reversed, which would duplicate the line.
                let patch = self.build_unidiff_patch(repo_root, path, ranges, "unstage").await?;
                (patch, vec!["apply", "--cached", "--unidiff-zero", "--whitespace=nowarn", "-"])
            }
            "revert" => {
                // Revert needs the worktree side patch reversed against HEAD.
                let patch = self.build_unidiff_patch(repo_root, path, ranges, "revert").await?;
                (patch, vec!["apply", "-R", "--unidiff-zero", "--whitespace=nowarn", "-"])
            }
            _ => return Err(AppError::bad_request("未知的行级操作类型")),
        };
        let out = self
            .run_utf8_with_stdin(repo_root, &apply_args, &patch, false)
            .await?;
        if !out.success {
            let stderr = out.stderr.trim();
            if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
                return Err(AppError::conflict(format!("行级操作冲突: {stderr}")));
            }
            return Err(AppError::git_error(format!(
                "行级操作失败 ({}): {}",
                action, stderr
            )));
        }
        Ok(())
    }

    /// Build an unidiff-zero patch covering absolute line ranges.
    /// `action` is one of "stage" / "unstage" / "revert"; it selects the old
    /// and new blobs and how each range maps onto them.
    ///
    /// Range coordinates come from the diff view the frontend shows:
    /// - stage/revert operate on the unstaged diff, so from/to refer to
    ///   worktree line numbers. The `side` field on each range tells whether
    ///   the selected lines are additions (side=right, + lines) or deletions
    ///   (side=left, - lines).
    /// - unstage operates on the staged diff (HEAD vs index), where from/to
    ///   refer to index (right) / HEAD (left) line numbers.
    ///
    /// To keep partially-staged index and worktree consistent, stage emits
    /// pure insertion/deletion hunks driven by `side` instead of a positional
    /// replace hunk: a replace hunk would delete the index line at the same
    /// absolute position (which may be trailing context, not the line the user
    /// selected), corrupting the index when index and worktree differ in size.
    /// Unstage/revert keep the positional replace shape (the task scope).
    async fn build_unidiff_patch(
        &self,
        repo_root: &Path,
        path: &str,
        ranges: &[crate::model::LineRange],
        action: &str,
    ) -> AppResult<Vec<u8>> {
        // Read the old and new content depending on the action.
        // - stage:    old = index (:0:), new = worktree
        // - unstage:  old = index (:0:), new = HEAD
        // - revert:   old = HEAD, new = worktree
        let (old_content, new_content): (Vec<u8>, Vec<u8>) = match action {
            "unstage" => {
                let old = self
                    .run_utf8(repo_root, &["show", &format!(":0:{}", path)], false)
                    .await;
                let old_bytes = match old {
                    Ok(o) if o.success => o.stdout.into_bytes(),
                    _ => tokio::fs::read(repo_root.join(path)).await.unwrap_or_default(),
                };
                let new = self
                    .run_utf8(repo_root, &["show", &format!("HEAD:{}", path)], false)
                    .await;
                let new_bytes = match new {
                    Ok(o) if o.success => o.stdout.into_bytes(),
                    _ => old_bytes.clone(),
                };
                (old_bytes, new_bytes)
            }
            "stage" => {
                // Old side = the current index, so the patch completes the
                // partially-staged index up to the worktree state instead of
                // replaying the HEAD→worktree delta (P0 fix #1).
                let old = self
                    .run_utf8(repo_root, &["show", &format!(":0:{}", path)], false)
                    .await;
                let old_bytes = match old {
                    Ok(o) if o.success => o.stdout.into_bytes(),
                    _ => tokio::fs::read(repo_root.join(path)).await.unwrap_or_default(),
                };
                let new_bytes = tokio::fs::read(repo_root.join(path))
                    .await
                    .map_err(|e| AppError::not_found(format!("无法读取文件 {path}: {e}")))?;
                (old_bytes, new_bytes)
            }
            _ => {
                // revert: old = HEAD, new = worktree.
                let old = self
                    .run_utf8(repo_root, &["show", &format!("HEAD:{}", path)], false)
                    .await;
                let old_bytes = match old {
                    Ok(o) if o.success => o.stdout.into_bytes(),
                    _ => Vec::new(),
                };
                let new_bytes = tokio::fs::read(repo_root.join(path))
                    .await
                    .map_err(|e| AppError::not_found(format!("无法读取文件 {path}: {e}")))?;
                (old_bytes, new_bytes)
            }
        };

        let old_text = String::from_utf8_lossy(&old_content);
        let new_text = String::from_utf8_lossy(&new_content);
        let old_lines: Vec<&str> = old_text.split('\n').collect();
        let new_lines: Vec<&str> = new_text.split('\n').collect();

        // Remove trailing empty element from split (file ends with \n).
        let old_lines = if old_lines.last() == Some(&"") && old_lines.len() > 1 {
            &old_lines[..old_lines.len() - 1]
        } else {
            &old_lines[..]
        };
        let new_lines = if new_lines.last() == Some(&"") && new_lines.len() > 1 {
            &new_lines[..new_lines.len() - 1]
        } else {
            &new_lines[..]
        };

        let mut out_lines: Vec<String> = Vec::new();
        out_lines.push(format!("diff --git a/{} b/{}", path, path));
        out_lines.push(format!("--- a/{}", path));
        out_lines.push(format!("+++ b/{}", path));

        // For stage, decide per range whether the worktree lines *replace*
        // existing index lines or are pure insertions. The index line at the
        // same position is part of the replacement only when it is not retained
        // anywhere in the worktree; otherwise it is trailing context that must
        // be kept (a positional replace hunk would delete it and corrupt the
        // index when index and worktree differ in size — P0 fix #1).
        let worktree_set: std::collections::HashSet<&str> = if action == "stage" {
            new_lines.iter().copied().collect()
        } else {
            std::collections::HashSet::new()
        };
        // Sort ranges by position so that pure-insert hunks are applied in
        // ascending order against the evolving index.
        let mut ranges: Vec<&crate::model::LineRange> = ranges.iter().collect();
        ranges.sort_by_key(|r| r.from);

        for range in ranges {
            let from = range.from;
            let to = range.to;
            // Reject out-of-range or inverted ranges instead of silently
            // clamping them (P1 fix #3).
            if from == 0 || to < from {
                return Err(AppError::bad_request("非法行范围"));
            }

            // Select the `-` and `+` lines for this hunk.
            let (sel_old, sel_new): (Vec<&str>, Vec<&str>) = if action == "stage" {
                let side = range.side.as_deref().unwrap_or("right");
                if side == "left" {
                    // Deletion: pure removal of the index lines.
                    (Self::take_lines(old_lines, from, to), Vec::new())
                } else {
                    // Addition/replacement: take the worktree lines, and pair
                    // them with the index lines at the same positions only when
                    // those index lines were consumed (not present in the
                    // worktree). Retained context lines are omitted so the
                    // hunk is a pure insertion.
                    let new_sel = Self::take_lines(new_lines, from, to);
                    let old_sel: Vec<&str> = Self::take_lines(old_lines, from, to)
                        .into_iter()
                        .filter(|l| !worktree_set.contains(l))
                        .collect();
                    (old_sel, new_sel)
                }
            } else {
                // unstage (index→HEAD) / revert (HEAD→worktree): positional
                // replace hunk — old lines at from..=to replaced by the new
                // lines at from..=to.
                (
                    Self::take_lines(old_lines, from, to),
                    Self::take_lines(new_lines, from, to),
                )
            };

            let old_count = sel_old.len() as u32;
            let new_count = sel_new.len() as u32;

            // Hunk header: @@ -from,old_count +from,new_count @@
            // If old_count == 0, it's a pure insertion at `from`.
            // If new_count == 0, it's a pure deletion at `from`.
            if old_count == 0 {
                out_lines.push(format!("@@ -{from},0 +{from},{new_count} @@"));
            } else if new_count == 0 {
                out_lines.push(format!("@@ -{from},{old_count} +{from},0 @@"));
            } else {
                out_lines.push(format!("@@ -{from},{old_count} +{from},{new_count} @@"));
            }
            for line in &sel_old {
                out_lines.push(format!("-{}", line));
            }
            for line in &sel_new {
                out_lines.push(format!("+{}", line));
            }
        }
        out_lines.push(String::new());
        Ok(out_lines.join("\n").into_bytes())
    }

    /// Collect the lines of `lines` whose 1-based absolute position falls in
    /// `from..=to` (inclusive). Missing positions simply contribute nothing.
    fn take_lines<'a>(lines: &[&'a str], from: u32, to: u32) -> Vec<&'a str> {
        lines
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                let ln = (*i as u32) + 1;
                ln >= from && ln <= to
            })
            .map(|(_, l)| *l)
            .collect()
    }

    // ---- tags (Phase 2) ----

    pub async fn tags(&self, repo_root: &Path) -> AppResult<Vec<crate::model::TagInfo>> {
        let out = self
            .run_utf8(
                repo_root,
                &[
                    "for-each-ref",
                    "--format=%(refname:short)%09%(objectname:short)%09%(objecttype)%09%(upstream:short)",
                    "refs/tags",
                ],
                false,
            )
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git tag 列表失败: {}",
                out.stderr.trim()
            )));
        }
        // Determine which tags exist on the remote (origin).
        let remote_tags = self.remote_tags(repo_root).await;
        let mut tags = Vec::new();
        for line in out.stdout.lines() {
            let mut parts = line.split('\t');
            let name = parts.next().unwrap_or("").to_string();
            let target = parts.next().unwrap_or("").to_string();
            let objtype = parts.next().unwrap_or("").to_string();
            let _upstream = parts.next().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            tags.push(crate::model::TagInfo {
                name: name.clone(),
                target,
                annotated: objtype == "tag",
                pushed: remote_tags.contains(&name),
            });
        }
        Ok(tags)
    }

    async fn remote_tags(&self, repo_root: &Path) -> Vec<String> {
        // Best effort; may fail offline. Skip entirely when there is no
        // remote (otherwise every tags() call would hang on ls-remote).
        let remotes = self
            .run_utf8(repo_root, &["remote"], false)
            .await
            .map(|o| o.stdout.trim().to_string())
            .unwrap_or_default();
        if remotes.is_empty() {
            return Vec::new();
        }
        // git ls-remote origin refs/tags/* — quick-fail on offline/unreachable:
        // wrap in a short timeout so a dead remote cannot stall the tags view.
        let out = self
            .run_with_stdin(repo_root, &["ls-remote", "origin", "refs/tags/*"], None, Duration::from_secs(5))
            .await;
        match out {
            Ok(o) if o.success => o
                .stdout
                .lines()
                .filter_map(|l| l.split_whitespace().nth(1))
                .map(|s| s.trim_start_matches("refs/tags/").to_string())
                .collect(),
            _ => Vec::new(),
        }
    }

    pub async fn tag_create(
        &self,
        repo_root: &Path,
        name: &str,
        reference: Option<&str>,
    ) -> AppResult<()> {
        // git tag <name> [ref] 无 `--` 分隔符支持：name/ref 以 `-` 开头会被
        // 当作选项（审计 D10），显式拒绝。
        if name.starts_with('-') {
            return Err(AppError::bad_request("名称不能以 - 开头"));
        }
        if let Some(r) = reference {
            if r.starts_with('-') {
                return Err(AppError::bad_request("ref 不能以 - 开头"));
            }
        }
        let mut args = vec!["tag", name];
        if let Some(r) = reference {
            args.push(r);
        }
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            let stderr = out.stderr.trim();
            if stderr.contains("already exists") {
                return Err(AppError::tag_exists(format!("Tag {} 已存在", name)));
            }
            if stderr.contains("is not a valid tag name")
                || stderr.contains("isn't a valid tag name")
                || stderr.contains("fatal: '\"'")
            {
                return Err(AppError::tag_invalid(format!("Tag 名称不合法: {name}")));
            }
            return Err(AppError::git_error(format!("git tag 创建失败: {stderr}")));
        }
        Ok(())
    }

    pub async fn tag_delete(&self, repo_root: &Path, name: &str) -> AppResult<()> {
        // git tag -d 无 `--` 分隔符支持：`-` 前缀 name 会被当作选项（审计 D10）。
        if name.starts_with('-') {
            return Err(AppError::bad_request("名称不能以 - 开头"));
        }
        let out = self
            .run_utf8(repo_root, &["tag", "-d", name], false)
            .await?;
        if !out.success {
            let stderr = out.stderr.trim();
            if stderr.contains("not found") || stderr.contains("not exist") {
                return Err(AppError::not_found(format!("Tag {} 不存在", name)));
            }
            return Err(AppError::git_error(format!("git tag -d 失败: {stderr}")));
        }
        Ok(())
    }

    pub async fn tag_push(&self, repo_root: &Path, name: &str) -> AppResult<()> {
        // git push origin <name> 无 `--` 分隔符支持：`-` 前缀 name 会被当作选项（审计 D10）。
        if name.starts_with('-') {
            return Err(AppError::bad_request("名称不能以 - 开头"));
        }
        let out = self
            .run_utf8(repo_root, &["push", "origin", name], true)
            .await?;
        if !out.success {
            let stderr = out.stderr.trim();
            if stderr.contains("already exists")
                || stderr.contains("rejected")
                || stderr.contains("fetch first")
                || stderr.contains("non-fast-forward")
            {
                return Err(AppError::conflict(format!(
                    "远程已存在同名 Tag {name}，推送被拒绝"
                )));
            }
            return Err(AppError::git_error(format!("git push tag 失败: {stderr}")));
        }
        Ok(())
    }

    // ---- graph (Phase 2) ----

    pub async fn graph(
        &self,
        repo_root: &Path,
        page: u32,
        per_page: u32,
    ) -> AppResult<crate::model::GraphResponse> {
        let skip = (page.saturating_sub(1)) * per_page;
        let fetch = per_page + 1; // fetch one extra to detect has_more
        let args = [
            "log",
            "--branches",
            "--tags",
            "HEAD",
            "--date-order",
            "--pretty=format:%H%x09%P%x09%an%x09%ar%x09%s",
            "--skip",
            &skip.to_string(),
            "--max-count",
            &fetch.to_string(),
        ];
        let out = self.run_utf8(repo_root, &args, true).await?; // complex (120s)
        if !out.success {
            return Err(AppError::git_error(format!(
                "git log --graph 失败: {}",
                out.stderr.trim()
            )));
        }
        // Current HEAD hash for highlighting.
        let head_hash = self
            .run_utf8(repo_root, &["rev-parse", "HEAD"], false)
            .await
            .map(|o| o.stdout.trim().to_string())
            .unwrap_or_default();

        let mut nodes = Vec::new();
        let mut has_more = false;
        for (idx, line) in out.stdout.lines().enumerate() {
            // Strip the graph prefix: find the first occurrence of a commit
            // marker followed by the record. The record starts after the last
            // graph-prefix column. Simplest robust approach: take substring
            // after the first `* ` node marker on the line.
            let rec = strip_graph_prefix(line);
            let rec = rec.trim();
            if rec.is_empty() {
                continue;
            }
            let mut parts = rec.split('\t');
            let hash = parts.next().unwrap_or("").to_string();
            let parents = parts.next().unwrap_or("").to_string();
            let author = parts.next().unwrap_or("").to_string();
            let relative = parts.next().unwrap_or("").to_string();
            let message = parts.next().unwrap_or("").to_string();
            if hash.is_empty() {
                continue;
            }
            if idx as u32 >= per_page {
                has_more = true;
                break;
            }
            let parent_list: Vec<String> = if parents.is_empty() {
                Vec::new()
            } else {
                parents
                    .split_whitespace()
                    .map(|s| s.to_string())
                    .collect()
            };
            nodes.push(crate::model::GraphNode {
                short_hash: hash.chars().take(7).collect(),
                hash: hash.clone(),
                parents: parent_list,
                author,
                relative_date: relative,
                message,
                is_current: hash == head_hash,
            });
        }
        Ok(crate::model::GraphResponse {
            nodes,
            has_more,
            cursor: if has_more {
                Some((page + 1).to_string())
            } else {
                None
            },
        })
    }

    // ---- blame (Phase 2) ----

    pub async fn blame(
        &self,
        repo_root: &Path,
        path: &str,
        from: Option<u32>,
        to: Option<u32>,
    ) -> AppResult<Vec<crate::model::BlameLine>> {
        // Reject binary files: git blame succeeds on binary files but the
        // output is meaningless, so detect NUL bytes in the file content.
        let full_path = repo_root.join(path);
        if full_path.exists() {
            let bytes = tokio::fs::read(&full_path).await.unwrap_or_default();
            if bytes.contains(&0u8) {
                return Err(AppError::bad_request("二进制文件无法 Blame"));
            }
        }
        let range_str: Option<String> = match (from, to) {
            (Some(f), Some(t)) => Some(format!("{f},{t}")),
            _ => None,
        };
        let mut args: Vec<&str> = vec!["blame", "--line-porcelain"];
        if let Some(r) = range_str.as_deref() {
            args.push("-L");
            args.push(r);
        }
        args.push("--");
        args.push(path);
        let out = self.run_utf8(repo_root, &args, true).await?;
        if !out.success {
            let stderr = out.stderr.trim();
            if stderr.contains("does not exist") || stderr.contains("No such") {
                return Err(AppError::not_found(format!("文件不存在: {path}")));
            }
            if stderr.contains("binary") || stderr.contains("Binary") {
                return Err(AppError::bad_request("二进制文件无法 Blame"));
            }
            // `-L from,to` 的 to 超过文件末尾时 git 报
            // "fatal: file X has only N lines"，属于范围越界而非服务端错误：
            // 返回空数组（前端据此把 hasMore 置 false，避免分页死循环）。
            if stderr.contains("has only") && stderr.contains("line") {
                return Ok(Vec::new());
            }
            return Err(AppError::git_error(format!("git blame 失败: {stderr}")));
        }
        parse_blame(&out.stdout)
    }

    // ---- conflict resolution (Phase 2) ----

    /// Read the three conflict versions via git show :1:/:2:/:3:.
    /// Returns (base, ours, theirs) — the caller swaps for rebase orientation.
    pub async fn conflict_versions(
        &self,
        repo_root: &Path,
        path: &str,
    ) -> AppResult<crate::model::ConflictContent> {
        let kind = self.conflict_kind_async(repo_root, path).await;
        let base = self.read_stage(repo_root, 1, path).await?;
        let ours = self.read_stage(repo_root, 2, path).await?;
        let theirs = self.read_stage(repo_root, 3, path).await?;
        // Binary detection via NUL sniff.
        let binary = base.as_ref().map(|s| s.as_bytes().contains(&0)).unwrap_or(false)
            || ours.as_ref().map(|s| s.as_bytes().contains(&0)).unwrap_or(false)
            || theirs.as_ref().map(|s| s.as_bytes().contains(&0)).unwrap_or(false);
        Ok(crate::model::ConflictContent {
            path: path.to_string(),
            kind,
            base,
            ours,
            theirs,
            binary,
        })
    }

    /// Async conflict kind detection using `git ls-files -u`.
    async fn conflict_kind_async(&self, repo_root: &Path, path: &str) -> String {
        let out = self
            .run_utf8(repo_root, &["ls-files", "-u", "--", path], false)
            .await;
        let mut stages = std::collections::HashSet::new();
        if let Ok(o) = out {
            for line in o.stdout.lines() {
                // Format: "<mode> <object> <stage>\t<path>"
                if let Some(tab_idx) = line.find('\t') {
                    let meta = &line[..tab_idx];
                    if let Some(stage) = meta.split_whitespace().nth(2) {
                        if let Ok(s) = stage.parse::<u8>() {
                            stages.insert(s);
                        }
                    }
                }
            }
        }
        match (stages.contains(&1), stages.contains(&2), stages.contains(&3)) {
            (true, true, true) => "UU".to_string(),  // both modified
            (true, false, true) => "DU".to_string(), // deleted by us: base+theirs, no ours
            (true, true, false) => "UD".to_string(), // deleted by them: base+ours, no theirs
            (true, false, false) => "DD".to_string(), // both deleted: base only
            (false, true, true) => "AA".to_string(), // both added: ours+theirs, no base
            (false, false, false) => "AA".to_string(), // fallback: treat as both added
            _ => "UU".to_string(),
        }
    }

    async fn read_stage(&self, repo_root: &Path, stage: u8, path: &str) -> AppResult<Option<String>> {
        let out = self
            .run_utf8(repo_root, &["show", &format!(":{}:{}", stage, path)], false)
            .await?;
        if out.success {
            Ok(Some(out.stdout))
        } else {
            // Stage missing (e.g. DU: no ours stage) — treat as empty/None.
            Ok(None)
        }
    }

    pub async fn conflict_resolve(
        &self,
        repo_root: &Path,
        path: &str,
        content: &str,
    ) -> AppResult<()> {
        // Write the resolved content to the worktree file, then git add.
        let full = repo_root.join(path);
        if let Some(parent) = full.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| AppError::git_error(format!("创建目录失败: {e}")))?;
        }
        tokio::fs::write(&full, content.as_bytes())
            .await
            .map_err(|e| AppError::git_error(format!("写入解决结果失败: {e}")))?;
        let out = self
            .run_utf8(repo_root, &["add", "--", path], false)
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git add 标记解决失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn rebase_abort(&self, repo_root: &Path) -> AppResult<()> {
        let out = self
            .run_utf8(repo_root, &["rebase", "--abort"], false)
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git rebase --abort 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn rebase_continue(&self, repo_root: &Path) -> AppResult<()> {
        // Inject `-c core.editor=true -c sequence.editor=true` so that rebase
        // steps needing an editor (reword/squash during continue) are skipped
        // instead of hanging until timeout. `git rebase --abort` never opens an
        // editor, so rebase_abort needs no such injection.
        let out = self
            .run_utf8(
                repo_root,
                &[
                    "-c",
                    "core.editor=true",
                    "-c",
                    "sequence.editor=true",
                    "rebase",
                    "--continue",
                ],
                false,
            )
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git rebase --continue 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    // ---- branch delete (Phase 2) ----

    pub async fn branch_delete(&self, repo_root: &Path, name: &str) -> AppResult<()> {
        // `-` 前缀 name 会被 git 当作选项（审计 D10）；显式拒绝。
        if name.starts_with('-') {
            return Err(AppError::bad_request("分支名不能以 - 开头"));
        }
        // Pre-check: cannot delete current branch.
        let current = self.current_branch(repo_root).await.unwrap_or_default();
        if current == name {
            return Err(AppError::branch_in_use("不能删除当前分支"));
        }
        // Check merged state relative to the current branch.
        let merged = self
            .run_utf8(
                repo_root,
                &["branch", "--merged", &current, "--format=%(refname:short)"],
                false,
            )
            .await;
        let is_merged = merged
            .map(|o| o.stdout.lines().any(|l| l.trim() == name))
            .unwrap_or(false);
        if is_merged {
            // Safe delete.
            let out = self
                .run_utf8(repo_root, &["branch", "-d", name], false)
                .await?;
            if !out.success {
                return Err(AppError::git_error(format!(
                    "git branch -d 失败: {}",
                    out.stderr.trim()
                )));
            }
            return Ok(());
        }
        // Unmerged: return the unmerged commit list and require force flag.
        let commits = self
            .run_utf8(
                repo_root,
                &["log", &format!("{current}..{name}"), "--oneline"],
                false,
            )
            .await
            .map(|o| o.stdout.lines().map(|l| l.to_string()).collect::<Vec<_>>())
            .unwrap_or_default();
        Err(AppError::branch_unmerged(format!(
            "分支 {name} 未合并，包含 {} 个未合并提交，强制删除需确认",
            commits.len()
        )))
    }

    pub async fn branch_delete_force(&self, repo_root: &Path, name: &str) -> AppResult<()> {
        // `-` 前缀 name 会被 git 当作选项（审计 D10）；显式拒绝。
        if name.starts_with('-') {
            return Err(AppError::bad_request("分支名不能以 - 开头"));
        }
        let current = self.current_branch(repo_root).await.unwrap_or_default();
        if current == name {
            return Err(AppError::branch_in_use("不能删除当前分支"));
        }
        let out = self
            .run_utf8(repo_root, &["branch", "-D", name], false)
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git branch -D 失败: {}",
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    // ---- stash show (Phase 2) ----

    pub async fn stash_show(&self, repo_root: &Path, id: u32) -> AppResult<crate::model::StashShowEntry> {
        let stash_ref = format!("stash@{{{}}}", id);
        // `-p --stat`：--stat 输出 "path | N ++--" 行供 files 解析；-p 输出 diff 正文。
        let out = self
            .run_utf8(repo_root, &["stash", "show", "-p", "--stat", &stash_ref], false)
            .await?;
        if !out.success {
            let stderr = out.stderr.trim();
            // stash@{N} 不存在（越界）时返回 not_found 而非 500 GIT_ERROR。
            // git 在仓库无 stash / 请求越界时输出：
            //   "fatal: log for 'stash' only has N entries"
            // 或（stash 为空时）
            //   "stash@{N} is not a valid reference"
            if stderr.contains("log for 'stash' only has")
                || (stderr.contains("stash@{") && stderr.contains("is not a valid reference"))
            {
                return Err(AppError::not_found(format!(
                    "stash@{id} 不存在（可能已被删除）"
                )));
            }
            return Err(AppError::git_error(format!(
                "git stash show 失败: {stderr}"
            )));
        }
        // Parse stat lines (" path | N ++--" or "path | N +") and diff body.
        let diff = out.stdout.clone();
        let mut files = Vec::new();
        for line in out.stdout.lines() {
            // stat lines look like: " src/foo.rs | 12 +++++-----"
            if let Some(pipe_idx) = line.rfind('|') {
                let path = line[..pipe_idx].trim().to_string();
                if path.is_empty() || path.starts_with("stash@") {
                    continue;
                }
                // Count +/- chars in the tail.
                let tail = &line[pipe_idx + 1..];
                let additions = tail.chars().filter(|c| *c == '+').count() as u32;
                let deletions = tail.chars().filter(|c| *c == '-').count() as u32;
                if additions == 0 && deletions == 0 && !tail.contains("Bin") {
                    continue;
                }
                files.push(crate::model::StashFileEntry {
                    status: "M".to_string(),
                    path,
                    additions,
                    deletions,
                });
            }
        }
        Ok(crate::model::StashShowEntry {
            id,
            files,
            diff,
        })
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
            let stderr = out.stderr.trim();
            // stash apply/pop 与工作区变更冲突时 git 在 stderr 输出 CONFLICT 信号；
            // 按审计要求返回 409 CONFLICT 而非 500 GIT_ERROR。
            if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
                return Err(AppError::conflict(format!("stash 应用冲突: {stderr}")));
            }
            return Err(AppError::git_error(format!(
                "git stash 应用失败: {stderr}"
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
            let stderr = out.stderr.trim();
            // stash@{N} 不存在（越界）时返回 not_found 而非 500 GIT_ERROR。
            // git 在仓库有 stash 但请求越界时输出 "fatal: log for 'stash' only has N entries"。
            if stderr.contains("log for 'stash' only has")
                || (stderr.contains("stash@{") && stderr.contains("is not a valid reference"))
            {
                return Err(AppError::not_found(format!(
                    "stash@{id} 不存在（可能已被删除）"
                )));
            }
            return Err(AppError::git_error(format!(
                "git stash drop 失败: {stderr}"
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
            "hard" => "--hard",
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

/// Strip the `git log --graph` ASCII prefix from a line, returning the part
/// that carries the `%H\t%P\t...` record.
fn strip_graph_prefix(line: &str) -> &str {
    // Without --graph, each line is already the raw record (hash\tparents\t...).
    // With --graph, the line starts with graph chars (*, |, /, \, etc.) before
    // the record. We detect graph prefix by checking if the line starts with a
    // graph character; if not, return the line as-is.
    if line.is_empty() {
        return line;
    }
    // Graph prefix chars: *, |, /, \, >, <, space. If the first non-space char
    // is a hex digit (0-9a-f), this is a raw record without graph prefix.
    let trimmed = line.trim_start();
    if let Some(first_ch) = trimmed.chars().next() {
        if first_ch.is_ascii_hexdigit() {
            return trimmed;
        }
    }
    // Has graph prefix: find the record after the last `* ` node marker.
    if let Some(first_tab) = line.find('\t') {
        let rec_start = line[..first_tab]
            .rfind("* ")
            .map(|i| i + 2)
            .unwrap_or(first_tab);
        let rec_start = if rec_start <= first_tab { rec_start } else { first_tab };
        &line[rec_start.min(line.len())..]
    } else {
        line
    }
}

/// Parse `git blame --line-porcelain` output into BlameLine entries.
fn parse_blame(raw: &str) -> AppResult<Vec<crate::model::BlameLine>> {
    let mut lines = Vec::new();
    // --line-porcelain: each group starts with "<hash> <orig-line> <final-line> <num-lines>"
    // followed by metadata (author, author-time, ...) and the content line.
    let mut iter = raw.lines().peekable();
    while let Some(line) = iter.next() {
        if line.is_empty() {
            continue;
        }
        // Group header: 40-hex hash + 3 numbers.
        let mut parts = line.split_whitespace();
        let hash = parts.next().unwrap_or("").to_string();
        if hash.len() < 7 {
            continue;
        }
        let _orig = parts.next().unwrap_or("0");
        let final_line = parts.next().unwrap_or("0").parse::<u32>().unwrap_or(0);
        let _num = parts.next().unwrap_or("0");
        // Skip metadata lines (author/author-time/... until content).
        let mut author = String::new();
        let mut rel_date = String::new();
        loop {
            match iter.peek() {
                Some(next) if next.starts_with("author ") => {
                    author = next.trim_start_matches("author ").to_string();
                    iter.next();
                }
                Some(next) if next.starts_with("author-time ") => {
                    let ts = next
                        .trim_start_matches("author-time ")
                        .trim()
                        .parse::<i64>()
                        .unwrap_or(0);
                    rel_date = relative_time(ts);
                    iter.next();
                }
                Some(next) if next.starts_with('\t') => {
                    // Content line.
                    let content = next.trim_start_matches('\t').to_string();
                    iter.next();
                    lines.push(crate::model::BlameLine {
                        short_hash: hash.chars().take(7).collect(),
                        hash: hash.clone(),
                        author,
                        relative_date: rel_date,
                        line_number: final_line,
                        content,
                    });
                    break;
                }
                Some(_) => {
                    // Other metadata (summary, filename, boundary...) — skip.
                    iter.next();
                }
                None => break,
            }
        }
    }
    Ok(lines)
}

fn relative_time(ts: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let diff = now - ts;
    if diff < 60 {
        "刚刚".to_string()
    } else if diff < 3600 {
        format!("{} 分钟前", diff / 60)
    } else if diff < 86400 {
        format!("{} 小时前", diff / 3600)
    } else {
        format!("{} 天前", diff / 86400)
    }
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
    // git diff emits "Binary files a/<path> and b/<path> differ" (or, for
    // format-patch output, "GIT binary patch"). The previous check for the
    // exact substring "Binary files differ" missed the common form because
    // the file names sit between "Binary files" and "differ"; match the
    // stable prefix "Binary files" instead.
    if raw.contains("Binary files") || raw.contains("GIT binary patch") {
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
