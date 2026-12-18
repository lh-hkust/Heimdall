use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::check_host;
use crate::credential::{CredentialStore, CREDENTIAL_SERVICE};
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
        // 3.2.4 配置中心化：注销清理全局配置子目录
        .route("/projects/:id/config", delete(delete_project_config))
        .route("/projects/:id/update", post(update_project))
        // 项目树右键菜单的文件操作（create/delete/rename）
        .route("/projects/:id/file", post(create_file).delete(delete_file))
        .route("/projects/:id/file/rename", post(rename_file))
        .route("/projects/:id/tree", get(get_project_tree))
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
        // R5 U3：每文件 +/- 统计
        .route("/repos/:id/diff/stat", get(diff_stat))
        .route("/repos/:id/diff/chain", post(diff_chain))
        .route("/repos/:id/diff/commit/:sha", get(diff_commit))
        .route("/repos/:id/diff/cache-stats", get(diff_cache_stats))
        .route("/repos/:id/diff/texts", post(diff_texts))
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
        // 3.4.12/3.4.13：签名配置 / Push 预检 / 认证凭证
        .route("/repos/:id/signing-config", get(get_signing_config))
        .route("/repos/:id/push/preview", get(push_preview))
        .route(
            "/repos/:id/auth/http-credential",
            post(store_http_credential),
        )
        .route("/repos/:id/auth/ssh-passphrase", post(store_ssh_passphrase))
        // Conflict endpoints use ?path= query params (Axum 0.7 `:path` only
        // matches a single segment, so subdirectory conflict files like
        // `src/foo.txt` would 404 on a path-param route).
        .route("/repos/:id/conflict", get(get_conflict))
        .route("/repos/:id/conflict/resolve", post(resolve_conflict))
        .route("/repos/:id/rebase/abort", post(rebase_abort))
        .route("/repos/:id/rebase/continue", post(rebase_continue))
        .route("/repos/:id/branches/delete", post(delete_branch))
        .route("/repos/:id/branches/rename", post(rename_branch))
        .route("/repos/:id/merge/continue", post(merge_continue_handler))
        .route("/repos/:id/rebase/skip", post(rebase_skip_handler))
        .route("/repos/:id/stash/clear", post(clear_stash))
        .route("/repos/:id/file/history", get(file_history))
        .route(
            "/repos/:id/gitignore/check",
            get(check_gitignore).post(check_gitignore_batch),
        )
        .route("/repos/:id/rebase/todo", get(rebase_todo))
        .route("/repos/:id/rebase", post(rebase_interactive))
        // 3.4.14/3.4.15：内存内 rebase 预览 / 三栏冲突保存与校验 / Skip 预览
        .route("/repos/:id/rebase/preview", post(rebase_preview))
        // 3.4.17：Revision 四态内容 + 子模块 Diff
        .route("/repos/:id/revision-content", get(revision_content))
        .route("/repos/:id/submodule-diff", get(submodule_diff))
        .route("/repos/:id/conflict/content", put(write_conflict_content))
        .route("/repos/:id/conflict/validate", post(validate_conflict))
        .route(
            "/repos/:id/operation/skip-preview",
            get(operation_skip_preview),
        )
        .route("/repos/:id/cherry-pick", post(cherry_pick))
        .route("/repos/:id/cherry-pick/abort", post(cherry_pick_abort))
        .route(
            "/repos/:id/cherry-pick/continue",
            post(cherry_pick_continue),
        )
        .route("/repos/:id/cherry-pick/skip", post(cherry_pick_skip))
        .route("/repos/:id/revert", post(revert))
        .route("/repos/:id/revert/abort", post(revert_abort))
        .route("/repos/:id/revert/continue", post(revert_continue))
        .route("/repos/:id/revert/skip", post(revert_skip))
        .route(
            "/repos/:id/worktrees",
            get(list_worktrees)
                .post(create_worktree)
                .delete(delete_worktree),
        )
        .route("/repos/:id/worktrees/lock", post(lock_worktree))
        .route("/repos/:id/worktrees/unlock", post(unlock_worktree))
        .route(
            "/repos/:id/submodules",
            get(list_submodules).post(add_submodule),
        )
        .route("/repos/:id/submodules/update", post(update_submodules))
        .route("/repos/:id/remotes", post(add_remote))
        .route(
            "/repos/:id/remotes/:name",
            delete(delete_remote).patch(patch_remote),
        )
        .route(
            "/repos/:id/tags/:name/delete-remote",
            post(delete_remote_tag),
        )
        .route(
            "/repos/:id/gitignore",
            get(get_gitignore).put(put_gitignore),
        )
        .route("/repos/:id/gitignore/add", post(add_gitignore))
        // 3.4.19：Store Dir ignore + 全局 ignore（core.excludesFile）
        .route(
            "/repos/:id/gitignore/store-dir",
            post(set_store_dir_gitignore),
        )
        .route(
            "/repos/:id/gitignore/global",
            get(get_global_gitignore).put(put_global_gitignore),
        )
        .route(
            "/gitignore/global",
            get(get_global_gitignore_standalone).put(put_global_gitignore_standalone),
        )
        .route("/repos/:id/search", get(search_commits))
        // 3.3.2 git-change-track：Editor Gutter 行级状态跟踪
        .route("/repos/:id/line-status", get(get_line_status))
        .route("/repos/clone", post(clone_repo))
        .route("/git/init", post(init_standalone))
        .route("/git/credentials", get(credentials))
        // T0: 3.1.5 凭证存储——凭证管理 CRUD
        .route("/git/credentials/stored", get(list_stored_credentials))
        .route("/git/credentials/store", post(store_credential))
        .route(
            "/git/credentials/stored/:account",
            get(get_credential).delete(delete_credential),
        )
        .route("/system", get(system_info))
        .route("/system/shutdown", post(system_shutdown))
        .route(
            "/ui/window-bounds",
            get(get_window_bounds).put(save_window_bounds),
        )
        // 审计 R6：VFS 变更事件出口（SSE）+ 轮询降级序号端点
        .route("/events", get(events_sse))
        .route("/events/seq", get(events_seq))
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
        // 通用设置（3.3.4-a P0-3）—— vcslog_show_in_editor + indexing（保留 /settings 兼容）
        .route(
            "/settings/general",
            get(get_general_settings).put(update_general_settings),
        )
        // 3.3.1 git-repo-model：新增 /repositories/* 只读路由（main.rs 已 nest 在 /api 下，
        // 实际对外路径为 /api/repositories/*；保持既有 /repos/:id/* 兼容）
        .route("/repositories", get(list_repositories))
        .route("/repositories/:repo_id", get(get_repository))
        .route("/repositories/:repo_id/state", get(get_repository_state))
        .route(
            "/repositories/:repo_id/remotes",
            get(get_repository_remotes),
        )
        .route(
            "/repositories/:repo_id/branches",
            get(get_repository_branches),
        )
        .route(
            "/repositories/:repo_id/worktrees",
            get(get_repository_worktrees),
        )
        // 3.4.1 + 3.4.2 git4idea-cmd-framework：新增 /repositories/:repo_id/log + /head 路由
        // 基于 GitRepository.current_head / current_branch，既有 /repos/:id/log + /head 保留兼容
        .route("/repositories/:repo_id/log", get(repository_log))
        .route("/repositories/:repo_id/head", get(repository_head))
        // VcsLog 框架（3.3.4-a）—— Log 数据模型 + VcsLogProvider 抽象 + PermanentGraph/VisibleGraph
        // 6 个新端点（对齐 D24 决策）：commits/refs/commit/changes/containing-branches/cache-invalidate
        .route("/vcslog/:project_id/commits", get(vcslog_commits))
        // 3.4.18：持久化 Log 索引状态与重建
        .route("/vcslog/:project_id/index-status", get(vcslog_index_status))
        .route(
            "/vcslog/:project_id/index/rebuild",
            post(vcslog_index_rebuild),
        )
        .route("/vcslog/:project_id/refs", get(vcslog_refs))
        .route(
            "/vcslog/:project_id/commit/:hash",
            get(vcslog_commit_detail),
        )
        .route(
            "/vcslog/:project_id/commit/:hash/changes",
            get(vcslog_commit_changes),
        )
        // 3.4.2 Git Log 集成：新增 /signature + /diff 端点（D5 + D8 决策）
        .route(
            "/vcslog/:project_id/commit/:hash/signature",
            get(vcslog_commit_signature),
        )
        .route(
            "/vcslog/:project_id/commit/:hash/diff",
            get(vcslog_commit_diff),
        )
        .route(
            "/vcslog/:project_id/containing-branches/:hash",
            get(vcslog_containing_branches),
        )
        .route("/vcslog/cache/invalidate", post(vcslog_cache_invalidate))
        // 3.5.1 github-integration：GitHub 账户 / PR / Review / Issue / Actions / Share Project
        // 路由表拆分到 `backend/src/github_api.rs`（避免 8k 行 api.rs 继续膨胀）；
        // 路由清单生成器同时扫描该文件，M8 契约测试仍覆盖新端点。
        .merge(crate::github_api::router())
        // 3.5.2 gitlab-integration：GitLab 账户 / MR / 评论 / Issue / CI / Share Project
        // 路由表拆分到 `backend/src/gitlab_api.rs`（避免 api.rs 继续膨胀）；
        // 路由清单生成器同时扫描该文件，M8 契约测试仍覆盖新端点。
        .merge(crate::gitlab_api::router())
        // 3.5.4 git-features-trainer：交互式 Git 教程课程 / 进度 / 示例项目
        // 路由表拆分到 `backend/src/trainer_api.rs`（避免 api.rs 继续膨胀）；
        // 路由清单生成器同时扫描该文件，M8 契约测试仍覆盖新端点。
        .merge(crate::trainer_api::router())
}

// ---- VcsLog 框架端点（3.3.4-a，对齐 D24 决策）----

/// GET /api/vcslog/:project_id/commits?page=&per_page=&filter=
///
/// 获取 commits 列表（分页，默认 per_page=100，max 1000）。
/// 3.4.2 前用 MockVcsLogProvider 返回空 DetailedLogData + UI 提示。
async fn vcslog_commits(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    headers: HeaderMap,
    Query(params): Query<VcsLogCommitsParams>,
) -> Result<Json<VcsLogCommitsResponse>, AppError> {
    check_host(&headers)?;
    let repo_id = resolve_vcslog_repo_id(&state, &project_id).await?;
    // P0-3b：数据层按 repo_id 分片，串扰隔离（原全局单例）。
    let repo_key = repo_id.as_str().to_string();
    // 3.4.18：持久化索引（懒加载/后台增量）；状态用于 read_all_hashes 与索引分页。
    let repo_root = vcslog_project_root(&state, &project_id).await?;
    let index_snapshot = state
        .log_index_manager
        .ensure(&repo_key, &repo_root, state.git_executor.clone())
        .await;
    let index_ready = index_snapshot.status == "ready";
    // 分页：page 从 1 开始，per_page 默认 100（审计 L-01：真·服务端分页 + 显式上限契约）
    let requested_per_page = params.per_page.unwrap_or(100);
    let truncated = requested_per_page as usize > crate::git_log_provider::MAX_PER_PAGE;
    let per_page =
        requested_per_page.clamp(1, crate::git_log_provider::MAX_PER_PAGE as u32) as usize;
    let page = params.page.unwrap_or(1).max(1) as usize;
    // P1-E/P3 修复：`filter=<JSON>` 解析失败不再静默降级为空 filter（会伪装成"无过滤"），
    // 记 warning 并返回 400，让调用方感知参数错误。
    let filter: crate::vcslog::VcsLogFilter = match params.filter.as_deref() {
        Some(raw) => serde_json::from_str(raw).map_err(|e| {
            tracing::warn!("VcsLog filter 参数解析失败: {e}");
            AppError::bad_request("filter 参数不是合法的 VcsLogFilter JSON")
        })?,
        None => crate::vcslog::VcsLogFilter::default(),
    };
    let filter_active = !is_vcslog_filter_empty(&filter);
    // P1-2 修复：解析 read_all_hashes query 参数（原写死 false，A4 E2E 零鉴别力）
    let read_all_hashes = params
        .read_all_hashes
        .as_deref()
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let requirements = crate::vcslog::LogDataRequirements {
        // 审计 L-01：per_page 即本页条数，page 真正透传给 provider（--skip=(page-1)*per_page）；
        // provider 内部多取 1 条探测记录用于 has_more。
        read_recent_commits_count: per_page,
        page,
        read_all_hashes,
        read_changes: false,
    };
    let refs_policy = crate::vcslog::RefsLoadingPolicy::FromLoadedCommits;
    // P0-3b：上次已加载的 refs 作为增量对齐基线（D17，按 repo 取）
    let previously_loaded = state
        .vcslog_data
        .read()
        .await
        .get(&repo_key)
        .map(|d| d.refs.clone())
        .unwrap_or_default();
    // P1-L 修复：GET 读请求不调用 trigger_refresh（原每请求递增版本号 →
    // 并发读互相取消，部分请求 refresh_stale 跳过写）。只读取当前版本，
    // 仅当显式 refresh（cache invalidate / VFS 事件）推进版本时才丢弃本次写入。
    let refresh_version = state.vcslog_refresher.current_version();
    let mut data = state
        .vcslog_provider
        .read_recent_commits(repo_id.clone(), requirements, refs_policy)
        .await?;

    // 3.4.18：索引 ready 且无过滤时，深分页（page>1）直接走索引（ORDER BY commit_time DESC LIMIT/OFFSET）。
    // page=1 仍走 provider（refs/current_branch 已由其返回，避免额外子进程）；索引页用于证明
    // 第 100 页不再依赖 `--skip` 后的在线扫描结果。
    let mut index_page_meta: Vec<crate::log_index::IndexedCommit> = Vec::new();
    let mut index_total: Option<usize> = None;
    if index_ready && !filter_active {
        if let Some((rows, total)) = state
            .log_index_manager
            .query_page(&repo_key, page, per_page)
        {
            index_total = Some(total);
            data.commits = rows
                .iter()
                .map(|c| {
                    crate::vcslog::TimedVcsCommit::new(
                        crate::vcslog::CommitHash(c.hash.clone()),
                        c.parents
                            .iter()
                            .map(|p| crate::vcslog::CommitHash(p.clone()))
                            .collect(),
                        c.commit_time,
                    )
                })
                .collect();
            index_page_meta = rows;
        }
    }

    // P0-2/P1-6：增量对齐（D17）——新增/变更/删除 ref 合计超 10% 判定为全量重建。
    let incremental = state
        .vcslog_refresher
        .compute_incremental_refs(&previously_loaded, &data.refs);

    // P0-2：写入 VcsLogData 数据层（refs / current_branch 增量对齐，版本号递增）。
    // 若期间发生显式 refresh（版本号推进），丢弃本次写入但仍返回给调用方。
    let refresh_stale = state.vcslog_refresher.is_cancelled(refresh_version);
    if !refresh_stale {
        let mut store = state.vcslog_data.write().await;
        let log_data = store.get_or_create(&repo_key);
        log_data.update_refs(data.refs.clone());
        log_data.current_branch = data.current_branch.clone();
    }

    // P0-2/P1-6：全量重建时清空 TopCommitsCache（避免已删除 ref 的可达 commit 残留）
    if incremental.needs_full_rebuild {
        state.vcslog_top_commits_cache.clear();
    }

    // P0-2：填充 TopCommitsCache（Memory 阶段过滤数据源）
    let mut cache_filled_for_this_request = false;
    // 审计 L-03：metadata 解析失败计数（provider warn + 计数，api 显式返回，不静默降级）
    let mut metadata_parse_failures = 0usize;
    if !data.commits.is_empty() {
        let metadata: Vec<crate::vcslog::VcsCommitMetadata> = if !index_page_meta.is_empty() {
            // 索引页：元数据直接来自索引，零额外子进程
            index_page_meta
                .iter()
                .map(|c| crate::vcslog::VcsCommitMetadata {
                    short: crate::vcslog::VcsShortCommitDetails {
                        commit: crate::vcslog::TimedVcsCommit::new(
                            crate::vcslog::CommitHash(c.hash.clone()),
                            c.parents
                                .iter()
                                .map(|p| crate::vcslog::CommitHash(p.clone()))
                                .collect(),
                            c.commit_time,
                        ),
                        repo_id: repo_id.clone(),
                        subject: c.subject.clone(),
                        author: crate::vcslog::VcsUser {
                            name: c.author.clone(),
                            email: c.email.clone(),
                        },
                        committer: crate::vcslog::VcsUser {
                            name: c.author.clone(),
                            email: c.email.clone(),
                        },
                        author_time: c.author_time,
                        commit_time: c.commit_time,
                    },
                    full_message: c.subject.clone(),
                })
                .collect()
        } else {
            let hashes: Vec<crate::vcslog::CommitHash> =
                data.commits.iter().map(|c| c.id.clone()).collect();
            let metadata = state
                .vcslog_provider
                .read_metadata(repo_id.clone(), &hashes)
                .await?;
            metadata_parse_failures =
                crate::git_log_provider::take_metadata_parse_failures(&repo_key);
            metadata
        };
        // 仅当本次请求的全部 commit 都拿到 metadata 且不超过缓存容量时，
        // Memory 阶段结果才可安全使用（避免上次请求残留/本次 FIFO 淘汰导致 commit 被误过滤）。
        // 有坏记录时本次不把 cache 视为完整（计数已可见，且不影响后续请求）。
        // R5 U8：只有“已加载完全部 commit”时 Memory 过滤才可信；分页窗口（has_more）
        // 只含最近 N 条，误当完整缓存会让深历史文本搜索恒 0。
        let loaded_all_commits = data.commits.len() <= per_page;
        cache_filled_for_this_request = metadata_parse_failures == 0
            && metadata.len() == data.commits.len()
            && loaded_all_commits
            && data.commits.len() <= state.vcslog_top_commits_cache.capacity();
        for m in metadata {
            state.vcslog_top_commits_cache.add(m);
        }
    }

    // P1-E 修复：filter 真实生效（两层降级 Memory → VCS）。
    // 原实现仅在 cache_filled_for_this_request 为 true 时尝试 Memory 过滤，
    // 而 Mock read_metadata 返回空 → 恒 false → 过滤分支永不执行（filter 形同虚设）。
    // 现改为：Memory 可用则用；否则（含 Mock 场景）降级到 VCS 阶段
    // provider.get_commits_matching_filter，两条路径均真实参与过滤。
    let mut commits = data.commits;
    if filter_active {
        let mut matching: Option<Vec<crate::vcslog::CommitHash>> = None;
        if cache_filled_for_this_request {
            let filter_result = state.vcslog_filterer.filter_memory(&filter).await;
            if filter_result.filter_kind == crate::vcslog::FilterKind::Memory {
                matching = Some(filter_result.matching_hashes);
            }
        }
        if matching.is_none() {
            // 降级 VCS 阶段（Memory miss / filter 含 Branch/Text/Structure/Parent/Range /
            // metadata 未完整填充——Mock provider 场景即走此路径）
            tracing::debug!("VcsLog filter 降级到 VCS 阶段（Memory 阶段不可用）");
            matching = Some(
                state
                    .vcslog_provider
                    .get_commits_matching_filter(
                        repo_id.clone(),
                        filter.clone(),
                        crate::vcslog::GraphOptions::default(),
                        per_page.saturating_mul(page).saturating_add(1),
                    )
                    .await?,
            );
        }
        // R5 U8：过滤结果必须按“匹配 hash”重新取页并补 metadata；
        // 修复前只 retain 当前未过滤页，深历史匹配（不在最近 N 条）永远返回 0。
        let matched = matching.as_ref().unwrap();
        let skip = (page.saturating_sub(1)).saturating_mul(per_page);
        let window: Vec<crate::vcslog::CommitHash> = matched
            .iter()
            .skip(skip)
            .take(per_page + 1)
            .cloned()
            .collect();
        if window.is_empty() {
            commits.clear();
        } else {
            let metas = state
                .vcslog_provider
                .read_metadata(repo_id.clone(), &window)
                .await?;
            for m in &metas {
                state.vcslog_top_commits_cache.add(m.clone());
            }
            commits = metas.iter().map(|m| m.short.commit.clone()).collect();
        }
    }

    // P1-H 修复：分支头节点集合（refs 中所有分支类型 ref 的 commit_hash → node_id）。
    // 同时用于 PermanentGraph.branch_heads（is_branch_head）与 VisibleGraph.matching_heads。
    let branch_head_commit_ids: Vec<crate::vcslog::CommitId> = data
        .refs
        .iter()
        .filter(|r| r.ref_type.is_branch())
        .map(|r| crate::vcslog::CommitId::new(r.commit_hash.clone(), repo_id.clone()))
        .collect();
    // 当前 HEAD：current_branch 对应分支 ref 的 commit_hash
    let current_head_commit_id: Option<crate::vcslog::CommitId> = data
        .current_branch
        .as_deref()
        .and_then(|branch| data.refs.iter().find(|r| r.name == branch))
        .map(|r| crate::vcslog::CommitId::new(r.commit_hash.clone(), repo_id.clone()));

    // P0-3b 修复：PermanentGraph 基于本次加载的**全部** commits（过滤后、分页前）构建，
    // 不再用分页后的 page_commits（原实现 page=2 会把整张图缩成该页节点）。
    let new_graph = {
        let mut builder = crate::vcslog::PermanentGraph::builder();
        for c in &commits {
            builder = builder.add_commit(
                crate::vcslog::CommitId::new(c.id.clone(), repo_id.clone()),
                c.timestamp,
                c.parents.clone(),
            );
        }
        for cid in &branch_head_commit_ids {
            builder = builder.add_branch_head(cid.clone());
        }
        std::sync::Arc::new(builder.build())
    };
    // P0-3b 累积窗口：若已有图严格包含本次全部 commit（节点更多，如从 page=2 回到 page=1），
    // 保留旧图不缩水，实现跨请求的累积效果（分页/回退不丢图）。
    let graph = {
        let existing = state
            .vcslog_data
            .read()
            .await
            .get(&repo_key)
            .and_then(|d| d.permanent_graph.clone());
        match existing {
            Some(old)
                if old.node_count() > new_graph.node_count()
                    && commits.iter().all(|c| {
                        old.commits_info
                            .get_node(&crate::vcslog::CommitId::new(c.id.clone(), repo_id.clone()))
                            .is_some()
                    }) =>
            {
                old
            }
            _ => new_graph,
        }
    };
    if !refresh_stale {
        state
            .vcslog_data
            .write()
            .await
            .get_or_create(&repo_key)
            .update_permanent_graph(graph.clone());
    }

    // P0-2：拓扑序 + 日期序排序（Kahn BFS）
    // 注意：过滤/排序作用于 provider 已加载的窗口（3.4.2 GitLogProvider 实现全量扫描后
    // 由 provider 下推，本提案 Mock 窗口即全部数据）。
    // 索引页已按 commit_time DESC 全局排序；不要再按页内拓扑重排（分页顺序会与 git 不一致）。
    let commits = if index_page_meta.is_empty() {
        state.vcslog_sorter.sort_by_date_topo_order(commits)
    } else {
        commits
    };
    // 审计 L-01：provider 只返回「当前页 + 1 条探测记录」，has_more 由取到数量正确计算，
    // 不再用 page*per_page 前缀切片（那会导致 provider 忽略 page + 1000 条静默死路）。
    let has_more = index_total
        .map(|total| page.saturating_mul(per_page) < total)
        .unwrap_or(commits.len() > per_page);
    let page_commits: Vec<_> = commits.iter().take(per_page).cloned().collect();
    // 累积窗口（不含 has_more 探测用的第 N+1 条）
    let window_len = commits.len().min(per_page);

    // D4/D38：构建 VisibleGraph 打印元素（供前端 VcsLogGraphTable 渲染真实图表行）。
    // P2-9 修复：visible_nodes 基于过滤后的**全部** commits（而非仅当前页），
    // 跨页分支线不再断裂；node_elements 即前端表格的完整数据源。
    // P1-H 修复：计算真实 branch_heads / current_head（原恒传 [] / None，
    // is_branch_head / is_current_head 结构性恒 false）。
    // P1-I 修复：relative_date 由 commit timestamp 计算（原恒为空串）。
    let cached = state.vcslog_top_commits_cache.get_all();
    let mut cached_by_hash: std::collections::HashMap<
        &crate::vcslog::CommitHash,
        &crate::vcslog::VcsCommitMetadata,
    > = std::collections::HashMap::new();
    for m in &cached {
        if m.short.repo_id == repo_id {
            cached_by_hash.insert(&m.short.commit.id, m);
        }
    }
    let mut meta: std::collections::HashMap<crate::vcslog::NodeId, crate::vcslog::NodeDisplayMeta> =
        std::collections::HashMap::new();
    let mut visible_nodes: Vec<crate::vcslog::NodeId> = Vec::with_capacity(window_len);
    for c in commits.iter().take(window_len) {
        let commit_id = crate::vcslog::CommitId::new(c.id.clone(), repo_id.clone());
        if let Some(node_id) = graph.commits_info.get_node(&commit_id) {
            visible_nodes.push(node_id);
            let m = cached_by_hash.get(&c.id);
            meta.insert(
                node_id,
                crate::vcslog::NodeDisplayMeta {
                    commit_hash: c.id.0.clone(),
                    subject: m.map(|x| x.short.subject.clone()).unwrap_or_default(),
                    author: m.map(|x| x.short.author.name.clone()).unwrap_or_default(),
                    relative_date: relative_time(c.timestamp),
                    // P2-5：真实 parents（不再由前端硬编码 []）
                    parents: c.parents.iter().map(|p| p.0.clone()).collect(),
                    // 审计 L-10/A22：行内签名徽章数据（零额外子进程，来自 %G? 快照）
                    signature: crate::git_log_provider::signature_for(&repo_key, &c.id.0),
                },
            );
        }
    }
    // 分支头节点 → node_id（仅保留落在当前图中的）
    let branch_heads: Vec<crate::vcslog::NodeId> = branch_head_commit_ids
        .iter()
        .filter_map(|cid| graph.commits_info.get_node(cid))
        .collect();
    // 当前 HEAD → node_id
    let current_head: Option<crate::vcslog::NodeId> = current_head_commit_id
        .as_ref()
        .and_then(|cid| graph.commits_info.get_node(cid));
    // P1-K 修复：直接复用 Arc<PermanentGraph>（原实现每请求对整张图做一次深拷贝
    // 再包成新 Arc，图上限 1 万节点，纯属浪费）。
    let visible = crate::vcslog::VisibleGraph::build_with_meta(
        graph,
        visible_nodes,
        branch_heads,
        current_head,
        Some(&meta),
    );
    let (node_elements, edge_elements) = (visible.node_elements, visible.edge_elements);

    // 3.4.18：read_all_hashes 真正接线——索引 ready 返回全量 hash；
    // 后台构建中返回 building；索引不可用（错误/超限）才显式 not_implemented。
    let (read_all_hashes_status, all_hashes, total_commits) = if !read_all_hashes {
        (None, None, None)
    } else if index_ready {
        (
            Some("ready"),
            state.log_index_manager.all_hashes(&repo_key),
            Some(index_snapshot.indexed_commits),
        )
    } else if index_snapshot.status == "building" {
        (Some("building"), None, None)
    } else {
        (Some("not_implemented"), None, None)
    };

    Ok(Json(VcsLogCommitsResponse {
        commits: page_commits
            .into_iter()
            .map(|c| {
                // 审计 L-10：行内签名状态来自 provider 的 %G? 快照（零额外子进程）
                let signature = index_page_meta
                    .iter()
                    .find(|row| row.hash == c.id.0)
                    .and_then(|row| row.signature.clone())
                    .or_else(|| crate::git_log_provider::signature_for(&repo_key, &c.id.0));
                VcsLogCommitSummary {
                    hash: c.id.0,
                    parents: c.parents.into_iter().map(|p| p.0).collect(),
                    timestamp: c.timestamp,
                    signature,
                }
            })
            .collect(),
        refs: data
            .refs
            .into_iter()
            .map(|r| VcsLogRefDto {
                commit_hash: r.commit_hash.0,
                name: r.name,
                ref_type: format!("{:?}", r.ref_type),
                repo_id: r.repo_id.0,
            })
            .collect(),
        current_branch: data.current_branch,
        has_more,
        // 审计 L-01：per_page 请求超过上限被截断时显式返回，避免静默截断
        truncated,
        // 审计 L-03：本次 read_metadata 解析失败条数（0 = 完整）
        metadata_parse_failures,
        // 审计 L-05：read_all_hashes=1 时显式返回 not_implemented（A18 blocked，非静默）
        read_all_hashes_status,
        all_hashes,
        total_commits,
        index_status: Some(index_snapshot.status.clone()),
        commit_source: Some(if index_page_meta.is_empty() {
            "git"
        } else {
            "index"
        }),
        cursor: None,
        node_elements,
        edge_elements,
    }))
}

/// 3.4.18：项目根路径（project_id == repo_id）。
async fn vcslog_project_root(state: &AppState, project_id: &str) -> AppResult<PathBuf> {
    let projects = state.read_projects().await;
    projects
        .iter()
        .find(|p| p.id == project_id)
        .map(|p| PathBuf::from(&p.path))
        .ok_or_else(|| AppError::not_found("项目不存在或未打开"))
}

/// GET /api/vcslog/:project_id/index-status
async fn vcslog_index_status(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Json<crate::log_index::IndexSnapshot>, AppError> {
    check_host(&headers)?;
    let repo_id = resolve_vcslog_repo_id(&state, &project_id).await?;
    let root = vcslog_project_root(&state, &project_id).await?;
    let snapshot = state
        .log_index_manager
        .ensure(repo_id.as_str(), &root, state.git_executor.clone())
        .await;
    Ok(Json(snapshot))
}

/// POST /api/vcslog/:project_id/index/rebuild
async fn vcslog_index_rebuild(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Json<crate::log_index::IndexSnapshot>, AppError> {
    check_host(&headers)?;
    let repo_id = resolve_vcslog_repo_id(&state, &project_id).await?;
    let root = vcslog_project_root(&state, &project_id).await?;
    let snapshot = state
        .log_index_manager
        .rebuild(repo_id.as_str(), &root, state.git_executor.clone())
        .await;
    Ok(Json(snapshot))
}

/// GET /api/vcslog/:project_id/refs
async fn vcslog_refs(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Json<Vec<VcsLogRefDto>>, AppError> {
    check_host(&headers)?;
    let repo_id = resolve_vcslog_repo_id(&state, &project_id).await?;
    // P0-3b：按 repo_id 分片取数据层条目
    let repo_key = repo_id.as_str().to_string();
    // P0-2：用 VcsLogData 中已加载的 refs 作为增量对齐基线（对齐 D17 决策）
    let previously_loaded = state
        .vcslog_data
        .read()
        .await
        .get(&repo_key)
        .map(|d| d.refs.clone())
        .unwrap_or_default();
    // P1-D 修复：refs 端点与 commits 端点共用同一版本号保护——
    // 读取当前版本（P1-L：读请求不递增），若期间发生显式 refresh 则丢弃本次写入，
    // 避免两个端点并发写 VcsLogData 时旧结果覆盖新状态。
    let refresh_version = state.vcslog_refresher.current_version();
    let data = state
        .vcslog_provider
        .read_recent_commits(
            repo_id,
            crate::vcslog::LogDataRequirements::default(),
            crate::vcslog::RefsLoadingPolicy::LoadAllRefs {
                previously_loaded: previously_loaded.clone(),
            },
        )
        .await?;
    // P0-2/P1-6：增量对齐（D17）——比较上次 refs 与本次 refs，
    // 新增/变更/删除 ref 合计超 10% 时判定为全量重建。
    let incremental = state
        .vcslog_refresher
        .compute_incremental_refs(&previously_loaded, &data.refs);
    // P1-6：ref 集合变化超 10% → 全量重建，清空 Memory 阶段缓存
    if incremental.needs_full_rebuild {
        state.vcslog_top_commits_cache.clear();
    }
    // P0-2：全量 refs 写入 VcsLogData（版本号递增，供下次 refresh 增量对齐基线）
    // 期间若有显式 refresh 推进版本号，则丢弃本次写入（P1-D 版本号保护）。
    if !state.vcslog_refresher.is_cancelled(refresh_version) {
        let mut store = state.vcslog_data.write().await;
        let log_data = store.get_or_create(&repo_key);
        log_data.update_refs(data.refs.clone());
        log_data.current_branch = data.current_branch.clone();
    }
    Ok(Json(
        data.refs
            .into_iter()
            .map(|r| VcsLogRefDto {
                commit_hash: r.commit_hash.0,
                name: r.name,
                ref_type: format!("{:?}", r.ref_type),
                repo_id: r.repo_id.0,
            })
            .collect(),
    ))
}

/// 未知 commit（形态合法但对象不存在）在 vcslog 读端点应返回 404。
///
/// 审计 L-09 边界：`validate_commit_ref` 只校验形态；全 40/64 位 hex 但对象不存在时
/// git 返回 `fatal: bad object <hash>`，`classify_git_error` 会归为 `REPO_CORRUPT`（422），
/// 对调用方是误导（仓库没坏，只是这个 commit 不存在）。此处按 stderr 关键字降级为 404。
fn map_commit_read_error(e: AppError, hash: &str) -> AppError {
    let msg = e.message();
    let unknown_object = [
        "bad object",
        "unknown revision",
        "not a valid object",
        "invalid object name",
        "ambiguous argument",
    ]
    .iter()
    .any(|k| msg.contains(k));
    if unknown_object {
        AppError::not_found(format!("commit 不存在: {hash}"))
    } else {
        e
    }
}

/// GET /api/vcslog/:project_id/commit/:hash
async fn vcslog_commit_detail(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, hash)): AxumPath<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<crate::vcslog::VcsFullCommitDetails>, AppError> {
    check_host(&headers)?;
    // 审计 L-09：四个 vcslog commit 端点统一 hash 形态校验（短 hash → 400 而非 500）
    if !crate::git_cmd_adapter::validate_commit_ref(&hash) {
        return Err(AppError::bad_request(format!(
            "hash 必须为完整 commit hash（40/64 位十六进制）或 HEAD/refs/*: {hash}"
        )));
    }
    let repo_id = resolve_vcslog_repo_id(&state, &project_id).await?;
    let commit_hash = crate::vcslog::CommitHash(hash.clone());
    let commit_id = crate::vcslog::CommitId::new(commit_hash.clone(), repo_id.clone());
    // P0-2：先查 CommitDetailsGetter（LRU 100），命中直接返回
    if let Some(cached) = state.vcslog_commit_details_getter.get(&commit_id) {
        return Ok(Json(cached));
    }
    let hashes = vec![commit_hash];
    let mut details = state
        .vcslog_provider
        .read_full_details(repo_id, &hashes)
        .await
        .map_err(|e| map_commit_read_error(e, &hash))?;
    let detail = details
        .pop()
        .ok_or_else(|| AppError::not_found("commit not found"))?;
    // P0-2：写回 CommitDetailsGetter（LRU 淘汰由 lru crate 处理）
    state
        .vcslog_commit_details_getter
        .add(commit_id, detail.clone());
    Ok(Json(detail))
}

/// GET /api/vcslog/:project_id/commit/:hash/changes
async fn vcslog_commit_changes(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, hash)): AxumPath<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Vec<crate::vcslog::VcsChange>>, AppError> {
    check_host(&headers)?;
    // 审计 L-09：统一 hash 形态校验
    if !crate::git_cmd_adapter::validate_commit_ref(&hash) {
        return Err(AppError::bad_request(format!(
            "hash 必须为完整 commit hash（40/64 位十六进制）或 HEAD/refs/*: {hash}"
        )));
    }
    let repo_id = resolve_vcslog_repo_id(&state, &project_id).await?;
    let commit_hash = crate::vcslog::CommitHash(hash.clone());
    let commit_id = crate::vcslog::CommitId::new(commit_hash.clone(), repo_id.clone());
    // P0-2：CommitDetailsGetter 命中则复用（与 detail 端点共享缓存）
    if let Some(cached) = state.vcslog_commit_details_getter.get(&commit_id) {
        return Ok(Json(cached.changes));
    }
    let hashes = vec![commit_hash];
    let mut details = state
        .vcslog_provider
        .read_full_details(repo_id, &hashes)
        .await
        .map_err(|e| map_commit_read_error(e, &hash))?;
    let detail = details
        .pop()
        .ok_or_else(|| AppError::not_found("commit not found"))?;
    let changes = detail.changes.clone();
    state.vcslog_commit_details_getter.add(commit_id, detail);
    Ok(Json(changes))
}

/// GET /api/vcslog/:project_id/commit/:hash/signature
///
/// 3.4.2 Git Log 集成：异步加载 commit 的 GPG 签名状态（D5 决策）。
/// 调用 GitCommitSignatureLoader 加载签名状态，5s 超时返回 Unknown。
async fn vcslog_commit_signature(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, hash)): AxumPath<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, AppError> {
    check_host(&headers)?;
    // 审计 L-09：统一 hash 形态校验（短 hash → 400；避免任意 revision/选项注入）
    if !crate::git_cmd_adapter::validate_commit_ref(&hash) {
        return Err(AppError::bad_request(format!(
            "hash 必须为完整 commit hash（40/64 位十六进制）或 HEAD/refs/*: {hash}"
        )));
    }
    let _repo_id = resolve_vcslog_repo_id(&state, &project_id).await?;
    let root = resolve_repo_root(&state, &project_id).await?;
    // 调用 GitCommitSignatureLoader 加载签名状态（5s 超时返回 Unknown）
    let status = state
        .git_commit_signature_loader
        .load_signature(&root, &hash)
        .await
        .map_err(|e| map_commit_read_error(e, &hash))?;
    let status_str = match status {
        Some(crate::vcslog::SignatureStatus::Verified) => "Verified",
        Some(crate::vcslog::SignatureStatus::Unverified) => "Unverified",
        Some(crate::vcslog::SignatureStatus::Unknown) => "Unknown",
        Some(crate::vcslog::SignatureStatus::None) => "None",
        None => "None",
    };
    Ok(Json(serde_json::json!({
        "status": status_str,
        "hash": hash,
    })))
}

/// GET /api/vcslog/:project_id/commit/:hash/diff
///
/// 3.4.2 Git Log 集成：commit 完整 Diff（D8 决策：复用 DiffManager::diff_commit）。
/// 作为既有 /repos/:id/diff/commit/:sha 的 alias，handler 内调 state.diff_manager.diff_commit。
async fn vcslog_commit_diff(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, hash)): AxumPath<(String, String)>,
    headers: HeaderMap,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<DiffResponse>>, AppError> {
    check_host(&headers)?;
    let root = resolve_repo_root(&state, &project_id).await?;
    // 审计 L-09：统一 hash 形态校验（40/64 hex 或 HEAD/refs/*）
    if !crate::git_cmd_adapter::validate_commit_ref(&hash) {
        return Err(AppError::bad_request(format!(
            "hash 必须为完整 commit hash（40/64 位十六进制）或 HEAD/refs/*: {hash}"
        )));
    }
    let parent = params.get("parent").cloned();
    if let Some(p) = &parent {
        if !crate::diff::is_full_sha(p) {
            return Err(AppError::bad_request(format!(
                "parent 必须为完整 commit hash（40 或 64 位十六进制）: {}",
                p
            )));
        }
    }
    let highlight = parse_highlight_policy(params.get("highlight"));
    // 审计 L-15：删除“取读锁后立刻 drop”的死代码（纯开销、无保护语义）。
    // A21：`?parent=<sha>` 现在真正生效（两个 commit 之间的 Diff）。
    let results = state
        .git_log_diff_handler
        .diff_commit(&root, &hash, parent.as_deref(), highlight)
        .await
        .map_err(|e| map_commit_read_error(e, &hash))?;
    Ok(Json(results))
}

/// GET /api/vcslog/:project_id/containing-branches/:hash
async fn vcslog_containing_branches(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, hash)): AxumPath<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Vec<VcsLogRefDto>>, AppError> {
    check_host(&headers)?;
    let repo_id = resolve_vcslog_repo_id(&state, &project_id).await?;
    let refs = state
        .vcslog_provider
        .get_containing_branches(repo_id, crate::vcslog::CommitHash(hash))
        .await?;
    Ok(Json(
        refs.into_iter()
            .map(|r| VcsLogRefDto {
                commit_hash: r.commit_hash.0,
                name: r.name,
                ref_type: format!("{:?}", r.ref_type),
                repo_id: r.repo_id.0,
            })
            .collect(),
    ))
}

/// POST /api/vcslog/cache/invalidate
///
/// 全局清空 VcsLog 缓存（无 :project_id，对齐 D26 决策）。
/// P1-4 修复：实际清空三层内存缓存 + VcsLogData，返回清空计数（原实现为空操作）。
/// 3.3.4-b 实现后追加关闭 db Connection → 删除 .db 文件。
async fn vcslog_cache_invalidate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    // 按 D16 淘汰优先级清空：CommitDetailsGetter → MiniDetailsGetter → TopCommitsCache
    let cleared_commit_details = state.vcslog_commit_details_getter.len();
    let cleared_mini_details = state.vcslog_mini_details_getter.len();
    let cleared_top_commits = state.vcslog_top_commits_cache.len();
    state.vcslog_commit_details_getter.clear();
    state.vcslog_mini_details_getter.clear();
    state.vcslog_top_commits_cache.clear();
    // 数据层（PermanentGraph + refs + current_branch）重置。
    // P0-3b：store 按 repo 分片，清空全部分片（全局 invalidate 语义，对齐 D26）。
    let cleared_repos = {
        let mut store = state.vcslog_data.write().await;
        let n = store.len();
        store.clear();
        n
    };
    // refresh 取消标志 + 版本号递增（取消进行中的 refresh）
    let new_refresh_version = state.vcslog_refresher.trigger_refresh();
    Ok(Json(serde_json::json!({
        "status": "ok",
        "message": "VcsLog cache invalidated",
        "cleared": {
            "top_commits": cleared_top_commits,
            "mini_details": cleared_mini_details,
            "commit_details": cleared_commit_details,
            "repos": cleared_repos,
        },
        "refresh_version": new_refresh_version,
    })))
}

/// VcsLog commits 端点查询参数。
#[derive(Debug, Deserialize)]
struct VcsLogCommitsParams {
    pub page: Option<u32>,
    pub per_page: Option<u32>,
    /// 过滤条件（JSON 编码的 `VcsLogFilter`；缺失时用空 filter，非法 JSON 返回 400）
    pub filter: Option<String>,
    /// 是否触发全量 hash 加载（P1-2 修复：原写死 false，A4 E2E 零鉴别力）
    #[serde(default)]
    pub read_all_hashes: Option<String>,
}

/// VcsLog commits 响应。
#[derive(Debug, Serialize)]
struct VcsLogCommitsResponse {
    pub commits: Vec<VcsLogCommitSummary>,
    pub refs: Vec<VcsLogRefDto>,
    pub current_branch: Option<String>,
    pub has_more: bool,
    /// 审计 L-01：per_page 超过上限（1000）被截断时显式告知（不再静默）。
    pub truncated: bool,
    /// 审计 L-03：本次 read_metadata 解析失败条数（0 = 完整；>0 时 Memory 过滤本次降级）。
    pub metadata_parse_failures: usize,
    /// 审计 L-05：`read_all_hashes=1` 显式返回 `"not_implemented"`（A18 blocked）；
    /// 未请求该参数时为 null。
    pub read_all_hashes_status: Option<&'static str>,
    /// 3.4.18：read_all_hashes=ready 时返回全量 hash（其他状态为 None）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_hashes: Option<Vec<String>>,
    /// 3.4.18：索引总 commit 数（ready 时）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_commits: Option<usize>,
    /// 3.4.18：索引状态（missing/building/ready/error）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index_status: Option<String>,
    /// 3.4.18：本页数据来源（`index` / `git`），用于分页性能与鉴别力断言。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_source: Option<&'static str>,
    pub cursor: Option<String>,
    /// VisibleGraph 打印元素（供前端 VcsLogGraphTable 渲染真实图表行，D4/D38）
    pub node_elements: Vec<crate::vcslog::NodePrintElement>,
    pub edge_elements: Vec<crate::vcslog::EdgePrintElement>,
}

/// VcsLog commit 摘要。
#[derive(Debug, Serialize)]
struct VcsLogCommitSummary {
    pub hash: String,
    pub parents: Vec<String>,
    pub timestamp: i64,
    /// 审计 L-10：行内签名状态（Verified / Unverified / Unknown；未签名为 None）。
    pub signature: Option<String>,
}

/// VcsLog ref DTO。
#[derive(Debug, Serialize)]
struct VcsLogRefDto {
    pub commit_hash: String,
    pub name: String,
    pub ref_type: String,
    pub repo_id: String,
}

/// 解析 VcsLog repo_id（3.3.1 前 project_id 直接作为 repo_id，对齐 D24 决策）。
///
/// P2-5 修复：校验 project_id 确实存在（在最近项目列表中），
/// 不存在返回 404（原实现无条件返回 200 + 空数据）。
async fn resolve_vcslog_repo_id(
    state: &AppState,
    project_id: &str,
) -> AppResult<crate::vcslog::VcsRoot> {
    // 3.3.1 交付前：project_id 直接作为 repo_id（即 ProjectInfo.id 充当 repo_id）
    // 3.3.1 交付后：若 GitRepository.id 与 ProjectInfo.id 不同，
    // 需在 handler 内通过 GitRepositoryManager.get_by_project_id(project_id).id 解析
    let projects = state.read_projects().await;
    if !projects.iter().any(|p| p.id == project_id) {
        return Err(AppError::not_found("项目不存在或未打开"));
    }
    Ok(crate::vcslog::VcsRoot(project_id.to_string()))
}

/// 判定 VcsLogFilter 是否为空（全部字段默认值 → 无需过滤）。
fn is_vcslog_filter_empty(filter: &crate::vcslog::VcsLogFilter) -> bool {
    filter.branch.is_empty()
        && filter.author.is_empty()
        && filter.date_after.is_none()
        && filter.date_before.is_none()
        && filter.text.is_none()
        && filter.structure.is_empty()
        && filter.parent.is_none()
        && filter.range.is_none()
        && filter.hash.is_empty()
}

/// 相对时间（epoch 秒 → "刚刚"/"N 分钟前"/"N 小时前"/"N 天前"）。
///
/// P1-I 修复：VcsLog 表格时间列原先恒为空串（`relative_date: String::new()`）。
/// 审计 G-01：实现已抽到 `git_cmd::relative_time`（唯一实现），此处只做委托，
/// 保证 API 与 adapter 的时间文案完全一致，避免再次分叉。
fn relative_time(epoch_secs: i64) -> String {
    git_cmd::relative_time(epoch_secs)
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
///
/// 3.5.1：`pub(crate)` 供 `github_api.rs` 复用（GitHub 写端点同样必须双校验）。
pub(crate) fn check_csrf_and_host(state: &AppState, headers: &HeaderMap) -> AppResult<()> {
    check_host(headers)?;
    // CSRF header 名固定为静态常量（安全协议的一部分，前后端一致，不可配置——
    // R3 审查问题 1：可配置化导致自定义值下前端硬编码 header 全部 403）
    if !headers
        .get(crate::CSRF_TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|v| v == state.csrf_token)
        .unwrap_or(false)
    {
        // 审计 P0-3（02-Audit）：CSRF 校验失败记 WARN 级日志（安全事件审计）
        tracing::warn!("CSRF 校验失败");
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
    // 区分不存在/无权限/无法解析，避免错误信息模糊（P2 审查问题 2.2.5）
    let root = dunce::canonicalize(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => AppError::not_found("路径不存在"),
        std::io::ErrorKind::PermissionDenied => AppError::forbidden("无权限访问该路径"),
        _ => AppError::invalid_path("路径无法解析"),
    })?;
    // 只允许打开目录作为项目（P2 审查问题 2.2.3）
    if !root.is_dir() {
        return Err(AppError::invalid_path("路径不是目录"));
    }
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

    // 3.2.4 配置中心化：计算 dot_idea（默认模式指向项目根 .idea，中心化模式指向全局子目录）
    let dot_idea = compute_dot_idea(state.as_ref(), &root).await;
    let project = ProjectInfo {
        id,
        path: base_path_str.clone(),
        name,
        branch,
        clean,
        is_git_repo: is_git,
        last_opened: now_unix(),
        dot_idea,
        git_repository_root: if is_git {
            Some(base_path_str)
        } else {
            None // 非 Git 项目无仓库根
        },
        default_module: Some(default_module),
    };
    state.upsert_recent_project(project.clone()).await?;
    // 启动 VFS 监听器（best-effort——失败记录 stderr 不阻塞项目打开）
    if let Err(e) = state.vfs.start_watcher(&root) {
        eprintln!(
            "Heimdall VFS: 启动监听器失败（项目 {}）: {:?}",
            project.id, e
        );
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
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    // 审计 R2-01：`?keep_recent=1` 只释放运行时资源、保留「最近项目」条目
    // （IDE 语义：关闭项目 ≠ 从最近列表删除）。默认行为（无参数）仍为移除。
    let keep_recent = params
        .get("keep_recent")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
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
        // R4-1：重置 AtomicBool 门闩——close 时 inflight 可能为 true（上次 refresh 仍在跑），
        // 不重置会导致下次 open 后首个事件被误判为已在跑而跳过。store(false) 释放门闩。
        state
            .git_refresh_inflight
            .store(false, std::sync::atomic::Ordering::Release);
        // P1-D：清理该项目的 diff 磁盘缓存 + 回收 DiffManager 项目级缓存实例
        state.diff_manager.release_project(&root).await;
    }
    // R2 审查问题 3.1：使用封装的 remove_project（加 projects_lock 保护并发安全）
    // 3.2.4 配置中心化：返回 orphaned_config_dir（仅配置中心化模式下返回非 null）
    let orphaned_config_dir = if keep_recent {
        state.remove_project_keep_recent(&id).await?
    } else {
        state.remove_project(&id).await?
    };
    // P0-3 修复（R3 审查）：先获取 repo_ids 再注销 git_repo_manager，避免 list_repos 返回空 Vec
    // GitStageTracker 按 repo_id（SHA-256）注销，必须在 unregister_project_git_repos 之前获取 repo_ids
    let repo_ids_to_unreg: Vec<String> = {
        let repos = state.git_repo_manager.list_repos(&id);
        let mut ids = Vec::new();
        for repo_arc in &repos {
            let repo = repo_arc.lock().await;
            ids.push(repo.id.clone());
        }
        ids
    };
    // 3.3.1 git-repo-model：注销 GitRepository（D11 .git/ 删除处理时也用此接口）
    unregister_project_git_repos(&state, &id);
    // 3.4.20：项目关闭后清理分支缓存（避免 repo_id 复用/无界残留）。
    state.branch_cache.invalidate_all();
    // 3.4.17：项目关闭清理 revision 内容缓存（内存上限内，主动释放）。
    state.revision_cache.invalidate_all();
    // P0-1 修复（spec A6.7）：注销 ChangeListManager + GitStageTracker
    state.change_list_manager.unregister_project(&id).await;
    for repo_id in &repo_ids_to_unreg {
        state.git_stage_tracker.unregister_project(repo_id).await;
    }
    // P0-3b：清理该项目的 VcsLog 分片数据（避免关闭后 PermanentGraph 无界残留）
    state.vcslog_data.write().await.remove(&id);
    Ok(Json(serde_json::json!({
        "closed": true,
        "orphaned_config_dir": orphaned_config_dir.map(|p| p.to_string_lossy().to_string()),
    })))
}

// ============================================================================
// 3.2.4 配置中心化：dot_idea 路径决策 + 注销清理
// ============================================================================

/// 计算项目的 dot_idea 路径（3.2.4 配置中心化）。
///
/// 从 AppState 读取 `store_project_settings_in_project_root` 设置值，
/// 从 `AppConfig::config_dir()` 获取全局配置目录，
/// 调用 `ProjectStoreDescriptor::new` 计算路径。
///
/// 默认模式（store_in_root == true）下 dot_idea 指向 `<project_root>/.idea/`，
/// **不做创建**（由 IDEA 或后续配置文件写入负责），始终返回 `Some(dot_idea)`。
///
/// 配置中心化模式下自动创建全局子目录；创建失败（权限/磁盘/路径无效）时降级为
/// `None`（内存临时配置不持久化），避免 open_project 因配置目录创建失败而报错。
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
    // 配置中心化模式：自动创建全局子目录；失败降级为 None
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

/// DELETE /projects/:id/config?path=<dot_idea> —— 删除项目的全局配置子目录（注销清理）。
///
/// 查询参数 `?path=`：要清理的全局配置子目录路径（由 close_project 的
/// `orphaned_config_dir` 返回）。项目已 close（不在列表）时跳过归属校验，
/// 否则验证 `path` 与该项目 `dot_idea` 一致，防止用合法 path 删除其他项目的全局配置。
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
    // Windows ADS 通道：`<config_dir>/.idea/keyA::$INDEX_ALLOCATION` 经 canonicalize 后
    // `starts_with` 通过，而 remove_dir_all 会删掉整个 `keyA` 目录。本端点删除的是
    // 绝对路径，故按组件名拒绝 `:`（盘符 Prefix 组件不受影响）。
    #[cfg(target_os = "windows")]
    {
        for component in path.components() {
            if let std::path::Component::Normal(name) = component {
                if name.to_string_lossy().contains(':') {
                    return Err(AppError::bad_request(
                        "拒绝删除：路径组件包含非法字符 ':'（不支持 NTFS 备用数据流语法）",
                    ));
                }
            }
        }
    }
    // 归属校验：项目仍在最近列表时，验证其 dot_idea 与传入 path 一致。
    // 项目已 close（不在列表）时跳过（契约允许 close 后凭 path 清理）。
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
        return Err(AppError::bad_request(
            "拒绝删除：不能删除配置目录根或全局 .idea 根",
        ));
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
    // canonicalize 后再次拒绝根相等：Windows 文件系统不区分大小写且会归一化尾点/尾空格，
    // 词法层的 `path == allowed_root` 可被 `.IDEA` / `.idea.` 绕过，而 `starts_with` 对
    // 「等值」也返回 true——因此必须在此处显式拦截，否则会删掉整个全局 .idea 根。
    let canonical_config_dir = config_dir.canonicalize().unwrap_or(config_dir.clone());
    if canonical_path == canonical_allowed || canonical_path == canonical_config_dir {
        return Err(AppError::bad_request(
            "拒绝删除：不能删除配置目录根或全局 .idea 根",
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

// ============================================================================
// 项目树右键菜单的文件操作（create / delete / rename）
// ============================================================================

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

/// 版本控制 / IDE 元数据目录名（删除文件操作的保护名单）。
const PROTECTED_DIRS: &[&str] = &[".git", ".idea", ".hg", ".svn"];

/// 规范化路径组件名后与保护名单比对。
///
/// 必须处理四种实际可绕过的变体（否则保护形同虚设）：
/// 1. **大小写**：Windows 文件系统不区分大小写，`.GIT` / `.Git/refs` 指向真实 `.git`；
/// 2. **尾部点**：Windows 会剥离名称末尾的 `.`，`.git.` 解析为 `.git`；
/// 3. **尾部空格**：Windows 同样剥离末尾空格，`.git ` 解析为 `.git`；
/// 4. **NTFS 备用数据流（ADS）**：`.git::$INDEX_ALLOCATION` 在 Win32 上解析为
///    「`.git` 目录的 `$INDEX_ALLOCATION` 流」，而 `remove_dir_all` 会删除整个 `.git`
///    目录、`rename` 会移走整个 `.git` 目录。`Path::components()` 不会把 `:` 当作
///    分隔符，因此该串是**单个**组件，必须按首个 `:` 截断后再比对。
///
/// Unix 上这些名称是不同文件，严格化只会"更保守"（拒绝一个本来无害的名字），
/// 不影响正确性；因此统一按 Windows 归一化规则处理。
fn protected_dir_match(name: &str) -> Option<&'static str> {
    // ADS：取首个 `:` 之前的部分（`.git::x` / `.git:$DATA` → `.git`）
    let base = name.split(':').next().unwrap_or(name);
    let normalized = base.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    if normalized.is_empty() {
        return None;
    }
    PROTECTED_DIRS
        .iter()
        .find(|d| d.eq_ignore_ascii_case(&normalized))
        .copied()
}

/// 检查目标路径（相对项目根）的**任一**组件是否命中保护名单。
///
/// 仅比对 `file_name()` 会漏掉 `.git/objects`、`.idea/modules.toml` 等嵌套路径，
/// 导致"保护关键目录"形同虚设。返回命中的目录名用于错误提示。
fn protected_dir_in(root: &Path, target: &Path) -> Option<&'static str> {
    let rel = target.strip_prefix(root).unwrap_or(target);
    for component in rel.components() {
        if let std::path::Component::Normal(name) = component {
            if let Some(name) = name.to_str() {
                if let Some(hit) = protected_dir_match(name) {
                    return Some(hit);
                }
            }
        }
    }
    None
}

/// 词法防护：拒绝含 `..` 组件或 NTFS ADS 语法（`name:stream`）的路径。
///
/// - `..` 组件：不解析即拦截，避免 `canonicalize` 之前的路径穿越。
/// - ADS：`.git::$INDEX_ALLOCATION` / `..::$INDEX_ALLOCATION` 在 Win32 上解析为
///   「某目录的备用数据流」，而 `remove_dir_all` / `rename` 会作用到**整个目录**，
///   既能越界（`..` 前缀）又能绕过保护名单（`.git` 前缀）。`Path::components()`
///   不把 `:` 当分隔符，故必须在此按组件名显式拒绝。
///   文件操作端点的 `path` 是相对项目根的路径，不含盘符，因此拒绝 `:` 无副作用。
///   `:` 仅在 Windows 有 ADS 语义，Unix 上 `foo:bar` 是合法文件名，故按平台门控。
fn reject_parent_dir_components(target: &Path) -> AppResult<()> {
    for component in target.components() {
        if component == std::path::Component::ParentDir {
            return Err(AppError::bad_request("路径包含 .. 组件，超出项目根目录"));
        }
        #[cfg(target_os = "windows")]
        if let std::path::Component::Normal(name) = component {
            if name.to_string_lossy().contains(':') {
                return Err(AppError::bad_request(
                    "路径组件包含非法字符 ':'（不支持 NTFS 备用数据流语法）",
                ));
            }
        }
    }
    Ok(())
}

/// 找到 `target` 最近的存在祖先目录（含自身），用于对可能尚未创建的路径做语义校验。
///
/// 创建操作的目标可能不存在，无法直接 `canonicalize`；对最近存在的祖先做
/// canonicalize 再比对项目根，既保留符号链接防护，又允许逐级创建父目录。
fn nearest_existing_ancestor(target: &Path) -> Option<PathBuf> {
    let mut current = Some(target);
    while let Some(p) = current {
        if p.exists() {
            return Some(p.to_path_buf());
        }
        current = p.parent();
    }
    None
}

/// 校验目标路径严格位于项目根目录内（防路径穿越）。
///
/// 先拒绝含 `..` 组件的原始路径（词法防护），再用 `canonicalize` 解析符号链接
/// 后做真实路径比较（语义防护），双保险避免 `root/../outside` 绕过 `starts_with`。
async fn ensure_within_project(root: &Path, target: &Path) -> AppResult<()> {
    reject_parent_dir_components(target)?;
    // 语义防护：canonicalize 后比较真实路径
    let canon_root =
        dunce::canonicalize(root).map_err(|_| AppError::internal("项目根目录无法解析"))?;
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

/// POST /projects/:id/file —— 在项目根内新建文件或目录。
///
/// 父目录可以不存在（逐级创建），因此用「最近存在祖先 canonicalize」做语义校验，
/// 而非要求父目录已存在。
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
    let raw_target = root.join(&body.path);
    reject_parent_dir_components(&raw_target)?;
    // 关键目录保护（与 delete_file/rename_file 同一名单）：禁止在 .git/.idea/.hg/.svn
    // 内创建文件。否则可先 create 空的 `.git/hooks/pre-commit`，再经 PUT /vfs/.../file
    // 写入脚本内容，随后 commit 即触发执行（任意代码执行）；`.git/index.lock`
    // 亦会造成 stage 恒 409 INDEX_LOCKED。
    if let Some(protected) = protected_dir_in(&root, &raw_target) {
        return Err(AppError::bad_request(format!(
            "不能在关键目录内创建: {protected}"
        )));
    }
    // 目标已存在 → 400（先于 canonicalize；避免已存在目标经 strip_prefix 得到空
    // remainder，join 后变成带尾分隔符的非法路径）
    if raw_target.exists() {
        return Err(AppError::bad_request("文件或目录已存在"));
    }
    // 新建目标不存在——用最近存在祖先做 canonicalize 语义校验（允许逐级创建父目录）
    let ancestor = nearest_existing_ancestor(&raw_target)
        .ok_or_else(|| AppError::bad_request("目标路径无法解析"))?;
    let canon_root =
        dunce::canonicalize(&root).map_err(|_| AppError::internal("项目根目录无法解析"))?;
    let canon_ancestor =
        dunce::canonicalize(&ancestor).map_err(|_| AppError::bad_request("目标路径无法解析"))?;
    if !canon_ancestor.starts_with(&canon_root) {
        return Err(AppError::bad_request("路径超出项目根目录"));
    }
    // 相对已存在祖先的剩余路径片段（均不含 `..`，已在上方拦截；此处非空）
    let remainder = raw_target
        .strip_prefix(&ancestor)
        .map_err(|_| AppError::bad_request("目标路径无法解析"))?;
    let target = canon_ancestor.join(remainder);
    // 链接绕过防护：词法检查看不到 junction/符号链接（`link -> .git`）。
    // target 已由 canonical 祖先 + 非链接剩余片段组合而成，此处再查一次即可。
    if let Some(protected) = protected_dir_in(&canon_root, &target) {
        return Err(AppError::bad_request(format!(
            "不能在关键目录内创建: {protected}"
        )));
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
    Ok(Json(
        serde_json::json!({ "created": true, "path": body.path }),
    ))
}

/// DELETE /projects/:id/file —— 删除项目根内的文件或目录。
async fn delete_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<FileOpRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let root = resolve_project_root(&state, &id).await?;
    let target = root.join(&body.path);
    // 词法防护先行（不依赖目标是否存在）
    reject_parent_dir_components(&target)?;
    // 关键目录保护——拒绝删除 .git/.idea/.hg/.svn 等版本控制/IDE 元数据目录，
    // 避免前端 DELETE /projects/:id/file body {path: ".git"} 一键摧毁仓库。
    // 必须**逐段**比对相对路径组件（而非仅 file_name）：`.git/objects`、
    // `.git/refs`、`.idea/modules.toml` 等嵌套路径同样会摧毁仓库/IDE 配置。
    if let Some(protected) = protected_dir_in(&root, &target) {
        return Err(AppError::bad_request(format!(
            "不能删除关键目录: {protected}"
        )));
    }
    // 目标不存在 → 404（先于语义校验，避免「不存在」被误报为 400 越界）
    if !target.exists() {
        return Err(AppError::not_found("文件或目录不存在"));
    }
    // 语义防护：canonicalize 后确认目标位于项目根内且不是项目根本身
    ensure_within_project(&root, &target).await?;
    // 链接绕过防护：上一步的词法比对看不到 junction/符号链接（`link -> .git`）。
    // canonicalize 解析到真实目标后再查一次保护名单。
    let canon_root =
        dunce::canonicalize(&root).map_err(|_| AppError::internal("项目根目录无法解析"))?;
    let canon_target = dunce::canonicalize(&target)
        .map_err(|_| AppError::bad_request("目标路径无法解析或不存在"))?;
    if let Some(protected) = protected_dir_in(&canon_root, &canon_target) {
        return Err(AppError::bad_request(format!(
            "不能删除关键目录: {protected}"
        )));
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
    Ok(Json(
        serde_json::json!({ "deleted": true, "path": body.path }),
    ))
}

/// POST /projects/:id/file/rename —— 重命名项目根内的文件或目录。
async fn rename_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RenameRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let root = resolve_project_root(&state, &id).await?;
    let old_path = root.join(&body.old_path);
    // 关键目录保护（与 delete_file 同一名单、同一逐段比对）：重命名 `.git` 会让
    // 仓库瞬间不可用，与删除同等破坏性。
    if let Some(protected) = protected_dir_in(&root, &old_path) {
        return Err(AppError::bad_request(format!(
            "不能重命名关键目录: {protected}"
        )));
    }
    ensure_within_project(&root, &old_path).await?;
    // 链接绕过防护：词法检查看不到 junction/符号链接（`link -> .git`）
    let canon_root =
        dunce::canonicalize(&root).map_err(|_| AppError::internal("项目根目录无法解析"))?;
    let canon_old = dunce::canonicalize(&old_path)
        .map_err(|_| AppError::bad_request("目标路径无法解析或不存在"))?;
    if let Some(protected) = protected_dir_in(&canon_root, &canon_old) {
        return Err(AppError::bad_request(format!(
            "不能重命名关键目录: {protected}"
        )));
    }
    // 新名称不得含路径分隔符、不得为 `..`
    let new_name_invalid = body.new_name.contains('/')
        || body.new_name.contains('\\')
        || body.new_name == ".."
        // `:` 仅在 Windows 上有 NTFS ADS 语义（`x::$INDEX_ALLOCATION` 会作用到
        // 同名真实目录/文件）；Unix 上 `foo:bar` 是合法文件名，不能一刀切拒绝。
        || (cfg!(windows) && body.new_name.contains(':'));
    if new_name_invalid {
        return Err(AppError::bad_request("新名称不能包含路径分隔符或 ':'"));
    }
    let parent = old_path.parent().unwrap_or(&root);
    let new_path = parent.join(&body.new_name);
    // 新名称已拒绝路径分隔符，且父目录在 root 内（已通过 ensure_within_project 校验），
    // 因此 new_path 天然在 root 内——无需再次校验
    // 同上：重命名到保护名单内的名称同样破坏仓库/IDE 配置。
    // 用 canonical 父目录（old_path 的父目录已解析链接）参与比对，防止经
    // junction 把条目移入真实 `.git` 内。
    let canon_parent = canon_old.parent().unwrap_or(&canon_root);
    let canon_new = canon_parent.join(&body.new_name);
    if let Some(protected) = protected_dir_in(&canon_root, &canon_new) {
        return Err(AppError::bad_request(format!(
            "不能重命名为关键目录: {protected}"
        )));
    }
    if new_path.exists() {
        return Err(AppError::bad_request("目标名称已存在"));
    }
    tokio::fs::rename(&old_path, &new_path)
        .await
        .map_err(|e| AppError::internal(format!("重命名失败: {e}")))?;
    Ok(Json(serde_json::json!({
        "renamed": true,
        "old_path": body.old_path,
        "new_name": body.new_name,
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
    let sub_clean =
        crate::sanitize_path(sub_path).map_err(|_| AppError::invalid_path("路径包含非法组件"))?;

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
        get_tree_status_map(&state, &git, &base_path, &id)
            .await
            .unwrap_or_default()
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

/// 获取文件树用的 git 状态映射（D5：优先复用 status cache）。
///
/// 优先从 `state.locks.guard(&id).cache` 读取（fresh 且未 dirty 时），
/// 从已缓存的 `StatusResponse` 分类列表构建 path→status 映射——兑现 brief D5
/// 「复用 state.locks 的 status cache」承诺，大仓库不每次 spawn git 进程，
/// 且树页面与状态页面看到同一时刻的 git status。
/// 缓存缺失/过期时回退轻量 `git status --porcelain=v1 -z` 解析。
///
/// 返回 (path→status 映射, untracked 路径集合)。
async fn get_tree_status_map(
    state: &AppState,
    git: &GitExecutor,
    root: &Path,
    id: &str,
) -> AppResult<(
    std::collections::HashMap<String, String>,
    std::collections::HashSet<String>,
)> {
    // 优先复用 repo_status 的 status cache（与状态页面共享 TTL + dirty 标记）
    let guard = state.locks.guard(id).await;
    let cached = {
        let cache = guard.cache.read().await;
        match cache.as_ref() {
            Some(entry) if entry.at.elapsed() < STATUS_CACHE_TTL && !entry.dirty => {
                Some(entry.result.clone())
            }
            _ => None,
        }
    };

    let (status_map, untracked_paths) = match cached.as_deref() {
        Some(Ok(status)) => status_response_to_map(status),
        _ => {
            // 缓存缺失/过期：轻量 porcelain 解析（不跑 binary 检测/分支解析）
            let output = git.run_porcelain_status(root).await?;
            let status_map = crate::project::tree::parse_porcelain_status(&output);
            let untracked_paths: std::collections::HashSet<String> = status_map
                .iter()
                .filter(|(_, s)| s == &"untracked")
                .map(|(k, _)| k.clone())
                .collect();
            (status_map, untracked_paths)
        }
    };

    Ok((status_map, untracked_paths))
}

/// 从 `StatusResponse` 的分类列表构建 path→status 映射。
///
/// 优先级：conflicted > staged > unstaged > untracked（与 xy_to_status 的
/// index 优先语义一致：MM 场景归 staged）。路径分隔符归一化为 `/`。
fn status_response_to_map(
    status: &crate::model::StatusResponse,
) -> (
    std::collections::HashMap<String, String>,
    std::collections::HashSet<String>,
) {
    let mut map = std::collections::HashMap::new();
    for e in &status.conflicted {
        map.insert(norm_path(&e.path), "conflicted".to_string());
    }
    for e in &status.staged {
        map.insert(norm_path(&e.path), "staged".to_string());
    }
    for e in &status.unstaged {
        map.entry(norm_path(&e.path))
            .or_insert_with(|| "unstaged".to_string());
    }
    let mut untracked_paths = std::collections::HashSet::new();
    for e in &status.untracked {
        let p = norm_path(&e.path);
        map.insert(p.clone(), "untracked".to_string());
        untracked_paths.insert(p);
    }
    (map, untracked_paths)
}

/// 路径分隔符归一化为 `/`（前端路径一致）。
fn norm_path(p: &str) -> String {
    p.replace('\\', "/")
}

async fn get_view_state(
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    // 审计 R7：view-states 目录随 config_dir() 派生（不再硬编码 ~/.heimdall）
    let path = crate::config::AppConfig::view_states_dir().join(format!("{id}.json"));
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
    // 审计 R7：视图状态目录随 config_dir() 派生
    let dir = crate::config::AppConfig::view_states_dir();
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

// ---- ui ----
//
// 审计 F1-01（窗口边界"写而不读"）结论：本应用是**浏览器页签**形态，
// 后端无法设置浏览器窗口的尺寸/位置（无 SetWindowPos / WebView2 句柄），
// 因此"重启后窗口大小位置保持"在 Web 形态下是 **N/A**，不是待实现功能。
//
// 决策（审计建议 a）：保留 `GET/PUT /api/ui/window-bounds` 端点（既有前端与
// E2E 依赖，删除会破坏契约），但**移除误导性语义**——它是"UI 状态持久化 +
// 诊断回读"，不是"窗口控制"。前端 `persistBounds`/启动恢复代码由 UI 修复员
// 按同一结论删除或改标注；后端不新增任何"读取并应用窗口尺寸"的伪实现。
//
// 持久化路径随 config_dir() 派生（审计 R7），测试实例不再污染真实用户目录。

async fn get_window_bounds(
    // 提取器需保留（路由/类型契约），GET 只读操作无需 state——见 check_host 注释
    State(_state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, AppError> {
    // GET 读操作——Host 校验防 DNS rebinding（CSRF 仅写端点需要，见 save_window_bounds）
    check_host(&headers)?;
    let path = crate::config::AppConfig::ui_config_path();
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
    let path = crate::config::AppConfig::ui_config_path();
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|e| AppError::internal(format!("创建 UI 配置目录失败: {e}")))?;
    }
    let incoming: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| AppError::bad_request("窗口边界不是合法 JSON"))?;
    let Some(incoming_obj) = incoming.as_object() else {
        return Err(AppError::bad_request("窗口边界必须是 JSON 对象"));
    };
    // 顶层键合并（而非整文件覆盖）：同一 ui-config.json 未来可能承载多类 UI 状态，
    // 不同写入方不应互相清空对方的键。读失败/损坏 → 视为空对象重建。
    let mut merged = match tokio::fs::read_to_string(&path).await {
        Ok(s) => serde_json::from_str::<serde_json::Value>(&s)
            .ok()
            .filter(|v| v.is_object())
            .unwrap_or_else(|| serde_json::json!({})),
        Err(_) => serde_json::json!({}),
    };
    if let Some(dst) = merged.as_object_mut() {
        for (k, v) in incoming_obj {
            dst.insert(k.clone(), v.clone());
        }
    }
    // 合并后上限（防止反复 PUT 累积超大 UI 状态）
    const UI_STATE_MAX_BYTES: usize = 64 * 1024;
    let serialized =
        serde_json::to_vec_pretty(&merged).map_err(|_| AppError::internal("序列化 UI 状态失败"))?;
    if serialized.len() > UI_STATE_MAX_BYTES {
        return Err(AppError::bad_request("UI 状态数据过大"));
    }
    tokio::fs::write(&path, serialized)
        .await
        .map_err(|_| AppError::internal("保存窗口边界失败"))?;
    Ok(Json(serde_json::json!({ "saved": true })))
}

// ---- events（审计 R6：VFS 变更事件出口）----

/// `GET /api/events`——VFS 变更事件 SSE 流。
///
/// 契约（前端待接点，见报告）：`event: change` + JSON
/// `{seq, project_key, kind, path}`；`kind ∈ create|modify|remove|rename`，
/// `path` 为相对项目根的 `/` 归一化路径（目录级事件可能为空串，前端忽略或整树刷新），
/// `project_key` 为 VFS 分区键（`config::project_key(project_root)` 路径派生，
/// 不是 `/api/projects` 的 hash id；单项目打开场景可忽略）。
///
/// 设计要点：
/// - **心跳**：`KeepAlive` 每 15s 发送注释行（`: heartbeat`），代理/浏览器不会因空闲断流；
/// - **断开清理**：客户端断开 → 响应 future 被 drop → 广播 receiver 释放，
///   无额外任务/句柄泄漏（`receiver_count()` 可观测）；
/// - **不阻塞 current_thread**：全是 async 等待，无同步 IO；
/// - **滞后处理**：慢客户端返回 `lagged` 事件（带 missed 计数 + 当前 seq），
///   前端应据此全量刷新，而不是丢事件后继续增量。
async fn events_sse(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<
    Sse<impl futures::stream::Stream<Item = Result<Event, std::convert::Infallible>>>,
    AppError,
> {
    // 与其它 GET 端点一致的 Host 校验（防 DNS rebinding）。EventSource 同源请求天然带 Host。
    check_host(&headers)?;
    let mut rx = state.vfs_events.subscribe();
    let seq = state.change_seq.clone();
    let stream = async_stream::stream! {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    let data = serde_json::to_string(&ev).unwrap_or_else(|_| "{}".to_string());
                    yield Ok(Event::default().event("change").data(data));
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(missed)) => {
                    let data = serde_json::json!({
                        "missed": missed,
                        "seq": seq.load(std::sync::atomic::Ordering::SeqCst),
                    })
                    .to_string();
                    yield Ok(Event::default().event("lagged").data(data));
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    };
    Ok(Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("heartbeat"),
    ))
}

/// `GET /api/events/seq`——轮询降级方案 + 可观测性。
///
/// 前端若不便使用 SSE，可轮询此端点比对 `seq`；`subscribers` 暴露当前 SSE 连接数
/// （用于验证"断开清理"：客户端断开后应回落）。
async fn events_seq(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "seq": state.change_seq.load(std::sync::atomic::Ordering::SeqCst),
        "subscribers": state.vfs_events.receiver_count(),
    }))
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
///
/// 3.5.1：`pub(crate)` 供 `github_api.rs` 复用（GitHub 端点同样只认项目 id）。
pub(crate) async fn resolve_project_root(state: &AppState, id: &str) -> AppResult<PathBuf> {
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
///
/// 审计 F6-01：请求体新增可选 `bom` / `eol` 覆盖字段：
/// - 省略 → 从磁盘现有文件检测 BOM/行尾并**原样写回**（CRLF 文件不再被整文件改成 LF）；
/// - `eol: "lf" | "crlf"` → 用户显式切换行尾（此时才转换）；
/// - `bom: true|false` → 用户显式切换 BOM。
#[derive(Debug, Deserialize)]
struct VfsFilePutReq {
    content: String,
    #[serde(default)]
    bom: Option<bool>,
    #[serde(default)]
    eol: Option<String>,
}

async fn vfs_file_put(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Query(params): Query<VfsFileQuery>,
    Json(req): Json<VfsFilePutReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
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
        return Err(AppError::bad_request(format!(
            "文件内容大小 {} 超过上限 {} 字节",
            req.content.len(),
            max_size
        )));
    }
    // 显式行尾覆盖：非法值直接 400（避免静默忽略导致"以为切换了但没生效"）。
    let eol_override = match req.eol.as_deref() {
        None => None,
        Some(s) => Some(
            crate::vfs::LineEnding::parse(s)
                .ok_or_else(|| AppError::bad_request("eol 只能是 lf / crlf / mixed"))?,
        ),
    };
    // 读取现有内容以保真 BOM/行尾。仅在合理大小内读取（编辑器本身 ≤1MiB 才可打开，
    // 这里给 4MiB 余量；超限则放弃保真、按显式/编辑器内容写，避免无界读）。
    let existing: Option<Vec<u8>> = if meta.len() <= 4 * 1024 * 1024 {
        std::fs::read(&abs).ok()
    } else {
        None
    };
    let bytes =
        crate::vfs::encode_text_for_save(&req.content, existing.as_deref(), req.bom, eol_override);
    let parent = abs
        .parent()
        .ok_or_else(|| AppError::invalid_path("路径无父目录"))?;
    let tmp_path = parent.join(format!(
        ".heimdall-tmp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&tmp_path, &bytes)
        .map_err(|e| AppError::internal(format!("写入临时文件失败: {e}")))?;
    // 审计 F6-04（同一保存路径）：rename 前继承原文件权限位，避免 0755 脚本
    // 保存后变 0644（git 会记录 mode 变更）。Windows 上仅保留只读属性语义。
    if let Err(e) = std::fs::set_permissions(&tmp_path, meta.permissions()) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::internal(format!("继承文件权限失败: {e}")));
    }
    if let Err(e) = std::fs::rename(&tmp_path, &abs) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::internal(format!("替换文件失败: {e}")));
    }
    state.vfs.refresh(&root, relative)?;
    Ok(Json(
        serde_json::json!({ "saved": true, "path": params.path }),
    ))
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

/// 收集项目下所有 GitRepository 的变更并**一次性**写入 ChangeListManager。
///
/// 审计 F2-08/F2-09 修复：原实现每个 repo 调一次 `update_changes`（整表 replace），
/// 多仓库项目只剩最后一个仓库的变更；子模块内部路径与父仓路径混在一层。
/// 现改为：循环内只收集并标注 `repo_id`/`root`，循环外 `merge_repo_changes`
/// 按 `(root, file, staged)` 去重后单次写入。
async fn collect_project_changes(
    state: &AppState,
    project_id: &str,
    git_ref: &dyn git_repo::GitCommandRunner,
) {
    let repo_infos: Vec<(String, PathBuf, Vec<(String, PathBuf)>)> = {
        let repos = state.git_repo_manager.list_repos(project_id);
        let mut infos = Vec::new();
        for repo_arc in &repos {
            let repo = repo_arc.lock().await;
            let mut subs = Vec::new();
            for sub in &repo.submodules {
                subs.push((sub.path.clone(), repo.root.join(&sub.path)));
            }
            infos.push((repo.id.clone(), repo.root.clone(), subs));
        }
        infos
    };
    if repo_infos.is_empty() {
        return;
    }
    let mut all: Vec<git_changes::Change> = Vec::new();
    for (repo_id, repo_root, submodule_roots) in &repo_infos {
        let provider = git_changes::ChangeProvider::new(state.git_stage_tracker.as_ref());
        match provider
            .get_changes(repo_id, git_ref, repo_root, submodule_roots)
            .await
        {
            Ok(changes) => {
                for mut change in changes {
                    // ChangeProvider 已标注；兜底兼容未来绕过 provider 的调用方。
                    if change.repo_id.is_none() {
                        change.repo_id = Some(repo_id.clone());
                    }
                    if change.root.is_none() {
                        change.root = Some(repo_root.to_string_lossy().to_string());
                    }
                    all.push(change);
                }
            }
            Err(e) => {
                // best-effort：ChangeProvider 失败不阻塞 status 响应。
                eprintln!(
                    "warning: ChangeProvider::get_changes 失败 (repo_id={}): {}（status 响应仍返回）",
                    repo_id, e
                );
            }
        }
    }
    let merged = git_changes::merge_repo_changes(all);
    // 用 project_id 作为 ChangeListManager key（与 register_project 一致）
    state
        .change_list_manager
        .update_changes(project_id, merged)
        .await;
}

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
    // 审计 F2-08/F2-09 + A14 性能：ChangeListManager 的聚合结果目前**没有读消费者**
    // （全仓只有 register/update/unregister），而 `collect_project_changes` 会再跑一轮
    // `git status --porcelain -z` + 子模块递归——在状态热路径上是纯开销（A14 实测
    // 929ms > 500ms 阈值的一部分）。因此改为**按需**：仅 `?include_changes=1` 时聚合，
    // 默认跳过；聚合逻辑本身（多仓合并/去重/子模块分桶）保留并有单测覆盖。
    let include_changes = params
        .get("include_changes")
        .map(|v| v == "true")
        .unwrap_or(false);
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
    // P2 修复（R4 审查 A2b）：force=true 时绕过 singleflight，始终启动新的 git status。
    // 原实现 force=true 绕过缓存读取但仍加入 singleflight，导致 openRepo 的 loadAll 启动的
    // singleflight 返回过期空结果时，A2 的 force=true 请求共享该过期结果。
    // 修复：force=true 时不加入 singleflight，直接执行 git status。
    let result = if force {
        let git = state.git_executor.clone();
        let _read = guard.rw_lock.read().await;
        let status_resp = git.status_with_branch(&root).await;
        status_resp
    } else {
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
        cell.get_or_init(|| async {
            let git = state.git_executor.clone();
            let _read = guard.rw_lock.read().await;
            let status_resp = git.status_with_branch(&root).await;
            // git-cmd-framework R2 修复（D7）：status_with_branch 完成后 drop 读锁，
            // 避免持读锁 await ChangeProvider::get_changes 子进程（可能 15s）阻塞写操作。
            // ChangeProvider 内部经 GitCommandRunner trait 的 run_utf8 信号量限流，
            // 不依赖外层读锁保护一致性（读锁主要保护 status_with_branch 期间不被写操作干扰）。
            drop(_read);

            status_resp
        })
        .await
        .clone()
    };
    // 审计 F2-08/F2-09：仅在显式请求时聚合（默认跳过，理由见上方
    // `include_changes` 注释——热路径上重复 git status 是 A14 的主要耗时来源）。
    if include_changes {
        if result.is_ok() {
            let git = state.git_executor.clone();
            use git_repo::GitCommandRunner;
            let git_ref: &dyn GitCommandRunner = git.as_ref();
            collect_project_changes(state.as_ref(), &id, git_ref).await;
        }
    }
    // 两条路径（force=true 直跑 / force=false singleflight）都需要更新缓存 + 清理 inflight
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

/// 3.4.4/3.4.20：分支列表。
///
/// 3.4.20 缓存：`(repo_id, refs_version)` 命中时直接返回（TTL 1s 兜底），
/// 未命中才执行一次 `for-each-ref` 拉取全部 scope，再按 `scope` 过滤。
async fn list_branches(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<(HeaderMap, Json<Vec<BranchInfo>>), AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = state.git_executor.clone();
    let scope = params.get("scope").map(|s| s.as_str()).unwrap_or("local");
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let version = crate::branch_cache::refs_version(&root);
    let mut headers = HeaderMap::new();
    if let Some(rows) = state.branch_cache.get(&id, version) {
        // 诊断头：前端/验收可断言「缓存是否真的命中」（不影响响应体契约）。
        headers.insert(
            "X-Branch-Cache",
            axum::http::HeaderValue::from_static("hit"),
        );
        return Ok((headers, Json(filter_branch_scope(&rows, scope))));
    }
    let rows = git.branches_all(&root).await?;
    // git 调用后再探测一次版本，避免把「读取期间发生的变化」缓存到旧版本键下。
    let version_after = crate::branch_cache::refs_version(&root);
    state.branch_cache.put(&id, version_after, rows.clone());
    headers.insert(
        "X-Branch-Cache",
        axum::http::HeaderValue::from_static("miss"),
    );
    Ok((headers, Json(filter_branch_scope(&rows, scope))))
}

/// 3.4.20：按 scope 过滤（local | remote | all），分支已按本地在前排序。
fn filter_branch_scope(rows: &[BranchInfo], scope: &str) -> Vec<BranchInfo> {
    match scope {
        "all" => rows.to_vec(),
        "remote" => rows
            .iter()
            .filter(|b| b.kind.as_deref() == Some("remote"))
            .cloned()
            .collect(),
        _ => rows
            .iter()
            .filter(|b| b.kind.as_deref() != Some("remote"))
            .cloned()
            .collect(),
    }
}

/// 3.4.4: POST /repos/:id/branches/rename { old, new }
async fn rename_branch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, AppError> {
    let old = req
        .get("old")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let new = req
        .get("new")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let result = git.branch_rename(&root, &old, &new).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    drop(_write);
    refresh_state_after_command(&state, &id, &root).await;
    Ok(Json(
        serde_json::json!({ "renamed": true, "old": old, "new": new }),
    ))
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
            req.track,
        )
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    state.branch_cache.invalidate(&id);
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
    if req.message.chars().count() > 5000 {
        return Err(AppError::bad_request("提交消息过长（上限 5000 字符）"));
    }
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let git_pre = state.git_executor.clone();
    // 3.4.3: Pre-check chain (conflicts / staged changes / in-progress op warnings).
    // 显式可测试的前置规则，错误码 PRE_CHECK_FAILED(409)。
    let status = git_pre.status(&root).await?;
    if !status.conflicted.is_empty() {
        return Err(AppError::pre_check_failed(format!(
            "存在 {} 个未解决的冲突文件，请先解决冲突",
            status.conflicted.len()
        )));
    }
    // detached HEAD 下任何提交都不可能成功：必须在「暂存区为空」等预检之前拒绝，
    // 否则返回 PRE_CHECK_FAILED 会掩盖真实原因（契约要求 DETACHED_HEAD，见 A34）。
    // 用 symbolic-ref 直接判定（与下方持锁后的二次校验同一口径），不依赖 status 缓存/解析分支。
    let detached_now = git_pre
        .run_utf8(&root, &["symbolic-ref", "--short", "HEAD"], false)
        .await
        .map(|o| !o.success || o.stdout.trim().is_empty() || o.stdout.trim() == "HEAD")
        .unwrap_or(false);
    if detached_now {
        return Err(AppError::detached_head(
            "当前处于 detached HEAD 状态，无法提交，请先切换到分支",
        ));
    }
    let amend = req.amend.unwrap_or(false);
    let mut warnings: Vec<String> = Vec::new();
    if !amend && req.fixup.is_none() {
        let staged = git_pre
            .run_utf8(&root, &["diff", "--cached", "--quiet"], false)
            .await?;
        // exit 0 => no staged changes; exit 1 => staged changes exist
        if staged.success {
            return Err(AppError::pre_check_failed(
                "暂存区为空：请先暂存要提交的文件",
            ));
        }
    }
    if let Some(op) = git_pre.op_in_progress(&root).await {
        warnings.push(format!(
            "{op} 进行中：本次提交将作为该操作的一部分（{}）",
            if amend { "amend" } else { "continue" }
        ));
    }

    // 3.4.12：签名配置校验（在持锁前完成，配置缺失时不占用写锁）。
    let sign = req.sign.unwrap_or(false);
    let mut signing_format: Option<String> = None;
    let mut signing_key: Option<String> = None;
    if sign {
        let cfg = crate::signing::read_cached(&state.signing_config_cache, git_pre.as_ref(), &root)
            .await?;
        let key = crate::signing::resolve_commit_key(&cfg, req.signing_key.as_deref())?;
        signing_format = Some(cfg.format.as_str().to_string());
        signing_key = Some(key);
    }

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

    let no_verify = req.no_verify.unwrap_or(false);
    let mut hooks_skipped = false;
    let mut hook_results: Vec<crate::hooks::HookRunResult> = Vec::new();
    let mut final_message = req.message.trim().to_string();

    // 3.4.12：自行执行 pre-commit / prepare-commit-msg / commit-msg；
    // fixup 提交由 git 原生处理 hook（保持既有行为）。
    let use_custom_hooks = !no_verify && req.fixup.is_none();
    let hook_outcome = if use_custom_hooks {
        let mut initial = req.message.trim().to_string();
        if let Some(desc) = req.description.as_deref().filter(|d| !d.trim().is_empty()) {
            initial.push_str("\n\n");
            initial.push_str(desc.trim());
        }
        match crate::hooks::run_commit_hooks(&git, &root, &initial, amend).await {
            Ok(outcome) => Some(outcome),
            Err(e) => {
                ip_lock.release().await;
                return Err(e);
            }
        }
    } else {
        if no_verify {
            hooks_skipped = true;
            // 审计要求：跳过 hooks 的行为可追溯（INFO 级，不记录提交内容）。
            tracing::info!(repo_id = %id, "用户显式跳过 Git Hooks（no_verify=true）");
        }
        None
    };
    let mut message_file: Option<PathBuf> = None;
    if let Some(outcome) = &hook_outcome {
        hook_results = outcome.results.clone();
        final_message = outcome.message.clone();
        match write_commit_message_file(&root, &final_message) {
            Ok(path) => message_file = Some(path),
            Err(e) => {
                ip_lock.release().await;
                return Err(e);
            }
        }
    }

    let spec = crate::git::CommitSpec {
        message: if message_file.is_some() {
            None
        } else {
            Some(req.message.trim())
        },
        message_file: message_file.as_deref(),
        description: if message_file.is_some() {
            None
        } else {
            req.description.as_deref()
        },
        amend,
        fixup: req.fixup.as_deref(),
        sign,
        signing_key: signing_key.as_deref(),
        signoff: req.signoff.unwrap_or(false),
        // 自定义 hook 已执行 → 让 git 跳过原生 hook，避免重复执行。
        no_verify: no_verify || hook_outcome.is_some(),
        // 3.5.3 Modal Commit：Author 覆盖（格式校验在 git::commit_spec 内统一执行）
        author: req.author.as_deref(),
    };
    let result = git.commit_spec(&root, &spec).await;
    ip_lock.release().await;
    if let Some(path) = message_file {
        let _ = std::fs::remove_file(&path);
    }
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
    Ok(Json(serde_json::json!({
        "committed": true,
        "warnings": warnings,
        "hooks": hook_results,
        "hooks_skipped": hooks_skipped,
        "message": final_message,
        "signed": sign,
        "signing_format": signing_format,
    })))
}

/// 3.4.12：把 hook 处理后的消息写入 gitdir 下的唯一临时文件（供 `git commit -F`）。
fn write_commit_message_file(root: &Path, message: &str) -> AppResult<PathBuf> {
    let gitdir = crate::git::worktree_gitdir(root).unwrap_or_else(|| root.join(".git"));
    std::fs::create_dir_all(&gitdir)
        .map_err(|e| AppError::internal(format!("创建 git 目录失败: {e}")))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = gitdir.join(format!(
        "HEIMDALL_COMMIT_FINAL_{}_{}",
        std::process::id(),
        nanos
    ));
    std::fs::write(&path, format!("{}\n", message.trim_end()))
        .map_err(|e| AppError::internal(format!("写入提交消息临时文件失败: {e}")))?;
    Ok(path)
}

/// 3.4.13：受保护分支列表（默认 main/master/release/*；可用
/// `HEIMDALL_PROTECTED_BRANCHES` 覆盖，逗号分隔）。
fn protected_branches() -> Vec<String> {
    std::env::var("HEIMDALL_PROTECTED_BRANCHES")
        .ok()
        .map(|raw| {
            raw.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| {
            vec![
                "main".to_string(),
                "master".to_string(),
                "release/*".to_string(),
            ]
        })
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
    // R3 独立验收 A16/A29：diff 端点显式拒绝绝对路径（sanitize_path 全局不拒绝，
    // 因为 open_project 需要接受绝对路径；此处按端点边界收紧）。
    if std::path::Path::new(&path).is_absolute() {
        return Err(AppError::invalid_path("path 必须是项目内相对路径"));
    }
    let full_path = root.join(&path);
    if full_path.exists() {
        crate::ensure_within(&root, &full_path)?;
    }
    let highlight = parse_highlight_policy(params.get("highlight"));
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    // 3.3.3：通过 DiffManager 调用算法层 + 缓存，向后兼容返回 DiffResponse
    let changes_only = params
        .get("mode")
        .map(|m| m == "changes-only")
        .unwrap_or(false);
    let result = if changes_only {
        state
            .diff_manager
            .diff_changes_only(&root, &path, highlight, false)
            .await?
    } else {
        state
            .diff_manager
            .diff_unstaged(&root, &path, highlight)
            .await?
    };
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
    // R3 独立验收 A16/A29：diff 端点显式拒绝绝对路径（sanitize_path 全局不拒绝，
    // 因为 open_project 需要接受绝对路径；此处按端点边界收紧）。
    if std::path::Path::new(&path).is_absolute() {
        return Err(AppError::invalid_path("path 必须是项目内相对路径"));
    }
    let full_path = root.join(&path);
    if full_path.exists() {
        crate::ensure_within(&root, &full_path)?;
    }
    let highlight = parse_highlight_policy(params.get("highlight"));
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    // 3.3.3：通过 DiffManager 调用算法层 + 缓存，向后兼容返回 DiffResponse
    let changes_only = params
        .get("mode")
        .map(|m| m == "changes-only")
        .unwrap_or(false);
    let result = if changes_only {
        state
            .diff_manager
            .diff_changes_only(&root, &path, highlight, true)
            .await?
    } else {
        state
            .diff_manager
            .diff_staged(&root, &path, highlight)
            .await?
    };
    Ok(Json(result))
}

/// 多文件 DiffRequestChain 浏览（3.3.3 新增端点）。
///
/// 接收 `{ "paths": [...], "mode": "unstaged" | "staged", "highlight": "by_line" | ... }`，
/// 返回每个文件的 `DiffResponse` 列表。
/// R5 U3：GET /api/repos/:id/diff/stat
async fn diff_stat(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<crate::model::DiffStatResponse>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let status = state.git_executor.status(&root).await?;
    let untracked: Vec<String> = status.untracked.iter().map(|e| e.path.clone()).collect();
    let entries = state.diff_manager.diff_stat(&root, &untracked).await?;
    let mut files = std::collections::HashMap::new();
    for entry in entries {
        files.insert(entry.path.clone(), entry);
    }
    Ok(Json(crate::model::DiffStatResponse { files }))
}

async fn diff_chain(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<DiffChainRequest>,
) -> Result<Json<Vec<DiffResponse>>, AppError> {
    // 写端点必须 CSRF + Host 校验
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_repo_root(&state, &id).await?;
    let paths = &body.paths;
    if paths.is_empty() {
        return Err(AppError::bad_request("paths 不能为空"));
    }
    // 路径遍历防护：任一 path 越界整体返回 400，不部分成功
    for path in paths {
        let _ = crate::sanitize_path(path)?;
        // R3 独立验收：chain 端点同样显式拒绝绝对路径
        if std::path::Path::new(path).is_absolute() {
            return Err(AppError::invalid_path("path 必须是项目内相对路径"));
        }
        let full_path = root.join(path);
        if full_path.exists() {
            crate::ensure_within(&root, &full_path)?;
        }
    }
    let mode = if body.mode.as_deref() == Some("staged") {
        "staged"
    } else {
        "unstaged"
    };
    let highlight = body
        .highlight
        .unwrap_or(crate::diff::HighlightPolicy::ByWord);
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let results = state
        .diff_manager
        .diff_chain(&root, paths, mode, highlight)
        .await?;
    Ok(Json(results))
}

/// commit vs parent 多文件 Diff（3.3.3 新增端点）。
///
/// 接收 commit SHA，返回 `Vec<DiffResponse>`（commit 与父 commit 的所有变更文件）。
/// 供下游 3.4.10 Git Diff 集成使用，前端本次不接入。
async fn diff_commit(
    State(state): State<Arc<AppState>>,
    AxumPath((id, sha)): AxumPath<(String, String)>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<DiffResponse>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    // SHA 校验：必须完整 commit hash（40 字符 SHA-1 或 64 字符 SHA-256）
    if !crate::diff::is_full_sha(&sha) {
        return Err(AppError::bad_request(format!(
            "sha 必须为完整 commit hash（40 或 64 位十六进制）: {}",
            sha
        )));
    }
    let parent = params.get("parent").cloned();
    if let Some(p) = &parent {
        if !crate::diff::is_full_sha(p) {
            return Err(AppError::bad_request(format!(
                "parent 必须为完整 commit hash（40 或 64 位十六进制）: {}",
                p
            )));
        }
    }
    let highlight = parse_highlight_policy(params.get("highlight"));
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let results = state
        .diff_manager
        .diff_commit(&root, &sha, parent.as_deref(), highlight)
        .await?;
    Ok(Json(results))
}

/// 文本对比（提案 3.5「Compare with Clipboard」+ 三方合并的后端支持）。
///
/// 不依赖 git 仓库内容，纯算法层调用：
/// - 2-way（`text1` + `text2`）→ `DiffManager::compare_texts`（经 `DiffContent` 抽象）
/// - 3-way（额外传 `base`）→ `DiffManager::three_way`
async fn diff_texts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<DiffTextsRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    // P3-C：校验 :id 对应已打开项目（避免任意 id 触发计算）
    let _root = resolve_repo_root(&state, &id).await?;
    let policy = match body.policy.as_deref() {
        Some("trim_whitespaces") => crate::diff::ComparisonPolicy::TrimWhitespaces,
        Some("ignore_whitespaces") => crate::diff::ComparisonPolicy::IgnoreWhitespaces,
        _ => crate::diff::ComparisonPolicy::Default,
    };
    // 三方合并模式（base 提供时）
    if let Some(base) = body.base.as_deref() {
        let blocks = state
            .diff_manager
            .three_way(base, &body.text1, &body.text2, policy)?;
        return Ok(Json(serde_json::json!({ "blocks": blocks })));
    }
    // 两方对比：经 DiffContent 抽象（File/Document/Empty 语义）
    use crate::diff::{ContentRevision, DiffContent};
    if body.mode.as_deref() == Some("revisions") {
        // ContentRevision 路径（版本化内容，含 SHA）——供 3.4.10 Git Diff 集成复用
        let left = ContentRevision::ByteBacked {
            path: std::path::PathBuf::from(body.path1.as_deref().unwrap_or("left")),
            sha: body.sha1.clone().unwrap_or_default(),
            bytes: std::sync::Arc::new(body.text1.into_bytes()),
        };
        let right = ContentRevision::ByteBacked {
            path: std::path::PathBuf::from(body.path2.as_deref().unwrap_or("right")),
            sha: body.sha2.clone().unwrap_or_default(),
            bytes: std::sync::Arc::new(body.text2.into_bytes()),
        };
        let fragments = state
            .diff_manager
            .compare_revisions(&left, &right, policy)?;
        return Ok(Json(serde_json::json!({ "fragments": fragments })));
    }
    let left = DiffContent::Document {
        bytes: std::sync::Arc::new(body.text1.into_bytes()),
        charset: "utf-8".to_string(),
        has_bom: false,
        highlight_file: None,
    };
    let right = DiffContent::Document {
        bytes: std::sync::Arc::new(body.text2.into_bytes()),
        charset: "utf-8".to_string(),
        has_bom: false,
        highlight_file: None,
    };
    let fragments = state.diff_manager.compare_contents(&left, &right, policy)?;
    Ok(Json(serde_json::json!({ "fragments": fragments })))
}

/// POST /diff/texts 请求体。
#[derive(Debug, serde::Deserialize)]
struct DiffTextsRequest {
    text1: String,
    text2: String,
    /// 可选：三方合并的 base 内容（提供时走 three_way 模式）
    #[serde(default)]
    base: Option<String>,
    /// 可选：`revisions` 时走 ContentRevision 抽象（含 SHA 的版本化内容）
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    path1: Option<String>,
    #[serde(default)]
    path2: Option<String>,
    #[serde(default)]
    sha1: Option<String>,
    #[serde(default)]
    sha2: Option<String>,
    #[serde(default)]
    policy: Option<String>,
}

/// 缓存命中统计（P0-1：供 E2E 观测真实缓存命中率，spec A20）。
///
/// P2-C：校验 repo 存在（不存在的 id 返回 404），避免任意 id 都能读到统计。
async fn diff_cache_stats(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let _root = resolve_repo_root(&state, &id).await?;
    let stats = state.diff_manager.cache_stats();
    Ok(Json(serde_json::json!({
        "hits": stats.hits,
        "misses": stats.misses,
        "hit_rate": stats.hit_rate(),
        // E2E 鉴别力锚点：diff_commit 生成路径计数（算法层 vs git 回退）
        "algo_path": stats.algo_path,
        "git_fallback": stats.git_fallback,
    })))
}

/// 解析 highlight query 参数为 HighlightPolicy（缺省 ByWord）。
fn parse_highlight_policy(value: Option<&String>) -> crate::diff::HighlightPolicy {
    match value.map(String::as_str) {
        Some("by_line") => crate::diff::HighlightPolicy::ByLine,
        Some("by_word") => crate::diff::HighlightPolicy::ByWord,
        Some("by_char") => crate::diff::HighlightPolicy::ByChar,
        Some("none") => crate::diff::HighlightPolicy::DoNotHighlight,
        _ => crate::diff::HighlightPolicy::ByWord,
    }
}

/// POST /diff/chain 请求体。
#[derive(Debug, serde::Deserialize)]
struct DiffChainRequest {
    paths: Vec<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    highlight: Option<crate::diff::HighlightPolicy>,
}

async fn log(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<impl IntoResponse, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let page: u32 = params.get("page").and_then(|v| v.parse().ok()).unwrap_or(1);
    let per_page: u32 = params
        .get("per_page")
        .and_then(|v| v.parse().ok())
        .unwrap_or(50);
    let git = state.git_executor.clone();
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let commits = git.log(&root, page, per_page).await?;
    // 3.4.1 git4idea-cmd-framework：既有 /repos/:id/log 标记 deprecated，
    // 建议迁移到 /api/repositories/:repo_id/log（基于 GitRepository.current_head）
    let mut response = Json(commits).into_response();
    response
        .headers_mut()
        .insert("deprecation", "true".parse().unwrap());
    response
        .headers_mut()
        .insert("sunset", "v0.4.0".parse().unwrap());
    Ok(response)
}

async fn head(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<impl IntoResponse, AppError> {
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
    let body = serde_json::json!({
        "branch": if detached { None } else { Some(branch) },
        "hash": hash,
        "detached": detached,
        "merge_in_progress": crate::git::is_merge_or_rebase_in_progress(&root),
        "rebase_in_progress": crate::git::is_rebase_in_progress(&root),
        "op_in_progress": op_in_progress,
    });
    // 3.4.1 git4idea-cmd-framework：既有 /repos/:id/head 标记 deprecated，
    // 建议迁移到 /api/repositories/:repo_id/head（复用 GitRepository.current_branch/current_head）
    let mut response = Json(body).into_response();
    response
        .headers_mut()
        .insert("deprecation", "true".parse().unwrap());
    response
        .headers_mut()
        .insert("sunset", "v0.4.0".parse().unwrap());
    Ok(response)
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
    Json(req): Json<FetchReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let all = req.all.unwrap_or(false);
    let remote = req
        .remote
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "origin".to_string());
    if all
        && req
            .remote
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    {
        return Err(AppError::bad_request(
            "remote 与 all 互斥：全量拉取请只传 all=true",
        ));
    }
    let prune = req.prune.unwrap_or(false);
    let opts = crate::git::FetchOptions {
        remote: Some(remote.clone()),
        all,
        prune,
        refspec: req.refspec.clone(),
    };
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let project_path = root.to_string_lossy().replace('\\', "/");
    let result = git.fetch_opts_with_auth(&root, &opts, &project_path).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let updates = crate::auth::map_auth_failure(
        result,
        git.as_ref(),
        &root,
        &remote,
        req.auth_retry.unwrap_or(false),
    )
    .await?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
    let count = updates.len();
    Ok(Json(serde_json::json!({
        "fetched": updates,
        "count": count,
        "remote": remote,
        "all": all,
        "prune": prune,
    })))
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
    // 3.4.5: no explicit branch (or HEAD) -> pull the current upstream
    let use_upstream = req
        .branch
        .as_deref()
        .map(|b| b.is_empty() || b == "HEAD")
        .unwrap_or(true);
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
    let project_path = root.to_string_lossy().replace('\\', "/");
    let result = if use_upstream {
        git.pull_default(&root, req.strategy.as_deref(), &project_path)
            .await
    } else {
        git.pull_with_auth(
            &root,
            remote,
            branch,
            req.strategy.as_deref(),
            &project_path,
        )
        .await
    };
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    crate::auth::map_auth_failure(
        result,
        git.as_ref(),
        &root,
        remote,
        req.auth_retry.unwrap_or(false),
    )
    .await?;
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
    // 3.4.13：只允许 --force-with-lease（禁止裸 --force）。
    let force = req.force.unwrap_or(false);
    let force_with_lease = req.force_with_lease.unwrap_or(false);
    if force && !force_with_lease {
        return Err(AppError::force_not_allowed(
            "强制推送仅允许 --force-with-lease；请在确认框中选择「安全强制推送」",
        ));
    }
    // 受保护分支的强制推送必须显式确认（普通推送保持向后兼容）。
    if force_with_lease
        && crate::git::matches_protected_branch(&branch, &protected_branches())
        && req.confirm_force != Some(true)
    {
        return Err(AppError::confirm_required(format!(
            "分支 {branch} 受保护：强制推送会覆盖远程提交，请二次确认后重试"
        )));
    }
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
    let project_path = root.to_string_lossy().replace('\\', "/");
    let result = git
        .push_with_auth(&root, remote, &branch, force_with_lease, &project_path)
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let outcome = crate::auth::map_auth_failure(
        result,
        git.as_ref(),
        &root,
        remote,
        req.auth_retry.unwrap_or(false),
    )
    .await?;
    // P0-1 修复（D3 双保险）：关键命令后主动刷新 GitRepository 状态
    // R2 N-1 修复：refresh 移到写锁释放后，避免 await 6 个 git 子进程阻塞读端点
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
    Ok(Json(serde_json::json!({
        "pushed": true,
        "refs": outcome.refs,
        "ref_updates": outcome.ref_updates,
        "remote_messages": outcome.remote_messages,
        "pull_request_links": outcome.pull_request_links,
        "forced": outcome.forced,
    })))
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
    let squash = req.mode.as_deref() == Some("squash");
    Ok(Json(
        serde_json::json!({ "merged": true, "squash": squash }),
    ))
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
    let id = fsutil::project_id(&root);
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| root.to_string_lossy().to_string());
    // 3.2.4 配置中心化：init 与 open 一致填充 dot_idea
    let dot_idea = compute_dot_idea(state.as_ref(), &root).await;
    let project = ProjectInfo {
        id,
        path: root.to_string_lossy().to_string(),
        name: name.clone(),
        branch: None,
        clean: true,
        is_git_repo: true,
        last_opened: now_unix(),
        dot_idea,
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
        eprintln!(
            "Heimdall VFS: 启动监听器失败（项目 {}）: {:?}",
            project.id, e
        );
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
    let id = fsutil::project_id(&root);
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| root.to_string_lossy().to_string());
    // 3.2.4 配置中心化：init_standalone 与 open_project 一致填充 dot_idea
    let dot_idea = compute_dot_idea(state.as_ref(), &root).await;
    let project = ProjectInfo {
        id: id.clone(),
        path: root.to_string_lossy().to_string(),
        name: name.clone(),
        branch: None,
        clean: true,
        is_git_repo: true,
        last_opened: now_unix(),
        dot_idea,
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
        eprintln!(
            "Heimdall VFS: 启动监听器失败（项目 {}）: {:?}",
            project.id, e
        );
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
        Ok(Json(
            serde_json::json!({ "shutdown": true, "via": "tray_signal" }),
        ))
    }
    #[cfg(not(target_os = "windows"))]
    {
        // 非 Windows 平台：没有托盘，shutdown 信号无消费者——返回 not_supported。
        // 主要用于在 CI（Linux/macOS）上跑测试时该端点不被期待触发退出。
        let _ = state;
        let _ = headers;
        Ok(Json(
            serde_json::json!({ "shutdown": false, "reason": "no_tray_on_non_windows" }),
        ))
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
        .stash_push_opts(
            &root,
            req.message.as_deref(),
            req.include_untracked.unwrap_or(false),
            req.keep_index.unwrap_or(false),
        )
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "stashed": true })))
}

/// 3.4.8: clear all stash entries.
async fn clear_stash(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let result = git.stash_clear(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    Ok(Json(serde_json::json!({ "cleared": true })))
}

/// 3.4.6: continue merge after conflicts resolved.
async fn merge_continue_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let result = git.merge_continue(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    drop(_write);
    refresh_state_after_command(&state, &id, &root).await;
    Ok(Json(serde_json::json!({ "continued": true })))
}

/// 3.4.6: skip current rebase commit.
async fn rebase_skip_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let result = git.rebase_skip(&root).await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    drop(_write);
    refresh_state_after_command(&state, &id, &root).await;
    Ok(Json(serde_json::json!({ "skipped": true })))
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
    let id = fsutil::project_id(&target);
    let name = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| target.to_string_lossy().to_string());
    // 3.2.4 配置中心化：clone 与 open_project 一致填充 dot_idea
    let dot_idea = compute_dot_idea(state.as_ref(), &target).await;
    let project = ProjectInfo {
        id: id.clone(),
        path: target.to_string_lossy().to_string(),
        name: name.clone(),
        branch: None,
        clean: true,
        is_git_repo: true,
        last_opened: now_unix(),
        dot_idea,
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
        eprintln!(
            "Heimdall VFS: 启动监听器失败（项目 {}）: {:?}",
            project.id, e
        );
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
    let mut agent_cmd = tokio::process::Command::new("ssh-add"); // CREATE_NO_WINDOW set below (Windows cfg block)
    agent_cmd
        .args(["-L"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        // tokio::process::Command inherits std's CommandExt on Windows;
        // creation_flags is available without an explicit trait import.
        // 审计 G-05：复用 process::executor 的单一常量，不新增字面量副本。
        use crate::process::executor::CREATE_NO_WINDOW;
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

// ---- T0: 3.1.5 凭证管理 CRUD ----

/// 列出已存储的凭证条目（不含密码明文）。
async fn list_stored_credentials(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<crate::credential::CredentialEntry>>, AppError> {
    check_host(&headers)?;
    let entries = state
        .credential_store
        .list(crate::credential::CREDENTIAL_SERVICE);
    Ok(Json(entries))
}

/// 手动存储凭证。
#[derive(Debug, Clone, serde::Deserialize)]
struct StoreCredentialReq {
    account: String,
    username: String,
    password: String,
}

async fn store_credential(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<StoreCredentialReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    // SSH passphrase account 标准化：前端传 `ssh:key:<raw_path>`，
    // 后端用 sha256(path)[..16] 哈希后存储（与 ssh_account() 一致）
    let account = if let Some(key_path) = req.account.strip_prefix("ssh:key:") {
        crate::credential::CredentialStoreManager::ssh_account(key_path)
    } else {
        req.account.clone()
    };
    state
        .credential_store
        .set(
            crate::credential::CREDENTIAL_SERVICE,
            &account,
            &req.username,
            &req.password,
        )
        .map_err(|e| AppError::internal(format!("存储凭证失败: {e}")))?;
    Ok(Json(
        serde_json::json!({ "stored": true, "account": req.account }),
    ))
}

/// 获取指定凭证（含密码明文，仅供本地复制 passphrase 使用）。
async fn get_credential(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(account): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    match state
        .credential_store
        .get(crate::credential::CREDENTIAL_SERVICE, &account)
    {
        Some((username, password)) => Ok(Json(serde_json::json!({
            "account": account,
            "username": username,
            "password": password,
        }))),
        None => Err(AppError::not_found("凭证不存在")),
    }
}

/// 删除指定凭证。
async fn delete_credential(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(account): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    // Axum Path extractor 已自动解码 percent-encoded 路径段
    state
        .credential_store
        .delete(crate::credential::CREDENTIAL_SERVICE, &account)
        .map_err(|e| AppError::internal(format!("删除凭证失败: {e}")))?;
    Ok(Json(
        serde_json::json!({ "deleted": true, "account": account }),
    ))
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
    let annotated = req.annotated.unwrap_or(false);
    if annotated && req.message.as_deref().unwrap_or("").trim().is_empty() {
        return Err(AppError::bad_request("annotated Tag 必须提供 message"));
    }
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let git = state.git_executor.clone();
    let result = git
        .tag_create_opts(
            &root,
            req.name.trim(),
            req.r#ref.as_deref(),
            annotated,
            req.message.as_deref(),
        )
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
        apply_rebase_orientation(&mut content);
    }
    Ok(Json(content))
}

/// D-1 修复：rebase 场景下把 `ConflictContent` 整体换向。
///
/// 修复前只 swap 顶层 `ours`/`theirs`，`blocks` 仍按 stage2=ours 生成
/// → 用户按 UI「采纳 ours（被变基分支）」实际取到上游内容。
///
/// 这里同时：
/// 1. swap 顶层 ours/theirs
/// 2. swap 每个 block 的 ours/theirs 内容
/// 3. `resolution_side` 的 ours ↔ theirs 互换（Both/None 不变）
fn apply_rebase_orientation(content: &mut crate::model::ConflictContent) {
    std::mem::swap(&mut content.ours, &mut content.theirs);
    content.kind = format!("{}-rebase", content.kind);
    if let Some(blocks) = content.blocks.as_mut() {
        for b in blocks.iter_mut() {
            std::mem::swap(&mut b.ours, &mut b.theirs);
            b.resolution_side = match b.resolution_side.as_deref() {
                Some("ours") => Some("theirs".to_string()),
                Some("theirs") => Some("ours".to_string()),
                other => other.map(str::to_string),
            };
        }
    }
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
    let git = state.git_executor.clone();
    // Under a rebase the stage semantics are reversed: git stage 2 is the
    // upstream and stage 3 is the branch being rebased. get_conflict already
    // swaps the display (ours = rebased branch), so resolve must read the
    // matching stage: "ours" -> stage 3, "theirs" -> stage 2.
    let rebase_reversed = crate::git::is_rebase_in_progress(&root);

    // ---- D-2 修复：所有参数校验与内容读取都在获取进程间锁之前完成 ----
    // 修复前 5 处早退（缺选择/读 ours 失败/读 theirs 失败/未知选择/缺内容）
    // 均直接 return 而未 release，导致锁残留 240s、仓库不可写。
    // 现在：先算好待写入内容（含全部可能失败的 IO），成功后才持锁落盘。
    //
    // 同时 D-4：区分「接受删除」（内容为 None + remove_file=true）与正常写入。

    // Resolution paths (in priority order):
    // 1. `content` — full manual merge text, written as-is.
    // 2. `choices` with per-block entries `[{block, choice, manual?}]` —
    //    reconstruct the file from the conflict blocks + per-block choices.
    // 3. `choices` with a single `[{choice}]` (no `block` field) — legacy
    //    whole-file ours/theirs resolution.
    let mut remove_file = false;
    let content: String = if let Some(c) = req.content {
        c
    } else if let Some(choices) = req.choices {
        if choices.is_empty() {
            return Err(AppError::bad_request("缺少解决选择"));
        }
        // Detect per-block choices: entries contain a numeric `block` field.
        let has_block = choices
            .iter()
            .any(|c| c.get("block").and_then(|v| v.as_u64()).is_some());
        if has_block {
            // Per-block reconstruction. Read the current conflict versions
            // (with rebase swap applied) to obtain the blocks, then rebuild
            // the file by walking the blocks and applying each choice.
            let mut cv = git
                .conflict_versions(&root, &path)
                .await
                .map_err(|e| AppError::git_error(format!("读取冲突版本失败: {:?}", e)))?;
            if rebase_reversed {
                apply_rebase_orientation(&mut cv);
            }
            let blocks = cv
                .blocks
                .as_ref()
                .ok_or_else(|| AppError::conflict("冲突文件无行级块结构（可能为二进制）"))?;
            // D-3 修复：无块结构（已解决/非冲突文件）时拒绝，绝不写入空内容。
            if blocks.is_empty() {
                return Err(AppError::conflict(
                    "该文件当前无未解决冲突块（可能已解决或非冲突文件），拒绝重建以避免清空文件",
                ));
            }
            // Collect (block_index, choice, manual_text) tuples.
            let mut parsed: Vec<(usize, String, Option<String>)> = Vec::new();
            for entry in &choices {
                let block_idx = entry
                    .get("block")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| AppError::bad_request("choices 缺少 block 字段"))?
                    as usize;
                let choice = entry
                    .get("choice")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let manual = entry
                    .get("manual")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                parsed.push((block_idx, choice, manual));
            }
            let choice_names: Vec<String> = parsed.iter().map(|(_, c, _)| c.clone()).collect();
            let reconstructed = crate::git::reconstruct_from_choices(blocks, &parsed);
            // D-4b 修复：整文件被「接受删除」——所有块都选了删除侧且重建结果为空。
            // **必须区分「theirs 是 None（stage 缺失 = 真删除）」与「theirs 是 Some("")（stage
            // 存在但内容空 = 空文件）」**。修复前用 `is_empty()` 判断，导致 UU 空文件被误删。
            // 正确判据：`cv.theirs.is_none()` 表示 stage 3 不存在 → 真删除；
            // `cv.theirs == Some("")` 表示空文件 → 落盘 0 字节而非删除。
            let all_delete = !parsed.is_empty()
                && choice_names.iter().all(|c| c == "theirs")
                && reconstructed.is_empty();
            let theirs_stage_absent = cv.theirs.is_none();
            if all_delete && theirs_stage_absent {
                remove_file = true;
            }
            reconstructed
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
                        // 3.4.15 D-4 对称修复：stage 不存在 = 该侧删除了文件
                        // （DU/UD 的删除方向）→ 接受删除，而非报「无法读取 ours」。
                        remove_file = true;
                        String::new()
                    } else {
                        v.stdout
                    }
                }
                "theirs" => {
                    let stage = if rebase_reversed { 2 } else { 3 };
                    let v = git
                        .run_utf8(&root, &["show", &format!(":{stage}:{path}")], false)
                        .await?;
                    if !v.success {
                        // D-4 修复：stage 不存在（git show 返回非零）= 该侧删除了文件
                        // （UD/DU 的删除方向）→ 删除文件。
                        remove_file = true;
                        String::new()
                    } else {
                        // D-4b 修复：stage 存在但内容为空 = 该侧保留了空文件
                        // （UU 空文件场景）→ **不删除，落盘 0 字节文件**。
                        // 修复前误判为删除，导致用户「接受对方清空文件」反而丢掉文件。
                        v.stdout
                    }
                }
                _ => return Err(AppError::bad_request("未知的解决选择")),
            }
        }
    } else {
        return Err(AppError::bad_request("缺少解决内容"));
    };

    // ---- 到这里所有可能失败的校验/IO 已完成，才获取锁 ----
    let guard = state.locks.guard(&id).await;
    let _write_guard = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let result = if remove_file {
        git.conflict_resolve_delete(&root, &path).await
    } else {
        git.conflict_resolve(&root, &path, &content).await
    };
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
    let result = git
        .rebase_continue_with_queue(&root, Path::new(&git_dir))
        .await;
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
            Err(AppError::git_error(format!(
                "git rebase --continue 失败: {}",
                stderr.trim()
            )))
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
    state.branch_cache.invalidate(&id);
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

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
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
        return Err(AppError::merge_in_progress(format!(
            "{op} 操作进行中，不能执行 cherry-pick"
        )));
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

    // 3.4.14：先归一化顺序（旧→新），再逐个应用，以便返回已应用数量与冲突 commit。
    let ordered = match git.order_commits_old_to_new(&root, &req.commits).await {
        Ok(o) => o,
        Err(e) => {
            ip_lock.release().await;
            return Err(e);
        }
    };
    let total = ordered.len();
    let mut applied: Vec<String> = Vec::new();
    for hash in &ordered {
        let outcome = match git.cherry_pick_one(&root, hash).await {
            Ok(o) => o,
            Err(e) => {
                ip_lock.release().await;
                locks::mark_dirty(&state.locks, &id).await;
                return Err(e);
            }
        };
        if outcome.success {
            applied.push(hash.clone());
            continue;
        }
        let stderr = outcome.stderr.clone();
        let stdout = outcome.stdout.clone();
        let subject = git
            .run_utf8(&root, &["log", "-1", "--format=%s", hash], false)
            .await
            .ok()
            .filter(|o| o.success)
            .map(|o| o.stdout.trim().to_string())
            .unwrap_or_default();
        let extra = serde_json::json!({
            "applied": applied,
            "applied_count": applied.len(),
            "total": total,
            "conflict_at": { "hash": hash, "subject": subject },
        });
        ip_lock.release().await;
        locks::mark_dirty(&state.locks, &id).await;
        drop(_write_guard);
        refresh_state_after_command(&state, &id, &root).await;
        if stderr.contains("is now empty")
            || stderr.contains("nothing to commit")
            || stdout.contains("is now empty")
            || stdout.contains("nothing to commit")
        {
            return Err(AppError::empty_commit(format!(
                "第 {} 个 cherry-pick（{}）产生空提交，可跳过",
                applied.len() + 1,
                hash
            ))
            .with_extra(extra));
        }
        if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
            return Err(AppError::conflict(format!(
                "第 {} 个 cherry-pick（{}）产生冲突；已应用 {} 个",
                applied.len() + 1,
                hash,
                applied.len()
            ))
            .with_extra(extra));
        }
        return Err(
            AppError::git_error(format!("cherry-pick {} 失败: {}", hash, stderr.trim()))
                .with_extra(extra),
        );
    }
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    drop(_write_guard);
    refresh_state_after_command(&state, &id, &root).await;
    Ok(Json(serde_json::json!({
        "cherry_picked": true,
        "applied": applied,
        "applied_count": applied.len(),
        "total": total,
    })))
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
        if stderr.contains("is now empty")
            || stderr.contains("nothing to commit")
            || out.stdout.contains("is now empty")
            || out.stdout.contains("nothing to commit")
        {
            Err(AppError::empty_commit("cherry-pick 继续后为空提交，可跳过"))
        } else if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
            Err(AppError::conflict("cherry-pick 继续后再次产生冲突"))
        } else {
            Err(AppError::git_error(format!(
                "git cherry-pick --continue 失败: {}",
                stderr.trim()
            )))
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
        Err(AppError::git_error(format!(
            "git cherry-pick --skip 失败: {}",
            out.stderr.trim()
        )))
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
        return Err(AppError::merge_in_progress(format!(
            "{op} 操作进行中，不能执行 revert"
        )));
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
            return Err(AppError::root_commit(format!(
                "提交 {h} 是 root commit，不可 Revert"
            )));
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
        if stderr.contains("is now empty")
            || stderr.contains("nothing to commit")
            || out.stdout.contains("is now empty")
            || out.stdout.contains("nothing to commit")
        {
            Err(AppError::empty_commit("revert 产生空提交，可跳过"))
        } else if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
            Err(AppError::conflict("revert 产生冲突"))
        } else {
            Err(AppError::git_error(format!(
                "git revert 失败: {}",
                stderr.trim()
            )))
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
        if stderr.contains("is now empty")
            || stderr.contains("nothing to commit")
            || out.stdout.contains("is now empty")
            || out.stdout.contains("nothing to commit")
        {
            Err(AppError::empty_commit("revert 继续后为空提交，可跳过"))
        } else if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
            Err(AppError::conflict("revert 继续后再次产生冲突"))
        } else {
            Err(AppError::git_error(format!(
                "git revert --continue 失败: {}",
                stderr.trim()
            )))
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
        Err(AppError::git_error(format!(
            "git revert --skip 失败: {}",
            out.stderr.trim()
        )))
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
    Ok(Json(
        serde_json::json!({ "entries": entries, "upstream": upstream }),
    ))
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
        return Err(AppError::merge_in_progress(format!(
            "{op} 操作进行中，不能发起 rebase"
        )));
    }
    let mode = req.mode.as_deref().unwrap_or("interactive");
    if mode == "plain" {
        // 3.4.14：普通 rebase（无需 todo），自动 stash 保护工作区。
        let verify = git
            .run_utf8(
                &root,
                &[
                    "rev-parse",
                    "--verify",
                    &format!("{}^{{commit}}", req.upstream),
                ],
                false,
            )
            .await;
        match verify {
            Ok(o) if o.success => {}
            _ => {
                ip_lock.release().await;
                return Err(AppError::branch_not_found(format!(
                    "起点引用不存在: {}",
                    req.upstream
                )));
            }
        }
        let status = match git.status(&root).await {
            Ok(s) => s,
            Err(e) => {
                ip_lock.release().await;
                return Err(e);
            }
        };
        let dirty = !status.staged.is_empty()
            || !status.unstaged.is_empty()
            || !status.untracked.is_empty();
        let mut stashed = false;
        if dirty {
            let before = git.stash_list(&root).await.map(|v| v.len()).unwrap_or(0);
            if let Err(e) = git
                .stash_push_opts(
                    &root,
                    Some("heimdall: auto-stash before rebase"),
                    true,
                    false,
                )
                .await
            {
                ip_lock.release().await;
                return Err(AppError::git_error(format!(
                    "自动暂存工作区失败，已中止 rebase（未修改历史）: {}",
                    e.message()
                )));
            }
            let after = git.stash_list(&root).await.map(|v| v.len()).unwrap_or(0);
            if after <= before {
                ip_lock.release().await;
                return Err(AppError::git_error(
                    "自动暂存失败：未创建 stash 条目，已中止 rebase（未修改历史）",
                ));
            }
            stashed = true;
        }
        let result = git.rebase_plain(&root, &req.upstream).await;
        ip_lock.release().await;
        locks::mark_dirty(&state.locks, &id).await;
        let out = match result {
            Ok(o) => o,
            Err(e) => return Err(e),
        };
        if !out.success {
            let stderr = out.stderr;
            let extra = serde_json::json!({
                "stashed": stashed,
                "stash_ref": if stashed { Some("stash@{0}".to_string()) } else { None },
            });
            if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
                return Err(AppError::conflict("rebase 产生冲突").with_extra(extra));
            }
            return Err(
                AppError::git_error(format!("git rebase 失败: {}", stderr.trim()))
                    .with_extra(extra),
            );
        }
        // 成功：恢复自动 stash（若存在）；恢复冲突则保留 stash 并返回警告。
        let mut unstash = "none";
        let mut stash_ref: Option<String> = None;
        let mut warnings: Vec<String> = Vec::new();
        if stashed {
            match git.stash_pop(&root).await {
                Ok(()) => unstash = "restored",
                Err(_) => {
                    unstash = "conflict";
                    stash_ref = Some("stash@{0}".to_string());
                    warnings.push(
                        "rebase 成功，但自动恢复工作区变更时产生冲突；改动已保留在 stash@{0}"
                            .to_string(),
                    );
                }
            }
        }
        drop(_write_guard);
        refresh_state_after_command(&state, &id, &root).await;
        return Ok(Json(serde_json::json!({
            "rebased": true,
            "mode": "plain",
            "stashed": stashed,
            "unstash": unstash,
            "stash_ref": stash_ref,
            "warnings": warnings,
        })));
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
        } else if stderr.contains("cannot 'squash'") || stderr.contains("without a previous commit")
        {
            Err(AppError::bad_request("squash/fixup 前驱必须是 pick/reword"))
        } else {
            Err(AppError::git_error(format!(
                "git rebase -i 失败: {}",
                stderr.trim()
            )))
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
        .worktree_add(
            &root,
            &target,
            reference,
            new_branch,
            req.branch_name.as_deref(),
        )
        .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    let out = match result {
        Ok(o) => o,
        Err(e) => return Err(e),
    };
    if out.success {
        Ok(Json(
            serde_json::json!({ "created": true, "path": req.path }),
        ))
    } else {
        let stderr = out.stderr;
        if stderr.contains("already checked out") || stderr.contains("is already used by") {
            Err(AppError::branch_in_use("分支已在其他 worktree 检出"))
        } else {
            Err(AppError::git_error(format!(
                "git worktree add 失败: {}",
                stderr.trim()
            )))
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
    let path_str = params
        .get("path")
        .ok_or_else(|| AppError::bad_request("path 参数必填"))?;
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
            Err(AppError::worktree_locked(
                "该 worktree 已锁定，请先解锁或强制删除",
            ))
        } else if stderr.contains("Permission denied") || stderr.contains("unable to remove") {
            Err(AppError::conflict("删除失败，目录可能被其他程序占用"))
        } else {
            Err(AppError::git_error(format!(
                "git worktree remove 失败: {}",
                stderr.trim()
            )))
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
        Err(AppError::git_error(format!(
            "git worktree lock 失败: {}",
            out.stderr.trim()
        )))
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
        Err(AppError::git_error(format!(
            "git worktree unlock 失败: {}",
            out.stderr.trim()
        )))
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
        Err(AppError::git_error(format!(
            "git submodule update 失败: {}",
            out.stderr.trim()
        )))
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
    if !is_allowed_clone_url(&req.url) && !req.url.starts_with("./") && !req.url.starts_with("../")
    {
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
            Err(AppError::git_error(format!(
                "git submodule add 失败: {}",
                stderr.trim()
            )))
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
        return Err(AppError::bad_request(
            "远程名不合法（非空、无空格、不含 /、不以 - 开头）",
        ));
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
            Err(AppError::git_error(format!(
                "git remote add 失败: {}",
                stderr.trim()
            )))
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
            return Err(AppError::git_error(format!(
                "git remote set-url 失败: {}",
                out.stderr.trim()
            )));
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
            Err(AppError::git_error(format!(
                "git remote remove 失败: {}",
                stderr.trim()
            )))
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
            Err(AppError::git_error(format!(
                "git push 删除远程 tag 失败: {}",
                stderr.trim()
            )))
        }
    }
}

// ---- gitignore ----

/// 3.4.9: GET /repos/:id/file/history?path=&follow=1&limit=100
async fn file_history(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<crate::model::FileHistoryEntry>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let path = params.get("path").cloned().unwrap_or_default();
    if path.trim().is_empty() {
        return Err(AppError::bad_request("path 参数必填"));
    }
    let _ = crate::sanitize_path(&path)?;
    if std::path::Path::new(&path).is_absolute() {
        return Err(AppError::invalid_path("path 必须是项目内相对路径"));
    }
    let follow = params
        .get("follow")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(true);
    let limit = params
        .get("limit")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(100);
    let git = state.git_executor.clone();
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.file_history(&root, &path, follow, limit).await?))
}

/// 3.4.11/3.4.19: GET /repos/:id/gitignore/check?paths=a,b (verbose sources)
///
/// 3.4.19 扩展：每行增加 `tracked`（是否已被 Git 跟踪）与未忽略时的 `reason`
/// （命中 `!` 否定规则 / 未匹配任何规则）。GET 保留以兼容既有调用方；
/// 批量（1000 路径）建议用 POST 版本，避免 URL 长度上限。
async fn check_gitignore(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<serde_json::Value>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let raw = params.get("paths").cloned().unwrap_or_default();
    let paths = split_check_paths(&raw);
    run_gitignore_check(&state, &root, &id, paths).await
}

/// 3.4.19: POST /repos/:id/gitignore/check { paths: [...] } —— 批量检查。
async fn check_gitignore_batch(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<GitignoreCheckReq>,
) -> Result<Json<Vec<serde_json::Value>>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    run_gitignore_check(&state, &root, &id, req.paths).await
}

fn split_check_paths(raw: &str) -> Vec<String> {
    raw.split(|c: char| c == ',' || c.is_whitespace())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

async fn run_gitignore_check(
    state: &AppState,
    root: &Path,
    id: &str,
    paths: Vec<String>,
) -> Result<Json<Vec<serde_json::Value>>, AppError> {
    if paths.is_empty() {
        return Err(AppError::bad_request("paths 参数必填"));
    }
    if paths.len() > 1000 {
        return Err(AppError::bad_request("paths 数量上限 1000"));
    }
    for p in &paths {
        let _ = crate::sanitize_path(p)?;
        if std::path::Path::new(p).is_absolute() {
            return Err(AppError::invalid_path("paths 必须是项目内相对路径"));
        }
    }
    let git = state.git_executor.clone();
    let guard = state.locks.guard(id).await;
    let _read = guard.rw_lock.read().await;
    let mut rows = git.check_ignore(root, &paths).await?;
    // 性能：本机单个 git 子进程 170-250ms（Windows 实测），单文件检查必须只付一次 spawn。
    // 仅在存在「已忽略」行时才做 ls-files（tracked 提示只对已忽略文件有意义）；
    // 解释器不主动解析 core.excludesFile——用缓存窥视（peek）复用已知路径，
    // 未命中时只读本地 .gitignore/info-exclude，不额外 spawn。
    let any_ignored = rows
        .iter()
        .any(|r| r.get("ignored").and_then(|v| v.as_bool()).unwrap_or(false));
    let tracked = if any_ignored {
        git.tracked_paths(root, &paths).await.unwrap_or_default()
    } else {
        std::collections::HashSet::new()
    };
    let cache_key = root.to_string_lossy().to_string();
    let global = state.global_ignore_cache.peek(&cache_key);
    let mut explainer = crate::gitignore_mgr::IgnoreExplainer::new(root, global);
    for row in rows.iter_mut() {
        let path = row
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let normalized = path.replace('\\', "/");
        let ignored = row
            .get("ignored")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if let Some(obj) = row.as_object_mut() {
            obj.insert(
                "tracked".to_string(),
                serde_json::json!(tracked.contains(&normalized)),
            );
            if !ignored {
                obj.insert(
                    "reason".to_string(),
                    serde_json::json!(explainer.explain(&path, &[])),
                );
            }
        }
    }
    Ok(Json(rows))
}

/// 3.4.6: POST /projects/:id/update — pull every registered repo (Update Project).
async fn update_project(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let repo_infos: Vec<(String, std::path::PathBuf)> = {
        let repos = state.git_repo_manager.list_repos(&id);
        let mut out = Vec::new();
        for repo_arc in &repos {
            let repo = repo_arc.lock().await;
            out.push((repo.id.clone(), repo.root.clone()));
        }
        out
    };
    if repo_infos.is_empty() {
        return Err(AppError::not_found("项目未打开或没有 Git 仓库"));
    }
    let git = state.git_executor.clone();
    let mut results: Vec<serde_json::Value> = Vec::new();
    let mut failed = 0usize;
    for (repo_id, root) in &repo_infos {
        // M-3（D-20261216-04）：update_project 走 pull_default 同样注入 remote 绑定
        let project_path = root.to_string_lossy().replace('\\', "/");
        match git.pull_default(root, None, &project_path).await {
            Ok(()) => results.push(serde_json::json!({ "repo_id": repo_id, "ok": true })),
            Err(e) => {
                failed += 1;
                results.push(serde_json::json!({
                    "repo_id": repo_id,
                    "ok": false,
                    "code": e.code(),
                    "message": e.message(),
                }));
            }
        }
    }
    locks::mark_dirty(&state.locks, &id).await;
    Ok(Json(serde_json::json!({
        "updated": results,
        "total": repo_infos.len(),
        "failed": failed,
    })))
}

/// 3.4.19：解析 ignore 目标路径（root | info-exclude | global）。
///
/// 返回值第二项是稳定标签，供前端/测试断言目标（`gitignore` / `info-exclude` / `global`）。
async fn resolve_gitignore_path(
    state: &AppState,
    root: &Path,
    target: &str,
) -> AppResult<(std::path::PathBuf, &'static str)> {
    match target.trim() {
        "" | "root" | "gitignore" => Ok((root.join(".gitignore"), "gitignore")),
        "info-exclude" | "info/exclude" => {
            let gitdir = crate::git::worktree_gitdir(root).unwrap_or_else(|| root.join(".git"));
            Ok((gitdir.join("info").join("exclude"), "info-exclude"))
        }
        "global" => {
            // 3.4.19：core.excludesFile（未配置时回退平台默认路径）。
            let info = crate::gitignore_mgr::resolve_global_ignore_cached(
                &state.global_ignore_cache,
                state.git_executor.as_ref(),
                root,
            )
            .await?;
            Ok((info.path, "global"))
        }
        other => Err(AppError::bad_request(format!(
            "target 仅允许 root / info-exclude / global，收到: {other}"
        ))),
    }
}

async fn get_gitignore(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let target = params.get("target").map(|s| s.as_str()).unwrap_or("");
    let (path, label) = resolve_gitignore_path(&state, &root, target).await?;
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    Ok(Json(serde_json::json!({
        "content": content,
        "target": label,
        "path": path.to_string_lossy(),
    })))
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
    let (path, label) = resolve_gitignore_path(&state, &root, target).await?;
    crate::gitignore_mgr::write_atomic(&path, &req.content)?;
    locks::mark_dirty(&state.locks, &id).await;
    Ok(Json(serde_json::json!({
        "written": true,
        "target": label,
        "path": path.to_string_lossy(),
    })))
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
    // 3.4.11: target selection (root .gitignore | .git/info/exclude | subdir)
    let target = req.target.as_deref().unwrap_or("root").trim();
    let (path, parent): (std::path::PathBuf, Option<std::path::PathBuf>) =
        if target == "info-exclude" || target == "info/exclude" {
            let gitdir = crate::git::worktree_gitdir(&root).unwrap_or_else(|| root.join(".git"));
            (
                gitdir.join("info").join("exclude"),
                Some(gitdir.join("info")),
            )
        } else if target == "global" {
            // 3.4.19：全局 ignore（core.excludesFile / 平台默认路径）。
            let info = crate::gitignore_mgr::resolve_global_ignore_cached(
                &state.global_ignore_cache,
                state.git_executor.as_ref(),
                &root,
            )
            .await?;
            (info.path, None)
        } else if target.is_empty() || target == "root" {
            (root.join(".gitignore"), None)
        } else {
            let _ = crate::sanitize_path(target)?;
            if std::path::Path::new(target).is_absolute() {
                return Err(AppError::invalid_path("target 必须是项目内相对目录"));
            }
            let dir = root.join(target);
            (dir.join(".gitignore"), Some(dir))
        };
    if let Some(dir) = parent {
        std::fs::create_dir_all(&dir)
            .map_err(|e| AppError::internal(format!("创建目录失败: {e}")))?;
    }
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    // Detect existing line ending style.
    let eol = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut out = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') && !existing.ends_with('\r') {
        out.push_str(&existing);
        out.push_str(eol);
    } else {
        out.push_str(&existing);
    }
    let mut existing_lines: std::collections::HashSet<String> =
        existing.lines().map(|l| l.trim_end().to_string()).collect();
    let mut added = 0usize;
    let mut skipped = 0usize;
    for rule in &req.rules {
        let rule_trimmed = rule.trim_end();
        if rule_trimmed.is_empty() {
            continue;
        }
        // Dedupe both against the existing file and within this request.
        if existing_lines.contains(rule_trimmed) {
            skipped += 1;
            continue;
        }
        existing_lines.insert(rule_trimmed.to_string());
        out.push_str(rule_trimmed);
        out.push_str(eol);
        added += 1;
    }
    if added > 0 {
        crate::gitignore_mgr::write_atomic(&path, &out)?;
    }
    // 3.4.19：已跟踪文件加进 .gitignore 不会生效，显式提示 `git rm --cached`。
    let tracked = tracked_rules(state.git_executor.as_ref(), &root, &req.rules).await;
    let hint = if tracked.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::json!({
            "code": "TRACKED_FILE_IGNORED",
            "message": "以下路径已被 Git 跟踪，忽略规则不会自动生效；如需忽略请先执行 git rm --cached <path>",
            "paths": tracked,
        })
    };
    locks::mark_dirty(&state.locks, &id).await;
    Ok(Json(serde_json::json!({
        "added": added > 0,
        "rules": added,
        "skipped": skipped,
        "target": target,
        "path": path.to_string_lossy(),
        "tracked": tracked,
        "hint": hint,
    })))
}

/// 3.4.19：判定规则中「已被 Git 跟踪」的路径（目录规则按前缀匹配）。
async fn tracked_rules(git: &GitExecutor, root: &Path, rules: &[String]) -> Vec<String> {
    let candidates: Vec<String> = rules
        .iter()
        .map(|r| {
            r.trim()
                .trim_start_matches('/')
                .trim_end_matches('/')
                .to_string()
        })
        .filter(|r| {
            !r.is_empty()
                && !r.starts_with('!')
                && !r.contains('*')
                && !r.contains('?')
                && !r.contains('[')
        })
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let Ok(set) = git.tracked_paths(root, &candidates).await else {
        return Vec::new();
    };
    rules
        .iter()
        .filter(|rule| {
            let c = rule
                .trim()
                .trim_start_matches('/')
                .trim_end_matches('/')
                .to_string();
            !c.is_empty()
                && !c.contains('*')
                && !c.contains('?')
                && set
                    .iter()
                    .any(|t| t == &c || t.starts_with(&format!("{c}/")))
        })
        .cloned()
        .collect()
}

/// 3.4.19: POST /repos/:id/gitignore/store-dir { enabled } —— 维护 Store Dir ignore。
///
/// 仅配置中心化模式（`store_project_settings_in_project_root=false`）有意义：
/// Store Dir 为 `<config_dir>/.idea/<project_key>/`，其内 `.gitignore` 用于避免
/// 用户误提交本地配置。生成幂等；项目根 `.gitignore` 已忽略 `.idea/` 时跳过。
async fn set_store_dir_gitignore(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<StoreDirIgnoreReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let centralized = !state.store_project_settings_in_project_root();
    if !centralized {
        return Err(AppError::bad_request(
            "仅配置中心化模式支持 Store Dir ignore（当前项目配置存储在项目根 .idea/）",
        ));
    }
    let config_dir = crate::config::AppConfig::config_dir();
    let desc = crate::project::store::ProjectStoreDescriptor::new(&root, false, &config_dir);
    let path = desc.dot_idea.join(".gitignore");
    if req.enabled {
        if crate::gitignore_mgr::root_ignores_idea(&root) {
            return Ok(Json(serde_json::json!({
                "enabled": true,
                "centralized": true,
                "created": false,
                "skipped": true,
                "added": 0,
                "path": path.to_string_lossy(),
                "ignored": crate::gitignore_mgr::STORE_DIR_RULES,
                "reason": "项目根 .gitignore 已忽略 .idea/，无需在 Store Dir 重复生成",
            })));
        }
        tokio::fs::create_dir_all(&desc.dot_idea)
            .await
            .map_err(|e| {
                AppError::internal(format!(
                    "创建 Store Dir 失败: {}: {e}",
                    desc.dot_idea.display()
                ))
            })?;
        let outcome = crate::gitignore_mgr::ensure_store_dir_ignore(&path)?;
        locks::mark_dirty(&state.locks, &id).await;
        return Ok(Json(serde_json::json!({
            "enabled": true,
            "centralized": true,
            "created": outcome.created,
            "skipped": outcome.added == 0,
            "added": outcome.added,
            "path": path.to_string_lossy(),
            "ignored": crate::gitignore_mgr::STORE_DIR_RULES,
        })));
    }
    let removed = crate::gitignore_mgr::remove_store_dir_ignore(&path)?;
    locks::mark_dirty(&state.locks, &id).await;
    Ok(Json(serde_json::json!({
        "enabled": false,
        "centralized": true,
        "removed": removed,
        "path": path.to_string_lossy(),
    })))
}

/// 3.4.19：全局 ignore 状态载荷（路径 / 是否存在 / 内容 / 来源）。
async fn global_ignore_payload(state: &AppState, cwd: &Path) -> AppResult<serde_json::Value> {
    let info = crate::gitignore_mgr::resolve_global_ignore_cached(
        &state.global_ignore_cache,
        state.git_executor.as_ref(),
        cwd,
    )
    .await?;
    let exists = info.path.exists();
    let content = if exists {
        std::fs::read_to_string(&info.path).unwrap_or_default()
    } else {
        String::new()
    };
    Ok(serde_json::json!({
        "path": info.path.to_string_lossy(),
        "exists": exists,
        "content": content,
        "source": info.source,
    }))
}

/// 3.4.19: GET /repos/:id/gitignore/global —— 仓库视角解析 core.excludesFile。
async fn get_global_gitignore(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    Ok(Json(global_ignore_payload(&state, &root).await?))
}

/// 3.4.19: PUT /repos/:id/gitignore/global { content } —— 原子写入全局 ignore。
async fn put_global_gitignore(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<GitignoreGlobalWriteReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    let info = crate::gitignore_mgr::resolve_global_ignore_cached(
        &state.global_ignore_cache,
        state.git_executor.as_ref(),
        &root,
    )
    .await?;
    crate::gitignore_mgr::write_atomic(&info.path, &req.content)?;
    locks::mark_dirty(&state.locks, &id).await;
    Ok(Json(serde_json::json!({
        "written": true,
        "path": info.path.to_string_lossy(),
        "source": info.source,
    })))
}

/// 3.4.19: GET /gitignore/global —— 无仓库视角（设置页），按全局 git config 解析。
async fn get_global_gitignore_standalone(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let cwd = crate::config::AppConfig::config_dir();
    Ok(Json(global_ignore_payload(&state, &cwd).await?))
}

/// 3.4.19: PUT /gitignore/global { content } —— 无仓库视角写入。
async fn put_global_gitignore_standalone(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<GitignoreGlobalWriteReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    write_guard_no_repo(&state, &headers).await?;
    let cwd = crate::config::AppConfig::config_dir();
    let info = crate::gitignore_mgr::resolve_global_ignore_cached(
        &state.global_ignore_cache,
        state.git_executor.as_ref(),
        &cwd,
    )
    .await?;
    crate::gitignore_mgr::write_atomic(&info.path, &req.content)?;
    Ok(Json(serde_json::json!({
        "written": true,
        "path": info.path.to_string_lossy(),
        "source": info.source,
    })))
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
    let search_type = params
        .get("type")
        .cloned()
        .unwrap_or_else(|| "message".to_string());
    let page: u32 = params.get("page").and_then(|v| v.parse().ok()).unwrap_or(1);
    let per_page: u32 = params
        .get("per_page")
        .and_then(|v| v.parse().ok())
        .unwrap_or(50)
        .max(1);
    let git = state.git_executor.clone();
    Ok(Json(
        git.search(&root, &q, &search_type, page, per_page).await?,
    ))
}

/// GET /repos/:id/line-status?path=<path> —— 获取 Editor Gutter 行级状态（3.3.2 git-change-track）。
///
/// 返回 `GitStageLineStatusTracker` 三方投影（HEAD↔Staged↔Local）的 `Vec<StagedRange>`。
/// 用于前端 CodeMirror 6 Gutter 扩展渲染行级变更标注：
/// - unstaged 新增：绿色实心矩形
/// - staged 新增：绿色边框矩形
/// - 同行 staged + unstaged：半圆角矩形
///
/// 响应体：
/// ```json
/// {
///   "path": "src/main.rs",
///   "staged_ranges": [
///     { "start_line": 3, "end_line": 3, "has_staged": true, "has_unstaged": false },
///     { "start_line": 5, "end_line": 5, "has_staged": false, "has_unstaged": true }
///   ]
/// }
/// ```
#[derive(serde::Serialize)]
struct LineStatusResponse {
    path: String,
    #[serde(rename = "staged_ranges")]
    staged_ranges: Vec<git_changes::StagedRange>,
}

async fn get_line_status(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<LineStatusResponse>, AppError> {
    use crate::error::AppError;
    use git_repo::GitCommandRunner;
    let path = params
        .get("path")
        .cloned()
        .ok_or_else(|| AppError::bad_request("path 参数必填"))?;
    if path.is_empty() {
        return Err(AppError::bad_request("path 不能为空"));
    }
    let root = resolve_repo_root(&state, &id).await?;
    let git = state.git_executor.clone();

    // P1-4：路径遍历防护——`local_path` 的 `tokio::fs::read` 必须校验路径位于 `root` 内，
    // 防止 `..`/符号链接绕过。`head_ref`/`staged_ref` 的 `git show` 由 git 自身限制在 repo 内，无需校验。
    let local_path = root.join(&path);
    reject_parent_dir_components(&local_path)?;
    // 语义防护：canonicalize 后比较真实路径（与 ensure_within_project 同策略，
    // 但此处允许 target == root 的子文件，故不调用 ensure_within_project 的「拒绝等于 root」分支）
    let canon_root =
        dunce::canonicalize(&root).map_err(|_| AppError::internal("项目根目录无法解析"))?;
    let canon_target = dunce::canonicalize(&local_path)
        .map_err(|_| AppError::bad_request("目标路径无法解析或不存在"))?;
    if !canon_target.starts_with(&canon_root) {
        return Err(AppError::bad_request("路径超出项目根目录"));
    }

    // 读取 HEAD 版本内容（git show HEAD:<path>）
    // P1-5：区分「HEAD 无此文件」（staged 新增 A 状态）与「git 执行失败」。
    // `show_blob` 失败返回 Err，HEAD 无此文件时 git show 退出非 0 → Err；两者均映射为 None。
    let head_ref = format!("HEAD:{}", path);
    let head_lines: Vec<String> = match git.show_blob(&root, &head_ref).await {
        Ok(b) => {
            let t = String::from_utf8_lossy(&b);
            t.lines().map(|s| s.to_string()).collect()
        }
        Err(_) => Vec::new(), // HEAD 无此文件（staged 新增）→ head_lines 为空
    };

    // 读取 Staged 版本内容（git show :<path>，index 版本）
    let staged_ref = format!(":{}", path);
    let (staged_lines, has_staged_version) = match git.show_blob(&root, &staged_ref).await {
        Ok(b) => {
            let t = String::from_utf8_lossy(&b);
            (
                t.lines().map(|s| s.to_string()).collect::<Vec<String>>(),
                true,
            )
        }
        Err(_) => (head_lines.clone(), false), // 无 staged 版本，回退到 HEAD
    };

    // 读取 Local 版本内容（工作区文件）——路径已在上方校验
    let local_bytes = tokio::fs::read(&local_path).await.unwrap_or_default();
    let local_text = String::from_utf8_lossy(&local_bytes);
    let local_lines: Vec<String> = local_text.lines().map(|s| s.to_string()).collect();

    // 构造 GitStageLineStatusTracker（三方投影 HEAD↔Staged↔Local）
    // P1-5：staged 新增（HEAD 无此文件）时 head_lines 为空，staged_lines 从 `git show :<path>` 获取（非空），
    // 三方 diff 正确处理空 head_lines（staged 新增行全标为 staged Added）。
    let tracker = if has_staged_version {
        git_changes::GitStageLineStatusTracker::new(&path, &head_lines, &staged_lines, &local_lines)
    } else {
        // 无 staged 版本（新文件/未跟踪），用空 staged 构造（Staged=Local，仅显示 unstaged 差异）
        git_changes::GitStageLineStatusTracker::new(&path, &head_lines, &local_lines, &local_lines)
    };

    Ok(Json(LineStatusResponse {
        path,
        staged_ranges: tracker.line_ranges().to_vec(),
    }))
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
        Ok(Json(
            serde_json::json!({ "results": json_results, "mode": "indexed" }),
        ))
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
        Ok(Json(
            serde_json::json!({ "results": results, "mode": "traversal" }),
        ))
    }
}

/// GET /settings —— 获取运行时设置（indexing + vcslog_show_in_editor）。
///
/// P1-F 修复：补 Host 校验（与同语义的 get_general_settings 一致；
/// 原实现无 check_host，与读端点安全基线不符）。
async fn get_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<crate::config::Settings>, AppError> {
    check_host(&headers)?;
    Ok(Json(crate::config::Settings {
        indexing: state.indexing_service.is_enabled(),
        vcslog_show_in_editor: state
            .vcslog_show_in_editor
            .load(std::sync::atomic::Ordering::SeqCst),
    }))
}

/// GeneralSettings 响应体（GET /settings/general）。
///
/// `/settings/general` 是通用设置的**权威端点**，承载三个运行时设置项。
/// `/settings` 保留为兼容端点（仅 `indexing` + `vcslog_show_in_editor`），
/// 两者共享同一持久化路径（`config.toml`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct GeneralSettings {
    /// 是否将项目级配置存储到项目根目录的 .idea/（默认 true，对齐 Rebased）。
    pub store_project_settings_in_project_root: bool,
    /// 是否在编辑器窗口显示 VcsLog（默认 true，Rebased 行为）。
    pub vcslog_show_in_editor: bool,
    /// 是否启用文件索引（与 /settings 共享同一运行时状态）。
    pub indexing: bool,
    /// 3.5.3 Modal Commit：`false` = 模态提交（默认），`true` = 非模态。
    ///
    /// 对齐 Rebased Advanced Setting `git.non.modal.commit`（命名上游即如此，
    /// 值语义「false=模态」容易误读，故在契约层固定并测试）。
    pub git_non_modal_commit: bool,
}

/// 构造当前通用设置的响应快照。
fn current_general_settings(state: &AppState) -> GeneralSettings {
    GeneralSettings {
        store_project_settings_in_project_root: state.store_project_settings_in_project_root(),
        vcslog_show_in_editor: state
            .vcslog_show_in_editor
            .load(std::sync::atomic::Ordering::SeqCst),
        indexing: state.indexing_service.is_enabled(),
        git_non_modal_commit: state.git_non_modal_commit(),
    }
}

/// GET /settings/general —— 仅需 Host check（读端点无 CSRF）。
async fn get_general_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<GeneralSettings>, AppError> {
    check_host(&headers)?;
    Ok(Json(current_general_settings(&state)))
}

/// 运行时设置部分更新请求（P2-11：仅更新显式提供的字段）。
///
/// 原实现用 `Json<Settings>`（`vcslog_show_in_editor` 带 serde default=true），
/// 旧客户端仅传 `{indexing}` 时会把用户已设置的 `vcslog_show_in_editor=false`
/// 静默重置回 true（`Settings.vue:129` 只传 indexing）。
#[derive(Debug, Clone, Default, Deserialize)]
struct SettingsPatch {
    pub indexing: Option<bool>,
    pub vcslog_show_in_editor: Option<bool>,
}

/// 通用设置部分更新请求（/settings/general 权威端点）。
///
/// 在 `SettingsPatch` 基础上增加 `store_project_settings_in_project_root`（3.2.4）。
/// 兼容端点 `/settings` 只接受 `SettingsPatch`，因此天然不会触碰该字段。
#[derive(Debug, Clone, Default, Deserialize)]
struct GeneralSettingsReq {
    #[serde(default)]
    pub store_project_settings_in_project_root: Option<bool>,
    #[serde(default)]
    pub vcslog_show_in_editor: Option<bool>,
    #[serde(default)]
    pub indexing: Option<bool>,
    /// 3.5.3 Modal Commit：仅更新显式提供的字段（缺省保持原值）。
    #[serde(default)]
    pub git_non_modal_commit: Option<bool>,
}

/// 应用运行时设置变更（/settings 与 /settings/general 共用，P2-10 去重）。
///
/// 语义：
/// - 仅更新显式提供的字段（未提供保持原值，P2-11）
/// - `store` 为 `Some` 时同时更新配置中心化内存值与持久化字段（3.2.4）；
///   兼容端点传 `None`，故不触碰该字段
/// - indexing=false→true 切换后重新扫描已打开项目（重复 true 不重扫）
/// - 持 `config_rw_lock()` 串行化 read-modify-write（并发 PUT 不丢更新）
/// - 持久化失败返回 500（不静默吞错）
async fn apply_general_settings(state: &AppState, req: GeneralSettingsReq) -> AppResult<()> {
    // ---- 1. 更新内存值（切换不重启应用）----
    if let Some(v) = req.store_project_settings_in_project_root {
        state.set_store_project_settings_in_project_root(v);
    }
    if let Some(v) = req.vcslog_show_in_editor {
        state
            .vcslog_show_in_editor
            .store(v, std::sync::atomic::Ordering::SeqCst);
    }
    // 3.5.3 Modal Commit：切换立即生效（前端 store 由响应值更新，无需重启）
    if let Some(v) = req.git_non_modal_commit {
        state.set_git_non_modal_commit(v);
    }
    // 提取为局部变量，避免与下方持久化段重复解构
    let indexing_patch = req.indexing;
    if let Some(indexing) = indexing_patch {
        // 区分"从 false 切换到 true"与"重复 true"——避免重复全量重建
        let was_enabled = state.indexing_service.is_enabled();
        state.indexing_service.set_enabled(indexing);
        // indexing=false→true 切换后，已打开项目需重新扫描
        if indexing && !was_enabled {
            let projects = state.read_projects().await;
            for p in &projects {
                let root = PathBuf::from(&p.path);
                let pk = crate::config::project_key(&root);
                state.indexing_service.start_scan(&root, &pk);
            }
        }
    }
    // ---- 2. 持锁 read-modify-write 持久化 ----
    let _rw_guard = crate::config::config_rw_lock().lock().await;
    // 用 load_for_update_async 而非 load：避免 HEIMDALL_PORT 环境变量被持久化进
    // 用户配置文件，且不阻塞 current_thread reactor（同步 read_to_string）。
    let mut config = crate::config::AppConfig::load_for_update_async().await;
    if let Some(v) = req.store_project_settings_in_project_root {
        config.store_project_settings_in_project_root = v;
    }
    if let Some(indexing) = indexing_patch {
        config.indexing = indexing;
    }
    if let Some(v) = req.vcslog_show_in_editor {
        config.vcslog_show_in_editor = v;
    }
    if let Some(v) = req.git_non_modal_commit {
        config.git_non_modal_commit = v;
    }
    config.save_atomic().await.map_err(|e| {
        eprintln!("Heimdall: 持久化设置失败: {e}");
        AppError::internal(format!("保存配置失败: {e}"))
    })?;
    Ok(())
}

/// PUT /settings/general —— 部分更新通用设置（须 CSRF + Host 双校验）。
///
/// 请求体用 `Bytes` + 手动反序列化，而非 `Json<GeneralSettingsReq>`：axum 默认
/// `Json` extractor 对类型不匹配返回 422，本端点契约要求 400（无效请求体）。
async fn update_general_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<GeneralSettings>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    let req: GeneralSettingsReq = serde_json::from_slice(&body)
        .map_err(|e| AppError::bad_request(format!("无效请求体: {e}")))?;
    apply_general_settings(state.as_ref(), req).await?;
    Ok(Json(current_general_settings(&state)))
}

/// PUT /settings —— 更新运行时设置（indexing + vcslog_show_in_editor，兼容旧客户端）。
///
/// P2-11：部分更新语义——仅更新请求中显式提供的字段，不再用 serde default 把
/// 未提供的 `vcslog_show_in_editor` 重置为 true。
///
/// 本端点是兼容入口：**不触碰** `store_project_settings_in_project_root`
/// （该字段由权威端点 /settings/general 管理），与 /settings/general 共享
/// `config_rw_lock()` 串行化，避免并发 read-modify-write 丢更新。
async fn update_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(patch): Json<SettingsPatch>,
) -> Result<Json<crate::config::Settings>, AppError> {
    // P1 修复：写端点须 CSRF + Host 校验（原仅 check_host，缺 CSRF）
    check_csrf_and_host(&state, &headers)?;
    // 兼容端点：只接受 indexing / vcslog_show_in_editor，不触碰
    // store_project_settings_in_project_root 与 3.5.3 的 git_non_modal_commit。
    apply_general_settings(
        state.as_ref(),
        GeneralSettingsReq {
            indexing: patch.indexing,
            vcslog_show_in_editor: patch.vcslog_show_in_editor,
            ..Default::default()
        },
    )
    .await?;
    Ok(Json(crate::config::Settings {
        indexing: state.indexing_service.is_enabled(),
        vcslog_show_in_editor: state
            .vcslog_show_in_editor
            .load(std::sync::atomic::Ordering::SeqCst),
    }))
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
            return Ok(Json(
                serde_json::to_value(&*g).unwrap_or(serde_json::Value::Null),
            ));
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
            return Ok(Json(
                serde_json::to_value(&g.remotes).unwrap_or(serde_json::Value::Array(vec![])),
            ));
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
            return Ok(Json(
                serde_json::to_value(&g.branches).unwrap_or(serde_json::Value::Array(vec![])),
            ));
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
            return Ok(Json(
                serde_json::to_value(&g.worktrees).unwrap_or(serde_json::Value::Array(vec![])),
            ));
        }
    }
    Err(AppError::not_found("GitRepository 不存在"))
}

/// `GET /api/repositories/:repo_id/log` —— 基于 GitRepository 的 log 查询
/// （spec A3：基于 GitRepository.current_head + log_stream 流式读取）
///
/// 返回 `{ current_head, commits: Vec<CommitEntry>, has_more }`。
/// 既有 `/repos/:id/log` 保留兼容（响应头加 Deprecation: true）。
async fn repository_log(
    State(state): State<Arc<AppState>>,
    AxumPath(repo_id): AxumPath<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    check_host(&headers)?;
    let page: u32 = params.get("page").and_then(|v| v.parse().ok()).unwrap_or(1);
    let per_page: u32 = params
        .get("per_page")
        .and_then(|v| v.parse().ok())
        .unwrap_or(50);

    // 通过 repo_id 查找 GitRepository
    let projects = state.read_projects().await;
    for project in &projects {
        let repo = state.git_repo_manager.get_repo(&project.id, &repo_id);
        if let Some(r) = repo {
            let g = r.lock().await;
            let root = g.root.clone();
            // 非 detached 时 current_head 为 None（git-repo-model D1 设计），
            // 从 current_branch.hash 获取 HEAD commit hash 作为 current_head 返回。
            let current_head = g
                .current_head
                .clone()
                .or_else(|| g.current_branch.as_ref().map(|b| b.hash.clone()));
            drop(g);
            // 调用 GitExecutor::log（内部使用 log_stream 流式收集，D6 流式改造）
            let commits = state.git_executor.log(&root, page, per_page).await?;
            let has_more = commits.len() as u32 == per_page;
            return Ok(Json(serde_json::json!({
                "current_head": current_head,
                "commits": commits,
                "has_more": has_more,
            })));
        }
    }
    Err(AppError::not_found("GitRepository 不存在"))
}

/// `GET /api/repositories/:repo_id/head` —— 基于 GitRepository 的 HEAD 查询
/// （spec A3.1 + A8：复用 GitRepository.current_branch + current_head + state，
/// 消除 api.rs:2678-2697 重复实现）
///
/// 返回 `{ current_head, current_branch, detached, op_in_progress }`。
/// 既有 `/repos/:id/head` 保留兼容（响应头加 Deprecation: true）。
async fn repository_head(
    State(state): State<Arc<AppState>>,
    AxumPath(repo_id): AxumPath<String>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    check_host(&headers)?;
    // 通过 repo_id 查找 GitRepository
    let projects = state.read_projects().await;
    for project in &projects {
        let repo = state.git_repo_manager.get_repo(&project.id, &repo_id);
        if let Some(r) = repo {
            let g = r.lock().await;
            // A8: 复用 GitRepository.current_branch（Option<GitBranch>，detached 时 None）
            // + current_head（Option<String>，仅 detached 时有值）+ state（GitRepositoryState）
            // 消除 api.rs:2678-2697 重复实现 detached 判定逻辑
            //
            // 非 detached 时 current_head 为 None（git-repo-model D1 设计：current_head 仅 detached 时填充），
            // 从 current_branch.hash 获取 HEAD commit hash 作为 current_head 返回。
            let detached = g.current_branch.is_none();
            let current_head = g
                .current_head
                .clone()
                .or_else(|| g.current_branch.as_ref().map(|b| b.hash.clone()));
            let current_branch = g.current_branch.as_ref().map(|b| b.name.clone());
            let op_in_progress = match g.state {
                git_repo::GitRepositoryState::Normal => None,
                git_repo::GitRepositoryState::Merging => Some("merging"),
                git_repo::GitRepositoryState::Rebasing => Some("rebasing"),
                git_repo::GitRepositoryState::Reverting => Some("reverting"),
                git_repo::GitRepositoryState::CherryPicking => Some("cherry_picking"),
                git_repo::GitRepositoryState::Bisecting => Some("bisecting"),
            };
            return Ok(Json(serde_json::json!({
                "current_head": current_head,
                "current_branch": current_branch,
                "detached": detached,
                "op_in_progress": op_in_progress,
            })));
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
async fn register_project_git_repos(state: &AppState, project_id: &str, project_root: &Path) {
    // 审计 F2-03：内容根以项目模型为准（`default_module.content_roots`），不再硬编码
    // 单内容根；模型缺省/为空时回退项目根，保持既有单 root 行为完全不变。
    // 多 root 的实际发现由 `git_discovery::discover` 的有界递归完成。
    let declared_roots: Vec<PathBuf> = state
        .read_projects()
        .await
        .into_iter()
        .find(|p| p.id == project_id)
        .and_then(|p| p.default_module)
        .map(|m| {
            m.content_roots
                .into_iter()
                .map(|c| PathBuf::from(c.path))
                .collect()
        })
        .unwrap_or_default();
    let content_roots = if declared_roots.is_empty() {
        vec![project_root.to_path_buf()]
    } else {
        declared_roots
    };
    // P0-4: 用 spawn_blocking 包裹同步 discover（含 std::fs I/O），避免冻结 current_thread reactor
    // R2 N-6: 区分 JoinError（panic）与正常空结果，避免静默吞没 panic
    //   原实现 `.unwrap_or_default()` 在 JoinError（panic）时静默返回空 Vec，无日志，
    //   导致 discover 失败时项目不注册 GitRepository 但调用方无感知。
    //   改用 match 显式区分：JoinError 时 eprintln 记录并 return；正常空 Vec 也 return。
    let discovered = match tokio::task::spawn_blocking(move || {
        git_discovery::discover(&content_roots)
    })
    .await
    {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!(
                project_id = %project_id,
                error = ?e,
                "register_project_git_repos discover spawn_blocking 失败（不注册 GitRepository）"
            );
            return;
        }
    };
    if discovered.is_empty() {
        return;
    }
    let repo_ids = state
        .git_repo_manager
        .register_project(project_id, discovered);
    // 对每个 GitRepository 调用 refresh_state 填充 state/current_branch/remotes/worktrees
    for repo_id in &repo_ids {
        if let Some(repo) = state.git_repo_manager.get_repo(project_id, repo_id) {
            // GitExecutor 实现 GitCommandRunner trait（git_repo_adapter.rs）
            crate::git_repo_adapter::refresh_repo_state(&repo, state.git_executor.as_ref()).await;
        }
    }

    // P0-1 修复（spec A6.2/A1.1）：注册 ChangeListManager + GitStageTracker
    //
    // 项目打开时注册 ChangeListManager（默认 LocalChangeList）+ GitStageTracker（RootState），
    // 后续 repo_status 端点调用 ChangeProvider::get_changes() 填充 LocalChangeList.changes。
    state.change_list_manager.register_project(project_id).await;
    for repo_id in &repo_ids {
        if let Some(repo_arc) = state.git_repo_manager.get_repo(project_id, repo_id) {
            let repo = repo_arc.lock().await;
            let repo_root = repo.root.clone();
            drop(repo);
            state
                .git_stage_tracker
                .register_project(repo_id, repo_root)
                .await;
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
    if !state
        .vfs
        .has_watcher(project_root, crate::vfs::WatcherKind::Indexing)
    {
        // 没有 Indexing watcher（如 indexing 被禁用或 open_project 的 watcher 启动失败）
        // → 降级：仅依赖关键命令后主动刷新 + 60s 定期刷新（A4.4）
        tracing::warn!(
            project_id = %project_id,
            "项目无 VFS watcher，GitDir 事件监听降级到关键命令后刷新 + 定期刷新(A4.4)"
        );
    } else {
        // 注册 on_git_change sink——VFS watcher 检测到 .git/ 变化时触发 refresh_state
        let manager = state.git_repo_manager.clone();
        let executor = state.git_executor.clone();
        let pid = project_id.to_string();
        // P1-J 修复（D17 触发链）：.git/ 变化同时推进 VcsLog refresh 版本号，
        // 使进行中的 commits 写入被 is_cancelled 判定为 stale 而丢弃（避免旧图覆盖新 HEAD）。
        // 原实现 subscribe_to_root_refresh_events 零调用方 → D17「VFS 变更 → VcsLog refresh」
        // 触发链完全断开，VcsLog 图表在外部 git 操作后不会自动失效。
        let vcslog_refresher = state.vcslog_refresher.clone();
        // R2 修复（D-2 串扰）：用 project_key 作为 sink 分区键，事件分发时只投递本项目的 sink
        let pk = crate::config::project_key(project_root);
        // VFS sink 传入的是相对 project_root 的路径；on_git_change → find_repo_for_path
        // 需要绝对路径（canonicalize + starts_with 比较）。在此闭包中捕获 project_root
        // 拼成绝对路径，否则 .git/ 事件永远匹配不到 repo（A4 即时路径失效）。
        let project_root_owned = project_root.to_path_buf();
        let vcslog_refresher_for_sink = vcslog_refresher.clone();
        // R4-1：AtomicBool 轻量门闩（替代 D-R3-6 的 std Mutex，避免跨线程死锁）。
        // sink 闭包 clone 后 move 进 VFS notify 的 std::thread；swap(true) 非阻塞，
        // 已在跑时跳过本次事件（合并），由 60s 定期刷新兜底覆盖合并窗口内的事件（D8）。
        let inflight = state.git_refresh_inflight.clone();
        let sink: crate::vfs::FileChangeSink = Arc::new(
            move |_pk: &str, path: &Path, kind: crate::vfs::VfsEventKind| {
                let manager = manager.clone();
                let executor = executor.clone();
                let pid = pid.clone();
                // P1-J：.git/refs 或 .git/HEAD 变化 → 推进 VcsLog refresh 版本号
                // （对齐 D17「VFS watcher 检测 .git/refs 变化 + debounce」）
                let is_vcslog_trigger = path.components().any(|c| c.as_os_str() == ".git")
                    && (path.to_string_lossy().contains("/refs/")
                        || path.file_name().map(|n| n == "HEAD").unwrap_or(false)
                        || path
                            .file_name()
                            .map(|n| n == "packed-refs")
                            .unwrap_or(false));
                if is_vcslog_trigger {
                    vcslog_refresher_for_sink.trigger_refresh();
                }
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
                    crate::vfs::VfsEventKind::Rename => notify::event::EventKind::Modify(
                        notify::event::ModifyKind::Name(notify::event::RenameMode::Any),
                    ),
                };
                // R4-1：AtomicBool 轻量门闩——同一项目同时只允许 1 个 refresh 任务在跑；
                // swap(true, AcqRel) 返回旧值：旧值为 true 说明已在跑 → return 跳过；
                // 旧值为 false 说明抢占成功 → 继续 spawn。任务结束 store(false, Release) 释放。
                // 不使用 std::sync::Mutex（D-R3-6 跨 std::thread 与 tokio 死锁根因）。
                if inflight.swap(true, std::sync::atomic::Ordering::AcqRel) {
                    return; // 已有刷新在跑，跳过本次事件（合并）
                }
                // sink 闭包是 Fn（可能调用多次），不能 move 出 inflight；每次调用 clone 一份进 spawn。
                let inflight_for_task = inflight.clone();
                tokio::spawn(async move {
                    manager
                        .on_git_change(&pid, &path, notify_kind, executor.as_ref())
                        .await;
                    inflight_for_task.store(false, std::sync::atomic::Ordering::Release);
                });
            },
        );
        if let Err(e) = state
            .vfs
            .register_sink(Some(&pk), crate::vfs::WatcherKind::GitDir, sink)
        {
            tracing::warn!(
                project_id = %project_id,
                error = ?e,
                "VFS GitDir sink 注册失败"
            );
        }
    }
}

/// 在 close_project 时注销 GitRepository（3.3.1 git-repo-model 接线）。
fn unregister_project_git_repos(state: &AppState, project_id: &str) {
    state.git_repo_manager.unregister_project(project_id);
    // P0-1 修复（spec A6.7）：注销 ChangeListManager + GitStageTracker
    // 注意：这是同步函数，ChangeListManager/GitStageTracker 的注销是 async，
    // 由 close_project handler 在调用本函数前/后异步注销。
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
    // 3.4.20：任何写命令（checkout/merge/rebase/cherry-pick/reset/fetch/...）后
    // 主动失效分支缓存，保证「操作后列表/状态栏立即更新」；TTL 1s 只是兜底。
    state.branch_cache.invalidate(project_id);
    if let Some(repo) = state
        .git_repo_manager
        .find_repo_for_path(project_id, repo_root)
    {
        crate::git_repo_adapter::refresh_repo_state(&repo, state.git_executor.as_ref()).await;
    }
}

/// 3.4.12: GET /repos/:id/signing-config —— 签名配置与可用性。
async fn get_signing_config(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = state.git_executor.clone();
    let cfg = crate::signing::read_cached(&state.signing_config_cache, git.as_ref(), &root).await?;
    let mut value = serde_json::to_value(&cfg)
        .map_err(|e| AppError::internal(format!("序列化签名配置失败: {e}")))?;
    value["config_hint"] = serde_json::json!(
        "git config user.signingkey <key>；SSH 签名另需 git config gpg.format ssh"
    );
    Ok(Json(value))
}

/// 3.4.13: GET /repos/:id/push/preview?remote=origin&branch=main
async fn push_preview(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = state.git_executor.clone();
    let remote = params
        .get("remote")
        .cloned()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "origin".to_string());
    let branch = match params
        .get("branch")
        .cloned()
        .filter(|s| !s.trim().is_empty())
    {
        Some(b) => b,
        None => git.current_branch(&root).await.unwrap_or_default(),
    };
    if branch.is_empty() {
        return Err(AppError::detached_head(
            "当前不在任何分支上，无法生成推送预检",
        ));
    }
    let preview = git
        .push_preview(&root, &remote, &branch, &protected_branches())
        .await?;
    let mut value = serde_json::to_value(&preview)
        .map_err(|e| AppError::internal(format!("序列化推送预检失败: {e}")))?;
    value["remote"] = serde_json::json!(remote);
    value["branch"] = serde_json::json!(branch);
    Ok(Json(value))
}

/// 3.4.13: POST /repos/:id/auth/http-credential —— 写入 HTTPS 凭证（不返回密码）。
async fn store_http_credential(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<HttpAuthCredentialReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    if req.username.trim().is_empty() || req.password.is_empty() {
        return Err(AppError::bad_request("用户名/密码不能为空"));
    }
    let git = state.git_executor.clone();
    let remote = req
        .remote
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("origin");
    let url = crate::auth::remote_url(git.as_ref(), &root, remote)
        .await
        .ok_or_else(|| AppError::no_remote(format!("未配置远程仓库 {remote}")))?;
    if crate::auth::is_ssh_url(&url) {
        return Err(AppError::bad_request(
            "该远程是 SSH 地址；请使用 /auth/ssh-passphrase 写入 passphrase",
        ));
    }
    let host = crate::auth::host_from_url(&url)
        .ok_or_else(|| AppError::bad_request("无法从远程 URL 解析 host"))?;
    let scheme = url.split_once("://").map(|(s, _)| s).unwrap_or("https");
    let account = crate::credential::CredentialStoreManager::https_account(
        scheme,
        req.username.trim(),
        &host,
    );
    state
        .credential_store
        .set(
            CREDENTIAL_SERVICE,
            &account,
            req.username.trim(),
            &req.password,
        )
        .map_err(|e| AppError::internal(format!("写入凭证失败: {e}")))?;
    Ok(Json(serde_json::json!({
        "stored": true,
        "host": host,
    })))
}

/// 3.4.13: POST /repos/:id/auth/ssh-passphrase —— 写入 SSH key passphrase（不返回明文）。
async fn store_ssh_passphrase(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<SshPassphraseReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    if req.key_path.trim().is_empty() || req.passphrase.is_empty() {
        return Err(AppError::bad_request("key_path/passphrase 不能为空"));
    }
    let normalized = crate::auth::normalize_key_path(&req.key_path);
    let account = crate::credential::CredentialStoreManager::ssh_account(&normalized);
    state
        .credential_store
        .set(CREDENTIAL_SERVICE, &account, "ssh", &req.passphrase)
        .map_err(|e| AppError::internal(format!("写入 SSH passphrase 失败: {e}")))?;
    Ok(Json(serde_json::json!({
        "stored": true,
        "key_path": normalized,
        "account": account,
    })))
}

/// 3.4.14: POST /repos/:id/rebase/preview —— 内存内（只读、近似）rebase 预览。
async fn rebase_preview(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RebasePreviewReq>,
) -> Result<Json<crate::model::RebasePreview>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_repo_root(&state, &id).await?;
    if req.upstream.trim().is_empty() {
        return Err(AppError::bad_request("upstream 不能为空"));
    }
    let git = state.git_executor.clone();
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    Ok(Json(git.rebase_preview(&root, &req.upstream).await?))
}

/// 3.4.15: PUT /repos/:id/conflict/content —— 三栏编辑器中栏保存。
///
/// 语义：
/// - 写入工作区文件；
/// - **仍有冲突标记**：不做 `git add`（保持未解决），返回 `markers_remaining=true`；
/// - 无标记：`git add` 标记解决，返回剩余冲突数。
async fn write_conflict_content(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<ConflictWriteReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    write_guard(&state, &headers, &root).await?;
    if req.path.trim().is_empty() {
        return Err(AppError::bad_request("path 不能为空"));
    }
    let _ = crate::sanitize_path(&req.path)?;
    if std::path::Path::new(&req.path).is_absolute() {
        return Err(AppError::invalid_path("path 必须是项目内相对路径"));
    }
    let full = root.join(&req.path);
    crate::ensure_within(&root, &full)?;
    let git = state.git_executor.clone();
    let markers_remaining = crate::git::conflict_markers_remaining(&req.content);
    let guard = state.locks.guard(&id).await;
    let _write = guard.rw_lock.write().await;
    let ip_lock = locks::InterProcessLock::new(&root, &id);
    ip_lock.acquire().await?;
    let result = async {
        if markers_remaining {
            // 只写工作区：保留 unmerged 状态，Continue 门禁仍生效。
            if let Some(parent) = full.parent() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|e| AppError::internal(format!("创建目录失败: {e}")))?;
            }
            tokio::fs::write(&full, req.content.as_bytes())
                .await
                .map_err(|e| AppError::internal(format!("写入冲突内容失败: {e}")))?;
            Ok::<(), AppError>(())
        } else {
            git.conflict_resolve(&root, &req.path, &req.content).await
        }
    }
    .await;
    ip_lock.release().await;
    locks::mark_dirty(&state.locks, &id).await;
    result?;
    let conflicts_left = git.unmerged_count(&root).await.unwrap_or(0);
    Ok(Json(serde_json::json!({
        "saved": true,
        "markers_remaining": markers_remaining,
        "conflicts_left": conflicts_left,
    })))
}

/// 3.4.15: POST /repos/:id/conflict/validate —— 冲突标记校验（不落盘）。
async fn validate_conflict(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(_id): AxumPath<String>,
    Json(req): Json<ConflictValidateReq>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_csrf_and_host(&state, &headers)?;
    let markers_remaining = crate::git::conflict_markers_remaining(&req.content);
    Ok(Json(serde_json::json!({
        "markers_remaining": markers_remaining,
        "path": req.path,
    })))
}

/// 3.4.15: GET /repos/:id/operation/skip-preview —— Skip 前展示将跳过的 commit。
async fn operation_skip_preview(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let git = state.git_executor.clone();
    Ok(Json(git.skip_preview(&root).await))
}

/// 3.4.17: GET /repos/:id/revision-content?revision=worktree|index|head|commit:<sha>&path=
async fn revision_content(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<(HeaderMap, Json<crate::revision::RevisionContent>), AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let path = params.get("path").cloned().unwrap_or_default();
    if path.trim().is_empty() {
        return Err(AppError::bad_request("path 参数必填"));
    }
    let revision = crate::revision::GitRevision::parse(
        params
            .get("revision")
            .map(|s| s.as_str())
            .unwrap_or("worktree"),
    )?;
    let git = state.git_executor.clone();
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;
    let (content, hit) = state
        .revision_cache
        .read(git.as_ref(), &root, &path, &revision)
        .await?;
    let mut headers = HeaderMap::new();
    headers.insert(
        "X-Revision-Cache",
        axum::http::HeaderValue::from_static(if hit { "hit" } else { "miss" }),
    );
    Ok((headers, Json(content)))
}

/// 3.4.17: GET /repos/:id/submodule-diff?path=libs/sub&from=&to=
///
/// gitlink 的旧/新 commit 默认取 `HEAD:<path>`（旧）与子模块工作区 HEAD（新）；
/// 子模块未初始化时返回 `initialized=false` 与明确提示，不报 500。
async fn submodule_diff(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, AppError> {
    let root = resolve_repo_root(&state, &id).await?;
    let path = params.get("path").cloned().unwrap_or_default();
    if path.trim().is_empty() {
        return Err(AppError::bad_request("path 参数必填"));
    }
    let _ = crate::sanitize_path(&path)?;
    if std::path::Path::new(&path).is_absolute() {
        return Err(AppError::invalid_path("path 必须是项目内相对路径"));
    }
    let git = state.git_executor.clone();
    let guard = state.locks.guard(&id).await;
    let _read = guard.rw_lock.read().await;

    // gitlink 校验：index mode 160000
    let ls = git
        .run_utf8(&root, &["ls-files", "-s", "-z", "--", &path], false)
        .await?;
    let record = ls.stdout.split('\0').find(|r| !r.is_empty()).unwrap_or("");
    let (mode, index_sha) = record
        .split_once(' ')
        .and_then(|(mode, rest)| rest.split_once(' ').map(|(sha, _)| (mode, sha)))
        .unwrap_or(("", ""));
    if mode != "160000" {
        return Ok(Json(serde_json::json!({
            "path": path,
            "is_gitlink": false,
            "initialized": false,
            "can_diff": false,
            "old_commit": serde_json::Value::Null,
            "new_commit": serde_json::Value::Null,
            "commits": [],
        })));
    }
    let sub_repo = root.join(&path);
    let initialized = sub_repo.join(".git").exists()
        && git
            .run_utf8(&sub_repo, &["rev-parse", "--git-dir"], false)
            .await
            .map(|o| o.success)
            .unwrap_or(false);
    let from_param = params.get("from").cloned().filter(|s| !s.trim().is_empty());
    let to_param = params.get("to").cloned().filter(|s| !s.trim().is_empty());
    let old_commit = match from_param {
        Some(f) => Some(f),
        None => git
            .run_utf8(&root, &["rev-parse", &format!("HEAD:{path}")], false)
            .await
            .ok()
            .filter(|o| o.success)
            .map(|o| o.stdout.trim().to_string())
            .filter(|s| !s.is_empty()),
    };
    let new_commit = match to_param {
        Some(t) => Some(t),
        None if initialized => git
            .run_utf8(&sub_repo, &["rev-parse", "HEAD"], false)
            .await
            .ok()
            .filter(|o| o.success)
            .map(|o| o.stdout.trim().to_string())
            .filter(|s| !s.is_empty()),
        None => Some(index_sha.to_string()).filter(|s| !s.is_empty()),
    };
    if !initialized {
        return Ok(Json(serde_json::json!({
            "path": path,
            "is_gitlink": true,
            "initialized": false,
            "can_diff": false,
            "message": "子模块未初始化：请先 git submodule update --init",
            "old_commit": old_commit,
            "new_commit": new_commit,
            "commits": [],
        })));
    }
    let (Some(from), Some(to)) = (old_commit.clone(), new_commit.clone()) else {
        return Ok(Json(serde_json::json!({
            "path": path, "is_gitlink": true, "initialized": true,
            "can_diff": false, "message": "缺少旧/新 commit（from/to）",
            "old_commit": old_commit, "new_commit": new_commit, "commits": [],
        })));
    };
    if from == to {
        return Ok(Json(serde_json::json!({
            "path": path, "is_gitlink": true, "initialized": true,
            "can_diff": true, "old_commit": from, "new_commit": to, "commits": [],
        })));
    }
    let range = format!("{from}..{to}");
    let log = git
        .run_utf8(
            &sub_repo,
            &[
                "log",
                "-n",
                "200",
                "--format=%H%x00%h%x00%an%x00%ar%x00%s",
                &range,
            ],
            false,
        )
        .await;
    let mut commits = Vec::new();
    if let Ok(out) = &log {
        if out.success {
            for line in out.stdout.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                let mut fields = line.split('\0');
                let hash = fields.next().unwrap_or("").to_string();
                if hash.is_empty() {
                    continue;
                }
                commits.push(serde_json::json!({
                    "hash": hash,
                    "short_hash": fields.next().unwrap_or(""),
                    "author": fields.next().unwrap_or(""),
                    "relative_date": fields.next().unwrap_or(""),
                    "subject": fields.next().unwrap_or(""),
                }));
            }
        }
    }
    let can_diff = log.map(|o| o.success).unwrap_or(false);
    Ok(Json(serde_json::json!({
        "path": path,
        "is_gitlink": true,
        "initialized": true,
        "can_diff": can_diff,
        "old_commit": old_commit,
        "new_commit": new_commit,
        "commits": commits,
        "total": commits.len(),
        "limit": 200,
    })))
}

#[cfg(test)]
mod security_tests {
    use super::{protected_dir_match, PROTECTED_DIRS};

    /// 小写原名命中。
    #[test]
    fn protected_dir_matches_canonical_names() {
        for name in PROTECTED_DIRS {
            assert_eq!(protected_dir_match(name), Some(*name), "{name} 应命中");
        }
    }

    /// Windows 大小写不敏感变体：`.GIT` / `.Git` / `.IDEA` 实际指向真实目录。
    #[test]
    fn protected_dir_matches_uppercase_variants() {
        assert_eq!(protected_dir_match(".GIT"), Some(".git"));
        assert_eq!(protected_dir_match(".Git"), Some(".git"));
        assert_eq!(protected_dir_match(".IDEA"), Some(".idea"));
        assert_eq!(protected_dir_match(".Hg"), Some(".hg"));
        assert_eq!(protected_dir_match(".SVN"), Some(".svn"));
    }

    /// Windows 归一化变体：尾部点 / 尾部空格会被文件系统剥离。
    #[test]
    fn protected_dir_matches_trailing_dot_and_space_variants() {
        assert_eq!(protected_dir_match(".git."), Some(".git"));
        assert_eq!(protected_dir_match(".git "), Some(".git"));
        assert_eq!(protected_dir_match(".git. "), Some(".git"));
        assert_eq!(protected_dir_match(".GIT."), Some(".git"));
        assert_eq!(protected_dir_match(".idea  "), Some(".idea"));
    }

    /// NTFS 备用数据流（ADS）变体：`.git::$INDEX_ALLOCATION` 在 Win32 上会把
    /// remove_dir_all / rename 作用到整个 `.git` 目录，必须按首个 `:` 截断后命中。
    #[test]
    fn protected_dir_matches_ntfs_ads_variants() {
        assert_eq!(protected_dir_match(".git::$INDEX_ALLOCATION"), Some(".git"));
        assert_eq!(protected_dir_match(".GIT::$INDEX_ALLOCATION"), Some(".git"));
        assert_eq!(protected_dir_match(".git:$DATA"), Some(".git"));
        assert_eq!(
            protected_dir_match(".idea::$INDEX_ALLOCATION"),
            Some(".idea")
        );
        assert_eq!(
            protected_dir_match(".git::$index_allocation."),
            Some(".git")
        );
    }

    /// 仅由 `.`/空格组成的名称不得匹配（trim 后为空 → None）。
    #[test]
    fn protected_dir_ignores_dot_and_space_only_names() {
        assert_eq!(protected_dir_match("..."), None);
        assert_eq!(protected_dir_match("   "), None);
        assert_eq!(protected_dir_match(""), None);
    }

    /// 普通名称不得被误判（避免误伤正常文件操作）。
    #[test]
    fn protected_dir_does_not_match_normal_names() {
        for name in [
            "git",
            "readme.md",
            ".gitignore",
            ".github",
            "src",
            "idea",
            "git.",
        ] {
            assert_eq!(protected_dir_match(name), None, "{name} 不应命中");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D-1：rebase 换向必须同时作用于顶层与每个 block（含 resolution_side 取反）。
    #[test]
    fn rebase_orientation_swaps_blocks_and_resolution_side() {
        let mut c = crate::model::ConflictContent {
            path: "f.txt".to_string(),
            kind: "UU".to_string(),
            base: Some("base".to_string()),
            ours: Some("upstream".to_string()),
            theirs: Some("feature".to_string()),
            binary: false,
            merged: None,
            blocks: Some(vec![
                crate::model::ConflictBlock {
                    block_type: "context".to_string(),
                    ours_start: 1,
                    ours_end: 1,
                    theirs_start: 1,
                    theirs_end: 1,
                    base_start: 1,
                    base_end: 1,
                    ours: vec!["O".to_string()],
                    theirs: vec!["T".to_string()],
                    base: vec!["B".to_string()],
                    resolution_side: Some("ours".to_string()),
                },
                crate::model::ConflictBlock {
                    block_type: "context".to_string(),
                    ours_start: 2,
                    ours_end: 2,
                    theirs_start: 2,
                    theirs_end: 2,
                    base_start: 2,
                    base_end: 2,
                    ours: vec!["O2".to_string()],
                    theirs: vec!["T2".to_string()],
                    base: vec!["B2".to_string()],
                    resolution_side: Some("theirs".to_string()),
                },
                crate::model::ConflictBlock {
                    block_type: "conflict".to_string(),
                    ours_start: 3,
                    ours_end: 3,
                    theirs_start: 3,
                    theirs_end: 3,
                    base_start: 3,
                    base_end: 3,
                    ours: vec!["CO".to_string()],
                    theirs: vec!["CT".to_string()],
                    base: vec!["CB".to_string()],
                    resolution_side: None,
                },
            ]),
        };
        apply_rebase_orientation(&mut c);
        // 顶层换向
        assert_eq!(c.ours.as_deref(), Some("feature"));
        assert_eq!(c.theirs.as_deref(), Some("upstream"));
        assert_eq!(c.kind, "UU-rebase");
        // block 内容换向
        let blocks = c.blocks.as_ref().unwrap();
        assert_eq!(blocks[0].ours, vec!["T".to_string()]);
        assert_eq!(blocks[0].theirs, vec!["O".to_string()]);
        // resolution_side 取反
        assert_eq!(blocks[0].resolution_side.as_deref(), Some("theirs"));
        assert_eq!(blocks[1].resolution_side.as_deref(), Some("ours"));
        // conflict 块 None 保持不变
        assert_eq!(blocks[2].resolution_side, None);
        assert_eq!(blocks[2].ours, vec!["CT".to_string()]);
    }

    /// P1-E：空 filter 判定（全部默认值 → 不触发过滤）。
    #[test]
    fn vcslog_filter_empty_detection() {
        assert!(is_vcslog_filter_empty(
            &crate::vcslog::VcsLogFilter::default()
        ));
        assert!(!is_vcslog_filter_empty(&crate::vcslog::VcsLogFilter {
            branch: vec!["main".to_string()],
            ..Default::default()
        }));
        assert!(!is_vcslog_filter_empty(&crate::vcslog::VcsLogFilter {
            author: vec![crate::vcslog::VcsUser {
                name: "Alice".to_string(),
                email: "alice@example.com".to_string(),
            }],
            ..Default::default()
        }));
        assert!(!is_vcslog_filter_empty(&crate::vcslog::VcsLogFilter {
            date_after: Some(1000),
            ..Default::default()
        }));
        assert!(!is_vcslog_filter_empty(&crate::vcslog::VcsLogFilter {
            hash: vec!["abc".to_string()],
            ..Default::default()
        }));
    }

    /// P1-I：相对时间计算（原恒为空串）。
    #[test]
    fn relative_time_buckets() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert_eq!(relative_time(now), "刚刚");
        assert_eq!(relative_time(now - 120), "2 分钟前");
        assert_eq!(relative_time(now - 3 * 3600), "3 小时前");
        assert_eq!(relative_time(now - 2 * 86400), "2 天前");
        // 未来时间戳（时钟漂移）不应 panic，saturating_sub 归 0 → "刚刚"
        assert_eq!(relative_time(now + 3600), "刚刚");
    }
}
