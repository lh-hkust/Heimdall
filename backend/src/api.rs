use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::check_host;
use crate::error::{AppError, AppResult};
use crate::fsutil;
use crate::git::GitExecutor;
use crate::locks;
use crate::model::*;
use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/projects", get(list_projects).post(open_project))
        .route("/projects/:id", get(get_project).delete(close_project))
        .route("/projects/:id/view-state", get(get_view_state).put(save_view_state))
        .route("/fs/browse", get(browse_dir))
        .route("/fs/drives", get(list_drives))
        .route("/fs/canonical", get(canonical_path))
        .route("/repos/:id/status", get(repo_status))
        .route("/repos/:id/branches", get(list_branches).post(create_branch))
        .route("/repos/:id/branches/current", get(get_current_branch))
        .route("/repos/:id/branches/checkout", post(checkout_branch))
        .route("/repos/:id/stage", post(stage))
        .route("/repos/:id/unstage", post(unstage))
        .route("/repos/:id/commit", post(commit))
        .route("/repos/:id/diff", get(diff_unstaged))
        .route("/repos/:id/diff/staged", get(diff_staged))
        .route("/repos/:id/discard", post(discard))
        .route("/repos/:id/log", get(log))
        .route("/repos/:id/head", get(head))
        .route("/repos/:id/file", get(file_content))
        .route("/repos/:id/remotes", get(list_remotes))
        .route("/repos/:id/fetch", post(fetch))
        .route("/repos/:id/pull", post(pull))
        .route("/repos/:id/push", post(push))
        .route("/repos/:id/merge", post(merge))
        .route("/repos/:id/merge/abort", post(merge_abort))
        .route("/repos/:id/reset", post(reset))
        .route("/repos/:id/init", post(init_repo))
        .route("/repos/:id/stash", get(list_stash).post(create_stash))
        .route("/repos/:id/stash/:stash_id", post(apply_stash).delete(drop_stash))
        .route("/repos/clone", post(clone_repo))
        .route("/git/init", post(init_standalone))
        .route("/git/credentials", get(credentials))
        .route("/system", get(system_info))
}

// ---- helpers ----

/// Resolve a repo id to its project root path (from recent projects file).
async fn resolve_repo_root(state: &AppState, id: &str) -> AppResult<PathBuf> {
    let projects = state.read_projects().await;
    let project = projects
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::not_found("项目不存在或未打开"))?;
    let root = PathBuf::from(&project.path);
    if !root.join(".git").exists() {
        return Err(AppError::not_a_git_repo("路径不是 Git 仓库"));
    }
    Ok(root)
}

/// Build GitExecutor + repo root for a request.
fn git_for<'a>(state: &'a Arc<AppState>, root: &PathBuf) -> GitExecutor {
    GitExecutor::new(state.clone())
}

/// Unified state-changing handler guard: Host check + CSRF + index.lock probe.
async fn write_guard(
    state: &AppState,
    headers: &HeaderMap,
    repo_root: &PathBuf,
) -> AppResult<()> {
    check_host(headers)?;
    if !headers
        .get("X-Heimdall-CSRF")
        .and_then(|v| v.to_str().ok())
        .map(|v| v == state.csrf_token)
        .unwrap_or(false)
    {
        return Err(AppError::forbidden("CSRF 校验失败"));
    }
    locks::probe_index_lock(repo_root)
}

/// CSRF + Host guard for write endpoints that have no repo_root (clone, init
/// standalone, close_project). Skip the index.lock probe since no repo is open.
async fn write_guard_no_repo(state: &AppState, headers: &HeaderMap) -> AppResult<()> {
    check_host(headers)?;
    if !headers
        .get("X-Heimdall-CSRF")
        .and_then(|v| v.to_str().ok())
        .map(|v| v == state.csrf_token)
        .unwrap_or(false)
    {
        return Err(AppError::forbidden("CSRF 校验失败"));
    }
    Ok(())
}

/// Whitelist clone URL protocols: http(s)://, git@, file://, ssh://.
/// Rejects dangerous transports like `ext::` that execute arbitrary commands.
fn is_allowed_clone_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Reject obvious traversal / scheme-relative tricks.
    if trimmed.starts_with("//") || trimmed.starts_with('\\') {
        return false;
    }
    // Reject ext:: protocol (command execution risk).
    if trimmed.starts_with("ext::") || trimmed.to_ascii_lowercase().starts_with("ext::") {
        return false;
    }
    // SCP-like form: git@host:path or user@host:path
    if trimmed.starts_with("git@") || trimmed.starts_with("ssh://") {
        return true;
    }
    // Check URL scheme via split_once(':'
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
    // No colon at all — Unix absolute path or relative path; allow as local path
    trimmed.starts_with('/')
}

// ---- projects ----

async fn list_projects(State(state): State<Arc<AppState>>) -> Result<Json<Vec<ProjectInfo>>, AppError> {
    Ok(Json(state.read_projects().await))
}

async fn open_project(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<OpenProjectReq>,
) -> Result<Json<ProjectInfo>, AppError> {
    check_host(&headers)?;
    let path = crate::sanitize_path(&req.path)?;
    let root = dunce::canonicalize(&path).map_err(|_| AppError::invalid_path("路径无法解析"))?;
    let git = GitExecutor::new(state.clone());
    if !git.is_git_repo(&root).await {
        return Err(AppError::not_a_git_repo("路径不是 Git 仓库，请先初始化"));
    }
    let status = git.status_with_branch(&root).await?;
    let id = fsutil::project_id(&root);
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| root.to_string_lossy().to_string());
    let project = ProjectInfo {
        id,
        path: root.to_string_lossy().to_string(),
        name,
        branch: status.branch,
        clean: status.clean,
        is_git_repo: true,
        last_opened: now_unix(),
    };
    state.upsert_recent_project(project.clone()).await;
    Ok(Json(project))
}

async fn get_project(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ProjectInfo>, AppError> {
    let projects = state.read_projects().await;
    projects
        .iter()
        .find(|p| p.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("项目不存在"))
        .map(Json)
}

async fn close_project(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    // Minimal: remove from recent list (does not delete files).
    let mut projects = state.read_projects().await;
    projects.retain(|p| p.id != id);
    state.save_projects(projects).await;
    Ok(Json(serde_json::json!({ "closed": true })))
}

async fn get_view_state(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let path = home.join(".heimdall").join("view-states").join(format!("{id}.json"));
    match tokio::fs::read_to_string(path).await {
        Ok(s) => {
            let value: serde_json::Value =
                serde_json::from_str(&s).map_err(|_| AppError::internal("视图状态解析失败"))?;
            Ok(Json(value))
        }
        Err(_) => Ok(Json(serde_json::json!({}))),
    }
}

async fn save_view_state(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    body: axum::body::Bytes,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let dir = home.join(".heimdall").join("view-states");
    let _ = tokio::fs::create_dir_all(&dir).await;
    let path = dir.join(format!("{id}.json"));
    let value: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| AppError::bad_request("视图状态不是合法 JSON"))?;
    tokio::fs::write(&path, serde_json::to_vec_pretty(&value).unwrap_or_default())
        .await
        .map_err(|_| AppError::internal("保存视图状态失败"))?;
    Ok(Json(serde_json::json!({ "saved": true })))
}

// ---- fs ----

async fn browse_dir(
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<fsutil::BrowseResponse>, AppError> {
    let path = params.get("path").cloned().unwrap_or_else(|| default_root());
    let show_files = params.get("files").map(|v| v == "1").unwrap_or(false);
    Ok(Json(fsutil::browse(&path, show_files)?))
}

async fn list_drives() -> Json<Vec<String>> {
    Json(fsutil::drives())
}

async fn canonical_path(
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let path = params.get("path").cloned().unwrap_or_default();
    let canon = fsutil::canonical(&path)?;
    Ok(Json(serde_json::json!({ "path": canon })))
}

fn default_root() -> String {
    #[cfg(target_os = "windows")]
    {
        fsutil::drives().first().cloned().unwrap_or_else(|| "C:\\".to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        "/".to_string()
    }
}

// ---- repos ----

async fn repo_status(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<StatusResponse>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let guard = state.locks.guard(&id).await;
    // singleflight status cache (fresh + not dirty => return cached).
    {
        let cache = guard.cache.read().await;
        if let Some(entry) = cache.as_ref() {
            let fresh = entry.at.elapsed() < std::time::Duration::from_secs(2);
            if fresh && !entry.dirty {
                return match entry.result.as_ref() {
                    Ok(r) => Ok(Json(r.clone())),
                    Err(e) => Err(e.clone()),
                };
            }
        }
    }
    // Request merging: share one OnceCell across concurrent requests.
    let mut inflight = guard.inflight.lock().await;
    let cell = match inflight.as_ref() {
        Some(c) => c.clone(),
        None => {
            let c = Arc::new(tokio::sync::OnceCell::new());
            *inflight = Some(c.clone());
            c
        }
    };
    drop(inflight);

    // get_or_init runs the closure only once; waiters share the same result.
    let result = cell
        .get_or_init(|| async {
            let git = GitExecutor::new(state.clone());
            let _read = guard.rw_lock.read().await;
            git.status_with_branch(&root).await
        })
        .await
        .clone();
    {
        let mut cache = guard.cache.write().await;
        *cache = Some(locks::StatusCacheEntry {
            result: Arc::new(result.clone()),
            at: tokio::time::Instant::now(),
            dirty: false,
        });
    }
    let mut inflight = guard.inflight.lock().await;
    *inflight = None;
    drop(inflight);

    match result {
        Ok(r) => Ok(Json(r)),
        Err(e) => Err(e),
    }
}

async fn list_branches(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<BranchInfo>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.branches(&root).await?))
}

async fn get_current_branch(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = GitExecutor::new(state.clone());
    let branch = git.current_branch(&root).await?;
    Ok(Json(serde_json::json!({ "branch": branch })))
}

async fn create_branch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<CreateBranchReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    // Pre-check: branch must not already exist.
    let exists = git
        .run_utf8(&root, &["rev-parse", "--verify", &format!("refs/heads/{}", req.name)], false)
        .await
        .map(|o| o.success)
        .unwrap_or(false);
    if exists {
        ip_lock.release().await;
        return Err(AppError::branch_exists(format!("分支 {} 已存在", req.name)));
    }
    let result = git
        .create_branch(&root, &req.name, req.start_point.as_deref(), req.checkout.unwrap_or(false))
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "created": true, "name": req.name })))
}

async fn checkout_branch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<CheckoutReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    // Acquire in-process write lock BEFORE the ip_lock so concurrent Heimdall
    // handlers serialize at the process level first (avoids thundering-herd on
    // the file lock).
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());

    // Pre-verify target branch exists.
    let check = git
        .run_utf8(&root, &["rev-parse", "--verify", &format!("refs/heads/{}", req.branch)], false)
        .await;
    match check {
        Ok(out) if out.success => {}
        _ => {
            ip_lock.release().await;
            return Err(AppError::branch_not_found(format!("分支 {} 不存在", req.branch)));
        }
    }

    // Check for in-progress merge or rebase.
    if root.join(".git").join("MERGE_HEAD").exists()
        || root.join(".git").join("rebase-merge").exists()
        || root.join(".git").join("rebase-apply").exists()
    {
        ip_lock.release().await;
        return Err(AppError::merge_in_progress("merge/rebase 进行中，请先完成或中止"));
    }

    let strategy = req.strategy.as_deref().unwrap_or("smart");
    let on_conflict = req.on_conflict.as_deref().unwrap_or("keep_stashed");

    let status = git.status_with_branch(&root).await;
    let has_changes = match &status {
        Ok(s) => !s.staged.is_empty() || !s.unstaged.is_empty() || !s.untracked.is_empty(),
        Err(_) => false,
    };

    let mut stash_created = false;
    let mut stash_id: Option<u32> = None;
    let original_branch = git.current_branch(&root).await.ok();

    if has_changes && strategy == "smart" {
        // Boundary: no-HEAD repo -> stash fails; skip stash for unborn branches.
        let has_head = git
            .run_utf8(&root, &["rev-parse", "--verify", "HEAD"], false)
            .await
            .map(|o| o.success)
            .unwrap_or(false);
        if has_head {
            // Record stash baseline before push.
            let before = git.run_utf8(&root, &["rev-parse", "-q", "--verify", "refs/stash"], false).await;
            let before_ref = before.map(|o| o.stdout.trim().to_string()).unwrap_or_default();
            let push_result = git.stash_push(&root, Some(&format!("heimdall-checkout-{}", req.branch)), true).await;
            if let Err(e) = push_result {
                ip_lock.release().await;
                return Err(e);
            }
            // Verify a stash was actually created.
            let after = git.run_utf8(&root, &["rev-parse", "-q", "--verify", "refs/stash"], false).await;
            let after_ref = after.map(|o| o.stdout.trim().to_string()).unwrap_or_default();
            if after_ref != before_ref && !after_ref.is_empty() {
                stash_created = true;
                // stash@{0} after push.
                stash_id = Some(0);
            }
        }
    }

    let checkout_result = if strategy == "force" {
        git.checkout(&root, &req.branch, true).await
    } else {
        git.checkout(&root, &req.branch, false).await
    };

    if let Err(e) = checkout_result {
        // Roll back: restore stashed changes. Use apply (not pop) so a failed
        // apply leaves the stash intact for manual recovery.
        if stash_created {
            let _ = git.stash_apply(&root, 0, false).await;
        }
        ip_lock.release().await;
        locks::mark_dirty(&state.locks, &id).await;
        return Err(e);
    }

    // Unstash after successful checkout.
    if stash_created {
        let pop_result = git.stash_pop(&root).await;
        match pop_result {
            Ok(_) => {
                ip_lock.release().await;
                locks::mark_dirty(&state.locks, &id).await;
                return Ok(Json(serde_json::json!({
                    "success": true,
                    "branch": req.branch,
                    "had_changes": true,
                    "stash_id": stash_id,
                    "stash_created": true,
                    "unstash_success": true,
                    "conflicts": [],
                    "final_state": "restored",
                })));
            }
            Err(e) => {
                if e.code() == "CONFLICT" || (e.code() == "GIT_ERROR" && e.message().contains("CONFLICT")) {
                    // Conflict on pop: on_conflict handling.
                    if on_conflict == "abort" {
                        // Roll back: NON-force checkout to original branch to
                        // preserve any changes on the target branch. If no
                        // original branch (detached HEAD), keep the stash so the
                        // user can recover with `git stash apply`.
                        if let Some(orig) = original_branch {
                            let _ = git.checkout(&root, &orig, false).await;
                            // Second pop may also conflict; surface the stash_id
                            // instead of silently swallowing the error.
                            let second_pop = git.stash_apply(&root, 0, false).await;
                            if let Err(pop_err) = second_pop {
                                ip_lock.release().await;
                                locks::mark_dirty(&state.locks, &id).await;
                                return Err(AppError::conflict(format!(
                                    "切换失败：恢复原分支时产生冲突，变更保留在 stash@{{0}} 中（{}）",
                                    pop_err.message()
                                )));
                            }
                        }
                        ip_lock.release().await;
                        locks::mark_dirty(&state.locks, &id).await;
                        return Err(AppError::conflict("切换失败：恢复原分支时产生冲突，变更已保留在 stash 中"));
                    }
                    // keep_stashed: stash remains for user recovery.
                    ip_lock.release().await;
                    locks::mark_dirty(&state.locks, &id).await;
                    return Ok(Json(serde_json::json!({
                        "success": true,
                        "branch": req.branch,
                        "had_changes": true,
                        "stash_id": stash_id,
                        "stash_created": true,
                        "unstash_success": false,
                        "conflicts": ["pop 冲突，变更保留在 stash 中"],
                        "final_state": "kept_stashed",
                    })));
                }
                ip_lock.release().await;
                locks::mark_dirty(&state.locks, &id).await;
                return Err(e);
            }
        }
    }

    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    Ok(Json(serde_json::json!({
        "success": true,
        "branch": req.branch,
        "had_changes": has_changes,
        "stash_id": stash_id,
        "stash_created": stash_created,
        "unstash_success": true,
        "conflicts": [],
        "final_state": "restored",
    })))
}

async fn stage(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<StageReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    if req.files.is_empty() {
        return Err(AppError::bad_request("文件列表为空"));
    }
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.stage_files(&root, &req.files).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "staged": req.files.len() })))
}

async fn unstage(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<StageReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    if req.files.is_empty() {
        return Err(AppError::bad_request("文件列表为空"));
    }
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.unstage_files(&root, &req.files).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "unstaged": req.files.len() })))
}

async fn commit(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<CommitReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    if req.message.trim().is_empty() {
        return Err(AppError::bad_request("提交消息不能为空"));
    }
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    // Pre-check: reject commits in detached HEAD state (no branch to update).
    let detached = git
        .run_utf8(&root, &["symbolic-ref", "--short", "HEAD"], false)
        .await
        .map(|o| !o.success || o.stdout.trim().is_empty() || o.stdout.trim() == "HEAD")
        .unwrap_or(true);
    if detached {
        ip_lock.release().await;
        return Err(AppError::detached_head("当前处于 detached HEAD 状态，无法提交，请先切换到分支"));
    }
    let result = git.commit(&root, req.message.trim(), req.description.as_deref()).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "committed": true })))
}

async fn discard(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<DiscardReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    if req.files.is_empty() {
        return Err(AppError::bad_request("文件列表为空"));
    }
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;

    // Split tracked vs untracked by checking status.
    let git = GitExecutor::new(state.clone());
    let status = git.status(&root).await?;
    let untracked: Vec<String> = status
        .untracked
        .iter()
        .filter(|e| req.files.contains(&e.path))
        .map(|e| e.path.clone())
        .collect();
    let tracked: Vec<String> = req
        .files
        .iter()
        .filter(|f| !untracked.contains(f))
        .cloned()
        .collect();

    // A40: 已暂存文件不允许回滚 —— 必须"请先取消暂存"。
    // 处于 conflicted 状态的文件也不允许直接回滚（属于未解决冲突）。
    let mut staged_or_conflicted: Vec<String> = Vec::new();
    for entry in status.staged.iter().chain(status.conflicted.iter()) {
        if tracked.contains(&entry.path) && !staged_or_conflicted.contains(&entry.path) {
            staged_or_conflicted.push(entry.path.clone());
        }
    }
    if !staged_or_conflicted.is_empty() {
        ip_lock.release().await;
        return Err(AppError::bad_request(format!(
            "以下文件已暂存，需先取消暂存：{}",
            staged_or_conflicted.join(", ")
        )));
    }

    // A41: 未跟踪文件的删除需要强确认（前端已展示"将删除文件"对话框）。
    if !untracked.is_empty() && req.confirm != Some(true) {
        ip_lock.release().await;
        return Err(AppError::bad_request(format!(
            "以下未跟踪文件将被删除，此操作不可恢复，请确认后重试（confirm=true）：{}",
            untracked.join(", ")
        )));
    }

    let mut result = Ok(());
    if !tracked.is_empty() {
        result = git.discard(&root, &tracked).await;
    }
    if result.is_ok() && !untracked.is_empty() {
        result = git.discard_untracked(&root, &untracked).await;
    }
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "discarded": req.files.len() })))
}

async fn diff_unstaged(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<DiffResponse>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let path = params.get("path").cloned().unwrap_or_default();
    if path.is_empty() {
        return Err(AppError::bad_request("缺少 path 参数"));
    }
    let _ = crate::sanitize_path(&path)?;
    let full_path = root.join(&path);
    if full_path.exists() {
        crate::ensure_within(&root, &full_path)?;
    }
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let result = git.diff_unstaged(&root, &path).await?;
    Ok(Json(result))
}

async fn diff_staged(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<DiffResponse>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let path = params.get("path").cloned().unwrap_or_default();
    if path.is_empty() {
        return Err(AppError::bad_request("缺少 path 参数"));
    }
    let _ = crate::sanitize_path(&path)?;
    let full_path = root.join(&path);
    if full_path.exists() {
        crate::ensure_within(&root, &full_path)?;
    }
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let result = git.diff_staged(&root, &path).await?;
    Ok(Json(result))
}

async fn log(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<CommitEntry>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let page: u32 = params.get("page").and_then(|v| v.parse().ok()).unwrap_or(1);
    let per_page: u32 = params.get("per_page").and_then(|v| v.parse().ok()).unwrap_or(50);
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.log(&root, page, per_page).await?))
}

async fn head(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let branch = git.current_branch(&root).await.unwrap_or_else(|_| "HEAD".to_string());
    let hash_out = git.run_utf8(&root, &["rev-parse", "--short", "HEAD"], false).await;
    let hash = hash_out.map(|o| o.stdout.trim().to_string()).unwrap_or_default();
    let detached = branch == "HEAD";
    Ok(Json(serde_json::json!({
        "branch": if detached { None } else { Some(branch) },
        "hash": hash,
        "detached": detached,
        "merge_in_progress": root.join(".git").join("MERGE_HEAD").exists(),
        "rebase_in_progress": root.join(".git").join("rebase-merge").exists() || root.join(".git").join("rebase-apply").exists(),
    })))
}

async fn file_content(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let path = params.get("path").cloned().unwrap_or_default();
    let reference = params.get("ref").cloned().unwrap_or_else(|| "HEAD".to_string());
    if path.is_empty() {
        return Err(AppError::bad_request("缺少 path 参数"));
    }
    // Path traversal protection: reject ".." segments and require the resolved
    // path to stay inside the repo root. The git show <ref>:<path> form is not
    // vulnerable to traversal, but we still validate to avoid ambiguous inputs.
    let _ = crate::sanitize_path(&path)?;
    let full_path = root.join(&path);
    if full_path.exists() {
        crate::ensure_within(&root, &full_path)?;
    }
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let out = git
        .run_utf8(&root, &["show", &format!("{}:{}", reference, path)], false)
        .await?;
    if !out.success {
        return Err(AppError::not_found("文件不存在"));
    }
    let binary = out.stdout.contains('\0');
    let content = if binary { String::new() } else { out.stdout };
    Ok(Json(serde_json::json!({
        "path": path,
        "content": content,
        "binary": binary,
    })))
}

async fn list_remotes(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<RemoteInfo>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.remotes(&root).await?))
}

async fn fetch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let remote = req.get("remote").and_then(|v| v.as_str()).unwrap_or("origin").to_string();
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.fetch(&root, &remote).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "fetched": true })))
}

async fn pull(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<PullReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let remote = req.remote.as_deref().unwrap_or("origin");
    let branch = req.branch.as_deref().unwrap_or("HEAD");
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    // Pre-check: reject pull when the workspace is dirty (would conflict / be
    // overwritten by the merge).
    let status = git.status(&root).await?;
    let dirty = !status.staged.is_empty()
        || !status.unstaged.is_empty()
        || !status.untracked.is_empty()
        || !status.conflicted.is_empty();
    if dirty {
        ip_lock.release().await;
        return Err(AppError::workspace_dirty("工作区有未提交改动，请先提交或暂存后再拉取"));
    }
    let result = git.pull(&root, remote, branch, req.strategy.as_deref()).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "pulled": true })))
}

async fn push(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<PushReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    if req.force == Some(true) && req.force_with_lease == Some(true) {
        return Err(AppError::bad_request("force 与 force_with_lease 不能同时为 true"));
    }
    let remote = req.remote.as_deref().unwrap_or("origin");
    // Resolve current branch if not given.
    let git = GitExecutor::new(state.clone());
    let branch = match req.branch.as_deref() {
        Some(b) if !b.is_empty() => b.to_string(),
        _ => git.current_branch(&root).await.unwrap_or_default(),
    };
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    // Pre-check: reject push when no remotes are configured.
    let remotes = git.remotes(&root).await?;
    if remotes.is_empty() || !remotes.iter().any(|r| r.name == remote) {
        ip_lock.release().await;
        return Err(AppError::no_remote(format!("未配置远程仓库 {remote}，无法推送")));
    }
    let result = git
        .push(&root, remote, &branch, req.force.unwrap_or(false), req.force_with_lease.unwrap_or(false))
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "pushed": true })))
}

async fn merge(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<MergeReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.merge(&root, &req.branch, req.mode.as_deref()).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "merged": true })))
}

async fn merge_abort(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.merge_abort(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "aborted": true })))
}

async fn reset(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<ResetReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let reference = req.r#ref.as_deref().unwrap_or("HEAD~1");
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    // Pre-check: reject reset on empty repos (no HEAD to reset to).
    let has_head = git
        .run_utf8(&root, &["rev-parse", "--verify", "HEAD"], false)
        .await
        .map(|o| o.success)
        .unwrap_or(false);
    if !has_head {
        ip_lock.release().await;
        return Err(AppError::empty_repo("仓库为空（无提交），无法 reset"));
    }
    let result = git.reset(&root, &req.mode, reference).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "reset": true })))
}

async fn init_repo(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let path = req.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let root = crate::sanitize_path(&path)?;
    let git = GitExecutor::new(state.clone());
    let result = git.init(&root).await;
    result?;
    let id = fsutil::project_id(&root);
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| root.to_string_lossy().to_string());
    let project = ProjectInfo {
        id,
        path: root.to_string_lossy().to_string(),
        name,
        branch: None,
        clean: true,
        is_git_repo: true,
        last_opened: now_unix(),
    };
    state.upsert_recent_project(project).await;
    Ok(Json(serde_json::json!({ "initialized": true })))
}

/// Standalone init endpoint: initialize a git repo at an arbitrary path,
/// independent of an open project id. Guarded like other write endpoints
/// (Host check + CSRF) but skips the index.lock probe since no repo is open.
async fn init_standalone(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let path = req.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let root = crate::sanitize_path(&path)?;
    let git = GitExecutor::new(state.clone());
    let result = git.init(&root).await;
    result?;
    let id = fsutil::project_id(&root);
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| root.to_string_lossy().to_string());
    let project = ProjectInfo {
        id: id.clone(),
        path: root.to_string_lossy().to_string(),
        name,
        branch: None,
        clean: true,
        is_git_repo: true,
        last_opened: now_unix(),
    };
    state.upsert_recent_project(project).await;
    Ok(Json(serde_json::json!({ "initialized": true, "id": id })))
}

/// Process info endpoint (used by test harnesses to measure RSS by PID).
async fn system_info() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "pid": std::process::id() }))
}

async fn list_stash(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<StashEntry>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.stash_list(&root).await?))
}

async fn create_stash(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<StashReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git
        .stash_push(&root, req.message.as_deref(), req.include_untracked.unwrap_or(false))
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "stashed": true })))
}

async fn apply_stash(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    AxumPath(stash_id): AxumPath<u32>,
    Json(req): Json<StashApplyReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.stash_apply(&root, stash_id, req.drop.unwrap_or(false)).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "applied": true })))
}

async fn drop_stash(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    AxumPath(stash_id): AxumPath<u32>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.stash_drop(&root, stash_id).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "dropped": true })))
}

async fn clone_repo(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CloneReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    if !is_allowed_clone_url(&req.url) {
        return Err(AppError::bad_request(
            "仅允许 http://、https://、git@、file://、ssh:// 协议的克隆地址",
        ));
    }
    let target = crate::sanitize_path(&req.path)?;
    if target.exists() {
        let mut has_content = false;
        if let Ok(mut d) = tokio::fs::read_dir(&target).await {
            has_content = d.next_entry().await.ok().flatten().is_some();
        }
        if has_content {
            return Err(AppError::conflict("目标路径已存在且包含文件，请选择其他路径"));
        }
    }
    let git = GitExecutor::new(state.clone());
    let result = git.clone(&req.url, &target).await;
    result?;
    let id = fsutil::project_id(&target);
    let name = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| target.to_string_lossy().to_string());
    let project = ProjectInfo {
        id: id.clone(),
        path: target.to_string_lossy().to_string(),
        name,
        branch: None,
        clean: true,
        is_git_repo: true,
        last_opened: now_unix(),
    };
    state.upsert_recent_project(project).await;
    Ok(Json(serde_json::json!({ "cloned": true, "id": id })))
}

async fn credentials(
    State(state): State<Arc<AppState>>,
) -> Result<Json<CredentialStatus>, AppError> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let ssh_dir = home.join(".ssh");
    let mut keys = Vec::new();
    for name in ["id_rsa", "id_ed25519", "id_ecdsa"] {
        let key = ssh_dir.join(name);
        if key.exists() {
            keys.push(key.to_string_lossy().to_string());
        }
    }
    // SSH agent check.
    let agent = tokio::process::Command::new("ssh-add")
        .args(["-L"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .await
        .map(|o| !o.stdout.is_empty())
        .unwrap_or(false);
    // Credential helper.
    let git = GitExecutor::new(state.clone());
    let helper = git
        .run_utf8(Path::new("."), &["config", "--get", "credential.helper"], false)
        .await
        .map(|o| o.stdout.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty());
    Ok(Json(CredentialStatus {
        ssh_keys: keys.clone(),
        ssh_agent: agent,
        credential_helper: helper.clone(),
        configured: !keys.is_empty() || agent || helper.is_some(),
    }))
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
