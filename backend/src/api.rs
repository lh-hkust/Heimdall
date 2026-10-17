use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::HeaderMap;
use axum::routing::{delete, get, post};
use axum::{Json, Router};

use crate::check_host;
use crate::error::{AppError, AppResult};
use crate::fsutil;
use crate::git::{is_allowed_clone_url, GitExecutor};
use crate::locks;
use crate::model::*;
use crate::state::AppState;

/// Status-cache freshness window: entries younger than this are served
/// without re-running `git status`.
const STATUS_CACHE_TTL: Duration = Duration::from_secs(2);

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/projects", get(list_projects).post(open_project))
        .route("/projects/:id", get(get_project).delete(close_project))
        .route(
            "/projects/:id/view-state",
            get(get_view_state).put(save_view_state),
        )
        .route("/fs/browse", get(browse_dir))
        .route("/fs/drives", get(list_drives))
        .route("/fs/canonical", get(canonical_path))
        .route("/repos/:id/status", get(repo_status))
        .route(
            "/repos/:id/branches",
            get(list_branches).post(create_branch),
        )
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
        .route(
            "/repos/:id/stash/:stash_id",
            post(apply_stash).delete(drop_stash),
        )
        .route("/repos/:id/stash-show/:stash_id", get(show_stash))
        .route("/repos/:id/diff/lines", post(line_stage))
        .route("/repos/:id/graph", get(graph))
        .route("/repos/:id/blame", get(blame))
        .route("/repos/:id/tags", get(list_tags).post(create_tag))
        .route("/repos/:id/tags/:name", delete(delete_tag))
        .route("/repos/:id/tags/:name/push", post(push_tag))
        // Conflict endpoints use ?path= query params (Axum 0.7 `:path` only
        // matches a single segment, so subdirectory conflict files like
        // `src/foo.txt` would 404 on a path-param route).
        .route("/repos/:id/conflict", get(get_conflict))
        .route("/repos/:id/conflict/resolve", post(resolve_conflict))
        .route("/repos/:id/rebase/abort", post(rebase_abort))
        .route("/repos/:id/rebase/continue", post(rebase_continue))
        .route("/repos/:id/branches/delete", post(delete_branch))
        .route("/repos/clone", post(clone_repo))
        .route("/git/init", post(init_standalone))
        .route("/git/credentials", get(credentials))
        .route("/system", get(system_info))
        .route("/system/shutdown", post(system_shutdown))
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

/// Shared Host + CSRF check used by every write endpoint.
fn check_csrf_and_host(state: &AppState, headers: &HeaderMap) -> AppResult<()> {
    check_host(headers)?;
    if !headers
        .get(crate::CSRF_TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|v| v == state.csrf_token)
        .unwrap_or(false)
    {
        return Err(AppError::forbidden("CSRF 校验失败"));
    }
    Ok(())
}

/// Unified state-changing handler guard: Host check + CSRF + index.lock probe.
async fn write_guard(state: &AppState, headers: &HeaderMap, repo_root: &Path) -> AppResult<()> {
    check_csrf_and_host(state, headers)?;
    locks::probe_index_lock(repo_root)
}

/// CSRF + Host guard for write endpoints that have no repo_root (clone, init
/// standalone, close_project). Skip the index.lock probe since no repo is open.
async fn write_guard_no_repo(state: &AppState, headers: &HeaderMap) -> AppResult<()> {
    check_csrf_and_host(state, headers)
}

// ---- projects ----

async fn list_projects(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<ProjectInfo>>, AppError> {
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
    state.upsert_recent_project(project.clone()).await?;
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
    state.save_projects(projects).await?;
    Ok(Json(serde_json::json!({ "closed": true })))
}

async fn get_view_state(
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let path = home
        .join(".heimdall")
        .join("view-states")
        .join(format!("{id}.json"));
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
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| AppError::internal(format!("创建视图状态目录失败: {e}")))?;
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
    let path = params.get("path").cloned().unwrap_or_else(default_root);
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
        fsutil::drives()
            .first()
            .cloned()
            .unwrap_or_else(|| "C:\\".to_string())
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
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<StatusResponse>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let guard = state.locks.guard(&id).await;
    // `?force=true` bypasses the TTL cache so external file changes are
    // visible immediately; request merging (singleflight) is still applied.
    let force = params.get("force").map(|v| v == "true").unwrap_or(false);
    // singleflight status cache (fresh + not dirty => return cached).
    if !force {
        let cache = guard.cache.read().await;
        if let Some(entry) = cache.as_ref() {
            let fresh = entry.at.elapsed() < STATUS_CACHE_TTL;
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
        .run_utf8(
            &root,
            &["rev-parse", "--verify", &format!("refs/heads/{}", req.name)],
            false,
        )
        .await
        .map(|o| o.success)
        .unwrap_or(false);
    if exists {
        ip_lock.release().await;
        return Err(AppError::branch_exists(format!("分支 {} 已存在", req.name)));
    }
    let result = git
        .create_branch(
            &root,
            &req.name,
            req.start_point.as_deref(),
            req.checkout.unwrap_or(false),
        )
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(
        serde_json::json!({ "created": true, "name": req.name }),
    ))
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
        .run_utf8(
            &root,
            &[
                "rev-parse",
                "--verify",
                &format!("refs/heads/{}", req.branch),
            ],
            false,
        )
        .await;
    match check {
        Ok(out) if out.success => {}
        _ => {
            ip_lock.release().await;
            return Err(AppError::branch_not_found(format!(
                "分支 {} 不存在",
                req.branch
            )));
        }
    }

    // Check for in-progress merge or rebase.
    if crate::git::is_merge_or_rebase_in_progress(&root) {
        ip_lock.release().await;
        return Err(AppError::merge_in_progress(
            "merge/rebase 进行中，请先完成或中止",
        ));
    }

    let strategy = req.strategy.as_deref().unwrap_or("smart");
    let on_conflict = req.on_conflict.as_deref().unwrap_or("keep_stashed");

    let status = git.status_with_branch(&root).await;
    let has_changes = match &status {
        Ok(s) => !s.staged.is_empty() || !s.unstaged.is_empty() || !s.untracked.is_empty(),
        Err(_) => false,
    };

    let (stash_created, stash_result) =
        prepare_stash(&git, &root, &req.branch, strategy, has_changes).await;
    let stash_id = match stash_result {
        Ok(id) => id,
        Err(e) => {
            ip_lock.release().await;
            return Err(e);
        }
    };
    let original_branch = git.current_branch(&root).await.ok();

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
        let unstash = unstash_or_recover(
            &git,
            &root,
            &req.branch,
            on_conflict,
            original_branch.as_deref(),
        )
        .await;
        ip_lock.release().await;
        locks::mark_dirty(&state.locks, &id).await;
        return Ok(Json(unstash?));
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

/// Stash working-tree changes before a smart checkout, if any exist and the
/// repo has a HEAD. Returns `(was_stashed, Ok(stash_id))`, or `Err` if the
/// stash push itself failed. A `None` stash_id means no stash was created.
async fn prepare_stash(
    git: &GitExecutor,
    root: &Path,
    branch: &str,
    strategy: &str,
    has_changes: bool,
) -> (bool, AppResult<Option<u32>>) {
    if !(has_changes && strategy == "smart") {
        return (false, Ok(None));
    }
    // Boundary: no-HEAD repo -> stash fails; skip stash for unborn branches.
    let has_head = git
        .run_utf8(root, &["rev-parse", "--verify", "HEAD"], false)
        .await
        .map(|o| o.success)
        .unwrap_or(false);
    if !has_head {
        return (false, Ok(None));
    }
    // Record stash baseline before push.
    let before = git
        .run_utf8(root, &["rev-parse", "-q", "--verify", "refs/stash"], false)
        .await;
    let before_ref = before
        .map(|o| o.stdout.trim().to_string())
        .unwrap_or_default();
    if let Err(e) = git
        .stash_push(root, Some(&format!("heimdall-checkout-{branch}")), true)
        .await
    {
        return (false, Err(e));
    }
    // Verify a stash was actually created.
    let after = git
        .run_utf8(root, &["rev-parse", "-q", "--verify", "refs/stash"], false)
        .await;
    let after_ref = after
        .map(|o| o.stdout.trim().to_string())
        .unwrap_or_default();
    if after_ref != before_ref && !after_ref.is_empty() {
        // stash@{0} after push.
        (true, Ok(Some(0)))
    } else {
        (false, Ok(None))
    }
}

/// Unstash after a successful checkout; on a pop conflict, honor
/// `on_conflict` (abort = roll back to the original branch, keep_stashed =
/// leave the stash for manual recovery). The caller releases the ip_lock and
/// marks the cache dirty after this resolves.
async fn unstash_or_recover(
    git: &GitExecutor,
    root: &Path,
    branch: &str,
    on_conflict: &str,
    original_branch: Option<&str>,
) -> AppResult<serde_json::Value> {
    let stash_id: Option<u32> = Some(0);
    let pop_result = git.stash_pop(root).await;
    match pop_result {
        Ok(_) => Ok(serde_json::json!({
            "success": true,
            "branch": branch,
            "had_changes": true,
            "stash_id": stash_id,
            "stash_created": true,
            "unstash_success": true,
            "conflicts": [],
            "final_state": "restored",
        })),
        Err(e) => {
            if e.code() == "CONFLICT"
                || (e.code() == "GIT_ERROR" && e.message().contains("CONFLICT"))
            {
                // Conflict on pop: on_conflict handling.
                if on_conflict == "abort" {
                    // Roll back: FORCE checkout to the original branch. The
                    // stash pop left conflict markers in the working tree (on
                    // the target branch), so a plain checkout cannot move off
                    // it — `git checkout -f` discards those markers and restores
                    // the original branch, then the stashed change is reapplied.
                    if let Some(orig) = original_branch {
                        let _ = git.checkout(root, orig, true).await;
                        // Second pop may also conflict; surface the stash_id
                        // instead of silently swallowing the error.
                        if let Err(pop_err) = git.stash_apply(root, 0, false).await {
                            return Err(AppError::conflict(format!(
                                "切换失败：恢复原分支时产生冲突，变更保留在 stash@{{0}} 中（{}）",
                                pop_err.message()
                            )));
                        }
                    }
                    return Err(AppError::conflict(
                        "切换失败：恢复原分支时产生冲突，变更已保留在 stash 中",
                    ));
                }
                // keep_stashed: stash remains for user recovery.
                Ok(serde_json::json!({
                    "success": true,
                    "branch": branch,
                    "had_changes": true,
                    "stash_id": stash_id,
                    "stash_created": true,
                    "unstash_success": false,
                    "conflicts": ["pop 冲突，变更保留在 stash 中"],
                    "final_state": "kept_stashed",
                }))
            } else {
                Err(e)
            }
        }
    }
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
        return Err(AppError::detached_head(
            "当前处于 detached HEAD 状态，无法提交，请先切换到分支",
        ));
    }
    let result = git
        .commit(&root, req.message.trim(), req.description.as_deref())
        .await;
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
    // B-2: 分开报告冲突文件与已暂存文件，避免误导性文案（冲突文件并非已暂存）。
    let mut staged: Vec<String> = Vec::new();
    let mut conflicted: Vec<String> = Vec::new();
    for entry in status.staged.iter() {
        if tracked.contains(&entry.path) && !staged.contains(&entry.path) {
            staged.push(entry.path.clone());
        }
    }
    for entry in status.conflicted.iter() {
        if tracked.contains(&entry.path) && !conflicted.contains(&entry.path) {
            conflicted.push(entry.path.clone());
        }
    }
    if !conflicted.is_empty() {
        ip_lock.release().await;
        return Err(AppError::bad_request(format!(
            "以下文件存在未解决的冲突，需先解决冲突：{}",
            conflicted.join(", ")
        )));
    }
    if !staged.is_empty() {
        ip_lock.release().await;
        return Err(AppError::bad_request(format!(
            "以下文件已暂存，需先取消暂存：{}",
            staged.join(", ")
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
    let per_page: u32 = params
        .get("per_page")
        .and_then(|v| v.parse().ok())
        .unwrap_or(50);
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
    // `git symbolic-ref --short HEAD` fails (non-zero) when HEAD is detached.
    // `current_branch` returns Ok("") in that case, so detect detached directly
    // from the command outcome instead of comparing against the string "HEAD".
    let sym_ref = git
        .run_utf8(&root, &["symbolic-ref", "--short", "HEAD"], false)
        .await;
    let branch = sym_ref
        .as_ref()
        .map(|o| o.stdout.trim().to_string())
        .unwrap_or_default();
    let detached = match &sym_ref {
        Ok(o) => !o.success || o.stdout.trim().is_empty() || o.stdout.trim() == "HEAD",
        Err(_) => true,
    };
    let hash_out = git
        .run_utf8(&root, &["rev-parse", "--short", "HEAD"], false)
        .await;
    let hash = hash_out
        .map(|o| o.stdout.trim().to_string())
        .unwrap_or_default();
    Ok(Json(serde_json::json!({
        "branch": if detached { None } else { Some(branch) },
        "hash": hash,
        "detached": detached,
        "merge_in_progress": crate::git::is_merge_or_rebase_in_progress(&root),
        "rebase_in_progress": crate::git::is_rebase_in_progress(&root),
    })))
}

async fn file_content(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let path = params.get("path").cloned().unwrap_or_default();
    let reference = params
        .get("ref")
        .cloned()
        .unwrap_or_else(|| "HEAD".to_string());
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
    let remote = req
        .get("remote")
        .and_then(|v| v.as_str())
        .unwrap_or("origin")
        .to_string();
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
        return Err(AppError::workspace_dirty(
            "工作区有未提交改动，请先提交或暂存后再拉取",
        ));
    }
    let result = git
        .pull(&root, remote, branch, req.strategy.as_deref())
        .await;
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
        return Err(AppError::bad_request(
            "force 与 force_with_lease 不能同时为 true",
        ));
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
        return Err(AppError::no_remote(format!(
            "未配置远程仓库 {remote}，无法推送"
        )));
    }
    let result = git
        .push(
            &root,
            remote,
            &branch,
            req.force.unwrap_or(false),
            req.force_with_lease.unwrap_or(false),
        )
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
    // Mode validation: only soft | mixed | hard are supported.
    if !matches!(req.mode.as_str(), "soft" | "mixed" | "hard") {
        ip_lock.release().await;
        return Err(AppError::bad_request(format!(
            "未知的 reset 模式: {}（仅支持 soft/mixed/hard）",
            req.mode
        )));
    }
    // Hard reset is destructive: refuse while a merge or rebase is in progress
    // (spec: merge/rebase in-progress 时拒绝或强确认，后端直接拒绝保护).
    if req.mode == "hard"
        && crate::git::is_merge_or_rebase_in_progress(&root)
    {
        ip_lock.release().await;
        return Err(AppError::merge_in_progress(
            "merge/rebase 进行中禁止 Reset --hard，请先中止或解决冲突",
        ));
    }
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
    AxumPath(_id): AxumPath<String>,
    Json(req): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let path = req
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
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
    state.upsert_recent_project(project).await?;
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
    let path = req
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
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
    state.upsert_recent_project(project).await?;
    Ok(Json(serde_json::json!({ "initialized": true, "id": id })))
}

/// Process info endpoint (used by test harnesses to measure RSS by PID).
async fn system_info() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "pid": std::process::id() }))
}

/// POST /system/shutdown — 触发 graceful shutdown。
///
/// 该端点通过设置静态 AtomicBool 退出标志通知主运行时退出。
/// 主运行时（main.rs）轮询 `tray::is_quit_requested()` 检测该标志后调用
/// `axum::serve` 的 graceful shutdown。
///
/// 设计目的：使托盘菜单「退出」与 API 触发走同一条退出路径，从而可
/// 通过 HTTP 自动化测试 graceful shutdown 而无需点击托盘 GUI。
///
/// 安全：与所有写端点一致，调 `check_csrf_and_host`（Host 头 + CSRF token），
/// 防止本机其他进程/恶意网页通过 loopback 直接 POST 终止 Heimdall（本地 DoS）。
async fn system_shutdown(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    #[cfg(target_os = "windows")]
    {
        crate::tray::signal_quit();
        Ok(Json(serde_json::json!({ "shutdown": true, "via": "tray_signal" })))
    }
    #[cfg(not(target_os = "windows"))]
    {
        // 非 Windows 平台：没有托盘，shutdown 信号无消费者——返回 not_supported。
        // 主要用于在 CI（Linux/macOS）上跑测试时该端点不被期待触发退出。
        let _ = state;
        let _ = headers;
        Ok(Json(serde_json::json!({ "shutdown": false, "reason": "no_tray_on_non_windows" })))
    }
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
        .stash_push(
            &root,
            req.message.as_deref(),
            req.include_untracked.unwrap_or(false),
        )
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "stashed": true })))
}

async fn apply_stash(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((id, stash_id)): AxumPath<(String, u32)>,
    Json(req): Json<StashApplyReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git
        .stash_apply(&root, stash_id, req.drop.unwrap_or(false))
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "applied": true })))
}

async fn drop_stash(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((id, stash_id)): AxumPath<(String, u32)>,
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
            return Err(AppError::conflict(
                "目标路径已存在且包含文件，请选择其他路径",
            ));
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
    state.upsert_recent_project(project).await?;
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
    let mut agent_cmd = tokio::process::Command::new("ssh-add");
    agent_cmd
        .args(["-L"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        // tokio::process::Command inherits std's CommandExt on Windows;
        // creation_flags is available without an explicit trait import.
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        agent_cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let agent = agent_cmd
        .output()
        .await
        .map(|o| !o.stdout.is_empty())
        .unwrap_or(false);
    // Credential helper.
    let git = GitExecutor::new(state.clone());
    let helper = git
        .run_utf8(
            Path::new("."),
            &["config", "--get", "credential.helper"],
            false,
        )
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

// ---- Phase 2: line staging ----

async fn line_stage(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<LineStageReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let _ = crate::sanitize_path(&req.path)?;
    let full_path = root.join(&req.path);
    crate::ensure_within(&root, &full_path)?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git
        .line_stage(&root, &req.path, &req.action, &req.ranges)
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(
        serde_json::json!({ "applied": true, "action": req.action }),
    ))
}

// ---- Phase 2: tags ----

async fn list_tags(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<TagInfo>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.tags(&root).await?))
}

async fn create_tag(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<TagCreateReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    if req.name.trim().is_empty() {
        return Err(AppError::bad_request("Tag 名称不能为空"));
    }
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git
        .tag_create(&root, req.name.trim(), req.r#ref.as_deref())
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "created": true })))
}

async fn delete_tag(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((id, name)): AxumPath<(String, String)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.tag_delete(&root, &name).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "deleted": true })))
}

async fn push_tag(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((id, name)): AxumPath<(String, String)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.tag_push(&root, &name).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "pushed": true })))
}

// ---- Phase 2: graph ----

async fn graph(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<GraphResponse>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let page: u32 = params.get("page").and_then(|v| v.parse().ok()).unwrap_or(1);
    let per_page: u32 = params
        .get("per_page")
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.graph(&root, page, per_page).await?))
}

// ---- Phase 2: blame ----

async fn blame(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<BlameLine>>, AppError> {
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
    let from = params.get("from").and_then(|v| v.parse().ok());
    let to = params.get("to").and_then(|v| v.parse().ok());
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.blame(&root, &path, from, to).await?))
}

// ---- Phase 2: conflict resolution ----

async fn get_conflict(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<ConflictContent>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let path = params.get("path").cloned().unwrap_or_default();
    if path.is_empty() {
        return Err(AppError::bad_request("缺少 path 参数"));
    }
    let _ = crate::sanitize_path(&path)?;
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let mut content = git.conflict_versions(&root, &path).await?;
    // Rebase scenario: swap ours/theirs display so "ours" = rebased branch
    // and "theirs" = upstream. The stage 2/3 meaning reverses under rebase.
    if crate::git::is_rebase_in_progress(&root) {
        std::mem::swap(&mut content.ours, &mut content.theirs);
        content.kind = format!("{}-rebase", content.kind);
    }
    Ok(Json(content))
}

async fn resolve_conflict(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
    Json(req): Json<ResolveConflictReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let path = params.get("path").cloned().unwrap_or_default();
    if path.is_empty() {
        return Err(AppError::bad_request("缺少 path 参数"));
    }
    write_guard(&state, &headers, &root).await?;
    let _ = crate::sanitize_path(&path)?;
    let full_path = root.join(&path);
    crate::ensure_within(&root, &full_path)?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    // Under a rebase the stage semantics are reversed: git stage 2 is the
    // upstream and stage 3 is the branch being rebased. get_conflict already
    // swaps the display (ours = rebased branch), so resolve must read the
    // matching stage: "ours" -> stage 3, "theirs" -> stage 2.
    let rebase_reversed = crate::git::is_rebase_in_progress(&root);
    // If a manual merged content is provided, write it; otherwise if choices
    // are provided, reconstruct the file from conflict blocks (simplified:
    // apply the "ours"/"theirs" choice per block). For the automated path we
    // currently support whole-file ours/theirs choice via `choices[0].choice`.
    let content: String = if let Some(c) = req.content {
        c
    } else if let Some(choices) = req.choices {
        if choices.is_empty() {
            return Err(AppError::bad_request("缺少解决选择"));
        }
        // Simplification: first choice determines whole-file resolution.
        let first = &choices[0];
        let choice = first.get("choice").and_then(|v| v.as_str()).unwrap_or("");
        match choice {
            "ours" => {
                let stage = if rebase_reversed { 3 } else { 2 };
                let v = git
                    .run_utf8(&root, &["show", &format!(":{stage}:{path}")], false)
                    .await?;
                if !v.success {
                    return Err(AppError::conflict("无法读取 ours 版本"));
                }
                v.stdout
            }
            "theirs" => {
                let stage = if rebase_reversed { 2 } else { 3 };
                let v = git
                    .run_utf8(&root, &["show", &format!(":{stage}:{path}")], false)
                    .await?;
                if !v.success {
                    return Err(AppError::conflict("无法读取 theirs 版本"));
                }
                v.stdout
            }
            _ => return Err(AppError::bad_request("未知的解决选择")),
        }
    } else {
        return Err(AppError::bad_request("缺少解决内容"));
    };
    let result = git.conflict_resolve(&root, &path, &content).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "resolved": true })))
}

// ---- Phase 2: rebase abort/continue ----

async fn rebase_abort(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    if !crate::git::is_rebase_in_progress(&root) {
        return Err(AppError::bad_request("当前没有进行中的 rebase"));
    }
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.rebase_abort(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "aborted": true })))
}

async fn rebase_continue(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    if !crate::git::is_rebase_in_progress(&root) {
        return Err(AppError::bad_request("当前没有进行中的 rebase"));
    }
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = git.rebase_continue(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "continued": true })))
}

// ---- Phase 2: branch delete ----

async fn delete_branch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, AppError> {
    let name = req
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if name.is_empty() {
        return Err(AppError::bad_request("缺少分支名"));
    }
    let force = req.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = GitExecutor::new(state.clone());
    let result = if force {
        git.branch_delete_force(&root, &name).await
    } else {
        git.branch_delete(&root, &name).await
    };
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "deleted": true, "name": name })))
}

// ---- Phase 2: stash show ----

async fn show_stash(
    State(state): State<Arc<AppState>>,
    AxumPath((id, stash_id)): AxumPath<(String, u32)>,
) -> Result<Json<StashShowEntry>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = GitExecutor::new(state.clone());
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.stash_show(&root, stash_id).await?))
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
