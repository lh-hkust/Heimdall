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

/// Raw (byte-exact) git invocation result. Unlike [`GitOutput`], stdout is kept
/// as raw bytes so binary blob content (e.g. for the `file/raw` endpoint) is
/// never mangled by a lossy UTF-8 conversion.
pub struct GitRawOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub success: bool,
}

const SIMPLE_OP_TIMEOUT: Duration = Duration::from_secs(15);
const COMPLEX_OP_TIMEOUT: Duration = Duration::from_secs(120);
/// Prefix length sniffed to detect binary files (NUL byte presence).
const BINARY_SNIFF_SIZE: usize = 8192;
/// Substrings that indicate a merge/stash/apply conflict in git stderr.
/// Union of the signals historically checked in stash_pop / pull / merge.
pub(crate) const CONFLICT_SIGNALS: &[&str] = &[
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
        let out = self.run_raw(repo_root, args, stdin_data, budget).await?;
        Ok(GitOutput {
            stdout: String::from_utf8_lossy(&out.stdout).to_string(),
            stderr: out.stderr,
            success: out.success,
        })
    }

    /// Run git keeping stdout as raw bytes (byte-exact, no lossy UTF-8
    /// conversion). Used by blob-reading endpoints such as `file/raw` where
    /// binary content must round-trip unchanged. stdout is drained to a byte
    /// vector instead of a String.
    pub async fn run_raw(
        &self,
        repo_root: &Path,
        args: &[&str],
        stdin_data: Option<&[u8]>,
        budget: Duration,
    ) -> AppResult<GitRawOutput> {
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
            // Clear inherited git env vars: if Heimdall is started from inside
            // a git work tree, GIT_DIR/GIT_WORK_TREE/GIT_INDEX_FILE would leak
            // into every child and make it operate on the wrong repository.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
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
        let mut stdout_buf: Vec<u8> = Vec::new();
        let mut stderr_buf: Vec<u8> = Vec::new();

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

        Ok(GitRawOutput {
            stdout: stdout_buf,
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

    /// Run a continuation-style command with `core.editor=true` so the commit
    /// message editor never blocks (cherry-pick --continue, revert --continue).
    pub async fn run_utf8_with_stdin_editor(
        &self,
        repo_root: &Path,
        args: &[&str],
        complex: bool,
    ) -> AppResult<GitOutput> {
        let prefixed: Vec<&str> = [
            "-c",
            "core.quotepath=false",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.editor=true",
        ]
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
        // Unified op-in-progress discriminator (rebase > revert > cherry-pick > merge).
        resp.op_in_progress = self.op_in_progress(repo_root).await;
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

    /// Detect which Git operation is currently in progress for this repo.
    /// Precedence: rebase > revert > cherry-pick > merge.
    ///
    /// Uses `git rev-parse --git-path` so linked worktrees (where `.git` is a
    /// file pointing at the real gitdir) resolve the correct state files.
    pub async fn op_in_progress(&self, repo_root: &Path) -> Option<String> {
        // Resolve the real git dir once (handles linked worktrees where `.git`
        // is a file); state files live under it. This keeps the probe at ONE
        // git invocation per status call (the status endpoint is on the hot
        // path and must stay well under the 500ms refresh budget).
        let gitdir = self.git_dir(repo_root).await?;
        let gitdir = Path::new(&gitdir);
        // rebase: rebase-merge or rebase-apply directory
        if gitdir.join("rebase-merge").is_dir() || gitdir.join("rebase-apply").is_dir() {
            return Some("rebase".to_string());
        }
        // revert: REVERT_HEAD — must be checked BEFORE CHERRY_PICK_HEAD
        // (git revert and cherry-pick share the sequencer but the HEAD files
        // are mutually exclusive; checking REVERT_HEAD first prevents a revert
        // conflict from being misreported as cherry-pick).
        if gitdir.join("REVERT_HEAD").exists() {
            return Some("revert".to_string());
        }
        // cherry-pick: CHERRY_PICK_HEAD
        if gitdir.join("CHERRY_PICK_HEAD").exists() {
            return Some("cherry-pick".to_string());
        }
        // merge: MERGE_HEAD
        if gitdir.join("MERGE_HEAD").exists() {
            return Some("merge".to_string());
        }
        None
    }

    /// Resolve the real git directory (`.git` file or directory) for a repo.
    pub async fn git_dir(&self, repo_root: &Path) -> Option<String> {
        let out = self
            .run_utf8(repo_root, &["rev-parse", "--absolute-git-dir"], false)
            .await
            .ok()?;
        if out.success {
            let p = out.stdout.trim();
            if !p.is_empty() {
                return Some(p.to_string());
            }
        }
        None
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

    // ---- raw blob read (Phase 3: file/raw) ----

    /// Read the blob at `<ref>:<path>` as raw bytes (byte-exact, binary-safe).
    ///
    /// Uses `git cat-file blob` instead of `git show`: `show` applies smudge
    /// filters and (on some configs) line-ending conversions, while `cat-file`
    /// returns the stored object bytes untouched. Combined with
    /// `-c core.autocrlf=false`, the returned bytes are identical to the
    /// committed blob.
    ///
    /// Returns `Ok(None)` when the ref or path does not resolve to a blob
    /// (caller decides the HTTP mapping, typically 404).
    pub async fn raw_blob(
        &self,
        repo_root: &Path,
        reference: &str,
        path: &str,
    ) -> AppResult<Option<Vec<u8>>> {
        let spec = format!("{reference}:{path}");
        let out = self
            .run_raw(repo_root, &["cat-file", "blob", &spec], None, Duration::from_secs(15))
            .await?;
        if !out.success {
            return Ok(None);
        }
        Ok(Some(out.stdout))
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
        // Compute line-level three-way alignment blocks for non-binary conflicts.
        let blocks = if !binary {
            let b = base.as_deref().unwrap_or("");
            let o = ours.as_deref().unwrap_or("");
            let t = theirs.as_deref().unwrap_or("");
            Some(diff3_blocks(b, o, t))
        } else {
            None
        };
        Ok(crate::model::ConflictContent {
            path: path.to_string(),
            kind,
            base,
            ours,
            theirs,
            binary,
            blocks,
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
            "--pretty=format:%H%x09%P%x09%an%x09%ar%x09%s",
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
            let parents = parts
                .next()
                .unwrap_or("")
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
            let author = parts.next().unwrap_or("").to_string();
            let relative = parts.next().unwrap_or("").to_string();
            let message = parts.next().unwrap_or("").to_string();
            if hash.is_empty() {
                continue;
            }
            commits.push(CommitEntry {
                hash: hash.clone(),
                short_hash: hash.chars().take(7).collect(),
                parents,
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

    /// 轻量 `git status --porcelain=v1 -z`（T0: 3.1.2 D5）。
    ///
    /// 仅 XY + path，不跑 binary 检测/分支解析/op_in_progress 检测。
    /// 用于文件树 API 的 git_status 标注。复用 run_raw 的并发控制与环境加固。
    pub async fn run_porcelain_status(&self, root: &Path) -> AppResult<Vec<u8>> {
        let out = self
            .run_raw(
                root,
                &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
                None,
                SIMPLE_OP_TIMEOUT,
            )
            .await?;
        Ok(out.stdout)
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
        op_in_progress: None,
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

// ======================= Phase 3 commands =======================

impl GitExecutor {
    /// Pre-check a list of commits: all must resolve to commit objects, and
    /// none may be merge commits (parents > 1) — unless allow_merge is set.
    /// Returns the parent count for each commit (0 for root commits).
    pub async fn commit_parent_counts(
        &self,
        repo_root: &Path,
        hashes: &[String],
    ) -> AppResult<Vec<(String, usize)>> {
        let mut counts = Vec::with_capacity(hashes.len());
        for h in hashes {
            // Verify it resolves to a commit object.
            let verify = self
                .run_utf8(repo_root, &["rev-parse", "--verify", &format!("{h}^{{commit}}")], false)
                .await?;
            if !verify.success {
                return Err(AppError::not_found(format!("提交不存在: {h}")));
            }
            // Count parents.
            let out = self
                .run_utf8(
                    repo_root,
                    &["rev-list", "--parents", "-n", "1", h],
                    false,
                )
                .await?;
            let mut fields = out.stdout.split_whitespace();
            let _commit = fields.next();
            let parent_count = fields.count();
            counts.push((h.clone(), parent_count));
        }
        Ok(counts)
    }

    /// `git cherry-pick <hash>...` — apply one or more commits onto HEAD.
    /// Returns a classification of the failure via stderr signals.
    pub async fn cherry_pick(&self, repo_root: &Path, commits: &[String]) -> AppResult<GitOutput> {
        let mut args = vec!["cherry-pick"];
        args.extend(commits.iter().map(|s| s.as_str()));
        self.run_utf8(repo_root, &args, true).await
    }

    pub async fn cherry_pick_abort(&self, repo_root: &Path) -> AppResult<()> {
        let out = self.run_utf8(repo_root, &["cherry-pick", "--abort"], false).await?;
        if !out.success {
            return Err(AppError::git_error(format!("git cherry-pick --abort 失败: {}", out.stderr.trim())));
        }
        Ok(())
    }

    pub async fn cherry_pick_skip(&self, repo_root: &Path) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["cherry-pick", "--skip"], false).await
    }

    /// `git revert <hash>...` — reverse commits onto HEAD.
    pub async fn revert(&self, repo_root: &Path, commits: &[String]) -> AppResult<GitOutput> {
        let mut args = vec!["revert"];
        args.extend(commits.iter().map(|s| s.as_str()));
        self.run_utf8(repo_root, &args, false).await
    }

    pub async fn revert_abort(&self, repo_root: &Path) -> AppResult<()> {
        let out = self.run_utf8(repo_root, &["revert", "--abort"], false).await?;
        if !out.success {
            return Err(AppError::git_error(format!("git revert --abort 失败: {}", out.stderr.trim())));
        }
        Ok(())
    }

    pub async fn revert_skip(&self, repo_root: &Path) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["revert", "--skip"], false).await
    }

    /// Read-only rebase todo preview: `git rev-list --reverse --topo-order
    /// --no-merges <upstream>..HEAD` with `%H%x09%s`. Does NOT start a rebase.
    pub async fn rebase_todo(
        &self,
        repo_root: &Path,
        upstream: &str,
    ) -> AppResult<Vec<crate::model::RebaseTodoEntry>> {
        // Validate upstream resolves to a commit.
        let verify = self
            .run_utf8(repo_root, &["rev-parse", "--verify", &format!("{upstream}^{{commit}}")], false)
            .await?;
        if !verify.success {
            return Err(AppError::branch_not_found(format!("起点引用不存在: {upstream}")));
        }
        let range = format!("{upstream}..HEAD");
        let out = self
            .run_utf8(
                repo_root,
                &[
                    "rev-list",
                    "--reverse",
                    "--topo-order",
                    "--no-merges",
                    &range,
                    "--pretty=format:%H%x09%s",
                ],
                false,
            )
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!("git rev-list 失败: {}", out.stderr.trim())));
        }
        let mut entries = Vec::new();
        // rev-list --pretty emits "commit <hash>" header lines interleaved with
        // the formatted line; filter to lines containing the tab separator.
        for line in out.stdout.lines() {
            if let Some((hash, subject)) = line.split_once('\t') {
                if hash.len() >= 7 {
                    entries.push(crate::model::RebaseTodoEntry {
                        action: "pick".to_string(),
                        hash: hash.to_string(),
                        message: None,
                        subject: subject.to_string(),
                    });
                }
            }
        }
        Ok(entries)
    }

    /// Validate rebase entries against the actual `rev-list` todo set.
    pub fn validate_rebase_entries(
        &self,
        entries: &[crate::model::RebaseTodoEntry],
        todo: &[crate::model::RebaseTodoEntry],
    ) -> AppResult<()> {
        // Hash sets must match exactly (drop rows keep the hash).
        let actual: std::collections::HashSet<&str> =
            todo.iter().map(|e| e.hash.as_str()).collect();
        let provided: std::collections::HashSet<&str> =
            entries.iter().map(|e| e.hash.as_str()).collect();
        if actual != provided {
            return Err(AppError::bad_request(
                "entries 提交集合与原始 todo 不一致（缺失或多余 hash）",
            ));
        }
        if entries.is_empty() {
            return Err(AppError::bad_request("entries 不能为空"));
        }
        // First entry must not be squash/fixup.
        if let Some(first) = entries.first() {
            if first.action == "squash" || first.action == "fixup" {
                return Err(AppError::bad_request(
                    "首项不得为 squash/fixup（git rebase -i 语义）",
                ));
            }
        }
        // Every squash/fixup must follow a pick/reword (allow chained squash).
        let mut prev_ok = false;
        for e in entries {
            match e.action.as_str() {
                "squash" | "fixup" => {
                    if !prev_ok {
                        return Err(AppError::bad_request(
                            "squash/fixup 的前驱必须是 pick/reword",
                        ));
                    }
                    prev_ok = true;
                }
                "pick" | "reword" => prev_ok = true,
                "drop" => prev_ok = false,
                other => {
                    return Err(AppError::bad_request(format!("未知 action: {other}")));
                }
            }
        }
        // At least one non-drop entry.
        if !entries.iter().any(|e| e.action != "drop") {
            return Err(AppError::bad_request("至少保留一个非 drop 项"));
        }
        Ok(())
    }

    /// Perform an interactive rebase with a pre-generated todo list and
    /// optional reword/squash message queue.
    ///
    /// Strategy: write the desired todo to a temp file; set GIT_SEQUENCE_EDITOR
    /// to a tiny script that copies it onto the file git passes as $1, and
    /// GIT_EDITOR to a script that feeds queued messages. Env injection only,
    /// no shell string interpolation.
    pub async fn rebase_interactive(
        &self,
        repo_root: &Path,
        upstream: &str,
        entries: &[crate::model::RebaseTodoEntry],
        work_dir: &Path,
    ) -> AppResult<GitOutput> {
        // Build todo text: `action <hash> <subject>` per line.
        let mut todo_text = String::new();
        for e in entries {
            let action = e.action.as_str();
            let subject = if e.subject.trim().is_empty() {
                "commit"
            } else {
                e.subject.trim()
            };
            todo_text.push_str(&format!("{action} {} {subject}\n", e.hash));
        }

        // Message queue for reword (one message per reword row, in order).
        let mut queue_text = String::new();
        for e in entries {
            if e.action == "reword" {
                if let Some(msg) = &e.message {
                    queue_text.push_str(msg);
                    queue_text.push('\0');
                } else {
                    // No new message supplied: keep the original subject by
                    // emitting an empty message (git keeps the existing one).
                    queue_text.push('\0');
                }
            }
        }

        let todo_file = work_dir.join("heimdall-todo.txt");
        let queue_file = work_dir.join("heimdall-msgq");
        std::fs::write(&todo_file, todo_text)
            .map_err(|e| AppError::internal(format!("写入 todo 临时文件失败: {e}")))?;
        std::fs::write(&queue_file, queue_text)
            .map_err(|e| AppError::internal(format!("写入消息队列临时文件失败: {e}")))?;

        // Editor injection: point GIT_SEQUENCE_EDITOR / GIT_EDITOR at our own
        // binary (current_exe) + internal subcommands. This is zero-dependency
        // (no python / sh script), cross-platform, and git invokes the editor
        // value as a command line with the target file appended as $1.
        let exe = std::env::current_exe()
            .map_err(|e| AppError::internal(format!("无法解析当前可执行文件路径: {e}")))?;
        let exe_str = exe.to_string_lossy().replace('\\', "/");
        // GIT_SEQUENCE_EDITOR: `<exe> _heimdall-seq-editor <source>`.
        // git appends the target todo path as $1 → args become:
        //   <exe> _heimdall-seq-editor <source> <git-todo>
        let seq_env = format!("\"{}\" _heimdall-seq-editor \"{}\"", exe_str, todo_file.to_string_lossy().replace('\\', "/"));
        // GIT_EDITOR: `<exe> _heimdall-msg-editor <queue>`.
        // git appends the COMMIT_EDITMSG path as $1 → args become:
        //   <exe> _heimdall-msg-editor <queue> <git-target>
        let msg_env = format!("\"{}\" _heimdall-msg-editor \"{}\"", exe_str, queue_file.to_string_lossy().replace('\\', "/"));
        let out = self
            .run_with_env(
                repo_root,
                &["rebase", "-i", upstream],
                COMPLEX_OP_TIMEOUT,
                &[
                    ("GIT_SEQUENCE_EDITOR", seq_env),
                    ("GIT_EDITOR", msg_env),
                    ("GIT_TERMINAL_PROMPT", "0".to_string()),
                ],
            )
            .await;

        // Always clean up the temp todo; keep the message queue when the rebase
        // is suspended by a conflict so `rebase --continue` can consume the
        // remaining reword/squash messages (spec: queue file bound to the
        // rebase state, survives across continue).
        let _ = std::fs::remove_file(&todo_file);
        match &out {
            Ok(o) if o.success => {
                let _ = std::fs::remove_file(&queue_file);
            }
            _ => {}
        }
        out
    }

    /// `git rebase --continue`, consuming the leftover reword/squash message
    /// queue if one exists from an interactive rebase that hit a conflict.
    /// Phase 3: unlike the Phase 2 continue (core.editor=true which would drop
    /// queued reword messages), this injects GIT_EDITOR to feed the queue.
    pub async fn rebase_continue_with_queue(
        &self,
        repo_root: &Path,
        git_dir: &Path,
    ) -> AppResult<GitOutput> {
        let queue_file = git_dir.join("heimdall-msgq");
        if queue_file.exists() {
            // Editor injection: point GIT_EDITOR at our own binary + the
            // `_heimdall-msg-editor` subcommand so continue consumes the
            // leftover reword/squash messages with zero external dependency.
            let exe = std::env::current_exe()
                .map_err(|e| AppError::internal(format!("无法解析当前可执行文件路径: {e}")))?;
            let exe_str = exe.to_string_lossy().replace('\\', "/");
            let msg_env = format!("\"{}\" _heimdall-msg-editor \"{}\"", exe_str, queue_file.to_string_lossy().replace('\\', "/"));
            let out = self
                .run_with_env(
                    repo_root,
                    &["-c", "sequence.editor=true", "rebase", "--continue"],
                    SIMPLE_OP_TIMEOUT,
                    &[("GIT_EDITOR", msg_env), ("GIT_TERMINAL_PROMPT", "0".to_string())],
                )
                .await;
            // Consumed fully? Drop the queue when empty so a later continue
            // falls back to the plain editor skip.
            if out.as_ref().map(|o| o.success).unwrap_or(false) && queue_file.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
                let _ = std::fs::remove_file(&queue_file);
            }
            out
        } else {
            // No leftover queue: plain continue with editors skipped.
            self.rebase_continue(repo_root).await.map(|_| GitOutput {
                stdout: String::new(),
                stderr: String::new(),
                success: true,
            })
        }
    }

    /// Run git with a custom env map (for GIT_SEQUENCE_EDITOR/GIT_EDITOR).
    async fn run_with_env(
        &self,
        repo_root: &Path,
        args: &[&str],
        budget: Duration,
        envs: &[(&str, String)],
    ) -> AppResult<GitOutput> {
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
            .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=5")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for (k, v) in envs {
            cmd.env(k, v);
        }
        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| AppError::git_error(format!("git 进程启动失败: {e}")))?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let mut stdout_buf: Vec<u8> = Vec::new();
        let mut stderr_buf: Vec<u8> = Vec::new();

        let drain_and_wait = async {
            let read_stdout = async {
                if let Some(mut so) = stdout {
                    let mut buf = [0u8; 8192];
                    loop {
                        match so.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => stdout_buf.extend_from_slice(&buf[..n]),
                        }
                    }
                }
            };
            let read_stderr = async {
                if let Some(mut se) = stderr {
                    let mut buf = [0u8; 8192];
                    loop {
                        match se.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => stderr_buf.extend_from_slice(&buf[..n]),
                        }
                    }
                }
            };
            let (_, _) = tokio::join!(read_stdout, read_stderr);
            child.wait().await
        };

        let status = match timeout(budget, drain_and_wait).await {
            Ok(res) => res.map_err(|e| AppError::git_error(format!("git 输出读取失败: {e}")))?,
            Err(_) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Err(AppError::git_timeout(format!("git 命令超时: {args:?}")));
            }
        };

        Ok(GitOutput {
            stdout: String::from_utf8_lossy(&stdout_buf).to_string(),
            stderr: String::from_utf8_lossy(&stderr_buf).to_string(),
            success: status.success(),
        })
    }

    /// `git worktree list --porcelain` → parsed entries.
    pub async fn worktrees(&self, repo_root: &Path) -> AppResult<Vec<crate::model::WorktreeEntry>> {
        let out = self
            .run_utf8(repo_root, &["worktree", "list", "--porcelain"], false)
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!("git worktree list 失败: {}", out.stderr.trim())));
        }
        let mut entries = Vec::new();
        let mut cur: Option<crate::model::WorktreeEntry> = None;
        for raw in out.stdout.lines() {
            let line = raw.trim_end();
            if line.is_empty() {
                if let Some(e) = cur.take() {
                    entries.push(e);
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("worktree ") {
                let e = cur.get_or_insert(crate::model::WorktreeEntry {
                    path: rest.to_string(),
                    branch: None,
                    head: None,
                    detached: false,
                    locked: false,
                    prunable: false,
                    main: false,
                });
                e.path = rest.to_string();
            } else if let Some(rest) = line.strip_prefix("HEAD ") {
                if let Some(e) = cur.as_mut() {
                    e.head = Some(rest.to_string());
                }
            } else if let Some(rest) = line.strip_prefix("branch ") {
                if let Some(e) = cur.as_mut() {
                    e.branch = Some(rest.trim_start_matches("refs/heads/").to_string());
                }
            } else if line == "detached" {
                if let Some(e) = cur.as_mut() {
                    e.detached = true;
                }
            } else if line == "locked" || line.starts_with("locked ") {
                if let Some(e) = cur.as_mut() {
                    e.locked = true;
                }
            } else if line == "prunable" {
                if let Some(e) = cur.as_mut() {
                    e.prunable = true;
                }
            }
        }
        if let Some(e) = cur.take() {
            entries.push(e);
        }
        // Mark the main worktree: path equals the repo root (canonicalized).
        let root_canon = crate::fsutil::canonicalize_quiet(repo_root);
        for e in &mut entries {
            if let Some(rc) = &root_canon {
                if crate::fsutil::canonicalize_quiet(Path::new(&e.path)).as_deref() == Some(rc.as_str()) {
                    e.main = true;
                }
            }
        }
        Ok(entries)
    }

    /// `git worktree add [-b <branch>] <path> <ref>`
    pub async fn worktree_add(
        &self,
        repo_root: &Path,
        path: &Path,
        reference: &str,
        new_branch: bool,
        branch_name: Option<&str>,
    ) -> AppResult<GitOutput> {
        let mut args: Vec<String> = vec!["worktree".into(), "add".into()];
        if new_branch {
            let bn = branch_name.unwrap_or(reference);
            args.push("-b".into());
            args.push(bn.to_string());
        }
        args.push(path.to_string_lossy().to_string());
        args.push(reference.to_string());
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        self.run_utf8(repo_root, &arg_refs, true).await
    }

    /// `git worktree remove [--force] <path>`
    pub async fn worktree_remove(&self, repo_root: &Path, path: &Path, force: bool) -> AppResult<GitOutput> {
        let mut args: Vec<String> = vec!["worktree".into(), "remove".into()];
        if force {
            args.push("--force".into());
        }
        args.push(path.to_string_lossy().to_string());
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        self.run_utf8(repo_root, &arg_refs, false).await
    }

    pub async fn worktree_lock(&self, repo_root: &Path, path: &Path) -> AppResult<GitOutput> {
        let p = path.to_string_lossy();
        self.run_utf8(repo_root, &["worktree", "lock", p.as_ref()], false).await
    }

    pub async fn worktree_unlock(&self, repo_root: &Path, path: &Path) -> AppResult<GitOutput> {
        let p = path.to_string_lossy();
        self.run_utf8(repo_root, &["worktree", "unlock", p.as_ref()], false).await
    }

    /// List submodules: parse .gitmodules (if present) + `git submodule status`.
    pub async fn submodules(&self, repo_root: &Path) -> AppResult<Vec<crate::model::SubmoduleEntry>> {
        // No .gitmodules => no submodules (the common case; must not 500).
        if !repo_root.join(".gitmodules").exists() {
            return Ok(Vec::new());
        }
        // Parse .gitmodules: path -> url.
        let cfg = self
            .run_utf8(
                repo_root,
                &["config", "-f", ".gitmodules", "--list", "--null"],
                false,
            )
            .await?;
        if !cfg.success {
            // Bad config line.
            let msg = cfg.stderr.trim();
            if msg.contains("bad config") {
                return Err(AppError::bad_request(format!(".gitmodules 格式错误: {msg}")));
            }
            return Err(AppError::git_error(format!("解析 .gitmodules 失败: {msg}")));
        }
        // Parse `submodule.<name>.path` / `submodule.<name>.url` entries into a
        // per-name map, then build path -> url. Keys are stable across the two
        // field kinds for the same submodule, so no ordering assumption.
        let mut by_name: std::collections::HashMap<String, (Option<String>, Option<String>)> =
            std::collections::HashMap::new();
        for field in cfg.stdout.split('\0').filter(|s| !s.is_empty()) {
            if let Some((k, v)) = field.split_once('=') {
                // Keys look like submodule.<name>.path / .url
                let rest = k.strip_prefix("submodule.").unwrap_or(k);
                if let Some(name) = rest.strip_suffix(".path") {
                    by_name
                        .entry(name.to_string())
                        .or_insert((None, None))
                        .0 = Some(v.to_string());
                } else if let Some(name) = rest.strip_suffix(".url") {
                    by_name
                        .entry(name.to_string())
                        .or_insert((None, None))
                        .1 = Some(v.to_string());
                }
            }
        }
        let mut urls = std::collections::HashMap::new();
        for (_name, (path, url)) in by_name {
            if let (Some(p), Some(u)) = (path, url) {
                urls.insert(p, u);
            }
        }
        // git submodule status for current commits/init state.
        let status = self
            .run_utf8(repo_root, &["submodule", "status"], false)
            .await;
        let mut entries: Vec<crate::model::SubmoduleEntry> = Vec::new();
        if let Ok(out) = status {
            if out.success {
                for line in out.stdout.lines() {
                    let (flag, rest) = line.split_at(1.min(line.len()));
                    let rest = rest.trim_start();
                    let mut parts = rest.splitn(2, char::is_whitespace);
                    let sha = parts.next().unwrap_or("").trim();
                    // `git submodule status` line: <sha> <path> (<branch>).
                    // Strip the trailing " (branch)" annotation; the path is
                    // everything before " (" (or the whole remainder).
                    let path_raw = parts.next().unwrap_or("").trim();
                    let path = path_raw
                        .split(" (")
                        .next()
                        .unwrap_or(path_raw)
                        .trim();
                    let status_flag = match flag {
                        "-" => "uninitialized",
                        "+" => "out-of-date",
                        "U" => "conflict",
                        _ => "normal",
                    };
                    entries.push(crate::model::SubmoduleEntry {
                        path: path.to_string(),
                        url: urls.get(path).cloned(),
                        head: if sha.is_empty() { None } else { Some(sha.to_string()) },
                        status: status_flag.to_string(),
                    });
                }
            }
        }
        // Include declared-but-not-cloned submodules.
        for (p, u) in &urls {
            if !entries.iter().any(|e| &e.path == p) {
                entries.push(crate::model::SubmoduleEntry {
                    path: p.clone(),
                    url: Some(u.clone()),
                    head: None,
                    status: "uninitialized".to_string(),
                });
            }
        }
        Ok(entries)
    }

    /// `git submodule update --init --recursive`
    pub async fn submodule_update(&self, repo_root: &Path) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["submodule", "update", "--init", "--recursive"], true).await
    }

    /// `git submodule add <url> <path>`
    pub async fn submodule_add(&self, repo_root: &Path, url: &str, path: &str) -> AppResult<GitOutput> {
        // `protocol.file.allow=always`: git blocks file:// submodule clones by
        // default (CVE-2022-39253 hardening). The URL has already passed the
        // protocol whitelist; local file:// submodules are a valid workflow.
        self.run_utf8(
            repo_root,
            &["-c", "protocol.file.allow=always", "submodule", "add", url, path],
            true,
        )
        .await
    }

    /// `git remote add <name> <url>`
    pub async fn remote_add(&self, repo_root: &Path, name: &str, url: &str) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["remote", "add", name, url], false).await
    }

    /// `git remote rename <old> <new>`
    pub async fn remote_rename(&self, repo_root: &Path, old: &str, new: &str) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["remote", "rename", old, new], false).await
    }

    /// `git remote set-url <name> <url>`
    pub async fn remote_set_url(&self, repo_root: &Path, name: &str, url: &str) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["remote", "set-url", name, url], false).await
    }

    /// `git remote remove <name>`
    pub async fn remote_remove(&self, repo_root: &Path, name: &str) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["remote", "remove", name], false).await
    }

    /// Clean branch.<name>.remote entries pointing at a removed remote.
    pub async fn cleanup_branch_remote_refs(&self, repo_root: &Path, remote: &str) -> AppResult<()> {
        let out = self
            .run_utf8(
                repo_root,
                &["config", "--get-regexp", r"^branch\..*\.remote$"],
                false,
            )
            .await
            .ok();
        if let Some(out) = out {
            if out.success {
                for line in out.stdout.lines() {
                    let mut parts = line.splitn(2, ' ');
                    let key = parts.next().unwrap_or("").trim();
                    let val = parts.next().unwrap_or("").trim();
                    if val == remote && !key.is_empty() {
                        let _ = self
                            .run_utf8(repo_root, &["config", "--unset", key], false)
                            .await;
                    }
                }
            }
        }
        Ok(())
    }

    /// Delete a remote tag: `git push <remote> :refs/tags/<name>`
    pub async fn delete_remote_tag(&self, repo_root: &Path, remote: &str, tag: &str) -> AppResult<GitOutput> {
        let refspec = format!(":refs/tags/{tag}");
        self.run_utf8(repo_root, &["push", remote, &refspec], true).await
    }

    /// Commit search: message/author via --grep/--author (--fixed-strings),
    /// hash via `<prefix> -1`. Returns entries plus has_more.
    pub async fn search(
        &self,
        repo_root: &Path,
        query: &str,
        search_type: &str,
        page: u32,
        per_page: u32,
    ) -> AppResult<crate::model::SearchResponse> {
        // Empty repo (no HEAD): empty result, not an error.
        let head_ok = self
            .run_utf8(repo_root, &["rev-parse", "--verify", "HEAD"], false)
            .await
            .map(|o| o.success)
            .unwrap_or(false);
        if !head_ok {
            return Ok(crate::model::SearchResponse {
                results: Vec::new(),
                has_more: false,
            });
        }
        let skip = (page.saturating_sub(1)) * per_page;
        let take = per_page + 1; // fetch one extra to compute has_more
        let mut args: Vec<String> = vec![];
        match search_type {
            "hash" => {
                // Validate hex prefix 7..40.
                if query.len() < 7 || query.len() > 40 || !query.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(AppError::bad_request("hash 搜索需为 7-40 位 hex 字符"));
                }
                // Hash search returns exactly one commit: `git log <prefix> -1`.
                // Do NOT combine with --max-count (it would override -1 and
                // list the whole reachable history).
                args.extend([
                    "log".into(),
                    query.to_string(),
                    "-1".into(),
                    "--pretty=format:%H%x09%P%x09%an%x09%ar%x09%s".into(),
                ]);
            }
            "author" => {
                if query.chars().count() < 3 {
                    return Err(AppError::bad_request("关键词至少 3 字符"));
                }
                args.extend([
                    "log".into(),
                    "--date-order".into(),
                    "--author".into(),
                    query.to_string(),
                    "--fixed-strings".into(),
                    "--regexp-ignore-case".into(),
                    format!("--skip={skip}"),
                    format!("--max-count={take}"),
                    "--pretty=format:%H%x09%P%x09%an%x09%ar%x09%s".into(),
                ]);
            }
            _ => {
                // message (default)
                if query.chars().count() < 3 {
                    return Err(AppError::bad_request("关键词至少 3 字符"));
                }
                args.extend([
                    "log".into(),
                    "--date-order".into(),
                    "--grep".into(),
                    query.to_string(),
                    "--fixed-strings".into(),
                    "--regexp-ignore-case".into(),
                    format!("--skip={skip}"),
                    format!("--max-count={take}"),
                    "--pretty=format:%H%x09%P%x09%an%x09%ar%x09%s".into(),
                ]);
            }
        }
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let out = self.run_utf8(repo_root, &arg_refs, false).await?;
        if !out.success {
            let msg = out.stderr.trim();
            if msg.contains("ambiguous") {
                return Err(AppError::not_found("short object ID 有歧义"));
            }
            if msg.contains("unknown revision") {
                return Err(AppError::not_found("提交不存在"));
            }
            return Err(AppError::git_error(format!("git log 搜索失败: {msg}")));
        }
        let mut results = Vec::new();
        for line in out.stdout.lines().filter(|l| !l.trim().is_empty()) {
            let mut parts = line.split('\t');
            let hash = parts.next().unwrap_or("").to_string();
            let parents = parts
                .next()
                .unwrap_or("")
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
            let author = parts.next().unwrap_or("").to_string();
            let rel = parts.next().unwrap_or("").to_string();
            let message = parts.next().unwrap_or("").to_string();
            if hash.is_empty() {
                continue;
            }
            results.push(crate::model::SearchEntry {
                hash: hash.clone(),
                short_hash: hash.chars().take(7).collect(),
                parents,
                author,
                relative_date: rel,
                message,
            });
            if results.len() as u32 >= per_page {
                break;
            }
        }
        let has_more = results.len() as u32 == per_page;
        Ok(crate::model::SearchResponse { results, has_more })
    }
}

/// Split text into lines (preserving order; trailing newline does not produce
/// an extra empty line). Empty input yields zero lines.
fn split_lines(s: &str) -> Vec<String> {
    if s.is_empty() {
        return Vec::new();
    }
    let mut v: Vec<String> = s.split('\n').map(|l| l.to_string()).collect();
    // split('\n') on "a\n" produces ["a", ""] — drop the trailing empty.
    if s.ends_with('\n') {
        v.pop();
    }
    v
}

/// Compute LCS-based longest common subsequence indices between two line slices.
/// Returns a vector of (a_idx, b_idx) pairs for matched lines.
fn lcs_matches(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let m = a.len();
    let n = b.len();
    if m == 0 || n == 0 {
        return Vec::new();
    }
    // dp[i][j] = LCS length of a[..i] and b[..j]
    let mut dp = vec![vec![0u32; n + 1]; m + 1];
    for i in 1..=m {
        for j in 1..=n {
            if a[i - 1] == b[j - 1] {
                dp[i][j] = dp[i - 1][j - 1] + 1;
            } else {
                dp[i][j] = dp[i - 1][j].max(dp[i][j - 1]);
            }
        }
    }
    let mut matches = Vec::new();
    let mut i = m;
    let mut j = n;
    while i > 0 && j > 0 {
        if a[i - 1] == b[j - 1] {
            matches.push((i - 1, j - 1));
            i -= 1;
            j -= 1;
        } else if dp[i - 1][j] >= dp[i][j - 1] {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    matches.reverse();
    matches
}

/// Three-way diff producing alignment blocks. Each block is either "context"
/// (all three sides equal) or "conflict" (any side differs). Line numbers are
/// 1-based; 0 means that side has no lines in the block (used for pure
/// insertions/deletions). This is a simplified diff3: it aligns ours vs base
/// and theirs vs base, then walks all three in lockstep over common matches.
pub(crate) fn diff3_blocks(base: &str, ours: &str, theirs: &str) -> Vec<crate::model::ConflictBlock> {
    let base_lines = split_lines(base);
    let ours_lines = split_lines(ours);
    let theirs_lines = split_lines(theirs);

    // Find matches base↔ours and base↔theirs.
    let m_ours = lcs_matches(&base_lines, &ours_lines);
    let m_theirs = lcs_matches(&base_lines, &theirs_lines);

    // Build sets of base indices matched in each side.
    use std::collections::HashSet;
    let base_ours: HashSet<usize> = m_ours.iter().map(|(b, _)| *b).collect();
    let base_theirs: HashSet<usize> = m_theirs.iter().map(|(b, _)| *b).collect();
    // Common base indices matched in BOTH sides are anchor points.
    let mut anchors: Vec<usize> = base_ours
        .intersection(&base_theirs)
        .copied()
        .collect();
    anchors.sort();

    let mut blocks = Vec::new();
    let mut b_idx = 0usize; // next unconsumed base line
    let mut o_idx = 0usize;
    let mut t_idx = 0usize;

    // Helper to flush a region between two anchor positions (or to end).
    let flush_region = |b_start: usize,
                        b_end: usize,
                        o_start: usize,
                        o_end: usize,
                        t_start: usize,
                        t_end: usize,
                        blocks: &mut Vec<crate::model::ConflictBlock>| {
        let b_slice: Vec<String> = base_lines[b_start..b_end].to_vec();
        let o_slice: Vec<String> = ours_lines[o_start..o_end].to_vec();
        let t_slice: Vec<String> = theirs_lines[t_start..t_end].to_vec();
        if b_slice.is_empty() && o_slice.is_empty() && t_slice.is_empty() {
            return;
        }
        // If all three are equal → context; otherwise conflict.
        let is_context = b_slice == o_slice && o_slice == t_slice;
        let block_type = if is_context { "context" } else { "conflict" };
        blocks.push(crate::model::ConflictBlock {
            block_type: block_type.to_string(),
            ours_start: if o_slice.is_empty() { 0 } else { (o_start + 1) as u32 },
            ours_end: (o_start + o_slice.len()) as u32,
            theirs_start: if t_slice.is_empty() { 0 } else { (t_start + 1) as u32 },
            theirs_end: (t_start + t_slice.len()) as u32,
            base_start: if b_slice.is_empty() { 0 } else { (b_start + 1) as u32 },
            base_end: (b_start + b_slice.len()) as u32,
            ours: o_slice,
            theirs: t_slice,
            base: b_slice,
        });
    };

    for &anchor in &anchors {
        // anchor is a base index. Find the corresponding ours/theirs indices.
        let o_anchor = m_ours.iter().find(|(b, _)| *b == anchor).map(|(_, o)| *o);
        let t_anchor = m_theirs.iter().find(|(b, _)| *b == anchor).map(|(_, t)| *t);
        let (Some(o_anchor), Some(t_anchor)) = (o_anchor, t_anchor) else { continue };

        // Flush the region before this anchor.
        flush_region(b_idx, anchor, o_idx, o_anchor, t_idx, t_anchor, &mut blocks);

        // The anchor line itself: emit as a single-line context block.
        blocks.push(crate::model::ConflictBlock {
            block_type: "context".to_string(),
            ours_start: (o_anchor + 1) as u32,
            ours_end: (o_anchor + 1) as u32,
            theirs_start: (t_anchor + 1) as u32,
            theirs_end: (t_anchor + 1) as u32,
            base_start: (anchor + 1) as u32,
            base_end: (anchor + 1) as u32,
            ours: vec![ours_lines[o_anchor].clone()],
            theirs: vec![theirs_lines[t_anchor].clone()],
            base: vec![base_lines[anchor].clone()],
        });

        b_idx = anchor + 1;
        o_idx = o_anchor + 1;
        t_idx = t_anchor + 1;
    }

    // Flush trailing region after the last anchor.
    flush_region(
        b_idx,
        base_lines.len(),
        o_idx,
        ours_lines.len(),
        t_idx,
        theirs_lines.len(),
        &mut blocks,
    );

    // Merge adjacent context blocks to reduce noise.
    let mut merged: Vec<crate::model::ConflictBlock> = Vec::new();
    for block in blocks {
        if let Some(last) = merged.last_mut() {
            if last.block_type == "context" && block.block_type == "context" {
                last.ours.extend(block.ours.clone());
                last.theirs.extend(block.theirs.clone());
                last.base.extend(block.base.clone());
                last.ours_end = block.ours_end;
                last.theirs_end = block.theirs_end;
                last.base_end = block.base_end;
                continue;
            }
        }
        merged.push(block);
    }
    merged
}

/// Reconstruct file content from base/ours/theirs line arrays and per-block
/// choices. Each choice is (block_index, "ours"|"theirs"|"base"|"manual").
/// Blocks without an explicit choice default to keeping all three sides
/// concatenated in conflict-marker style (<<<<<<< / ======= / >>>>>>>) so the
/// user can still edit manually; for context blocks the content is taken from
/// ours (== theirs == base).
pub(crate) fn reconstruct_from_choices(
    blocks: &[crate::model::ConflictBlock],
    choices: &[(usize, String, Option<String>)],
) -> String {
    // Build a lookup: block_index -> ("ours"|"theirs"|"base"|"manual", manual_text)
    use std::collections::HashMap;
    let mut choice_map: HashMap<usize, (String, Option<String>)> = HashMap::new();
    for (idx, choice, manual) in choices {
        choice_map.insert(*idx, (choice.clone(), manual.clone()));
    }
    let mut out: Vec<String> = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        if block.block_type == "context" {
            // Context: take from ours (all three equal).
            out.extend(block.ours.clone());
            continue;
        }
        match choice_map.get(&i) {
            Some((c, _)) if c == "ours" => out.extend(block.ours.clone()),
            Some((c, _)) if c == "theirs" => out.extend(block.theirs.clone()),
            Some((c, _)) if c == "base" => out.extend(block.base.clone()),
            Some((c, Some(m))) if c == "manual" => {
                for line in m.split('\n') {
                    out.push(line.to_string());
                }
            }
            _ => {
                // No choice: emit git conflict markers so the file remains
                // resolvable by a manual edit pass.
                out.push("<<<<<<< ours".to_string());
                out.extend(block.ours.clone());
                out.push("=======".to_string());
                out.extend(block.theirs.clone());
                out.push(">>>>>>> theirs".to_string());
            }
        }
    }
    out.join("\n")
}
