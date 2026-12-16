//! GitHub 集成 HTTP 路由（阶段 4 · 3.5.1）。
//!
//! 路由分组：
//! - `/github/accounts*`：账户清单、令牌登录、OAuth 设备码、默认账户、登出；
//! - `/github/repos`、`/github/rate-limit`：克隆对话框的仓库列表与限流状态；
//! - `/repos/:id/github/*`：项目维度的 PR / Review / Issue / Actions / Share Project。
//!
//! 约定（与既有端点一致）：
//! - 写端点必须调用 [`check_csrf_and_host`]（Host + CSRF 双校验）；
//! - 错误统一走 [`AppError`]，用户可见文案来自 `github` crate 的动作词文案，
//!   GitHub 原始响应只进 `detail`；
//! - 项目根路径统一经 [`resolve_project_root`]，不信任前端传入的绝对路径。

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use github::{
    GithubAccount, GithubCheckRun, GithubError, GithubErrorKind, GithubIssue, GithubIssueComment,
    GithubPullFile, GithubPullRequest, GithubReview, GithubReviewComment, GithubReviewThread,
    RemoteRepo,
};

use crate::api::{check_csrf_and_host, resolve_project_root};
use crate::check_host;
use crate::error::{AppError, AppResult};
use crate::model::RemoteInfo;
use crate::state::AppState;

/// GitHub 集成路由表（由 `api::router()` merge）。
pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        // ---- 账户 ----
        .route("/github/accounts", get(list_accounts))
        .route("/github/accounts/token", post(login_with_token))
        .route("/github/accounts/oauth/start", post(oauth_start))
        .route("/github/accounts/oauth/poll", post(oauth_poll))
        .route(
            "/github/accounts/:account_id",
            axum::routing::delete(logout),
        )
        .route(
            "/github/accounts/:account_id/default",
            post(set_default_account),
        )
        .route("/github/accounts/:account_id/check", get(check_account))
        .route(
            "/github/accounts/:account_id/rate-limit",
            get(account_rate_limit),
        )
        .route("/github/accounts/:account_id/meta", get(account_meta))
        // ---- 仓库列表（克隆对话框）----
        .route("/github/repos", get(list_repos))
        .route("/github/rate-limit", get(default_rate_limit))
        // ---- 项目上下文 ----
        .route("/repos/:id/github/context", get(repo_context))
        .route("/repos/:id/github/account", put(set_project_account))
        .route("/repos/:id/github/remote", put(set_project_remote))
        // ---- remote 级账号绑定（多账户鉴权） ----
        .route("/repos/:id/github/bindings", get(list_bindings))
        .route("/repos/:id/github/bindings", put(set_binding))
        .route(
            "/repos/:id/github/bindings/:remote",
            axum::routing::delete(delete_binding),
        )
        .route("/repos/:id/github/resolve", get(resolve_account_for_remote))
        // ---- 引导静默 ----
        .route("/repos/:id/github/suppress", get(get_suppress))
        .route("/repos/:id/github/suppress", put(set_suppress))
        .route("/repos/:id/github/suppress/reset", post(reset_suppress))
        // ---- Pull Request ----
        .route("/repos/:id/github/pulls", get(list_pulls).post(create_pull))
        .route("/repos/:id/github/pulls/:number", get(get_pull))
        .route(
            "/repos/:id/github/pulls/:number/state",
            post(set_pull_state),
        )
        .route("/repos/:id/github/pulls/:number/merge", post(merge_pull))
        // 详情已聚合 files/reviews/comments/checks（见 get_pull），不再暴露重复的只读端点。
        .route(
            "/repos/:id/github/pulls/:number/reviews",
            post(create_review),
        )
        .route(
            "/repos/:id/github/pulls/:number/comments",
            post(create_pull_comment),
        )
        .route(
            "/repos/:id/github/pulls/:number/comments/:comment_id/replies",
            post(reply_pull_comment),
        )
        .route(
            "/repos/:id/github/pulls/:number/comments/:comment_id/resolve",
            post(resolve_pull_comment),
        )
        // Reactions（PR 本体 + 行内评论；toggle 内部自动创建/删除）
        .route(
            "/repos/:id/github/pulls/:number/reactions",
            get(get_pull_reactions),
        )
        .route(
            "/repos/:id/github/pulls/:number/reactions/toggle",
            post(toggle_pull_reaction),
        )
        .route(
            "/repos/:id/github/pulls/:number/comments/:comment_id/reactions/toggle",
            post(toggle_comment_reaction),
        )
        // Pending review（追踪/丢弃未提交评审）
        .route(
            "/repos/:id/github/pulls/:number/pending-review",
            get(get_pending_review),
        )
        .route(
            "/repos/:id/github/pulls/:number/reviews/:review_id",
            axum::routing::delete(delete_pending_review),
        )
        // Suggested Change 应用到本地工作区
        .route(
            "/repos/:id/github/pulls/:number/comments/:comment_id/apply-suggestion",
            post(apply_suggestion),
        )
        // PR 创建前变更预览（compare base...head）
        .route("/repos/:id/github/compare", get(compare_branches))
        // ---- Issues ----
        .route("/repos/:id/github/issues", get(list_issues))
        // Tasks 平台适配：Issue → 任务实体（提案 5 就绪后直接消费）
        .route("/repos/:id/github/tasks", get(list_tasks))
        .route("/repos/:id/github/issues/:number", get(get_issue))
        .route(
            "/repos/:id/github/issues/:number/comments",
            post(create_issue_comment),
        )
        // ---- 远程分支清理（PR 合并后）----
        .route(
            "/repos/:id/github/branches/delete",
            post(delete_remote_branch),
        )
        // ---- Share Project on GitHub ----
        .route("/repos/:id/github/share", post(share_project))
        // ---- GitHub Actions 文件校验（后端内置 schema 子集）----
        .route("/repos/:id/github/actions/validate", post(validate_actions))
        // ---- GitHub Actions JSON Schema 元信息 ----
        .route("/repos/:id/github/actions/schema", get(actions_schema))
}

// ---------------- 公共辅助 ----------------

/// `GithubError` → 统一 `AppError`（状态码 + 用户文案 + 排障 detail）。
pub(crate) fn map_github_error(err: GithubError) -> AppError {
    let mut app = match err.kind {
        GithubErrorKind::Auth => AppError::authentication_failed(err.message.clone()),
        GithubErrorKind::Forbidden => AppError::forbidden(err.message.clone()),
        GithubErrorKind::NotFound => AppError::not_found(err.message.clone()),
        GithubErrorKind::RateLimited => AppError::rate_limited(err.message.clone()),
        GithubErrorKind::Validation => AppError::bad_request(err.message.clone()),
        GithubErrorKind::Config => AppError::bad_request(err.message.clone()),
        // 网络 / GitHub 5xx / 解析失败都按「上游不可用」返回 502，前端提示稍后重试。
        GithubErrorKind::Network | GithubErrorKind::Server | GithubErrorKind::Parse => {
            AppError::upstream_unavailable(err.message.clone())
        }
    };
    if let Some(detail) = err.detail {
        app = app.with_detail(detail);
    }
    if let Some(secs) = err.retry_after_secs {
        app = app.with_extra(json!({ "retry_after_secs": secs }));
    }
    app
}

/// 项目根 + 全部远程 + 生效 GitHub 远程 + 生效远程名。
///
/// 优先使用项目级选择（`PUT /repos/:id/github/remote`），否则按
/// “已登录服务器 → github.com” 自动识别。
async fn project_and_remote(
    state: &AppState,
    project_id: &str,
) -> AppResult<(PathBuf, Vec<RemoteInfo>, Option<RemoteRepo>, Option<String>)> {
    let root = resolve_project_root(state, project_id).await?;
    let remotes = state.git_executor.remotes(&root).await.unwrap_or_default();
    let servers = state.github.servers().await;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let preferred = state.github.project_remote(&project_path).await;
    let mut remote: Option<RemoteRepo> = None;
    let mut active: Option<String> = None;
    if let Some(name) = preferred.as_deref() {
        if let Some(entry) = remotes.iter().find(|entry| entry.name == name) {
            if let Some(parsed) = github::parse_remote(&entry.url) {
                let known = parsed.host == "github.com"
                    || servers.iter().any(|server| parsed.is_on(server));
                if known {
                    remote = Some(parsed);
                    active = Some(entry.name.clone());
                }
            }
        }
    }
    if remote.is_none() {
        // 自动识别必须确定：`parse_remotes` 用 HashMap，顺序不稳定；
        // 多 GitHub 远程时优先 origin，其次按名称字典序取第一个。
        let mut candidates: Vec<(String, RemoteRepo)> = remotes
            .iter()
            .filter_map(|entry| {
                let parsed = github::parse_remote(&entry.url)?;
                let known = parsed.host == "github.com"
                    || servers.iter().any(|server| parsed.is_on(&server));
                known.then(|| (entry.name.clone(), parsed))
            })
            .collect();
        candidates.sort_by(|left, right| left.0.cmp(&right.0));
        if let Some((name, parsed)) = candidates
            .iter()
            .find(|(name, _)| name == "origin")
            .or_else(|| candidates.first())
        {
            remote = Some(parsed.clone());
            active = Some(name.clone());
        }
    }
    Ok((root, remotes, remote, active))
}

/// 项目必须是 GitHub 仓库，否则给出可操作提示。
async fn require_remote(
    state: &AppState,
    project_id: &str,
) -> AppResult<(PathBuf, RemoteRepo, String)> {
    let (root, _remotes, remote, _active) = project_and_remote(state, project_id).await?;
    let remote = remote.ok_or_else(|| {
        AppError::no_remote("当前项目没有 GitHub 远程仓库，请先添加 origin 远程后重试")
    })?;
    let path = root.to_string_lossy().replace('\\', "/");
    Ok((root, remote, path))
}

/// 账户列表响应。
#[derive(Debug, Serialize)]
struct AccountsResponse {
    accounts: Vec<GithubAccount>,
    default_id: Option<String>,
    /// 是否配置了 OAuth App（false 时前端只展示令牌登录）
    oauth_available: bool,
}

/// 项目可选 GitHub 远程。
#[derive(Debug, Serialize)]
struct RemoteOption {
    name: String,
    repo: RemoteRepo,
}

/// 项目 GitHub 上下文。
#[derive(Debug, Serialize)]
struct RepoContext {
    /// 项目根路径（POSIX 分隔符，与其它端点一致）
    project_path: String,
    /// 识别到的 GitHub 远程（None 表示不是 GitHub 项目）
    remote: Option<RemoteRepo>,
    /// 解析出的账户（None 表示未登录或未选择）
    account: Option<GithubAccount>,
    /// 项目级默认账户 id
    project_default_id: Option<String>,
    /// 已登录账户覆盖的服务器主机名
    servers: Vec<String>,
    /// 项目是否已有 `origin` 远程（前端据此决定是否提供 Share 入口）
    has_origin: bool,
    /// 全部 GitHub 远程（多远程切换）
    remotes: Vec<RemoteOption>,
    /// 当前生效的远程名
    active_remote: Option<String>,
}

// ---------------- 账户 ----------------

async fn list_accounts(State(state): State<Arc<AppState>>) -> Json<AccountsResponse> {
    let accounts = state.github.accounts().await;
    let default_id = state
        .github
        .default_account()
        .await
        .map(|account| account.id);
    Json(AccountsResponse {
        accounts,
        default_id,
        oauth_available: std::env::var("HEIMDALL_GITHUB_OAUTH_CLIENT_ID")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false),
    })
}

#[derive(Debug, Deserialize)]
struct TokenLoginRequest {
    /// 服务器（缺省 github.com；GHE 填主机名）
    #[serde(default)]
    server: Option<String>,
    /// 个人访问令牌
    token: String,
    /// 可选：固定登录名（要求令牌与指定用户匹配）
    #[serde(default)]
    login: Option<String>,
}

async fn login_with_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<TokenLoginRequest>,
) -> AppResult<Json<GithubAccount>> {
    check_csrf_and_host(&state, &headers)?;
    let server = req.server.unwrap_or_default();
    let account = state
        .github
        .login_with_token(&server, &req.token, req.login.as_deref())
        .await
        .map_err(map_github_error)?;
    Ok(Json(account))
}

#[derive(Debug, Deserialize)]
struct OAuthStartRequest {
    #[serde(default)]
    server: Option<String>,
}

async fn oauth_start(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<OAuthStartRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let server = req.server.unwrap_or_default();
    let info = state
        .github
        .start_device_login(&server)
        .await
        .map_err(map_github_error)?;
    // device_code 是轮询凭据，随响应返回给同一客户端；不写日志。
    Ok(Json(json!({
        "device_code": info.device_code,
        "user_code": info.user_code,
        "verification_uri": info.verification_uri,
        "expires_in": info.expires_in,
        "interval": info.interval,
    })))
}

#[derive(Debug, Deserialize)]
struct OAuthPollRequest {
    #[serde(default)]
    server: Option<String>,
    device_code: String,
    #[serde(default)]
    interval: Option<u64>,
}

async fn oauth_poll(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<OAuthPollRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let server = req.server.unwrap_or_default();
    let state_result = state
        .github
        .poll_device_login(&server, &req.device_code, req.interval.unwrap_or(5))
        .await
        .map_err(map_github_error)?;
    Ok(Json(match state_result {
        github::DeviceLoginState::Pending { interval_secs } => {
            json!({ "status": "pending", "interval_secs": interval_secs })
        }
        github::DeviceLoginState::SlowDown { interval_secs } => {
            json!({ "status": "slow_down", "interval_secs": interval_secs })
        }
        github::DeviceLoginState::Authorized { account } => {
            json!({ "status": "authorized", "account": account })
        }
        github::DeviceLoginState::Expired => json!({ "status": "expired" }),
        github::DeviceLoginState::Denied => json!({ "status": "denied" }),
    }))
}

async fn logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(account_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let removed = state
        .github
        .logout(&account_id)
        .await
        .map_err(map_github_error)?;
    if !removed {
        return Err(AppError::not_found(
            "GitHub 账户不存在，请刷新账户列表后重试",
        ));
    }
    Ok(Json(json!({ "removed": true })))
}

async fn set_default_account(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(account_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    state
        .github
        .set_default(&account_id)
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({ "ok": true })))
}

async fn check_account(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(account_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    // 只读端点只做 Host 校验（W-16：GET 不应强制 CSRF，否则 CLI/契约工具不可用）。
    check_host(&headers)?;
    let check = state
        .github
        .check_account(&account_id)
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({
        "login": check.user.login,
        "name": check.user.name,
        "scopes": check.scopes,
        "can_write": check.can_write,
        "missing_scopes": check.missing_scopes,
    })))
}

async fn account_rate_limit(
    State(state): State<Arc<AppState>>,
    AxumPath(account_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    let account = state
        .github
        .resolve_account(None, Some(&account_id))
        .await
        .map_err(map_github_error)?;
    let rate = state.github.rate_limit(&account).await;
    Ok(Json(json!({
        "remaining": rate.remaining,
        "limit": rate.limit,
        "reset_at": rate.reset_at,
    })))
}

async fn default_rate_limit(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let account =
        state.github.default_account().await.ok_or_else(|| {
            AppError::bad_request("尚未登录 GitHub 账户，请先在设置中添加账户后重试")
        })?;
    let rate = state.github.rate_limit(&account).await;
    Ok(Json(json!({
        "remaining": rate.remaining,
        "limit": rate.limit,
        "reset_at": rate.reset_at,
    })))
}

// ---------------- 仓库列表 / 上下文 ----------------

#[derive(Debug, Deserialize)]
struct RepoListQuery {
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    per_page: Option<u32>,
    /// 非空时走 `/search/repositories`
    #[serde(default)]
    search: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
}

async fn list_repos(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RepoListQuery>,
) -> AppResult<Json<Value>> {
    let (account, client) = state
        .github
        .client_for(None, query.account_id.as_deref())
        .await
        .map_err(map_github_error)?;
    let page = query.page.unwrap_or(1);
    let per_page = query.per_page.unwrap_or(50);
    let repos = match query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(term) => client.search_repos(term, page, per_page).await,
        None => client.list_repos(page, per_page).await,
    }
    .map_err(map_github_error)?;
    Ok(Json(json!({
        "items": repos.items,
        "page": repos.page,
        "per_page": repos.per_page,
        "has_next": repos.has_next,
        "account_id": account.id,
    })))
}

async fn repo_context(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
) -> AppResult<Json<RepoContext>> {
    let (root, remotes, remote, active_remote) = project_and_remote(&state, &project_id).await?;
    let has_origin = remotes.iter().any(|entry| entry.name == "origin");
    let servers = state.github.servers().await;
    let remote_options: Vec<RemoteOption> = remotes
        .iter()
        .filter_map(|entry| {
            let repo = github::parse_remote(&entry.url)?;
            let known =
                repo.host == "github.com" || servers.iter().any(|server| repo.is_on(server));
            known.then(|| RemoteOption {
                name: entry.name.clone(),
                repo,
            })
        })
        .collect();
    let mut remote_options = remote_options;
    remote_options.sort_by(|left, right| left.name.cmp(&right.name));
    let project_path = root.to_string_lossy().replace('\\', "/");
    let project_default_id = state.github.project_default(&project_path).await;
    let account = state
        .github
        .resolve_account(Some(&project_path), None)
        .await
        .ok();
    let server_hosts: Vec<String> = servers
        .into_iter()
        .map(|server| server.host().to_string())
        .collect();
    Ok(Json(RepoContext {
        project_path,
        remote,
        account,
        project_default_id,
        servers: server_hosts,
        has_origin,
        remotes: remote_options,
        active_remote,
    }))
}

#[derive(Debug, Deserialize)]
struct SetProjectRemoteRequest {
    /// None / 空字符串表示清除覆盖，回落到自动识别
    #[serde(default)]
    name: Option<String>,
}

/// 选择项目用于 PR 操作的 GitHub 远程（多远程项目）。
async fn set_project_remote(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<SetProjectRemoteRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let name = req
        .name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(name) = name {
        let remotes = state.git_executor.remotes(&root).await.unwrap_or_default();
        let entry = remotes
            .iter()
            .find(|entry| entry.name == name)
            .ok_or_else(|| AppError::bad_request("选择的远程仓库不存在，请刷新后重试"))?;
        let repo = github::parse_remote(&entry.url).ok_or_else(|| {
            AppError::bad_request("选择的远程不是 GitHub 地址，请换一个远程后重试")
        })?;
        let servers = state.github.servers().await;
        if repo.host != "github.com" && !servers.iter().any(|server| repo.is_on(server)) {
            return Err(AppError::bad_request(
                "选择的远程不属于已登录的 GitHub 服务器，请先添加对应账户后重试",
            ));
        }
    }
    state
        .github
        .set_project_remote(&project_path, name)
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
struct SetProjectAccountRequest {
    /// None / 空字符串表示清除项目级覆盖，回落到全局默认账户
    #[serde(default)]
    account_id: Option<String>,
}

async fn set_project_account(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<SetProjectAccountRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let account_id = req.account_id.as_deref().filter(|s| !s.is_empty());
    state
        .github
        .set_project_default(&project_path, account_id)
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- remote 级账号绑定（多账户鉴权） ----------------

/// 列出某仓库所有 remote 的账号绑定。
async fn list_bindings(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    let root = resolve_project_root(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let remotes = state.git_executor.remotes(&root).await.unwrap_or_default();
    let accounts = state.github.accounts().await;
    let account_map: std::collections::HashMap<String, &GithubAccount> =
        accounts.iter().map(|a| (a.id.clone(), a)).collect();
    let bindings = state.github.remote_defaults_for(&project_path).await;
    let mut rows: Vec<Value> = Vec::new();
    for remote in &remotes {
        let bound_account_id = bindings
            .iter()
            .find(|(name, _)| name == &remote.name)
            .map(|(_, id)| id.clone());
        let mut entry = serde_json::json!({
            "remote": remote.name,
            "url": remote.url,
            "account_id": bound_account_id,
        });
        if let Some(id) = &bound_account_id {
            if let Some(account) = account_map.get(id) {
                entry["account"] = serde_json::to_value(account).unwrap_or(Value::Null);
            }
        } else {
            entry["account"] = Value::Null;
        }
        rows.push(entry);
    }
    Ok(Json(json!({ "bindings": rows })))
}

#[derive(Debug, Deserialize)]
struct SetBindingRequest {
    remote: String,
    #[serde(default)]
    account_id: Option<String>,
}

/// 设置或清除 remote 级账号绑定。
async fn set_binding(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<SetBindingRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let remote = req.remote.trim();
    if remote.is_empty() {
        return Err(AppError::bad_request("远程名不能为空"));
    }
    let remotes = state.git_executor.remotes(&root).await.unwrap_or_default();
    if !remotes.iter().any(|r| r.name == remote) {
        return Err(AppError::bad_request(format!(
            "远程仓库 {remote} 不存在，请刷新后重试"
        )));
    }
    let account_id = req.account_id.as_deref().filter(|s| !s.is_empty());
    state
        .github
        .set_remote_default(&project_path, remote, account_id)
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({ "ok": true })))
}

/// 删除 remote 级账号绑定。
async fn delete_binding(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, remote)): AxumPath<(String, String)>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    state
        .github
        .set_remote_default(&project_path, &remote, None)
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
struct ResolveQuery {
    #[serde(default)]
    remote: Option<String>,
}

/// 解析某 remote 应使用的账号（含命中层级），供前端预览解析链。
async fn resolve_account_for_remote(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    Query(query): Query<ResolveQuery>,
) -> AppResult<Json<Value>> {
    let root = resolve_project_root(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let remote_name = query.remote.as_deref().filter(|s| !s.is_empty());
    match state
        .github
        .resolve_for_remote(Some(&project_path), remote_name)
        .await
    {
        Some((account, level)) => Ok(Json(json!({
            "account": serde_json::to_value(&account).unwrap_or(Value::Null),
            "level": serde_json::to_value(level).unwrap_or(Value::Null),
            "resolved": true,
            "remote": remote_name.unwrap_or(""),
        }))),
        None => Ok(Json(json!({
            "account": Value::Null,
            "level": Value::Null,
            "resolved": false,
            "remote": remote_name.unwrap_or(""),
        }))),
    }
}

/// 获取某仓库的引导静默配置。
async fn get_suppress(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    let root = resolve_project_root(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let snapshot = state.github.suppress_config().await;
    let remotes = state.git_executor.remotes(&root).await.unwrap_or_default();
    let remote_suppress: Vec<Value> = remotes
        .iter()
        .map(|r| {
            let name = r.name.clone();
            let suppressed = snapshot.is_suppressed(&project_path, &name);
            json!({ "remote": name, "suppressed": suppressed })
        })
        .collect();
    Ok(Json(
        json!({ "global": snapshot.global, "remotes": remote_suppress }),
    ))
}

#[derive(Debug, Deserialize)]
struct SetSuppressRequest {
    scope: String,
    #[serde(default)]
    remote: Option<String>,
}

/// 设置引导静默（不提醒某 remote 的绑定引导）。
async fn set_suppress(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<SetSuppressRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    match req.scope.as_str() {
        "remote" => {
            let remote = req.remote.as_deref().unwrap_or("");
            state
                .github
                .suppress_remote(&project_path, remote)
                .await
                .map_err(map_github_error)?;
        }
        "repo" => {
            state
                .github
                .suppress_repo(&project_path)
                .await
                .map_err(map_github_error)?;
        }
        "global" => {
            state
                .github
                .suppress_global()
                .await
                .map_err(map_github_error)?;
        }
        _ => return Err(AppError::bad_request("scope 必须为 remote / repo / global")),
    }
    Ok(Json(json!({ "ok": true })))
}

/// 重置所有静默配置（恢复全部引导提示）。
async fn reset_suppress(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let _ = resolve_project_root(&state, &project_id).await?;
    state
        .github
        .reset_suppress()
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- Pull Request ----------------

#[derive(Debug, Deserialize)]
struct PullListQuery {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    direction: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    assignee: Option<String>,
    #[serde(default)]
    reviewer: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    head: Option<String>,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    per_page: Option<u32>,
    #[serde(default)]
    account_id: Option<String>,
}

async fn list_pulls(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    Query(query): Query<PullListQuery>,
) -> AppResult<Json<Value>> {
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), query.account_id.as_deref())
        .await
        .map_err(map_github_error)?;
    let mut github_query = github::PullQuery::new();
    github_query.state = query.state;
    github_query.sort = query.sort;
    github_query.direction = query.direction;
    github_query.author = query.author;
    github_query.assignee = query.assignee;
    github_query.reviewer = query.reviewer;
    github_query.label = query.label;
    github_query.head = query.head;
    github_query.base = query.base;
    if let Some(page) = query.page {
        github_query.page = page;
    }
    if let Some(per_page) = query.per_page {
        github_query.per_page = per_page;
    }
    // author/assignee/reviewer/label 在 REST /pulls 不支持精确过滤：
    // 任一存在时走 /search/issues（head/base 仅 REST 路径支持，搜索时忽略）。
    let use_search = [
        github_query.author.as_deref(),
        github_query.assignee.as_deref(),
        github_query.reviewer.as_deref(),
        github_query.label.as_deref(),
    ]
    .iter()
    .any(|value| value.map(|value| !value.trim().is_empty()).unwrap_or(false));
    let page = if use_search {
        client
            .search_pulls(&remote.owner, &remote.name, &github_query)
            .await
            .map_err(map_github_error)?
    } else {
        client
            .list_pulls(&remote.owner, &remote.name, &github_query)
            .await
            .map_err(map_github_error)?
    };
    Ok(Json(json!({
        "items": page.items,
        "page": page.page,
        "per_page": page.per_page,
        "has_next": page.has_next,
    })))
}

#[derive(Debug, Deserialize)]
struct CreatePullRequest {
    title: String,
    head: String,
    base: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    reviewers: Vec<String>,
    #[serde(default)]
    assignees: Vec<String>,
    #[serde(default)]
    labels: Vec<String>,
    /// 跳过「分支已推送」预检（fork 流程或测试使用）
    #[serde(default)]
    skip_push_check: bool,
    #[serde(default)]
    account_id: Option<String>,
}

async fn create_pull(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<CreatePullRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, remote, project_path) = require_remote(&state, &project_id).await?;
    if req.title.trim().is_empty() {
        return Err(AppError::bad_request("请填写拉取请求标题后再提交"));
    }
    if req.head.trim().is_empty() || req.base.trim().is_empty() {
        return Err(AppError::bad_request("请选择源分支和目标分支后再提交"));
    }
    if !req.skip_push_check {
        ensure_branch_pushed(&state, &root, &remote, &req.head).await?;
    }
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), req.account_id.as_deref())
        .await
        .map_err(map_github_error)?;
    let pull = client
        .create_pull(
            &remote.owner,
            &remote.name,
            req.title.trim(),
            req.head.trim(),
            req.base.trim(),
            req.body.as_deref(),
            req.draft,
        )
        .await
        .map_err(map_github_error)?;
    // reviewers / labels / assignees 使用**专用端点**（W-05）。
    // PR 已创建，补充信息失败不回滚 PR，但必须把失败原因透传给用户（warnings）。
    let mut warnings: Vec<String> = Vec::new();
    if !req.reviewers.is_empty() {
        if let Err(err) = client
            .request_reviewers(&remote.owner, &remote.name, pull.number, &req.reviewers)
            .await
        {
            warnings.push(format!("Reviewers 未生效：{}", err.message));
        }
    }
    if !req.labels.is_empty() {
        if let Err(err) = client
            .add_labels(&remote.owner, &remote.name, pull.number, &req.labels)
            .await
        {
            warnings.push(format!("Labels 未生效：{}", err.message));
        }
    }
    if !req.assignees.is_empty() {
        if let Err(err) = client
            .add_assignees(&remote.owner, &remote.name, pull.number, &req.assignees)
            .await
        {
            warnings.push(format!("Assignees 未生效：{}", err.message));
        }
    }
    let mut payload = serde_json::to_value(&pull).unwrap_or_else(|_| json!({}));
    payload["warnings"] = json!(warnings);
    Ok(Json(payload))
}

/// 创建 PR 前检查源分支是否已推送到远程（对应提案 §5.3）。
///
/// W-14：按项目 remotes 找到与目标 GitHub 仓库一致的 remote（不假定名字是 origin）；
/// 支持 `owner:branch` 形式的 head（取 `:` 后的分支名）。
async fn ensure_branch_pushed(
    state: &AppState,
    root: &std::path::Path,
    remote_repo: &RemoteRepo,
    head: &str,
) -> AppResult<()> {
    let branch = head.rsplit(':').next().unwrap_or(head).trim();
    if branch.is_empty() {
        return Err(AppError::bad_request(
            "请选择要推送的源分支后再创建拉取请求",
        ));
    }
    let remotes = state.git_executor.remotes(root).await.unwrap_or_default();
    let remote_name = remotes
        .iter()
        .find(|remote| {
            github::parse_remote(&remote.url)
                .map(|repo| repo.owner == remote_repo.owner && repo.name == remote_repo.name)
                .unwrap_or(false)
        })
        .map(|remote| remote.name.clone())
        .unwrap_or_else(|| "origin".to_string());
    let tracking = format!("refs/remotes/{remote_name}/{branch}");
    let out = state
        .git_executor
        .run_utf8(
            root,
            &["rev-parse", "--verify", "--quiet", &tracking],
            false,
        )
        .await?;
    if !out.success || out.stdout.trim().is_empty() {
        return Err(AppError::pre_check_failed(
            "源分支尚未推送到远程，请先推送后再创建拉取请求",
        ));
    }
    Ok(())
}

async fn get_pull(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, number)): AxumPath<(String, u64)>,
) -> AppResult<Json<Value>> {
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let pull = client
        .get_pull(&remote.owner, &remote.name, number)
        .await
        .map_err(map_github_error)?;
    // 并行拉取详情附属数据：单次 IPC 往返，减少前端瀑布。
    // W-12/W-08/W-09：鉴权/权限/限流错误直接上报；其余子请求失败降级并在
    // `partial_errors` 中说明（不再伪装成“空列表”）。
    let (
        files,
        reviews,
        comments,
        threads,
        conversation,
        checks,
        timeline,
        reactions,
        pending_review,
    ) = tokio::join!(
        client.list_pull_files(&remote.owner, &remote.name, number, 1, 100),
        client.list_reviews(&remote.owner, &remote.name, number),
        client.list_review_comments(&remote.owner, &remote.name, number),
        client.list_review_threads(&remote.owner, &remote.name, number),
        client.list_issue_comments(&remote.owner, &remote.name, number),
        client.list_check_runs(&remote.owner, &remote.name, &pull.head.sha),
        client.list_timeline(&remote.owner, &remote.name, number),
        client.pull_reactions(&remote.owner, &remote.name, number),
        client.pending_review(&remote.owner, &remote.name, number),
    );
    let mut partial_errors: Vec<String> = Vec::new();
    let files = soft_partial(
        files.map(|page| page.items),
        "变更文件",
        Vec::<GithubPullFile>::new(),
        &mut partial_errors,
    )?;
    let reviews = soft_partial(
        reviews,
        "评审",
        Vec::<GithubReview>::new(),
        &mut partial_errors,
    )?;
    let comments = soft_partial(
        comments,
        "行内评论",
        Vec::<GithubReviewComment>::new(),
        &mut partial_errors,
    )?;
    let threads = soft_partial(
        threads,
        "评审线程",
        Vec::<GithubReviewThread>::new(),
        &mut partial_errors,
    )?;
    let conversation = soft_partial(
        conversation,
        "会话评论",
        Vec::<GithubIssueComment>::new(),
        &mut partial_errors,
    )?;
    let checks = soft_partial(
        checks,
        "检查项",
        Vec::<GithubCheckRun>::new(),
        &mut partial_errors,
    )?;
    let timeline = soft_partial(timeline, "时间线", Vec::<Value>::new(), &mut partial_errors)?;
    let reactions = soft_partial(
        reactions,
        "Reactions",
        github::PullReactions::default(),
        &mut partial_errors,
    )?;
    let pending_review = soft_partial(
        pending_review,
        "待提交评审",
        Option::<GithubReview>::None,
        &mut partial_errors,
    )?;
    Ok(Json(json!({
        "pull": pull,
        "files": files,
        "reviews": reviews,
        "comments": comments,
        "threads": threads,
        "conversation": conversation,
        "checks": checks,
        "timeline": timeline,
        "reactions": reactions,
        "pending_review": pending_review,
        "partial_errors": partial_errors,
    })))
}

/// 详情子请求的降级策略（W-12）：
/// - 鉴权/权限/限流：直接返回错误，让用户看到可操作提示；
/// - 其他失败（解析/上游 5xx/网络）：记录 `partial_errors` 并降级为空集合。
fn soft_partial<T>(
    result: Result<T, GithubError>,
    section: &str,
    fallback: T,
    partial_errors: &mut Vec<String>,
) -> AppResult<T> {
    match result {
        Ok(value) => Ok(value),
        Err(err)
            if matches!(
                err.kind,
                GithubErrorKind::Auth | GithubErrorKind::Forbidden | GithubErrorKind::RateLimited
            ) =>
        {
            Err(map_github_error(err))
        }
        Err(err) => {
            tracing::warn!(section, error = %err.message, "GitHub 详情子请求失败，已降级为空");
            partial_errors.push(format!("{section} 加载失败：{}", err.message));
            Ok(fallback)
        }
    }
}

#[derive(Debug, Deserialize)]
struct PullStateRequest {
    /// open / closed
    state: String,
}

async fn set_pull_state(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number)): AxumPath<(String, u64)>,
    Json(req): Json<PullStateRequest>,
) -> AppResult<Json<GithubPullRequest>> {
    check_csrf_and_host(&state, &headers)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    if req.state != "open" && req.state != "closed" {
        return Err(AppError::bad_request(
            "拉取请求状态只能是 open 或 closed，请修改后重试",
        ));
    }
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let pull = client
        .update_pull_state(&remote.owner, &remote.name, number, &req.state)
        .await
        .map_err(map_github_error)?;
    Ok(Json(pull))
}

#[derive(Debug, Deserialize)]
struct MergeRequest {
    /// merge / squash / rebase
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

async fn merge_pull(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number)): AxumPath<(String, u64)>,
    Json(req): Json<MergeRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let outcome = client
        .merge_pull(
            &remote.owner,
            &remote.name,
            number,
            req.method.as_deref().unwrap_or("merge"),
            req.title.as_deref(),
            req.message.as_deref(),
        )
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({
        "merged": outcome.merged,
        "sha": outcome.sha,
        "message": outcome.message,
    })))
}

#[derive(Debug, Deserialize)]
struct CreateReviewRequest {
    /// APPROVE / REQUEST_CHANGES / COMMENT
    event: String,
    #[serde(default)]
    body: Option<String>,
    /// 行内评论（GitHub Review comment 结构）
    #[serde(default)]
    comments: Vec<Value>,
}

async fn create_review(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number)): AxumPath<(String, u64)>,
    Json(req): Json<CreateReviewRequest>,
) -> AppResult<Json<GithubReview>> {
    check_csrf_and_host(&state, &headers)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let review = client
        .create_review(
            &remote.owner,
            &remote.name,
            number,
            &req.event,
            req.body.as_deref(),
            req.comments,
        )
        .await
        .map_err(map_github_error)?;
    Ok(Json(review))
}

#[derive(Debug, Deserialize)]
struct CreatePullCommentRequest {
    body: String,
    /// 文件路径（行内评论必填）
    #[serde(default)]
    path: Option<String>,
    /// 行号（行内评论必填）
    #[serde(default)]
    line: Option<u32>,
    /// LEFT / RIGHT（缺省 RIGHT）
    #[serde(default)]
    side: Option<String>,
    /// 评论所属提交（缺省用 PR head sha）
    #[serde(default)]
    commit_id: Option<String>,
}

async fn create_pull_comment(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number)): AxumPath<(String, u64)>,
    Json(req): Json<CreatePullCommentRequest>,
) -> AppResult<Json<GithubReviewComment>> {
    check_csrf_and_host(&state, &headers)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    if req.body.trim().is_empty() {
        return Err(AppError::bad_request("请填写评论内容后再提交"));
    }
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let (path, line) = match (req.path.as_deref(), req.line) {
        (Some(path), Some(line)) if !path.is_empty() => (path, line),
        _ => {
            return Err(AppError::bad_request(
                "行内评论必须指定文件路径与行号，请重新选择位置后提交",
            ))
        }
    };
    let commit_id = match req.commit_id {
        Some(id) if !id.trim().is_empty() => id,
        _ => {
            client
                .get_pull(&remote.owner, &remote.name, number)
                .await
                .map_err(map_github_error)?
                .head
                .sha
        }
    };
    if commit_id.is_empty() {
        return Err(AppError::bad_request(
            "无法确定评论所属提交，请刷新拉取请求后重试",
        ));
    }
    let comment = client
        .create_review_comment(
            &remote.owner,
            &remote.name,
            number,
            req.body.trim(),
            &commit_id,
            path,
            line,
            req.side.as_deref().unwrap_or("RIGHT"),
        )
        .await
        .map_err(map_github_error)?;
    Ok(Json(comment))
}

#[derive(Debug, Deserialize)]
struct ReplyCommentRequest {
    body: String,
}

async fn reply_pull_comment(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number, comment_id)): AxumPath<(String, u64, u64)>,
    Json(req): Json<ReplyCommentRequest>,
) -> AppResult<Json<GithubReviewComment>> {
    check_csrf_and_host(&state, &headers)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    if req.body.trim().is_empty() {
        return Err(AppError::bad_request("请填写回复内容后再提交"));
    }
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let comment = client
        .reply_review_comment(
            &remote.owner,
            &remote.name,
            number,
            comment_id,
            req.body.trim(),
        )
        .await
        .map_err(map_github_error)?;
    Ok(Json(comment))
}

#[derive(Debug, Deserialize)]
struct ResolveThreadRequest {
    #[serde(default = "default_true")]
    resolved: bool,
}

fn default_true() -> bool {
    true
}

async fn resolve_pull_comment(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number, comment_id)): AxumPath<(String, u64, u64)>,
    Json(req): Json<ResolveThreadRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let thread_id = client
        .resolve_thread_of_comment(
            &remote.owner,
            &remote.name,
            number,
            comment_id,
            req.resolved,
        )
        .await
        .map_err(map_github_error)?;
    match thread_id {
        Some(id) => Ok(Json(json!({ "ok": true, "thread_id": id }))),
        None => Err(AppError::not_found(
            "未找到该评论所属的评审线程，请刷新拉取请求后重试",
        )),
    }
}

// ---------------- Reactions / Pending review / Compare / Suggested Change ----------------

const REACTION_CONTENTS: [&str; 8] = [
    "+1", "-1", "laugh", "hooray", "confused", "heart", "rocket", "eyes",
];

#[derive(Debug, Deserialize)]
struct ReactionToggleRequest {
    content: String,
    /// 显式目标状态（缺省按当前状态取反）
    #[serde(default)]
    active: Option<bool>,
}

async fn get_pull_reactions(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, number)): AxumPath<(String, u64)>,
) -> AppResult<Json<github::PullReactions>> {
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let reactions = client
        .pull_reactions(&remote.owner, &remote.name, number)
        .await
        .map_err(map_github_error)?;
    Ok(Json(reactions))
}

async fn toggle_pull_reaction(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number)): AxumPath<(String, u64)>,
    Json(req): Json<ReactionToggleRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let content = normalize_reaction(&req.content)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let viewer = client.viewer_login().await.map_err(map_github_error)?;
    let reactions = client
        .list_pull_reactions(&remote.owner, &remote.name, number)
        .await
        .map_err(map_github_error)?;
    let mine = reactions.iter().find(|reaction| {
        reaction.content == content
            && reaction
                .user
                .as_ref()
                .map(|user| user.login.eq_ignore_ascii_case(&viewer))
                .unwrap_or(false)
    });
    let target = req.active.unwrap_or(mine.is_none());
    if target {
        if mine.is_none() {
            client
                .create_pull_reaction(&remote.owner, &remote.name, number, &content)
                .await
                .map_err(map_github_error)?;
        }
    } else if let Some(reaction) = mine {
        client
            .delete_pull_reaction(&remote.owner, &remote.name, number, reaction.id)
            .await
            .map_err(map_github_error)?;
    }
    Ok(Json(json!({ "active": target, "content": content })))
}

async fn toggle_comment_reaction(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number, comment_id)): AxumPath<(String, u64, u64)>,
    Json(req): Json<ReactionToggleRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let _ = number;
    let content = normalize_reaction(&req.content)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let viewer = client.viewer_login().await.map_err(map_github_error)?;
    let reactions = client
        .list_comment_reactions(&remote.owner, &remote.name, comment_id)
        .await
        .map_err(map_github_error)?;
    let mine = reactions.iter().find(|reaction| {
        reaction.content == content
            && reaction
                .user
                .as_ref()
                .map(|user| user.login.eq_ignore_ascii_case(&viewer))
                .unwrap_or(false)
    });
    let target = req.active.unwrap_or(mine.is_none());
    if target {
        if mine.is_none() {
            client
                .create_comment_reaction(&remote.owner, &remote.name, comment_id, &content)
                .await
                .map_err(map_github_error)?;
        }
    } else if let Some(reaction) = mine {
        client
            .delete_comment_reaction(&remote.owner, &remote.name, comment_id, reaction.id)
            .await
            .map_err(map_github_error)?;
    }
    Ok(Json(json!({ "active": target, "content": content })))
}

fn normalize_reaction(content: &str) -> AppResult<String> {
    let content = content.trim();
    if REACTION_CONTENTS.contains(&content) {
        Ok(content.to_string())
    } else {
        Err(AppError::bad_request(
            "Reaction 类型不受支持（+1/-1/laugh/hooray/confused/heart/rocket/eyes）",
        ))
    }
}

async fn get_pending_review(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, number)): AxumPath<(String, u64)>,
) -> AppResult<Json<Value>> {
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let review = client
        .pending_review(&remote.owner, &remote.name, number)
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({ "review": review })))
}

async fn delete_pending_review(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number, review_id)): AxumPath<(String, u64, u64)>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    client
        .delete_pending_review(&remote.owner, &remote.name, number, review_id)
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({ "deleted": true })))
}

#[derive(Debug, Deserialize)]
struct CompareQuery {
    base: String,
    head: String,
}

async fn compare_branches(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    Query(query): Query<CompareQuery>,
) -> AppResult<Json<github::CompareResult>> {
    let base = query.base.trim();
    let head = query.head.trim();
    if base.is_empty() || head.is_empty() {
        return Err(AppError::bad_request("请选择源分支与目标分支后再预览变更"));
    }
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let compare = client
        .compare(&remote.owner, &remote.name, base, head)
        .await
        .map_err(map_github_error)?;
    Ok(Json(compare))
}

async fn account_meta(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(account_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    check_host(&headers)?;
    let account = state
        .github
        .resolve_account(None, Some(&account_id))
        .await
        .map_err(map_github_error)?;
    let client = state
        .github
        .client(&account)
        .await
        .map_err(map_github_error)?;
    let meta = client.server_meta().await.map_err(map_github_error)?;
    Ok(Json(json!({
        "server": account.server.host(),
        "installed_version": meta.installed_version,
        "verifiable_password_authentication": meta.verifiable_password_authentication,
    })))
}

#[derive(Debug, Deserialize)]
struct ApplySuggestionRequest {
    /// 评论中第几个 ```suggestion 块（默认 0）
    #[serde(default)]
    block_index: Option<usize>,
}

/// 把评论中的 Suggested Change 应用到本地工作区文件。
///
/// 安全/正确性约束：
/// - 只允许应用到仓库相对路径（拒绝绝对路径与 `..`）；
/// - 当前分支必须等于 PR 的 head 分支（否则行号可能错位）；
/// - 只支持新文件侧（RIGHT）建议；
/// - 原子写入（临时文件 + rename）。
async fn apply_suggestion(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number, comment_id)): AxumPath<(String, u64, u64)>,
    Json(req): Json<ApplySuggestionRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let comment = client
        .get_review_comment(&remote.owner, &remote.name, comment_id)
        .await
        .map_err(map_github_error)?;
    let Some(path) = comment.path.as_deref().filter(|value| !value.is_empty()) else {
        return Err(AppError::bad_request("该评论没有关联文件，无法应用建议"));
    };
    let Some(target_line) = comment.line.or(comment.original_line) else {
        return Err(AppError::bad_request("该评论没有行号信息，无法应用建议"));
    };
    if comment
        .side
        .as_deref()
        .map(|side| side.eq_ignore_ascii_case("LEFT"))
        .unwrap_or(false)
    {
        return Err(AppError::bad_request(
            "只能应用新文件侧（RIGHT）的 Suggested Change",
        ));
    }
    if path.starts_with('/') || path.contains("..") {
        return Err(AppError::invalid_path("建议关联的文件路径不合法"));
    }

    let pull = client
        .get_pull(&remote.owner, &remote.name, number)
        .await
        .map_err(map_github_error)?;
    let head_ref = pull.head.ref_name.trim();
    if head_ref.is_empty() {
        return Err(AppError::bad_request("无法确定 PR 的源分支，请刷新后重试"));
    }
    let current = state
        .git_executor
        .run_utf8(&root, &["rev-parse", "--abbrev-ref", "HEAD"], false)
        .await?;
    let current = current.stdout.trim();
    if current != head_ref {
        return Err(AppError::conflict(format!(
            "请先检出 PR 分支 {head_ref} 后再应用建议（当前分支：{current}）"
        )));
    }

    let blocks = extract_suggestion_blocks(&comment.body);
    let index = req.block_index.unwrap_or(0);
    let Some(snippet) = blocks.get(index) else {
        return Err(AppError::bad_request(
            "该评论中没有可应用的 Suggested Change（suggestion 代码块）",
        ));
    };

    let target = root.join(path);
    let original = tokio::fs::read_to_string(&target).await.map_err(|error| {
        AppError::not_found(format!(
            "本地文件 {path} 读取失败，请确认已检出文件后重试：{error}"
        ))
    })?;
    let trailing_newline = original.ends_with('\n');
    let mut lines: Vec<String> = original.split('\n').map(|line| line.to_string()).collect();
    if trailing_newline {
        lines.pop();
    }
    let end_line = target_line as usize;
    let start_line = comment.start_line.unwrap_or(target_line) as usize;
    if start_line == 0 || end_line < start_line || end_line > lines.len() {
        return Err(AppError::conflict(format!(
            "建议行号（{start_line}-{end_line}）与本地文件不匹配，请先同步 PR 分支后重试"
        )));
    }
    let replacement: Vec<String> = if snippet.is_empty() {
        Vec::new()
    } else {
        snippet.split('\n').map(|line| line.to_string()).collect()
    };
    let applied_count = replacement.len();
    lines.splice(start_line - 1..end_line, replacement);
    let mut updated = lines.join("\n");
    if trailing_newline && !updated.is_empty() {
        updated.push('\n');
    }
    let tmp = target.with_extension(format!("{}.heimdall-suggestion.tmp", std::process::id()));
    tokio::fs::write(&tmp, updated.as_bytes())
        .await
        .map_err(|error| {
            AppError::internal(format!("写入建议失败，请检查文件权限后重试：{error}"))
        })?;
    tokio::fs::rename(&tmp, &target)
        .await
        .map_err(|error| AppError::internal(format!("保存建议文件失败，请重试：{error}")))?;

    Ok(Json(json!({
        "path": path,
        "start_line": start_line,
        "end_line": end_line,
        "applied_lines": applied_count,
        "deleted": applied_count == 0,
        "branch": current,
    })))
}

/// 提取评论中的 ```suggestion 代码块内容（已去掉围栏与尾换行）。
fn extract_suggestion_blocks(body: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in body.lines() {
        if let Some(buffer) = current.as_mut() {
            if line.trim() == "```" {
                let block = buffer.trim_end_matches('\n').to_string();
                blocks.push(block);
                current = None;
            } else {
                buffer.push_str(line);
                buffer.push('\n');
            }
        } else if line.trim_start().starts_with("```suggestion") {
            current = Some(String::new());
        }
    }
    blocks
}

// ---------------- Issues ----------------

#[derive(Debug, Deserialize)]
struct IssueListQuery {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    search: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    per_page: Option<u32>,
}

/// 单个 Issue 详情（W-10）：聚合 issue + 评论 + 时间线，供前端详情抽屉。
async fn get_issue(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, number)): AxumPath<(String, u64)>,
) -> AppResult<Json<Value>> {
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let issue: GithubIssue = client
        .get_issue(&remote.owner, &remote.name, number)
        .await
        .map_err(map_github_error)?;
    let (comments, timeline) = tokio::join!(
        client.list_issue_comments(&remote.owner, &remote.name, number),
        client.list_timeline(&remote.owner, &remote.name, number),
    );
    let mut partial_errors: Vec<String> = Vec::new();
    let comments = soft_partial(
        comments,
        "评论",
        Vec::<GithubIssueComment>::new(),
        &mut partial_errors,
    )?;
    let timeline = soft_partial(timeline, "时间线", Vec::<Value>::new(), &mut partial_errors)?;
    Ok(Json(json!({
        "issue": issue,
        "comments": comments,
        "timeline": timeline,
        "partial_errors": partial_errors,
    })))
}

#[derive(Debug, Deserialize)]
struct DeleteBranchRequest {
    branch: String,
}

/// 删除远程分支（PR 合并后的清理动作，验收 §5.5.3）。
async fn delete_remote_branch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<DeleteBranchRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let branch = req.branch.trim();
    if branch.is_empty() {
        return Err(AppError::bad_request("请选择要删除的远程分支后重试"));
    }
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    client
        .delete_branch(&remote.owner, &remote.name, branch)
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({ "deleted": true, "branch": branch })))
}

/// Tasks 平台适配端点：Issue → 任务实体（过滤 PR）。
async fn list_tasks(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    Query(query): Query<IssueListQuery>,
) -> AppResult<Json<Value>> {
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let page = client
        .list_tasks(
            &remote.owner,
            &remote.name,
            query.state.as_deref().unwrap_or("open"),
            query.page.unwrap_or(1),
            query.per_page.unwrap_or(30),
        )
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({
        "items": page.items,
        "page": page.page,
        "per_page": page.per_page,
        "has_next": page.has_next,
    })))
}

async fn list_issues(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    Query(query): Query<IssueListQuery>,
) -> AppResult<Json<Value>> {
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let page = query.page.unwrap_or(1);
    let per_page = query.per_page.unwrap_or(30);
    let result = match query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(term) => {
            let scoped = format!("repo:{}/{} is:issue {term}", remote.owner, remote.name);
            client.search_issues(&scoped, page, per_page).await
        }
        None => {
            client
                .list_issues(
                    &remote.owner,
                    &remote.name,
                    query.state.as_deref().unwrap_or("open"),
                    page,
                    per_page,
                )
                .await
        }
    }
    .map_err(map_github_error)?;
    // Issues API 会返回 PR，这里过滤掉（PR 走 PR 面板）。
    let mut items = result.items;
    items.retain(|issue| !issue.is_pull_request());
    Ok(Json(json!({
        "items": items,
        "page": result.page,
        "per_page": result.per_page,
        "has_next": result.has_next,
    })))
}

#[derive(Debug, Deserialize)]
struct CreateIssueCommentRequest {
    body: String,
}

async fn create_issue_comment(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, number)): AxumPath<(String, u64)>,
    Json(req): Json<CreateIssueCommentRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (_root, remote, project_path) = require_remote(&state, &project_id).await?;
    if req.body.trim().is_empty() {
        return Err(AppError::bad_request("请填写评论内容后再提交"));
    }
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let comment = client
        .create_issue_comment(&remote.owner, &remote.name, number, req.body.trim())
        .await
        .map_err(map_github_error)?;
    Ok(Json(json!({ "item": comment })))
}

// ---------------- Share Project ----------------

#[derive(Debug, Deserialize)]
struct ShareProjectRequest {
    /// 新仓库名（缺省用项目目录名）
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    private: bool,
    #[serde(default)]
    description: Option<String>,
    /// 是否创建后立即推送当前分支（默认 true）
    #[serde(default = "default_true")]
    push: bool,
}

async fn share_project(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<ShareProjectRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .github
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_github_error)?;
    let name = req.name.clone().unwrap_or_else(|| {
        root.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "heimdall-project".to_string())
    });
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad_request(
            "仓库名不能为空，请填写新 GitHub 仓库名后重试",
        ));
    }
    // W-13：Share Project 只负责“把还没有远程的项目分享出去”。
    // 已有 origin 时不覆盖（否则会破坏 GitLab/其它远程配置），先拒绝再建仓。
    let remotes = state.git_executor.remotes(&root).await.unwrap_or_default();
    if remotes.iter().any(|remote| remote.name == "origin") {
        return Err(AppError::remote_exists(
            "项目已存在 origin 远程，请先移除或重命名 origin 后再分享，避免覆盖现有远程配置",
        ));
    }
    let created = client
        .create_repo(&name, req.private, req.description.as_deref())
        .await
        .map_err(map_github_error)?;
    let clone_url = created
        .clone_url
        .clone()
        .unwrap_or_else(|| format!("https://github.com/{}.git", created.full_name));

    // 仅在无 origin 时写入（上面已拦截覆盖场景）。
    state
        .git_executor
        .remote_add(&root, "origin", &clone_url)
        .await?;

    let mut pushed = false;
    let mut branch = String::new();
    if req.push {
        let head = state
            .git_executor
            .run_utf8(&root, &["rev-parse", "--abbrev-ref", "HEAD"], false)
            .await?;
        branch = head.stdout.trim().to_string();
        if branch.is_empty() || branch == "HEAD" {
            return Err(AppError::detached_head(
                "当前处于游离 HEAD 状态，请先切换到分支后再分享项目",
            ));
        }
        state
            .git_executor
            .push(&root, "origin", &branch, false, false)
            .await?;
        pushed = true;
    }

    Ok(Json(json!({
        "repo": created,
        "remote_url": clone_url,
        "branch": branch,
        "pushed": pushed,
    })))
}

// ---------------- Actions Schema ----------------

#[derive(Debug, Deserialize)]
struct ValidateActionsRequest {
    /// 仓库相对路径（决定 workflow/action 类型）
    path: String,
    /// 文件内容；缺省时从工作区读取
    #[serde(default)]
    content: Option<String>,
}

async fn validate_actions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<ValidateActionsRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    let path = req.path.trim();
    if path.is_empty() || path.starts_with('/') || path.contains("..") {
        return Err(AppError::invalid_path(
            "Actions 文件路径不合法，请使用仓库相对路径",
        ));
    }
    if !crate::github_actions::is_actions_file(path) {
        return Err(AppError::bad_request(
            "该文件不是 GitHub Actions 文件（需为 action.yml/action.yaml 或 .github/workflows/*.yml）",
        ));
    }
    let content = match req.content {
        Some(content) => content,
        None => tokio::fs::read_to_string(root.join(path))
            .await
            .map_err(|error| {
                AppError::not_found(format!("读取 {path} 失败，请确认文件存在后重试：{error}"))
            })?,
    };
    let result = crate::github_actions::validate(path, &content);
    let value = serde_json::to_value(&result)
        .map_err(|error| AppError::internal(format!("序列化校验结果失败：{error}")))?;
    Ok(Json(value))
}

async fn actions_schema(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    // 仅校验项目存在（schema 本身是静态元信息，不需要 GitHub 调用）。
    let _root = resolve_project_root(&state, &project_id).await?;
    Ok(Json(json!({
        "workflow": {
            "globs": [".github/workflows/*.yml", ".github/workflows/*.yaml"],
            "schema_url": "https://json.schemastore.org/github-workflow.json",
        },
        "action": {
            "globs": ["action.yml", "action.yaml"],
            "schema_url": "https://json.schemastore.org/github-action.json",
        },
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_github_errors_to_http_semantics() {
        let auth = map_github_error(github::GithubError::auth());
        assert_eq!(auth.status(), axum::http::StatusCode::UNAUTHORIZED);

        let forbidden = map_github_error(github::GithubError::forbidden());
        assert_eq!(forbidden.status(), axum::http::StatusCode::FORBIDDEN);

        let limited = map_github_error(github::GithubError::rate_limited(Some(30)));
        assert_eq!(limited.status(), axum::http::StatusCode::TOO_MANY_REQUESTS);

        let not_found = map_github_error(github::GithubError::not_found("仓库"));
        assert_eq!(not_found.status(), axum::http::StatusCode::NOT_FOUND);

        let upstream = map_github_error(github::GithubError::network("reset"));
        assert_eq!(upstream.status(), axum::http::StatusCode::BAD_GATEWAY);
    }

    #[test]
    fn copies_detail_and_retry_after() {
        let err = github::GithubError::rate_limited(Some(42));
        let mapped = map_github_error(err);
        let json = mapped.to_payload();
        assert_eq!(json["error"]["retry_after_secs"], 42);
        assert_eq!(json["error"]["code"], "RATE_LIMITED");
    }
}
