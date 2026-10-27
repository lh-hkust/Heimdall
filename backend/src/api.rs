use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;

use crate::check_host;
use crate::error::{AppError, AppResult};
use crate::fsutil;
use crate::git::{is_allowed_clone_url, GitExecutor, CONFLICT_SIGNALS};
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
        .route("/projects/:id/tree", get(get_project_tree))
        .route(
            "/projects/:id/view-state",
            get(get_view_state).put(save_view_state),
        )
        .route("/projects/:id/config", delete(delete_project_config))
        .route("/settings/general", get(get_general_settings).put(update_general_settings))
        .route("/fs/browse", get(browse_dir))
        .route("/fs/drives", get(list_drives))
        .route("/fs/canonical", get(canonical_path))
        .route("/projects/:id/file", post(create_file).delete(delete_file))
        .route("/projects/:id/file/rename", post(rename_file))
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
        .route("/repos/:id/file/raw", get(file_raw))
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
        .route("/repos/:id/rebase/todo", get(rebase_todo))
        .route("/repos/:id/rebase", post(rebase_interactive))
        .route("/repos/:id/cherry-pick", post(cherry_pick))
        .route("/repos/:id/cherry-pick/abort", post(cherry_pick_abort))
        .route("/repos/:id/cherry-pick/continue", post(cherry_pick_continue))
        .route("/repos/:id/cherry-pick/skip", post(cherry_pick_skip))
        .route("/repos/:id/revert", post(revert))
        .route("/repos/:id/revert/abort", post(revert_abort))
        .route("/repos/:id/revert/continue", post(revert_continue))
        .route("/repos/:id/revert/skip", post(revert_skip))
        .route(
            "/repos/:id/worktrees",
            get(list_worktrees).post(create_worktree).delete(delete_worktree),
        )
        .route("/repos/:id/worktrees/lock", post(lock_worktree))
        .route("/repos/:id/worktrees/unlock", post(unlock_worktree))
        .route("/repos/:id/submodules", get(list_submodules).post(add_submodule))
        .route("/repos/:id/submodules/update", post(update_submodules))
        .route("/repos/:id/remotes", post(add_remote))
        .route(
            "/repos/:id/remotes/:name",
            delete(delete_remote).patch(patch_remote),
        )
        .route("/repos/:id/tags/:name/delete-remote", post(delete_remote_tag))
        .route("/repos/:id/gitignore", get(get_gitignore).put(put_gitignore))
        .route("/repos/:id/gitignore/add", post(add_gitignore))
        .route("/repos/:id/search", get(search_commits))
        .route("/repos/clone", post(clone_repo))
        .route("/git/init", post(init_standalone))
        .route("/git/credentials", get(credentials))
        .route("/system", get(system_info))
        .route("/system/shutdown", post(system_shutdown))
        .route("/ui/window-bounds", get(get_window_bounds).put(save_window_bounds))
        // VFS（T0: 3.1.3）—— 文件元数据缓存 + 变更监听
        .route("/vfs/:project_id/tree", get(vfs_tree))
        .route("/vfs/:project_id/file", get(vfs_file).put(vfs_file_put))
        .route("/vfs/:project_id/refresh", post(vfs_refresh))
        // 文件索引（3.2.3）—— 索引进度 + 文件搜索
        .route("/indexing/progress", get(indexing_progress))
        .route("/search/filename", get(search_filename))
        .route("/search/content", get(search_content))
        // 设置（3.2.3）—— 运行时可改设置（indexing 开关）
        .route("/settings", get(get_settings).put(update_settings))
        // 3.3.1 git-repo-model：新增 /repositories/* 只读路由（main.rs 已 nest 在 /api 下，
        // 实际对外路径为 /api/repositories/*；保持既有 /repos/:id/* 兼容）
        .route("/repositories", get(list_repositories))
        .route("/repositories/:repo_id", get(get_repository))
        .route("/repositories/:repo_id/state", get(get_repository_state))
        .route("/repositories/:repo_id/remotes", get(get_repository_remotes))
        .route("/repositories/:repo_id/branches", get(get_repository_branches))
        .route("/repositories/:repo_id/worktrees", get(get_repository_worktrees))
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
    // CSRF header 名固定为静态常量（安全协议的一部分，前后端一致，不可配置——
    // R3 审查问题 1：可配置化导致自定义值下前端硬编码 header 全部 403）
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
    let git = state.git_executor.clone();
    let is_git = git.is_git_repo(&root).await;
    let id = fsutil::project_id(&root);
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| root.to_string_lossy().to_string());
    let base_path_str = root.to_string_lossy().to_string();
    let default_module = crate::project::model::ModuleInfo::default_for(&name, &base_path_str);

    // D2: 允许任意目录打开，is_git_repo 标注是否 Git 仓库
    // A2.1 修复：bare 仓库无工作树，`git status` 会失败（fatal: this operation must be
    // run in a work tree），因此 bare 仓库不查询 status（branch=None, clean=true）。
    let is_bare = is_git && !root.join(".git").exists();
    let (branch, clean) = if is_git && !is_bare {
        let status = git.status_with_branch(&root).await?;
        (status.branch, status.clean)
    } else {
        // 非 Git 目录或 bare 仓库：branch=None, clean=true
        (None, true)
    };

    let project = ProjectInfo {
        id,
        path: base_path_str,
        name,
        branch,
        clean,
        is_git_repo: is_git,
        last_opened: now_unix(),
        dot_idea: compute_dot_idea(&state, &root).await,
        git_repository_root: if is_git {
            Some(root.to_string_lossy().to_string())
        } else {
            None
        },
        default_module: Some(default_module),
    };
    state.upsert_recent_project(project.clone()).await?;
    // 启动 VFS 监听器（best-effort——失败记录 stderr 不阻塞项目打开）
    if let Err(e) = state.vfs.start_watcher(&root) {
        eprintln!("Heimdall VFS: 启动监听器失败（项目 {}）: {:?}", project.id, e);
    }
    // 启动索引扫描（仅当 indexing=true 时——VFS 刷新无论 indexing 值都执行）
    if state.indexing_service.is_enabled() {
        let pk = crate::config::project_key(&root);
        state.indexing_service.start_scan(&root, &pk);
    }
    // 3.3.1 git-repo-model：注册 GitRepository 到 GitRepositoryManager（仅 Git 仓库）
    if is_git {
        register_project_git_repos(state.as_ref(), &project.id, &root).await;
    }
    Ok(Json(project))
}

async fn get_project(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ProjectInfo>, AppError> {
    let projects = state.read_projects().await;
    let project = projects
        .iter()
        .find(|p| p.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("项目不存在"))?;

    // A12: get_project 实时检测 is_git_repo（不依赖 projects.json 缓存过期）
    let root = PathBuf::from(&project.path);
    let is_git_now = root.join(".git").exists();
    if project.is_git_repo != is_git_now {
        // is_git_repo 状态变化，更新并重新获取 branch/clean
        let mut updated = project.clone();
        updated.is_git_repo = is_git_now;
        if is_git_now {
            let git = state.git_executor.clone();
            if let Ok(status) = git.status_with_branch(&root).await {
                updated.branch = status.branch;
                updated.clean = status.clean;
            }
        } else {
            updated.branch = None;
            updated.clean = true;
        }
        // 更新最近项目列表中的记录
        state.upsert_recent_project(updated.clone()).await?;
        Ok(Json(updated))
    } else {
        Ok(Json(project))
    }
}

async fn close_project(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    // 停止 VFS 监听器 + 取消索引扫描（best-effort）—— 需先查到项目路径再移除
    let projects = state.read_projects().await;
    if let Some(p) = projects.iter().find(|p| p.id == id) {
        let root = PathBuf::from(&p.path);
        if let Err(e) = state.vfs.stop_watcher(&root) {
            eprintln!("Heimdall VFS: 停止监听器失败（项目 {}）: {:?}", id, e);
        }
        // 注：GitDir 复用 Indexing watcher（P0-1 修复），无需单独停止；
        // stop_watcher 已停止该项目的唯一 PollWatcher。
        // 取消索引扫描 + 清理索引数据
        let pk = crate::config::project_key(&root);
        state.indexing_service.cancel_and_clear(&pk).await;
        // R2 修复（N-2 sink 累积泄漏）：注销该项目的所有项目级 sink（如 GitDir sink），
        // 避免 close_project 后 sink 仍留在 sinks Vec 中无界累积 + 事件扇出放大。
        // 全局 sink（pk=None 的 IndexingService sink）不受影响。
        state.vfs.unregister_sink(&pk);
    }
    // 3.2.4 配置中心化：移除项目并返回 orphaned_config_dir（仅配置中心化模式下返回非 null）
    let orphaned_config_dir = state.remove_project(&id).await?;
    // 3.3.1 git-repo-model：注销 GitRepository（D11 .git/ 删除处理时也用此接口）
    unregister_project_git_repos(&state, &id);
    Ok(Json(serde_json::json!({
        "closed": true,
        "orphaned_config_dir": orphaned_config_dir.map(|p| p.to_string_lossy().to_string()),
    })))
}

/// GET /projects/:id/tree?path=. — 结构化文件树（T0: 3.1.2）
///
/// 单层 lazy expansion（D4）+ git 状态标注（D5）+ 排除规则 + 路径穿越防护。
async fn get_project_tree(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(params): axum::extract::Query<TreeQueryParams>,
) -> Result<Json<crate::project::tree::TreeResponse>, AppError> {
    let projects = state.read_projects().await;
    let project = projects
        .iter()
        .find(|p| p.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("项目不存在"))?;

    let base_path = PathBuf::from(&project.path);
    if !base_path.is_dir() {
        return Err(AppError::not_found("项目路径不存在"));
    }

    // 路径参数处理：空或 "." 表示根
    let raw_sub_path = params.path.as_deref().unwrap_or(".").trim();
    let sub_path = if raw_sub_path.is_empty() || raw_sub_path == "." {
        "."
    } else {
        raw_sub_path
    };

    // 路径穿越防护：拒绝 .. 组件
    let sub_clean = crate::sanitize_path(sub_path)
        .map_err(|_| AppError::invalid_path("路径包含非法组件"))?;

    // 拒绝绝对路径（必须相对路径）
    if sub_clean.is_absolute() {
        return Err(AppError::invalid_path("path 参数必须是相对路径"));
    }

    // 构造目标路径并 ensure_within 检查
    let target = if sub_clean == Path::new(".") {
        base_path.clone()
    } else {
        base_path.join(&sub_clean)
    };
    crate::ensure_within(&base_path, &target)?;

    // 获取 content_roots（从 default_module）
    let content_roots: Vec<crate::project::model::ContentRootInfo> = project
        .default_module
        .as_ref()
        .map(|m| m.content_roots.clone())
        .unwrap_or_else(|| {
            vec![crate::project::model::ContentRootInfo::default_for(
                &project.path,
            )]
        });

    // 获取 git 状态映射（D5: 轻量 porcelain 解析 + status cache 复用）
    let (status_map, untracked_paths) = if project.is_git_repo {
        // 复用 state.locks 的 status cache（与 repo_status 共享 TTL + singleflight）
        let git = state.git_executor.clone();
        get_tree_status_map(&git, &base_path).await.unwrap_or_default()
    } else {
        (
            std::collections::HashMap::new(),
            std::collections::HashSet::new(),
        )
    };

    let tree = crate::project::tree::build_tree(
        &base_path,
        &content_roots,
        sub_path,
        &status_map,
        &untracked_paths,
    )?;

    Ok(Json(tree))
}

/// 查询参数：path（相对路径，默认 "."）
#[derive(Debug, serde::Deserialize)]
struct TreeQueryParams {
    path: Option<String>,
}

/// 获取文件树用的 git 状态映射（轻量 porcelain 解析，D5）。
///
/// 返回 (path→status 映射, untracked 路径集合)。
async fn get_tree_status_map(
    git: &GitExecutor,
    root: &Path,
) -> AppResult<(
    std::collections::HashMap<String, String>,
    std::collections::HashSet<String>,
)> {
    // 轻量 git status --porcelain=v1 -z（不跑 binary 检测/分支解析）
    let output = git.run_porcelain_status(root).await?;

    let status_map = crate::project::tree::parse_porcelain_status(&output);
    let untracked_paths: std::collections::HashSet<String> = status_map
        .iter()
        .filter(|(_, s)| s == &"untracked")
        .map(|(k, _)| k.clone())
        .collect();

    Ok((status_map, untracked_paths))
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

// ---- file operations (project tree context menu) ----

#[derive(serde::Deserialize)]
struct FileOpRequest {
    path: String,
    #[serde(default)]
    is_dir: bool,
}

#[derive(serde::Deserialize)]
struct RenameRequest {
    old_path: String,
    new_name: String,
}

/// 校验目标路径严格位于项目根目录内（防路径穿越）。
///
/// 先拒绝含 `..` 组件的原始路径（词法防护），再用 `canonicalize` 解析符号链接
/// 后做真实路径比较（语义防护），双保险避免 `root/../outside` 绕过 `starts_with`。
async fn ensure_within_project(root: &Path, target: &Path) -> AppResult<()> {
    // 词法防护：拒绝任何含 `..` 组件的路径（不解析即拦截）
    if target.components().any(|c| c == std::path::Component::ParentDir) {
        return Err(AppError::bad_request("路径包含 .. 组件，超出项目根目录"));
    }
    // 语义防护：canonicalize 后比较真实路径
    let canon_root = dunce::canonicalize(root)
        .map_err(|_| AppError::internal("项目根目录无法解析"))?;
    let canon_target = dunce::canonicalize(target)
        .map_err(|_| AppError::bad_request("目标路径无法解析或不存在"))?;
    if !canon_target.starts_with(&canon_root) {
        return Err(AppError::bad_request("路径超出项目根目录"));
    }
    // 拒绝 target 等于 root 本身——防止空路径/`.`/`./` 删除整个项目根目录
    if canon_target == canon_root {
        return Err(AppError::bad_request("不能操作项目根目录本身"));
    }
    Ok(())
}

async fn create_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<FileOpRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let root = resolve_project_root(&state, &id).await?;
    // 拒绝空路径/`.`/`./`——这些会导致 target = root 本身
    let trimmed = body.path.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == "./" {
        return Err(AppError::bad_request("路径不能为空或项目根目录"));
    }
    // 新建文件可能不存在，无法 canonicalize——用父目录的 canonicalize 校验
    let raw_target = root.join(&body.path);
    if raw_target.components().any(|c| c == std::path::Component::ParentDir) {
        return Err(AppError::bad_request("路径包含 .. 组件，超出项目根目录"));
    }
    let parent = raw_target.parent().unwrap_or(&root);
    let canon_parent = dunce::canonicalize(parent)
        .map_err(|_| AppError::bad_request("目标父目录无法解析或不存在"))?;
    let canon_root = dunce::canonicalize(&root)
        .map_err(|_| AppError::internal("项目根目录无法解析"))?;
    if !canon_parent.starts_with(&canon_root) {
        return Err(AppError::bad_request("路径超出项目根目录"));
    }
    let target = canon_parent.join(raw_target.file_name().unwrap_or_default());
    if target.exists() {
        return Err(AppError::bad_request("文件或目录已存在"));
    }
    if body.is_dir {
        tokio::fs::create_dir_all(&target)
            .await
            .map_err(|e| AppError::internal(format!("创建目录失败: {e}")))?;
    } else {
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| AppError::internal(format!("创建父目录失败: {e}")))?;
        }
        tokio::fs::write(&target, b"")
            .await
            .map_err(|e| AppError::internal(format!("创建文件失败: {e}")))?;
    }
    Ok(Json(serde_json::json!({ "created": true, "path": body.path })))
}

async fn delete_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<FileOpRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let root = resolve_project_root(&state, &id).await?;
    let target = root.join(&body.path);
    ensure_within_project(&root, &target).await?;
    // 关键目录保护——拒绝删除 .git/.idea/.hg/.svn 等版本控制/IDE 元数据目录，
    // 避免前端 DELETE /projects/:id/file body {path: ".git"} 一键摧毁仓库
    const PROTECTED_DIRS: &[&str] = &[".git", ".idea", ".hg", ".svn"];
    let file_name = target.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if PROTECTED_DIRS.contains(&file_name) {
        return Err(AppError::bad_request(&format!(
            "不能删除关键目录: {file_name}"
        )));
    }
    if !target.exists() {
        return Err(AppError::not_found("文件或目录不存在"));
    }
    if target.is_dir() {
        tokio::fs::remove_dir_all(&target)
            .await
            .map_err(|e| AppError::internal(format!("删除目录失败: {e}")))?;
    } else {
        tokio::fs::remove_file(&target)
            .await
            .map_err(|e| AppError::internal(format!("删除文件失败: {e}")))?;
    }
    Ok(Json(serde_json::json!({ "deleted": true, "path": body.path })))
}

async fn rename_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RenameRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let root = resolve_project_root(&state, &id).await?;
    let old_path = root.join(&body.old_path);
    ensure_within_project(&root, &old_path).await?;
    if body.new_name.contains('/') || body.new_name.contains('\\') || body.new_name == ".." {
        return Err(AppError::bad_request("新名称不能包含路径分隔符"));
    }
    let parent = old_path.parent().unwrap_or(&root);
    let new_path = parent.join(&body.new_name);
    // 新名称已拒绝路径分隔符，且父目录在 root 内（已通过 ensure_within_project 校验），
    // 因此 new_path 天然在 root 内——无需再次校验
    if new_path.exists() {
        return Err(AppError::bad_request("目标名称已存在"));
    }
    tokio::fs::rename(&old_path, &new_path)
        .await
        .map_err(|e| AppError::internal(format!("重命名失败: {e}")))?;
    Ok(Json(serde_json::json!({ "renamed": true, "old_path": body.old_path, "new_name": body.new_name })))
}

// ---- ui ----

async fn get_window_bounds(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, AppError> {
    // GET 读操作——Host 校验防 DNS rebinding（CSRF 仅写端点需要，见 save_window_bounds）
    check_host(&headers)?;
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let path = home.join(".heimdall").join("ui-config.json");
    match tokio::fs::read_to_string(path).await {
        Ok(s) => {
            let value: serde_json::Value =
                serde_json::from_str(&s).unwrap_or_else(|_| serde_json::json!({}));
            Ok(Json(value))
        }
        Err(_) => Ok(Json(serde_json::json!({}))),
    }
}

async fn save_window_bounds(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    // 限制 body 大小——窗口边界 JSON 远小于 4KB，超限视为 DoS 攻击
    if body.len() > 4096 {
        return Err(AppError::bad_request("窗口边界数据过大"));
    }
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let dir = home.join(".heimdall");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| AppError::internal(format!("创建 UI 配置目录失败: {e}")))?;
    let path = dir.join("ui-config.json");
    let value: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| AppError::bad_request("窗口边界不是合法 JSON"))?;
    tokio::fs::write(&path, serde_json::to_vec_pretty(&value).unwrap_or_default())
        .await
        .map_err(|_| AppError::internal("保存窗口边界失败"))?;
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

// ---- VFS（T0: 3.1.3）----

/// Resolve a project id to its root path (from recent projects file).
/// Unlike `resolve_repo_root`, this does NOT require `.git` to exist
/// (VFS supports non-Git directories).
async fn resolve_project_root(state: &AppState, id: &str) -> AppResult<PathBuf> {
    let projects = state.read_projects().await;
    let project = projects
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::not_found("项目不存在或未打开"))?;
    Ok(PathBuf::from(&project.path))
}

/// 返回项目根下文件树（带深度限制）。`depth` 默认 1，上限 5。
/// `path` 默认为项目根（相对路径）；受 `ensure_within` 路径遍历保护。
#[derive(Debug, Deserialize)]
struct VfsTreeQuery {
    depth: Option<u32>,
    path: Option<String>,
}

async fn vfs_tree(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Query(params): Query<VfsTreeQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_host(&headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    let depth = params.depth.unwrap_or_else(crate::vfs::default_tree_depth);
    let entries = if let Some(path_str) = &params.path {
        let candidate = Path::new(path_str);
        if candidate
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(AppError::invalid_path("路径包含 .. 遍历"));
        }
        let abs = root.join(candidate);
        crate::ensure_within(&root, &abs)?;
        crate::vfs::collect_tree(&state.vfs, &root, depth)
    } else {
        crate::vfs::collect_tree(&state.vfs, &root, depth)
    }?;
    Ok(Json(serde_json::json!({
        "project_id": project_id,
        "path": root.to_string_lossy(),
        "entries": entries,
    })))
}

/// `GET /api/vfs/:project_id/file?path=<relative>`
#[derive(Debug, Deserialize)]
struct VfsFileQuery {
    path: String,
}

async fn vfs_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Query(params): Query<VfsFileQuery>,
) -> Result<Json<crate::vfs::VirtualFileContent>, AppError> {
    check_host(&headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    let relative = Path::new(&params.path);
    if relative
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(AppError::invalid_path("路径包含 .. 遍历"));
    }
    let abs = root.join(relative);
    crate::ensure_within(&root, &abs)?;
    let content = crate::vfs::read_file_content(&root, relative)?;
    Ok(Json(content))
}

/// `PUT /api/vfs/:project_id/file?path=<relative>`——保存文件内容到工作区
#[derive(Debug, Deserialize)]
struct VfsFilePutReq {
    content: String,
}

async fn vfs_file_put(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Query(params): Query<VfsFileQuery>,
    Json(req): Json<VfsFilePutReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_project_root(&state, &project_id).await?;
    write_guard(&state, &headers, &root).await?;
    let relative = Path::new(&params.path);
    if relative
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(AppError::invalid_path("路径包含 .. 遍历"));
    }
    let abs = root.join(relative);
    crate::ensure_within(&root, &abs)?;
    let meta = std::fs::metadata(&abs).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            AppError::not_found("文件不存在")
        } else {
            AppError::internal(format!("读取文件元数据失败: {e}"))
        }
    })?;
    if meta.is_dir() {
        return Err(AppError::invalid_path("路径是目录，非文件"));
    }
    let max_size = crate::config::DEFAULT_MAX_BODY_SIZE;
    if req.content.len() as u64 > max_size as u64 {
        return Err(AppError::payload_too_large(format!(
            "文件内容大小 {} 超过上限 {} 字节",
            req.content.len(),
            max_size
        )));
    }
    let parent = abs.parent().ok_or_else(|| AppError::invalid_path("路径无父目录"))?;
    let tmp_path = parent.join(format!(
        ".heimdall-tmp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&tmp_path, req.content.as_bytes())
        .map_err(|e| AppError::internal(format!("写入临时文件失败: {e}")))?;
    if let Err(e) = std::fs::rename(&tmp_path, &abs) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::internal(format!("替换文件失败: {e}")));
    }
    state.vfs.refresh(&root, relative)?;
    Ok(Json(serde_json::json!({ "saved": true, "path": params.path })))
}

/// `POST /api/vfs/:project_id/refresh`
async fn vfs_refresh(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    state.vfs.refresh_all(&root)?;
    Ok(Json(serde_json::json!({ "refreshed": true })))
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
            let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.branches(&root).await?))
}

async fn get_current_branch(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();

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

    // Check for any in-progress operation (merge/rebase/cherry-pick/revert).
    if let Some(op) = git.op_in_progress(&root).await {
        ip_lock.release().await;
        return Err(AppError::merge_in_progress(format!(
            "{op} 进行中，请先完成或中止"
        )));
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
        // 仅在 unstash 成功后刷新（unstash? 失败时 return Err 路径不刷新）
        match unstash {
            Ok(v) => {
                // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
                // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
                drop(_write_guard);
                refresh_state_after_command(&state, &id, &root).await;
                return Ok(Json(v));
            }
            Err(e) => return Err(e),
        }
    }

    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
    let result = git.stage_files(&root, &req.files).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
    let result = git.unstage_files(&root, &req.files).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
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
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.log(&root, page, per_page).await?))
}

async fn head(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = state.git_executor.clone();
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
    let op_in_progress = git.op_in_progress(&root).await;
    Ok(Json(serde_json::json!({
        "branch": if detached { None } else { Some(branch) },
        "hash": hash,
        "detached": detached,
        "merge_in_progress": crate::git::is_merge_or_rebase_in_progress(&root),
        "rebase_in_progress": crate::git::is_rebase_in_progress(&root),
        "op_in_progress": op_in_progress,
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
    let git = state.git_executor.clone();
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

/// GET /repos/:id/file/raw — 以原始字节返回 `<ref>:<path>` 的 blob 内容。
///
/// 与 `GET /repos/:id/file`（JSON 包裹、二进制截断）不同，本端点：
/// - 字节级精确（`git cat-file blob` + `-c core.autocrlf=false`），二进制文件
///   可无损往返（下载/对比哈希）；
/// - 响应体直接是文件字节（`application/octet-stream`），不经过 JSON 编码；
/// - 路径/引用不存在时返回 404（JSON 错误体，`{"error": {...}}`）。
///
/// 参数与既有 `file_content` 一致：`?path=<path>&ref=<ref>`（ref 默认 HEAD）。
/// 由于 Axum 0.7 的 `:path` 只匹配单段路径，子目录文件仍走 query 参数，
/// 与冲突端点同一设计决策（见 router() 注释）。
async fn file_raw(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<axum::response::Response, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let path = params.get("path").cloned().unwrap_or_default();
    let reference = params
        .get("ref")
        .cloned()
        .unwrap_or_else(|| "HEAD".to_string());
    if path.is_empty() {
        return Err(AppError::bad_request("缺少 path 参数"));
    }
    // Path traversal protection: reject ".." segments. `git cat-file blob
    // <ref>:<path>` never touches the filesystem, so a traversal attempt
    // cannot escape the repo, but we still reject it as ambiguous input.
    let _ = crate::sanitize_path(&path)?;
    let full_path = root.join(&path);
    if full_path.exists() {
        crate::ensure_within(&root, &full_path)?;
    }
    let git = state.git_executor.clone();
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let bytes = git
        .raw_blob(&root, &reference, &path)
        .await?
        .ok_or_else(|| AppError::not_found("文件不存在"))?;
    let headers = [(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/octet-stream"),
    )];
    Ok((headers, bytes).into_response())
}

async fn list_remotes(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<RemoteInfo>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
    let result = git.fetch(&root, &remote).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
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
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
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
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
    let result = git.merge(&root, &req.branch, req.mode.as_deref()).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
    let result = git.merge_abort(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
    // Mode validation: only soft | mixed | hard are supported.
    if !matches!(req.mode.as_str(), "soft" | "mixed" | "hard") {
        ip_lock.release().await;
        return Err(AppError::bad_request(format!(
            "未知的 reset 模式: {}（仅支持 soft/mixed/hard）",
            req.mode
        )));
    }
    // Hard reset is destructive: refuse while any operation is in progress
    // (merge/rebase/cherry-pick/revert — spec: 进行中时拒绝或强确认，后端直接拒绝).
    if req.mode == "hard" {
        if let Some(op) = git.op_in_progress(&root).await {
            ip_lock.release().await;
            return Err(AppError::merge_in_progress(format!(
                "{op} 进行中禁止 Reset --hard，请先中止或解决冲突"
            )));
        }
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
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
    let result = git.init(&root).await;
    result?;
    // R2-8 修复：与 open_project 一致，canonicalize 后再计算 project_key/dot_idea，
    // 避免 init 用未规范化路径导致与 open_project 的全局子目录不一致（残留重复目录）。
    // R3-P2 修复：git init 成功后 canonicalize 失败时不返回错误（git 仓库已创建是事实，
    // 返回错误会让用户以为 init 失败但实际仓库已存在）。改用原始 root 继续，记录 stderr 警告。
    let root = match dunce::canonicalize(&root) {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "Heimdall: init_repo canonicalize {:?} 失败（git 仓库已创建，使用原始路径）: {e}",
                root
            );
            root
        }
    };
    let id = fsutil::project_id(&root);
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| root.to_string_lossy().to_string());
    let project = ProjectInfo {
        id,
        path: root.to_string_lossy().to_string(),
        name: name.clone(),
        branch: None,
        clean: true,
        is_git_repo: true,
        last_opened: now_unix(),
        dot_idea: compute_dot_idea(&state, &root).await,
        git_repository_root: Some(root.to_string_lossy().to_string()),
        default_module: Some(crate::project::model::ModuleInfo::default_for(
            &name,
            &root.to_string_lossy(),
        )),
    };
    state.upsert_recent_project(project.clone()).await?;
    // D-9 修复（R2 跨 change 对接）：init_repo 与 open_project 保持生命周期一致，
    // 启动 VFS watcher + 索引扫描 + 注册 GitRepository 到 GitRepositoryManager。
    // 旧实现只 upsert_recent_project，无 watcher / 无 register，导致 init 后
    // `GET /api/repositories?project_id=` 返回空（A4 即时路径完全失效）。
    if let Err(e) = state.vfs.start_watcher(&root) {
        eprintln!("Heimdall VFS: 启动监听器失败（项目 {}）: {:?}", project.id, e);
    }
    if state.indexing_service.is_enabled() {
        let pk = crate::config::project_key(&root);
        state.indexing_service.start_scan(&root, &pk);
    }
    // init_repo 创建的就是 Git 仓库，is_git 恒为 true
    register_project_git_repos(state.as_ref(), &project.id, &root).await;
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
    let git = state.git_executor.clone();
    let result = git.init(&root).await;
    result?;
    // R2-8 修复：与 open_project 一致，canonicalize 后再计算 project_key/dot_idea。
    // R3-P2 修复：git init 成功后 canonicalize 失败不返回错误（仓库已创建），用原始路径继续。
    let root = match dunce::canonicalize(&root) {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "Heimdall: init_standalone canonicalize {:?} 失败（git 仓库已创建，使用原始路径）: {e}",
                root
            );
            root
        }
    };
    let id = fsutil::project_id(&root);
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| root.to_string_lossy().to_string());
    let project = ProjectInfo {
        id: id.clone(),
        path: root.to_string_lossy().to_string(),
        name: name.clone(),
        branch: None,
        clean: true,
        is_git_repo: true,
        last_opened: now_unix(),
        dot_idea: compute_dot_idea(&state, &root).await,
        git_repository_root: Some(root.to_string_lossy().to_string()),
        default_module: Some(crate::project::model::ModuleInfo::default_for(
            &name,
            &root.to_string_lossy(),
        )),
    };
    state.upsert_recent_project(project.clone()).await?;
    // D-9 修复（R2 跨 change 对接）：init_standalone 与 open_project 保持生命周期一致，
    // 启动 VFS watcher + 索引扫描 + 注册 GitRepository 到 GitRepositoryManager。
    // 旧实现只 upsert_recent_project，无 watcher / 无 register，导致 init 后
    // `GET /api/repositories?project_id=` 返回空（A4 即时路径完全失效）。
    if let Err(e) = state.vfs.start_watcher(&root) {
        eprintln!("Heimdall VFS: 启动监听器失败（项目 {}）: {:?}", project.id, e);
    }
    if state.indexing_service.is_enabled() {
        let pk = crate::config::project_key(&root);
        state.indexing_service.start_scan(&root, &pk);
    }
    // init_standalone 创建的就是 Git 仓库，is_git 恒为 true
    register_project_git_repos(state.as_ref(), &project.id, &root).await;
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
    let result = (*git).clone(&req.url, &target).await;
    result?;
    // R2-8 修复：与 open_project 一致，canonicalize 后再计算 project_key/dot_idea。
    // R3-P2 修复：git clone 成功后 canonicalize 失败不返回错误（仓库已创建），用原始路径继续。
    let target = match dunce::canonicalize(&target) {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "Heimdall: clone_repo canonicalize {:?} 失败（git 仓库已克隆，使用原始路径）: {e}",
                target
            );
            target
        }
    };
    let id = fsutil::project_id(&target);
    let name = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| target.to_string_lossy().to_string());
    let project = ProjectInfo {
        id: id.clone(),
        path: target.to_string_lossy().to_string(),
        name: name.clone(),
        branch: None,
        clean: true,
        is_git_repo: true,
        last_opened: now_unix(),
        dot_idea: compute_dot_idea(&state, &target).await,
        git_repository_root: Some(target.to_string_lossy().to_string()),
        default_module: Some(crate::project::model::ModuleInfo::default_for(
            &name,
            &target.to_string_lossy(),
        )),
    };
    state.upsert_recent_project(project.clone()).await?;
    // D-9 修复（R2 跨 change 对接）：clone_repo 与 open_project 保持生命周期一致，
    // 启动 VFS watcher + 索引扫描 + 注册 GitRepository 到 GitRepositoryManager。
    // 旧实现只 upsert_recent_project，无 watcher / 无 register，导致 clone 后
    // `GET /api/repositories?project_id=` 返回空（A4 即时路径完全失效）。
    if let Err(e) = state.vfs.start_watcher(&target) {
        eprintln!("Heimdall VFS: 启动监听器失败（项目 {}）: {:?}", project.id, e);
    }
    if state.indexing_service.is_enabled() {
        let pk = crate::config::project_key(&target);
        state.indexing_service.start_scan(&target, &pk);
    }
    // clone_repo 创建的就是 Git 仓库，is_git 恒为 true
    register_project_git_repos(state.as_ref(), &project.id, &target).await;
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
    // Under a rebase the stage semantics are reversed: git stage 2 is the
    // upstream and stage 3 is the branch being rebased. get_conflict already
    // swaps the display (ours = rebased branch), so resolve must read the
    // matching stage: "ours" -> stage 3, "theirs" -> stage 2.
    let rebase_reversed = crate::git::is_rebase_in_progress(&root);

    // Resolution paths (in priority order):
    // 1. `content` — full manual merge text, written as-is.
    // 2. `choices` with per-block entries `[{block, choice, manual?}]` —
    //    reconstruct the file from the conflict blocks + per-block choices.
    //    Block indices refer to the `blocks` array of the conflict_versions
    //    response (post rebase-swap).
    // 3. `choices` with a single `[{choice}]` (no `block` field) — legacy
    //    whole-file ours/theirs resolution.
    let content: String = if let Some(c) = req.content {
        c
    } else if let Some(choices) = req.choices {
        if choices.is_empty() {
            return Err(AppError::bad_request("缺少解决选择"));
        }
        // Detect per-block choices: entries contain a numeric `block` field.
        let has_block = choices.iter().any(|c| c.get("block").and_then(|v| v.as_u64()).is_some());
        if has_block {
            // Per-block reconstruction. Read the current conflict versions
            // (with rebase swap applied) to obtain the blocks, then rebuild
            // the file by walking the blocks and applying each choice.
            let mut cv = git.conflict_versions(&root, &path).await
                .map_err(|e| AppError::git_error(format!("读取冲突版本失败: {:?}", e)))?;
            if rebase_reversed {
                std::mem::swap(&mut cv.ours, &mut cv.theirs);
                cv.kind = format!("{}-rebase", cv.kind);
            }
            let blocks = cv.blocks.as_ref()
                .ok_or_else(|| AppError::conflict("冲突文件无行级块结构（可能为二进制）"))?;
            // Collect (block_index, choice, manual_text) tuples.
            let mut parsed: Vec<(usize, String, Option<String>)> = Vec::new();
            for entry in &choices {
                let block_idx = entry.get("block")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| AppError::bad_request("choices 缺少 block 字段"))?
                    as usize;
                let choice = entry.get("choice")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let manual = entry.get("manual")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                parsed.push((block_idx, choice, manual));
            }
            crate::git::reconstruct_from_choices(blocks, &parsed)
        } else {
            // Legacy whole-file choice: first entry's `choice` field.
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
    let git = state.git_executor.clone();
    let result = git.rebase_abort(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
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
    let git = state.git_executor.clone();
    let git_dir = git
        .git_dir(&root)
        .await
        .unwrap_or_else(|| root.join(".git").to_string_lossy().to_string());
    let result = git.rebase_continue_with_queue(&root, Path::new(&git_dir)).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = result?;
    if out.success {
        // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
        // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
        drop(_write_guard);
        refresh_state_after_command(&state, &id, &root).await;
        Ok(Json(serde_json::json!({ "continued": true })))
    } else {
        let stderr = out.stderr;
        if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
            Err(AppError::conflict("rebase 继续后再次产生冲突"))
        } else {
            Err(AppError::git_error(format!("git rebase --continue 失败: {}", stderr.trim())))
        }
    }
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
    let git = state.git_executor.clone();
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
    let git = state.git_executor.clone();
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.stash_show(&root, stash_id).await?))
}

// ======================= 3.2.4 配置中心化 Settings API =======================

/// GET /api/settings/general —— 返回当前 GeneralSettings。
///
/// P1-6 修复：补齐 Host 校验防 DNS rebinding（对齐 spec A12「仅需 Host check」）。
async fn get_general_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, AppError> {
    check_host(&headers)?;
    Ok(Json(serde_json::json!({
        "store_project_settings_in_project_root": state.store_project_settings_in_project_root(),
    })))
}

/// PUT /api/settings/general —— 更新 GeneralSettings（需 CSRF + Host check）。
async fn update_general_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<GeneralSettingsReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    // R2-6 修复：read-modify-write 全程持 config_rw_lock 串行化，
    // 避免并发 PUT 读到同一旧值后各自覆盖（丢更新）。
    let _rw_guard = crate::config::config_rw_lock().lock().await;
    // 读取当前完整 AppConfig → 修改字段 → 原子保存 → 更新 AppState 内存值。
    // R2-8 修复：用 load_for_update()（不应用 HEIMDALL_PORT env 覆盖），
    // 避免 save_atomic 把 env 端口值泄漏写入 config.toml。
    let (mut config, _) = crate::config::AppConfig::load_for_update();
    config.store_project_settings_in_project_root = req.store_project_settings_in_project_root;
    config.save_atomic().await.map_err(|e| {
        AppError::internal(format!("保存配置失败: {e}"))
    })?;
    state.set_store_project_settings_in_project_root(req.store_project_settings_in_project_root);
    Ok(Json(serde_json::json!({
        "store_project_settings_in_project_root": req.store_project_settings_in_project_root,
    })))
}

/// GeneralSettings 请求体。
#[derive(Debug, Clone, Deserialize)]
pub struct GeneralSettingsReq {
    pub store_project_settings_in_project_root: bool,
}

/// DELETE /api/projects/:id/config —— 删除项目的全局配置子目录（注销清理）。
///
/// 查询参数 `?path=<dot_idea>`：要清理的全局配置子目录路径（由 close_project 返回）。
///
/// **P0-1 修复（注销清理断链）**：close_project 先移除项目，本端点再查列表必 404。
/// 故改为：从查询参数取 dot_idea 路径，避免依赖最近列表中项目仍存在。
///
/// **P1-2 修复（路径白名单校验）**：删除前先做词法 starts_with 校验（避免 canonicalize
/// 不存在路径绕过白名单），再做 canonicalize 校验。拒绝默认模式 dot_idea（指向项目根 .idea）
/// 或可手工编辑 projects.json 注入的任意路径。
///
/// **幂等处理**：目录不存在视为已清理，返回 `{cleaned:false}`，不报错（注销流程已完成的语义）。
async fn delete_project_config(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(params): axum::extract::Query<DeleteConfigQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    let raw_path = params.path.trim();
    if raw_path.is_empty() {
        return Err(AppError::bad_request("path 查询参数必填"));
    }
    let path = crate::sanitize_path(raw_path)?;
    // R2-7 修复（_id 归属验证）：当项目仍存在于最近列表时，验证其 dot_idea 与传入 path 一致，
    // 防止用合法 path 删除其他项目的全局配置。项目已 close（不在列表）时跳过归属验证
    // （P0-1 契约允许 close 后凭 path 清理）。
    let projects = state.read_projects().await;
    if let Some(project) = projects.iter().find(|p| p.id == id) {
        match project.dot_idea.as_ref() {
            Some(dot_idea) if *dot_idea == path => {}
            Some(dot_idea) => {
                return Err(AppError::bad_request(format!(
                    "拒绝删除：path 与项目 {} 的 dot_idea 不一致（期望 {:?}）",
                    id, dot_idea
                )));
            }
            None => {
                return Err(AppError::bad_request(format!(
                    "拒绝删除：项目 {} 无全局配置目录（默认模式或降级）",
                    id
                )));
            }
        }
    }
    // 路径白名单校验：仅允许删除 <config_dir>/.idea/ 下的全局配置子目录。
    let config_dir = crate::config::AppConfig::config_dir();
    let allowed_root = config_dir.join(crate::project::store::DIRECTORY_STORE_FOLDER);
    // 第一层：词法校验（path 必须以 <config_dir>/.idea/ 开头——避免 canonicalize 不存在路径绕过白名单）
    if !path.starts_with(&allowed_root) {
        return Err(AppError::bad_request(
            "拒绝删除：路径不在全局配置目录下（仅允许清理配置中心化模式的全局 .idea 子目录）",
        ));
    }
    // 二次确认：路径不能等于 config_dir 本身或 allowed_root（避免删除整个 .idea 根）
    if path == allowed_root || path == config_dir {
        return Err(AppError::bad_request("拒绝删除：不能删除配置目录根或全局 .idea 根"));
    }
    // 第二层：canonicalize 后再次校验白名单（防符号链接逃逸）
    let canonical_allowed = allowed_root.canonicalize().unwrap_or(allowed_root.clone());
    let canonical_path = match path.canonicalize() {
        Ok(p) => p,
        Err(_) => {
            // 目录不存在——幂等处理：视为已清理，返回 cleaned:false（不报错）
            return Ok(Json(serde_json::json!({ "cleaned": false })));
        }
    };
    if !canonical_path.starts_with(&canonical_allowed) {
        return Err(AppError::bad_request(
            "拒绝删除：规范化后路径逃逸全局配置目录（可能符号链接攻击）",
        ));
    }
    match tokio::fs::remove_dir_all(&canonical_path).await {
        Ok(_) => Ok(Json(serde_json::json!({ "cleaned": true }))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // 幂等处理：目录已被外部清理，返回 cleaned:false 不报错
            Ok(Json(serde_json::json!({ "cleaned": false })))
        }
        Err(e) => Err(AppError::internal(format!(
            "删除全局配置目录 {:?} 失败: {e}",
            canonical_path
        ))),
    }
}

/// DELETE /api/projects/:id/config 查询参数。
#[derive(Debug, Clone, Deserialize)]
pub struct DeleteConfigQuery {
    /// 要清理的全局配置子目录路径（由 close_project 的 orphaned_config_dir 返回）。
    pub path: String,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 计算项目的 dot_idea 路径（3.2.4 配置中心化）。
///
/// 从 AppState 读取 store_project_settings_in_project_root 设置值，
/// 从 AppConfig::config_dir() 获取全局配置目录，
/// 调用 ProjectStoreDescriptor::new 计算路径。
///
/// **A24 实现**：配置中心化模式下，若全局子目录不存在则 `create_dir_all` 自动创建。
///
/// **A23 实现**：全局子目录创建失败（权限/磁盘/路径无效）时降级为 `None`
/// （内存临时配置不持久化），避免 open_project 因配置目录创建失败而报错。
///
/// 默认模式（store_in_project_root == true）下 dot_idea 指向 `<project_root>/.idea/`，
/// 不做创建（由 IDEA 或后续配置文件写入负责），始终返回 `Some(dot_idea)`。
async fn compute_dot_idea(state: &AppState, project_root: &Path) -> Option<PathBuf> {
    let store_in_root = state.store_project_settings_in_project_root();
    let config_dir = crate::config::AppConfig::config_dir();
    let desc = crate::project::store::ProjectStoreDescriptor::new(
        project_root,
        store_in_root,
        &config_dir,
    );
    if store_in_root {
        // 默认模式：dot_idea 指向项目根 .idea，不做创建（IDEA 管理）
        return Some(desc.dot_idea);
    }
    // 配置中心化模式：A24 自动创建全局子目录；A23 创建失败降级为 None
    match tokio::fs::create_dir_all(&desc.dot_idea).await {
        Ok(_) => Some(desc.dot_idea),
        Err(e) => {
            eprintln!(
                "Heimdall: 创建全局配置子目录 {:?} 失败，降级为内存临时配置: {e}",
                desc.dot_idea
            );
            None
        }
    }
}

// ======================= Phase 3 handlers =======================

// ---- cherry-pick ----

async fn cherry_pick(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<CherryPickReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();

    // Pre-checks: op in progress, empty repo, commits exist, no merge commits.
    if let Some(op) = git.op_in_progress(&root).await {
        ip_lock.release().await;
        return Err(AppError::merge_in_progress(format!("{op} 操作进行中，不能执行 cherry-pick")));
    }
    let head_ok = git
        .run_utf8(&root, &["rev-parse", "--verify", "HEAD"], false)
        .await
        .map(|o| o.success)
        .unwrap_or(false);
    if !head_ok {
        ip_lock.release().await;
        return Err(AppError::empty_repo("仓库无提交，不能 cherry-pick"));
    }
    if req.commits.is_empty() {
        ip_lock.release().await;
        return Err(AppError::bad_request("commits 不能为空"));
    }
    let counts = match git.commit_parent_counts(&root, &req.commits).await {
        Ok(c) => c,
        Err(e) => {
            ip_lock.release().await;
            return Err(e);
        }
    };
    for (h, n) in &counts {
        if *n > 1 {
            ip_lock.release().await;
            return Err(AppError::cherry_pick_merge_commit(format!(
                "提交 {h} 是 merge commit，cherry-pick 需要 -m 参数，不支持"
            )));
        }
    }

    let result = git.cherry_pick(&root, &req.commits).await;
    let out = match result {
        Ok(o) => o,
        Err(e) => {
            ip_lock.release().await;
            locks::mark_dirty(&state.locks, &id).await;
            return Err(e);
        }
    };
    if out.success {
        ip_lock.release().await;
        locks::mark_dirty(&state.locks, &id).await;
        // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
        // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
        drop(_write_guard);
        refresh_state_after_command(&state, &id, &root).await;
        Ok(Json(serde_json::json!({ "cherry_picked": true })))
    } else {
        let stderr = out.stderr.clone();
        ip_lock.release().await;
        locks::mark_dirty(&state.locks, &id).await;
        // Empty-commit signals must be checked BEFORE conflict signals: git's
        // empty cherry-pick message contains "possibly due to conflict
        // resolution" which would otherwise be misclassified as CONFLICT.
        // Note: git may print "nothing to commit" on stdout (e.g. empty
        // revert/cherry-pick of an empty commit), so probe both streams.
        if stderr.contains("is now empty") || stderr.contains("nothing to commit")
            || out.stdout.contains("is now empty") || out.stdout.contains("nothing to commit")
        {
            Err(AppError::empty_commit("cherry-pick 产生空提交，可跳过"))
        } else if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
            Err(AppError::conflict("cherry-pick 产生冲突"))
        } else {
            Err(AppError::git_error(format!("git cherry-pick 失败: {}", stderr.trim())))
        }
    }
}

async fn cherry_pick_abort(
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
    let git = state.git_executor.clone();
    if git.op_in_progress(&root).await.as_deref() != Some("cherry-pick") {
        ip_lock.release().await;
        return Err(AppError::bad_request("没有进行中的 cherry-pick"));
    }
    let result = git.cherry_pick_abort(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
    Ok(Json(serde_json::json!({ "aborted": true })))
}

async fn cherry_pick_continue(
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
    let git = state.git_executor.clone();
    if git.op_in_progress(&root).await.as_deref() != Some("cherry-pick") {
        ip_lock.release().await;
        return Err(AppError::bad_request("没有进行中的 cherry-pick"));
    }
    // Run with GIT_EDITOR=true to skip the message editor.
    let out = git
        .run_utf8_with_stdin_editor(&root, &["cherry-pick", "--continue"], false)
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = out?;
    if out.success {
        // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
        // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
        drop(_write_guard);
        refresh_state_after_command(&state, &id, &root).await;
        Ok(Json(serde_json::json!({ "continued": true })))
    } else {
        let stderr = out.stderr;
        if stderr.contains("is now empty") || stderr.contains("nothing to commit")
            || out.stdout.contains("is now empty") || out.stdout.contains("nothing to commit")
        {
            Err(AppError::empty_commit("cherry-pick 继续后为空提交，可跳过"))
        } else if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
            Err(AppError::conflict("cherry-pick 继续后再次产生冲突"))
        } else {
            Err(AppError::git_error(format!("git cherry-pick --continue 失败: {}", stderr.trim())))
        }
    }
}

async fn cherry_pick_skip(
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
    let git = state.git_executor.clone();
    if git.op_in_progress(&root).await.as_deref() != Some("cherry-pick") {
        ip_lock.release().await;
        return Err(AppError::bad_request("没有进行中的 cherry-pick"));
    }
    let out = git.cherry_pick_skip(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = out?;
    if out.success {
        // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
        // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
        drop(_write_guard);
        refresh_state_after_command(&state, &id, &root).await;
        Ok(Json(serde_json::json!({ "skipped": true })))
    } else {
        Err(AppError::git_error(format!("git cherry-pick --skip 失败: {}", out.stderr.trim())))
    }
}

// ---- revert ----

async fn revert(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RevertReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();

    if let Some(op) = git.op_in_progress(&root).await {
        ip_lock.release().await;
        return Err(AppError::merge_in_progress(format!("{op} 操作进行中，不能执行 revert")));
    }
    let head_ok = git
        .run_utf8(&root, &["rev-parse", "--verify", "HEAD"], false)
        .await
        .map(|o| o.success)
        .unwrap_or(false);
    if !head_ok {
        ip_lock.release().await;
        return Err(AppError::empty_repo("仓库无提交，不能 revert"));
    }
    if req.commits.is_empty() {
        ip_lock.release().await;
        return Err(AppError::bad_request("commits 不能为空"));
    }
    let counts = match git.commit_parent_counts(&root, &req.commits).await {
        Ok(c) => c,
        Err(e) => {
            ip_lock.release().await;
            return Err(e);
        }
    };
    for (h, n) in &counts {
        if *n > 1 {
            ip_lock.release().await;
            return Err(AppError::revert_merge_commit(format!(
                "提交 {h} 是 merge commit，不可直接 Revert"
            )));
        }
        if *n == 0 {
            ip_lock.release().await;
            return Err(AppError::root_commit(format!("提交 {h} 是 root commit，不可 Revert")));
        }
    }

    let result = git.revert(&root, &req.commits).await;
    let out = match result {
        Ok(o) => o,
        Err(e) => {
            ip_lock.release().await;
            locks::mark_dirty(&state.locks, &id).await;
            return Err(e);
        }
    };
    if out.success {
        ip_lock.release().await;
        locks::mark_dirty(&state.locks, &id).await;
        // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
        // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
        drop(_write_guard);
        refresh_state_after_command(&state, &id, &root).await;
        Ok(Json(serde_json::json!({ "reverted": true })))
    } else {
        let stderr = out.stderr.clone();
        ip_lock.release().await;
        locks::mark_dirty(&state.locks, &id).await;
        if stderr.contains("is now empty") || stderr.contains("nothing to commit")
            || out.stdout.contains("is now empty") || out.stdout.contains("nothing to commit")
        {
            Err(AppError::empty_commit("revert 产生空提交，可跳过"))
        } else if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
            Err(AppError::conflict("revert 产生冲突"))
        } else {
            Err(AppError::git_error(format!("git revert 失败: {}", stderr.trim())))
        }
    }
}

async fn revert_abort(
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
    let git = state.git_executor.clone();
    if git.op_in_progress(&root).await.as_deref() != Some("revert") {
        ip_lock.release().await;
        return Err(AppError::bad_request("没有进行中的 revert"));
    }
    let result = git.revert_abort(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
    Ok(Json(serde_json::json!({ "aborted": true })))
}

async fn revert_continue(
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
    let git = state.git_executor.clone();
    if git.op_in_progress(&root).await.as_deref() != Some("revert") {
        ip_lock.release().await;
        return Err(AppError::bad_request("没有进行中的 revert"));
    }
    let out = git
        .run_utf8_with_stdin_editor(&root, &["revert", "--continue"], false)
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = out?;
    if out.success {
        // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
        // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
        drop(_write_guard);
        refresh_state_after_command(&state, &id, &root).await;
        Ok(Json(serde_json::json!({ "continued": true })))
    } else {
        let stderr = out.stderr;
        if stderr.contains("is now empty") || stderr.contains("nothing to commit")
            || out.stdout.contains("is now empty") || out.stdout.contains("nothing to commit")
        {
            Err(AppError::empty_commit("revert 继续后为空提交，可跳过"))
        } else if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
            Err(AppError::conflict("revert 继续后再次产生冲突"))
        } else {
            Err(AppError::git_error(format!("git revert --continue 失败: {}", stderr.trim())))
        }
    }
}

async fn revert_skip(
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
    let git = state.git_executor.clone();
    if git.op_in_progress(&root).await.as_deref() != Some("revert") {
        ip_lock.release().await;
        return Err(AppError::bad_request("没有进行中的 revert"));
    }
    let out = git.revert_skip(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = out?;
    if out.success {
        // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
        // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
        drop(_write_guard);
        refresh_state_after_command(&state, &id, &root).await;
        Ok(Json(serde_json::json!({ "skipped": true })))
    } else {
        Err(AppError::git_error(format!("git revert --skip 失败: {}", out.stderr.trim())))
    }
}

// ---- interactive rebase ----

async fn rebase_todo(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    // Read-only: host check only (no CSRF required for GET is acceptable per
    // existing GET handlers, but keep host check).
    check_host(&headers)?;
    let upstream = params.get("upstream").map(|s| s.as_str()).unwrap_or("HEAD");
    if upstream == "HEAD" {
        return Err(AppError::bad_request("upstream 不能为 HEAD 自身"));
    }
    let git = state.git_executor.clone();
    let entries = git.rebase_todo(&root, upstream).await?;
    Ok(Json(serde_json::json!({ "entries": entries, "upstream": upstream })))
}

async fn rebase_interactive(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RebaseReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();

    if req.upstream == "HEAD" {
        ip_lock.release().await;
        return Err(AppError::bad_request("upstream 不能为 HEAD 自身"));
    }
    if let Some(op) = git.op_in_progress(&root).await {
        ip_lock.release().await;
        return Err(AppError::merge_in_progress(format!("{op} 操作进行中，不能发起 rebase")));
    }
    // Validate entries against actual todo set.
    let todo = match git.rebase_todo(&root, &req.upstream).await {
        Ok(t) => t,
        Err(e) => {
            ip_lock.release().await;
            return Err(e);
        }
    };
    if let Err(e) = git.validate_rebase_entries(&req.entries, &todo) {
        ip_lock.release().await;
        return Err(e);
    }
    // Work dir for temp scripts: use the repo's git dir.
    let git_dir = git.git_dir(&root).await;
    let work_dir = git_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join(".git"));
    let out = git
        .rebase_interactive(&root, &req.upstream, &req.entries, &work_dir)
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = match out {
        Ok(o) => o,
        Err(e) => return Err(e),
    };
    if out.success {
        // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
        // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
        drop(_write_guard);
        refresh_state_after_command(&state, &id, &root).await;
        Ok(Json(serde_json::json!({ "rebased": true })))
    } else {
        let stderr = out.stderr;
        if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
            Err(AppError::conflict("rebase 产生冲突"))
        } else if stderr.contains("cannot 'squash'") || stderr.contains("without a previous commit") {
            Err(AppError::bad_request("squash/fixup 前驱必须是 pick/reword"))
        } else {
            Err(AppError::git_error(format!("git rebase -i 失败: {}", stderr.trim())))
        }
    }
}

// ---- worktree ----

async fn list_worktrees(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<crate::model::WorktreeEntry>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = state.git_executor.clone();
    Ok(Json(git.worktrees(&root).await?))
}

async fn create_worktree(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<WorktreeCreateReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();

    // Path validation: absolute, non-empty, not the repo root.
    let target = PathBuf::from(&req.path);
    if req.path.trim().is_empty() || !target.is_absolute() {
        ip_lock.release().await;
        return Err(AppError::invalid_path("worktree 路径必须为绝对路径"));
    }
    if crate::fsutil::canonicalize_quiet(&target) == crate::fsutil::canonicalize_quiet(&root) {
        ip_lock.release().await;
        return Err(AppError::invalid_path("worktree 路径不能等于仓库根目录"));
    }
    let reference = req.r#ref.as_deref().unwrap_or("HEAD");
    let new_branch = req.new_branch.unwrap_or(false);
    if new_branch {
        let bn = req.branch_name.as_deref().unwrap_or("");
        if bn.is_empty() {
            ip_lock.release().await;
            return Err(AppError::bad_request("new_branch 时 branch_name 必填"));
        }
        if bn.starts_with('-') {
            ip_lock.release().await;
            return Err(AppError::bad_request("分支名不能以 - 开头"));
        }
    }
    let result = git
        .worktree_add(&root, &target, reference, new_branch, req.branch_name.as_deref())
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = match result {
        Ok(o) => o,
        Err(e) => return Err(e),
    };
    if out.success {
        Ok(Json(serde_json::json!({ "created": true, "path": req.path })))
    } else {
        let stderr = out.stderr;
        if stderr.contains("already checked out") || stderr.contains("is already used by") {
            Err(AppError::branch_in_use("分支已在其他 worktree 检出"))
        } else {
            Err(AppError::git_error(format!("git worktree add 失败: {}", stderr.trim())))
        }
    }
}

async fn delete_worktree(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
    body: Option<Json<WorktreeDeleteReq>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let path_str = params.get("path").ok_or_else(|| AppError::bad_request("path 参数必填"))?;
    let target = PathBuf::from(path_str);
    // Never allow deleting the main worktree (path == repo root).
    if crate::fsutil::canonicalize_quiet(&target) == crate::fsutil::canonicalize_quiet(&root) {
        return Err(AppError::bad_request("不能删除主工作区"));
    }
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let force = body
        .as_ref()
        .and_then(|b| b.force)
        .or_else(|| params.get("force").map(|v| v == "true"))
        .unwrap_or(false);
    let result = git.worktree_remove(&root, &target, force).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = match result {
        Ok(o) => o,
        Err(e) => return Err(e),
    };
    if out.success {
        Ok(Json(serde_json::json!({ "removed": true })))
    } else {
        let stderr = out.stderr;
        if stderr.contains("modified or untracked files") || stderr.contains("contains modified") {
            Err(AppError::workspace_dirty("该 worktree 有未提交变更"))
        } else if stderr.contains("locked") {
            Err(AppError::worktree_locked("该 worktree 已锁定，请先解锁或强制删除"))
        } else if stderr.contains("Permission denied") || stderr.contains("unable to remove") {
            Err(AppError::conflict("删除失败，目录可能被其他程序占用"))
        } else {
            Err(AppError::git_error(format!("git worktree remove 失败: {}", stderr.trim())))
        }
    }
}

/// Validate a worktree path for lock/unlock: absolute and not the main worktree.
fn validate_worktree_path(root: &Path, path_str: &str) -> AppResult<PathBuf> {
    let target = PathBuf::from(path_str);
    if path_str.trim().is_empty() || !target.is_absolute() {
        return Err(AppError::invalid_path("worktree 路径必须为绝对路径"));
    }
    if crate::fsutil::canonicalize_quiet(&target) == crate::fsutil::canonicalize_quiet(root) {
        return Err(AppError::bad_request("不能对主工作区执行该操作"));
    }
    Ok(target)
}

async fn lock_worktree(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<WorktreePathReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let target = validate_worktree_path(&root, &req.path)?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let out = git.worktree_lock(&root, &target).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = out?;
    if out.success {
        Ok(Json(serde_json::json!({ "locked": true })))
    } else {
        Err(AppError::git_error(format!("git worktree lock 失败: {}", out.stderr.trim())))
    }
}

async fn unlock_worktree(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<WorktreePathReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let target = validate_worktree_path(&root, &req.path)?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let out = git.worktree_unlock(&root, &target).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = out?;
    if out.success {
        Ok(Json(serde_json::json!({ "unlocked": true })))
    } else {
        Err(AppError::git_error(format!("git worktree unlock 失败: {}", out.stderr.trim())))
    }
}

// ---- submodule ----

async fn list_submodules(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<crate::model::SubmoduleEntry>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = state.git_executor.clone();
    Ok(Json(git.submodules(&root).await?))
}

async fn update_submodules(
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
    let git = state.git_executor.clone();
    let out = git.submodule_update(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = out?;
    if out.success {
        Ok(Json(serde_json::json!({ "updated": true })))
    } else {
        Err(AppError::git_error(format!("git submodule update 失败: {}", out.stderr.trim())))
    }
}

async fn add_submodule(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<SubmoduleAddReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    // URL protocol whitelist (ext:: etc.) — allow relative URLs for submodules.
    if !is_allowed_clone_url(&req.url) && !req.url.starts_with("./") && !req.url.starts_with("../") {
        return Err(AppError::bad_request("子模块 URL 不被允许的协议"));
    }
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let out = git.submodule_add(&root, &req.url, &req.path).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = match out {
        Ok(o) => o,
        Err(e) => return Err(e),
    };
    if out.success {
        Ok(Json(serde_json::json!({ "added": true, "path": req.path })))
    } else {
        let stderr = out.stderr;
        if stderr.contains("already exists in the index") || stderr.contains("already exists") {
            Err(AppError::invalid_path("子模块路径已存在"))
        } else {
            Err(AppError::git_error(format!("git submodule add 失败: {}", stderr.trim())))
        }
    }
}

// ---- remote management ----

async fn add_remote(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RemoteAddReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    // Name validation: non-empty, no whitespace, no '/', no leading '-'.
    let name = req.name.trim();
    if name.is_empty()
        || name.chars().any(|c| c.is_whitespace())
        || name.contains('/')
        || name.starts_with('-')
    {
        return Err(AppError::bad_request("远程名不合法（非空、无空格、不含 /、不以 - 开头）"));
    }
    if !is_allowed_clone_url(&req.url) {
        return Err(AppError::bad_request("远程 URL 不被允许的协议"));
    }
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let out = git.remote_add(&root, name, &req.url).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = match out {
        Ok(o) => o,
        Err(e) => return Err(e),
    };
    if out.success {
        Ok(Json(serde_json::json!({ "added": true, "name": name })))
    } else {
        let stderr = out.stderr;
        if stderr.contains("already exists") {
            Err(AppError::remote_exists(format!("远程 {name} 已存在")))
        } else {
            Err(AppError::git_error(format!("git remote add 失败: {}", stderr.trim())))
        }
    }
}

async fn patch_remote(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((id, name)): AxumPath<(String, String)>,
    Json(req): Json<RemotePatchReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    if req.new_name.is_none() && req.url.is_none() {
        return Err(AppError::bad_request("new_name 与 url 至少提供一个"));
    }
    if let Some(new_name) = &req.new_name {
        let nn = new_name.trim();
        if nn.is_empty()
            || nn.chars().any(|c| c.is_whitespace())
            || nn.contains('/')
            || nn.starts_with('-')
        {
            return Err(AppError::bad_request("新远程名不合法"));
        }
    }
    if let Some(url) = &req.url {
        if !is_allowed_clone_url(url) {
            return Err(AppError::bad_request("远程 URL 不被允许的协议"));
        }
    }
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    // Apply set-url first (on the OLD name), then rename (minimizes the
    // intermediate "new name + old url" window).
    if let Some(url) = &req.url {
        let out = git.remote_set_url(&root, &name, url).await?;
        if !out.success {
            ip_lock.release().await;
            return Err(AppError::git_error(format!("git remote set-url 失败: {}", out.stderr.trim())));
        }
    }
    if let Some(new_name) = &req.new_name {
        let out = git.remote_rename(&root, &name, new_name).await?;
        if !out.success {
            ip_lock.release().await;
            let stderr = out.stderr;
            return Err(if stderr.contains("already exists") {
                AppError::remote_exists(format!("远程 {new_name} 已存在"))
            } else if stderr.contains("does not exist") {
                AppError::not_found(format!("远程 {name} 不存在"))
            } else {
                AppError::git_error(format!("git remote rename 失败: {}", stderr.trim()))
            });
        }
    }
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    Ok(Json(serde_json::json!({ "patched": true })))
}

async fn delete_remote(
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
    let git = state.git_executor.clone();
    let out = git.remote_remove(&root, &name).await;
    let _ = git.cleanup_branch_remote_refs(&root, &name).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = match out {
        Ok(o) => o,
        Err(e) => return Err(e),
    };
    if out.success {
        Ok(Json(serde_json::json!({ "removed": true, "name": name })))
    } else {
        let stderr = out.stderr;
        if stderr.contains("does not exist") {
            Err(AppError::not_found(format!("远程 {name} 不存在")))
        } else {
            Err(AppError::git_error(format!("git remote remove 失败: {}", stderr.trim())))
        }
    }
}

async fn delete_remote_tag(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((id, name)): AxumPath<(String, String)>,
    Json(req): Json<RemoteTagDeleteReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let remote = req.remote.as_deref().unwrap_or("origin");
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let out = git.delete_remote_tag(&root, remote, &name).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = match out {
        Ok(o) => o,
        Err(e) => return Err(e),
    };
    if out.success {
        Ok(Json(serde_json::json!({ "deleted": true, "tag": name })))
    } else {
        let stderr = out.stderr;
        if stderr.contains("remote ref does not exist") || stderr.contains("does not appear") {
            Err(AppError::not_found(format!("远程 tag {name} 不存在")))
        } else {
            Err(AppError::git_error(format!("git push 删除远程 tag 失败: {}", stderr.trim())))
        }
    }
}

// ---- gitignore ----

async fn get_gitignore(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let target = params.get("target").map(|s| s.as_str()).unwrap_or("");
    let path = if target == "info-exclude" {
        root.join(".git").join("info").join("exclude")
    } else if target.is_empty() {
        root.join(".gitignore")
    } else {
        return Err(AppError::bad_request("target 仅允许 info-exclude"));
    };
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    Ok(Json(serde_json::json!({ "content": content, "target": if target.is_empty() { "gitignore" } else { target } })))
}

async fn put_gitignore(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
    Json(req): Json<GitignoreWriteReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let target = params.get("target").map(|s| s.as_str()).unwrap_or("");
    let path = if target == "info-exclude" {
        root.join(".git").join("info").join("exclude")
    } else if target.is_empty() {
        root.join(".gitignore")
    } else {
        return Err(AppError::bad_request("target 仅允许 info-exclude"));
    };
    // Atomic write: temp file + rename.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &req.content)
        .map_err(|e| AppError::internal(format!("写入失败: {e}")))?;
    std::fs::rename(&tmp, &path).map_err(|e| AppError::internal(format!("替换失败: {e}")))?;
    locks::mark_dirty(&state.locks, &id).await;
    Ok(Json(serde_json::json!({ "written": true })))
}

async fn add_gitignore(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<GitignoreAddReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    // Reject rules containing newlines.
    for rule in &req.rules {
        if rule.contains('\n') || rule.contains('\r') {
            return Err(AppError::bad_request("规则不能包含换行"));
        }
    }
    let path = root.join(".gitignore");
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    // Detect existing line ending style.
    let eol = if existing.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') && !existing.ends_with('\r') {
        out.push_str(&existing);
        out.push_str(eol);
    } else {
        out.push_str(&existing);
    }
    for rule in &req.rules {
        out.push_str(rule.trim_end());
        out.push_str(eol);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &out).map_err(|e| AppError::internal(format!("写入失败: {e}")))?;
    std::fs::rename(&tmp, &path).map_err(|e| AppError::internal(format!("替换失败: {e}")))?;
    locks::mark_dirty(&state.locks, &id).await;
    Ok(Json(serde_json::json!({ "added": true, "rules": req.rules.len() })))
}

// ---- commit search ----

async fn search_commits(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<crate::model::SearchResponse>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let q = params.get("q").cloned().unwrap_or_default();
    if q.is_empty() {
        return Err(AppError::bad_request("q 参数必填"));
    }
    if q.chars().count() > 256 || q.chars().any(|c| c.is_control()) {
        return Err(AppError::bad_request("关键词过长或含控制字符"));
    }
    let search_type = params.get("type").cloned().unwrap_or_else(|| "message".to_string());
    let page: u32 = params.get("page").and_then(|v| v.parse().ok()).unwrap_or(1);
    let per_page: u32 = params
        .get("per_page")
        .and_then(|v| v.parse().ok())
        .unwrap_or(50)
        .max(1);
    let git = state.git_executor.clone();
    Ok(Json(git.search(&root, &q, &search_type, page, per_page).await?))
}

// ---- 文件索引 / 搜索 / 设置（3.2.3）----

/// GET /indexing/progress?project_id=<id> —— 获取索引进度。
async fn indexing_progress(
    State(state): State<Arc<AppState>>,
    axum::extract::Query(params): axum::extract::Query<HashMap<String, String>>,
) -> Result<Json<crate::indexing::IndexingProgress>, AppError> {
    let project_id = params
        .get("project_id")
        .ok_or_else(|| AppError::bad_request("缺少 project_id 参数"))?;
    let projects = state.read_projects().await;
    let project = projects
        .iter()
        .find(|p| p.id == *project_id)
        .ok_or_else(|| AppError::not_found("项目不存在"))?;
    let root = PathBuf::from(&project.path);
    let pk = crate::config::project_key(&root);
    Ok(Json(state.indexing_service.get_progress(&pk)))
}

/// GET /search/filename?project_id=<id>&q=<query> —— 文件名搜索（基于 VFS 遍历，不依赖索引）。
async fn search_filename(
    State(state): State<Arc<AppState>>,
    axum::extract::Query(params): axum::extract::Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let project_id = params
        .get("project_id")
        .ok_or_else(|| AppError::bad_request("缺少 project_id 参数"))?;
    let q = params
        .get("q")
        .ok_or_else(|| AppError::bad_request("缺少 q 参数"))?;
    if q.is_empty() {
        return Ok(Json(serde_json::json!({ "results": [] })));
    }
    // P1-R3-4 修复：查询长度限制（对齐 search_commits 的 256 限制，防超长 query DoS）
    // P3-R4 修复：补 control 字符检查（与 search_commits 完全对齐）
    if q.chars().count() > 256 || q.chars().any(|c| c.is_control()) {
        return Err(AppError::bad_request("查询关键词过长或含控制字符"));
    }
    let projects = state.read_projects().await;
    let project = projects
        .iter()
        .find(|p| p.id == *project_id)
        .ok_or_else(|| AppError::not_found("项目不存在"))?;
    let root = PathBuf::from(&project.path);
    // 遍历 VFS 文件树（深度 5），模糊匹配文件名
    let tree = crate::vfs::collect_tree(&state.vfs, &root, 5)?;
    let q_lower = q.to_lowercase();
    let results: Vec<serde_json::Value> = tree
        .iter()
        .filter(|n| {
            // P2 修复：排除 .git/node_modules 等目录下的文件
            !n.is_dir
                && n.name.to_lowercase().contains(&q_lower)
                && !crate::config::is_excluded_dir(&n.path)
        })
        .map(|n| {
            serde_json::json!({
                "path": n.path,
                "name": n.name,
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "results": results })))
}

/// GET /search/content?project_id=<id>&q=<query> —— 全文搜索。
/// 索引启用时基于 trigram 索引快速定位；索引禁用时遍历 VFS 文件树逐文件搜索。
async fn search_content(
    State(state): State<Arc<AppState>>,
    axum::extract::Query(params): axum::extract::Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let project_id = params
        .get("project_id")
        .ok_or_else(|| AppError::bad_request("缺少 project_id 参数"))?;
    let q = params
        .get("q")
        .ok_or_else(|| AppError::bad_request("缺少 q 参数"))?;
    if q.is_empty() {
        return Ok(Json(serde_json::json!({ "results": [] })));
    }
    // P1-R3-4 修复：查询长度限制（对齐 search_commits 的 256 限制，防超长 query DoS）
    // P3-R4 修复：补 control 字符检查（与 search_commits 完全对齐）
    if q.chars().count() > 256 || q.chars().any(|c| c.is_control()) {
        return Err(AppError::bad_request("查询关键词过长或含控制字符"));
    }
    let projects = state.read_projects().await;
    let project = projects
        .iter()
        .find(|p| p.id == *project_id)
        .ok_or_else(|| AppError::not_found("项目不存在"))?;
    let root = PathBuf::from(&project.path);
    let pk = crate::config::project_key(&root);

    if state.indexing_service.is_enabled() {
        // 索引启用——基于 trigram 索引搜索
        // P0 修复：search_content 改为 async，异步读取文件内容
        let results = state.indexing_service.search_content(&pk, &root, q).await;
        let json_results: Vec<serde_json::Value> = results
            .iter()
            .map(|r| {
                serde_json::json!({
                    "path": r.path,
                    "line": r.line,
                    "snippet": r.snippet,
                })
            })
            .collect();
        Ok(Json(serde_json::json!({ "results": json_results, "mode": "indexed" })))
    } else {
        // 索引禁用——遍历 VFS 文件树逐文件搜索
        let tree = crate::vfs::collect_tree(&state.vfs, &root, 5)?;
        let mut results: Vec<serde_json::Value> = Vec::new();
        for node in tree.iter().filter(|n| !n.is_dir) {
            // 排除目录
            if crate::config::is_excluded_dir(&node.path) {
                continue;
            }
            let abs = root.join(&node.path);
            // 大文件跳过——P0 修复：改用 tokio::fs::metadata 异步
            let skip = match tokio::fs::metadata(&abs).await {
                Ok(meta) => meta.len() > 1024 * 1024,
                Err(_) => true,
            };
            if skip {
                tokio::task::yield_now().await;
                continue;
            }
            // P0 修复：异步读取文件内容（原 std::fs::read_to_string 同步阻塞 reactor）
            if let Ok(content) = tokio::fs::read_to_string(&abs).await {
                for (line_num, line) in content.lines().enumerate() {
                    if line.contains(q.as_str()) {
                        let snippet = if line.len() > 200 {
                            let cut = line
                                .char_indices()
                                .take(200)
                                .last()
                                .map(|(i, c)| i + c.len_utf8())
                                .unwrap_or(200);
                            format!("{}...", &line[..cut])
                        } else {
                            line.to_string()
                        };
                        results.push(serde_json::json!({
                            "path": node.path,
                            "line": line_num + 1,
                            "snippet": snippet,
                        }));
                    }
                }
            }
            // 每文件 yield 确保不饿死 reactor
            tokio::task::yield_now().await;
        }
        Ok(Json(serde_json::json!({ "results": results, "mode": "traversal" })))
    }
}

/// GET /settings —— 获取运行时设置（仅 indexing）。
async fn get_settings(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::config::Settings>, AppError> {
    Ok(Json(crate::config::Settings {
        indexing: state.indexing_service.is_enabled(),
    }))
}

/// PUT /settings —— 更新运行时设置（仅 indexing）。
async fn update_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<crate::config::Settings>,
) -> Result<Json<crate::config::Settings>, AppError> {
    // P1 修复：写端点须 CSRF + Host 校验（原仅 check_host，缺 CSRF）
    check_csrf_and_host(&state, &headers)?;
    // P2 修复：区分"从 false 切换到 true"与"重复 true"——避免重复全量重建
    let was_enabled = state.indexing_service.is_enabled();
    // 更新内存中的索引启用状态（P2-R3 修复：删除 indexing_enabled 死字段，统一用 indexing_service）
    state.indexing_service.set_enabled(req.indexing);
    // P1 修复：indexing=false→true 切换后，已打开项目需重新扫描
    // P2 修复：仅当实际从 false→true 切换时才触发重扫（重复 true 不重扫）
    if req.indexing && !was_enabled {
        let projects = state.read_projects().await;
        for p in &projects {
            let root = PathBuf::from(&p.path);
            let pk = crate::config::project_key(&root);
            state.indexing_service.start_scan(&root, &pk);
        }
    }
    // 持久化到 config.toml（读取现有配置 + 更新 indexing + 保存）。
    // R3-P1 修复（同类遗漏）：与 update_general_settings 一致——
    // 1) 用 load_for_update() 不应用 HEIMDALL_PORT env 覆盖，避免 env 值泄漏写入 config.toml
    // 2) 全程持 config_rw_lock 串行化 read-modify-write，避免与 update_general_settings 并发丢更新
    let _rw_guard = crate::config::config_rw_lock().lock().await;
    let (mut config, _) = crate::config::AppConfig::load_for_update();
    config.indexing = req.indexing;
    // R4 audit-sweep 修复（同类遗漏）：与 update_general_settings 一致——
    // save_atomic 失败必须 map_err 返回 500，禁止 if let Err 静默吞（原返回 200 让客户端误以为成功）
    config.save_atomic().await.map_err(|e| {
        eprintln!("Heimdall: 持久化设置失败: {e}");
        AppError::internal(format!("保存配置失败: {e}"))
    })?;
    Ok(Json(req))
}

// ============================================================================
// 3.3.1 git-repo-model：/api/repositories/* 只读路由 handler
//
// 路由前缀 /api/repositories 与既有 /repos/:id/* 区分（D2 兼容策略）：
// - 既有 /repos/:id/* 用 project_id（SHA-256(project_path)）作为 :id
// - 新增 /api/repositories/* 用 repo_id（SHA-256(repo_root_path)）作为 :repo_id
// - 两者命名空间独立，路由前缀足够区分，不冲突
// ============================================================================

/// `GET /api/repositories?project_id=<id>` —— 列出项目下所有 GitRepository
/// （spec A1：打开 Git 仓库 → GitRepositoryManager 注册一个 GitRepository 实体）
async fn list_repositories(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    check_host(&headers)?;
    let project_id = params
        .get("project_id")
        .ok_or_else(|| AppError::bad_request("缺少 project_id 参数"))?;
    // F-8 修复：spec A5.2 要求「项目未打开时返回 404」。
    // 用 GitRepositoryManager.is_project_registered 判断项目是否已注册（open_project 时注册，
    // close_project 时注销）。未注册 → 404；已注册但无 Git 仓库 → 200+[]。
    if !state.git_repo_manager.is_project_registered(project_id) {
        return Err(AppError::not_found("项目未打开或已关闭"));
    }
    let repos = state.git_repo_manager.list_repos(project_id);
    // 序列化每个 GitRepository（持有 tokio 锁）
    let mut arr: Vec<serde_json::Value> = Vec::with_capacity(repos.len());
    for r in &repos {
        let g = r.lock().await;
        arr.push(serde_json::to_value(&*g).unwrap_or(serde_json::Value::Null));
    }
    Ok(Json(serde_json::Value::Array(arr)))
}

/// `GET /api/repositories/:repo_id` —— 获取单个 GitRepository 详情
/// （spec A1.1：序列化字段 id/root/gitdir/kind/state/current_branch/...）
async fn get_repository(
    State(state): State<Arc<AppState>>,
    AxumPath(repo_id): AxumPath<String>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    check_host(&headers)?;
    // 在所有 project 中查找该 repo_id
    let projects = state.read_projects().await;
    for project in &projects {
        let repo = state.git_repo_manager.get_repo(&project.id, &repo_id);
        if let Some(r) = repo {
            let g = r.lock().await;
            return Ok(Json(serde_json::to_value(&*g).unwrap_or(serde_json::Value::Null)));
        }
    }
    Err(AppError::not_found("GitRepository 不存在"))
}

/// `GET /api/repositories/:repo_id/state` —— 获取仓库状态
/// （spec A3：状态机检测 MERGING/REBASING/REVERTING/CHERRY_PICKING/BISECTING/NORMAL）
async fn get_repository_state(
    State(state): State<Arc<AppState>>,
    AxumPath(repo_id): AxumPath<String>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    check_host(&headers)?;
    let projects = state.read_projects().await;
    for project in &projects {
        let repo = state.git_repo_manager.get_repo(&project.id, &repo_id);
        if let Some(r) = repo {
            let g = r.lock().await;
            return Ok(Json(serde_json::json!({
                "state": g.state.as_str(),
            })));
        }
    }
    Err(AppError::not_found("GitRepository 不存在"))
}

/// `GET /api/repositories/:repo_id/remotes` —— 获取远程配置列表
/// （spec A6：GitRemote{name, fetch_url, push_url}，URL 已脱敏 D10）
async fn get_repository_remotes(
    State(state): State<Arc<AppState>>,
    AxumPath(repo_id): AxumPath<String>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    check_host(&headers)?;
    let projects = state.read_projects().await;
    for project in &projects {
        let repo = state.git_repo_manager.get_repo(&project.id, &repo_id);
        if let Some(r) = repo {
            let g = r.lock().await;
            return Ok(Json(serde_json::to_value(&g.remotes).unwrap_or(
                serde_json::Value::Array(vec![]),
            )));
        }
    }
    Err(AppError::not_found("GitRepository 不存在"))
}

/// `GET /api/repositories/:repo_id/branches` —— 获取分支列表
async fn get_repository_branches(
    State(state): State<Arc<AppState>>,
    AxumPath(repo_id): AxumPath<String>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    check_host(&headers)?;
    let projects = state.read_projects().await;
    for project in &projects {
        let repo = state.git_repo_manager.get_repo(&project.id, &repo_id);
        if let Some(r) = repo {
            let g = r.lock().await;
            return Ok(Json(serde_json::to_value(&g.branches).unwrap_or(
                serde_json::Value::Array(vec![]),
            )));
        }
    }
    Err(AppError::not_found("GitRepository 不存在"))
}

/// `GET /api/repositories/:repo_id/worktrees` —— 获取 worktree 列表
/// （spec A7：仅识别，不实现 add/remove）
async fn get_repository_worktrees(
    State(state): State<Arc<AppState>>,
    AxumPath(repo_id): AxumPath<String>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    check_host(&headers)?;
    let projects = state.read_projects().await;
    for project in &projects {
        let repo = state.git_repo_manager.get_repo(&project.id, &repo_id);
        if let Some(r) = repo {
            let g = r.lock().await;
            return Ok(Json(serde_json::to_value(&g.worktrees).unwrap_or(
                serde_json::Value::Array(vec![]),
            )));
        }
    }
    Err(AppError::not_found("GitRepository 不存在"))
}

/// 在 open_project 时注册 GitRepository 到 GitRepositoryManager（3.3.1 git-repo-model 接线）。
///
/// 调用 `git_discovery::discover(content_roots)` 识别 Git 仓库，
/// 然后 `GitRepositoryManager::register_project(project_id, discovered)` 注册。
/// 项目关闭时调用 `unregister_project`（已在 close_project 中调用）。
///
/// # P0-4 修复：spawn_blocking 包裹 discover
///
/// `git_discovery::discover` 内部用同步 `std::fs` I/O（`is_dir`/`is_file`/`read_to_string`），
/// 在 `current_thread` tokio 下无 await 点会冻结整个 reactor（阻塞所有其他任务）。
/// 用 `tokio::task::spawn_blocking` 将同步 I/O 移到独立阻塞线程池执行。
///
/// # P0-1 修复（D7 + A4.4）：启动 VFS GitDir watcher + 注册 sink
///
/// 启动 VFS GitDir watcher 监听 `.git/` 元数据变化，触发 `on_git_change` 调用
/// `refresh_state`（D8：失败不重试 + 保留旧 state）。best-effort：失败降级到仅关键命令后
/// 主动刷新（A4.4 容错降级）。
async fn register_project_git_repos(
    state: &AppState,
    project_id: &str,
    project_root: &Path,
) {
    // 用项目根作为内容根扫描 Git 仓库（单内容根，多内容根场景留给后续扩展）
    let content_roots = vec![project_root.to_path_buf()];
    // P0-4: 用 spawn_blocking 包裹同步 discover（含 std::fs I/O），避免冻结 current_thread reactor
    // R2 N-6: 区分 JoinError（panic）与正常空结果，避免静默吞没 panic
    //   原实现 `.unwrap_or_default()` 在 JoinError（panic）时静默返回空 Vec，无日志，
    //   导致 discover 失败时项目不注册 GitRepository 但调用方无感知。
    //   改用 match 显式区分：JoinError 时 eprintln 记录并 return；正常空 Vec 也 return。
    let discovered = match tokio::task::spawn_blocking(move || git_discovery::discover(&content_roots))
        .await
    {
        Ok(d) => d,
        Err(e) => {
            eprintln!(
                "warning: register_project_git_repos discover spawn_blocking 失败(项目 {}): {:?}(不注册 GitRepository)",
                project_id, e
            );
            return;
        }
    };
    if discovered.is_empty() {
        return;
    }
    let repo_ids = state.git_repo_manager.register_project(project_id, discovered);
    // 对每个 GitRepository 调用 refresh_state 填充 state/current_branch/remotes/worktrees
    for repo_id in &repo_ids {
        if let Some(repo) = state.git_repo_manager.get_repo(project_id, repo_id) {
            // GitExecutor 实现 GitCommandRunner trait（git_repo_adapter.rs）
            crate::git_repo_adapter::refresh_repo_state(&repo, state.git_executor.as_ref()).await;
        }
    }

    // P0-1 修复（D7 + A4.4）：注册 GitDir sink 监听 .git/ 元数据变化
    //
    // 设计要点：**不启动独立 watcher**。open_project 已通过 `start_watcher`
    // （WatcherKind::Indexing）启动 PollWatcher 递归监听整个项目根（含 `.git/`）；
    // GitDir 只注册 sink，在事件分发时按 WatcherKind 区分过滤（P0-8）——
    // GitDir sink 不过滤 `.git/` 事件，Indexing sink 按 is_excluded_dir 过滤。
    //
    // 为何不启动第二个 watcher：同一项目根起两个 PollWatcher 会让 Windows 文件句柄
    // 翻倍，close_project 时句柄释放变慢（vfs-test V4「关闭后可删除项目根」失败）。
    // 复用单 watcher + 多 sink 是 D7 的原设计意图（"事件 sink 链中根据 path 是否以
    // .git/ 开头分发"）。
    if !state.vfs.has_watcher(project_root, crate::vfs::WatcherKind::Indexing) {
        // 没有 Indexing watcher（如 indexing 被禁用或 open_project 的 watcher 启动失败）
        // → 降级：仅依赖关键命令后主动刷新 + 60s 定期刷新（A4.4）
        eprintln!(
            "warning: 项目 {} 无 VFS watcher，GitDir 事件监听降级到关键命令后刷新 + 定期刷新(A4.4)",
            project_id
        );
    } else {
        // 注册 on_git_change sink——VFS watcher 检测到 .git/ 变化时触发 refresh_state
        let manager = state.git_repo_manager.clone();
        let executor = state.git_executor.clone();
        let pid = project_id.to_string();
        // R2 修复（D-2 串扰）：用 project_key 作为 sink 分区键，事件分发时只投递本项目的 sink
        let pk = crate::config::project_key(project_root);
        // VFS sink 传入的是相对 project_root 的路径；on_git_change → find_repo_for_path
        // 需要绝对路径（canonicalize + starts_with 比较）。在此闭包中捕获 project_root
        // 拼成绝对路径，否则 .git/ 事件永远匹配不到 repo（A4 即时路径失效）。
        let project_root_owned = project_root.to_path_buf();
        // D-R3-6：只 clone inflight 集合句柄（不捕获 AppState 本身，避免
        // AppState → VFS → sink → AppState 的 Arc 循环引用使 shutdown 信号不可达）
        let inflight = state.git_refresh_inflight.clone();
        let sink: crate::vfs::FileChangeSink = Arc::new(move |_pk: &str, path: &Path, kind: crate::vfs::VfsEventKind| {
            let manager = manager.clone();
            let executor = executor.clone();
            let pid = pid.clone();
            let inflight = inflight.clone();
            // 相对路径 → 绝对路径（VFS 传递的是相对 project_root 的 rel）
            let path = if path.is_absolute() {
                path.to_path_buf()
            } else {
                project_root_owned.join(path)
            };
            // VfsEventKind → notify::event::EventKind 转换
            let notify_kind = match kind {
                crate::vfs::VfsEventKind::Create => {
                    notify::event::EventKind::Create(notify::event::CreateKind::Any)
                }
                crate::vfs::VfsEventKind::Modify => {
                    notify::event::EventKind::Modify(notify::event::ModifyKind::Any)
                }
                crate::vfs::VfsEventKind::Remove => {
                    notify::event::EventKind::Remove(notify::event::RemoveKind::Any)
                }
                crate::vfs::VfsEventKind::Rename => {
                    notify::event::EventKind::Modify(notify::event::ModifyKind::Name(notify::event::RenameMode::Any))
                }
            };
            // D-R3-6 修复（R3 P3）：同一项目同时只允许一个 sink 刷新任务在跑。
            // 一次 `git commit` 会产生数十个 `.git/` 路径事件，若每个事件都 spawn 任务，
            // 任务队列会无界堆积（每个任务内 6 个 git 子进程 + 持 repo tokio Mutex）。
            // 这里在 spawn 前同步抢占名额（提交合并），已在跑时直接跳过本次事件。
            // 名额由 GitRefreshGuard 在任务结束时 Drop 释放（panic/abort 也能释放）。
            let Some(refresh_guard) = crate::state::GitRefreshGuard::try_acquire(&inflight, &pid) else {
                return;
            };
            // spawn tokio task 调用 async on_git_change（避免阻塞 VFS debounce 主循环）
            tokio::spawn(async move {
                // guard 随任务存活，任务结束时释放名额
                let guard = refresh_guard;
                manager
                    .on_git_change(&pid, &path, notify_kind, executor.as_ref())
                    .await;
                // D-R3-6：合并窗口内到达的事件只登记了 pending（未 spawn），
                // 这里补跑整项目刷新，确保最后一个事件之后的状态不滞后。
                // 上限 2 轮：避免持续涌入的 .git/ 事件让本任务长期占用名额
                //（剩余事件由下一次事件或 60s 定期刷新兜底，D8）。
                for _ in 0..2 {
                    if !guard.take_pending() {
                        break;
                    }
                    manager.refresh_project(&pid, executor.as_ref()).await;
                }
            });
        });
        if let Err(e) = state.vfs.register_sink(Some(&pk), crate::vfs::WatcherKind::GitDir, sink) {
            eprintln!(
                "warning: VFS GitDir sink 注册失败(项目 {}): {:?}",
                project_id, e
            );
        }
    }
}

/// 在 close_project 时注销 GitRepository（3.3.1 git-repo-model 接线）。
fn unregister_project_git_repos(state: &AppState, project_id: &str) {
    state.git_repo_manager.unregister_project(project_id);
}

/// 关键命令后主动刷新 GitRepository 状态（P0-1 修复：D3 双保险策略）。
///
/// # 职责
///
/// 关键命令（pull/fetch/push/merge/rebase/cherry-pick/revert/checkout/stage/unstage/commit/reset 等）
/// 成功后调用，主动刷新 GitRepository 状态。作为 VFS notify 事件丢失的兜底（D3 双保险）。
///
/// # best-effort
///
/// - `find_repo_for_path` 返回 None 时不报错（项目可能未注册 GitRepository）
/// - `refresh_state` 失败时记录 warning 不阻塞响应（D8：保留旧 state）
///
/// # 调用方
///
/// 21 个关键命令 handler 成功路径末尾调用，**仅在成功路径追加**（失败路径不追加避免无意义刷新）。
async fn refresh_state_after_command(state: &AppState, project_id: &str, repo_root: &Path) {
    if let Some(repo) = state
        .git_repo_manager
        .find_repo_for_path(project_id, repo_root)
    {
        crate::git_repo_adapter::refresh_repo_state(&repo, state.git_executor.as_ref()).await;
    }
}
