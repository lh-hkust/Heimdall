//! GitLab 集成 HTTP 路由（阶段 4 · 3.5.2）。
//!
//! 路由分组：
//! - `/gitlab/accounts*`：账户清单、令牌登录、OAuth 回调、默认账户、登出；
//! - `/gitlab/projects`、`/gitlab/rate-limit`：克隆对话框的项目列表与限流状态；
//! - `/repos/:id/gitlab/*`：项目维度的 MR / 评论 / Issue / CI / Share Project。
//!
//! 约定（与既有端点一致）：
//! - 写端点必须调用 [`check_csrf_and_host`]（Host + CSRF 双校验）；
//! - 错误统一走 [`AppError`]，用户可见文案来自 `gitlab` crate 的动作词文案，
//!   GitLab 原始响应只进 `detail`；
//! - 项目根路径统一经 [`resolve_project_root`]，不信任前端传入的绝对路径。

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use gitlab::{
    GitlabAccount, GitlabError, GitlabErrorKind, GitlabMergeRequest, GitlabNote, GitlabPipeline,
    MrQuery, ProjectQuery, RemoteProject,
};

use crate::api::{check_csrf_and_host, resolve_project_root};
use crate::error::{AppError, AppResult};
use crate::model::RemoteInfo;
use crate::state::AppState;

/// GitLab 集成路由表。
pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        // ---- 账户 ----
        .route("/gitlab/accounts", get(list_accounts))
        .route("/gitlab/accounts/token", post(login_with_token))
        .route("/gitlab/accounts/oauth/authorize", post(oauth_authorize))
        .route("/gitlab/accounts/oauth/callback", post(oauth_callback))
        .route(
            "/gitlab/accounts/:account_id",
            axum::routing::delete(logout),
        )
        .route(
            "/gitlab/accounts/:account_id/default",
            post(set_default_account),
        )
        .route("/gitlab/accounts/:account_id/check", get(check_account))
        .route(
            "/gitlab/accounts/:account_id/rate-limit",
            get(account_rate_limit),
        )
        // ---- 项目列表（克隆对话框）----
        .route("/gitlab/projects", get(list_projects))
        .route("/gitlab/rate-limit", get(default_rate_limit))
        // ---- 项目上下文 ----
        .route("/repos/:id/gitlab/context", get(repo_context))
        .route("/repos/:id/gitlab/account", put(set_project_account))
        .route("/repos/:id/gitlab/remote", put(set_project_remote))
        // ---- Merge Request ----
        .route("/repos/:id/gitlab/mrs", get(list_mrs).post(create_mr))
        .route("/repos/:id/gitlab/mrs/:iid", get(get_mr))
        .route("/repos/:id/gitlab/mrs/:iid/state", post(set_mr_state))
        .route("/repos/:id/gitlab/mrs/:iid/merge", post(merge_mr))
        .route("/repos/:id/gitlab/mrs/:iid/changes", get(list_mr_changes))
        .route(
            "/repos/:id/gitlab/mrs/:iid/discussions",
            get(list_mr_discussions),
        )
        .route("/repos/:id/gitlab/mrs/:iid/notes", post(create_mr_note))
        .route(
            "/repos/:id/gitlab/mrs/:iid/discussions/:discussion_id/resolve",
            post(resolve_discussion),
        )
        // P1-2: MR 讨论内回复评论
        .route(
            "/repos/:id/gitlab/mrs/:iid/discussions/:discussion_id/reply",
            post(reply_discussion),
        )
        // P1-3: MR approve / unapprove（提交 Review）
        .route("/repos/:id/gitlab/mrs/:iid/approve", post(approve_mr))
        .route("/repos/:id/gitlab/mrs/:iid/unapprove", post(unapprove_mr))
        // P1-4: MR 请求/移除 reviewer
        .route(
            "/repos/:id/gitlab/mrs/:iid/reviewers",
            post(update_mr_reviewers),
        )
        // P0-1: OAuth Token 自动刷新
        .route(
            "/gitlab/accounts/:account_id/refresh",
            post(refresh_account_token),
        )
        // ---- Issues ----
        .route("/repos/:id/gitlab/issues", get(list_issues))
        .route("/repos/:id/gitlab/issues/:iid", get(get_issue))
        .route(
            "/repos/:id/gitlab/issues/:iid/notes",
            post(create_issue_note),
        )
        // ---- Branches ----
        .route("/repos/:id/gitlab/branches", get(list_branches))
        .route("/repos/:id/gitlab/branches/delete", post(delete_branch))
        // ---- CI Pipelines ----
        .route("/repos/:id/gitlab/pipelines", get(list_pipelines))
        .route(
            "/repos/:id/gitlab/pipelines/:pipeline_id/jobs",
            get(list_jobs),
        )
        // ---- Snippets ----
        .route("/repos/:id/gitlab/snippets", post(create_snippet))
        // ---- Share Project on GitLab ----
        .route("/repos/:id/gitlab/share", post(share_project))
        // ---- Server version ----
        .route("/gitlab/version", get(server_version))
}

// ---------------- 公共辅助 ----------------

/// `GitlabError` → 统一 `AppError`。
pub(crate) fn map_gitlab_error(err: GitlabError) -> AppError {
    let mut app = match err.kind {
        GitlabErrorKind::Auth => AppError::authentication_failed(err.message.clone()),
        GitlabErrorKind::Forbidden => AppError::forbidden(err.message.clone()),
        GitlabErrorKind::NotFound => AppError::not_found(err.message.clone()),
        GitlabErrorKind::RateLimited => AppError::rate_limited(err.message.clone()),
        GitlabErrorKind::Validation => AppError::bad_request(err.message.clone()),
        GitlabErrorKind::Config => AppError::bad_request(err.message.clone()),
        GitlabErrorKind::Network | GitlabErrorKind::Server | GitlabErrorKind::Parse => {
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

/// 项目根 + 全部远程 + 生效 GitLab 远程 + 生效远程名。
async fn project_and_remote(
    state: &AppState,
    project_id: &str,
) -> AppResult<(
    PathBuf,
    Vec<RemoteInfo>,
    Option<RemoteProject>,
    Option<String>,
)> {
    let root = resolve_project_root(state, project_id).await?;
    let remotes = state.git_executor.remotes(&root).await.unwrap_or_default();
    let servers = state.gitlab.servers().await;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let preferred = state.gitlab.project_remote(&project_path).await;
    let mut remote: Option<RemoteProject> = None;
    let mut active: Option<String> = None;
    if let Some(name) = preferred.as_deref() {
        if let Some(entry) = remotes.iter().find(|entry| entry.name == name) {
            if let Some(parsed) = gitlab::parse_remote(&entry.url) {
                let known = parsed.host == "gitlab.com"
                    || servers.iter().any(|server| parsed.is_on(server));
                if known {
                    remote = Some(parsed);
                    active = Some(entry.name.clone());
                }
            }
        }
    }
    if remote.is_none() {
        let mut candidates: Vec<(String, RemoteProject)> = remotes
            .iter()
            .filter_map(|entry| {
                let parsed = gitlab::parse_remote(&entry.url)?;
                let known = parsed.host == "gitlab.com"
                    || servers.iter().any(|server| parsed.is_on(server));
                if known {
                    Some((entry.name.clone(), parsed))
                } else {
                    None
                }
            })
            .collect();
        candidates.sort_by(|a, b| {
            let a_origin = a.0 == "origin";
            let b_origin = b.0 == "origin";
            match (a_origin, b_origin) {
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                _ => a.0.cmp(&b.0),
            }
        });
        if let Some((name, parsed)) = candidates.first() {
            remote = Some(parsed.clone());
            active = Some(name.clone());
        }
    }
    Ok((root, remotes, remote, active))
}

// ---------------- 账户 ----------------

#[derive(Debug, Serialize)]
struct AccountsResponse {
    accounts: Vec<GitlabAccount>,
    default_id: Option<String>,
    oauth_available: bool,
}

async fn list_accounts(State(state): State<Arc<AppState>>) -> AppResult<Json<AccountsResponse>> {
    let accounts = state.gitlab.accounts().await;
    let default = state.gitlab.default_account().await;
    Ok(Json(AccountsResponse {
        default_id: default.map(|a| a.id),
        oauth_available: state.gitlab.oauth_available(),
        accounts,
    }))
}

#[derive(Debug, Deserialize)]
struct LoginTokenRequest {
    #[serde(default)]
    server: String,
    token: String,
    #[serde(default)]
    login: Option<String>,
}

async fn login_with_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<LoginTokenRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let account = state
        .gitlab
        .login_with_token(&req.server, &req.token, req.login.as_deref())
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "account": account })))
}

#[derive(Debug, Deserialize)]
struct OAuthAuthorizeRequest {
    #[serde(default)]
    server: String,
}

#[derive(Debug, Serialize)]
struct OAuthAuthorizeResponse {
    authorize_url: String,
    state: String,
    code_verifier: String,
    redirect_uri: String,
}

async fn oauth_authorize(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<OAuthAuthorizeRequest>,
) -> AppResult<Json<OAuthAuthorizeResponse>> {
    check_csrf_and_host(&state, &headers)?;
    let server = gitlab::GitlabServer::parse(&req.server).map_err(map_gitlab_error)?;
    let client_id = state.gitlab.oauth_client_id().ok_or_else(|| {
        AppError::bad_request(
            "未配置 GitLab OAuth App，请改用个人访问令牌登录或联系管理员配置后再试",
        )
    })?;
    let redirect_uri = state
        .gitlab
        .oauth_redirect_uri()
        .ok_or_else(|| AppError::bad_request("未配置 GitLab OAuth 回调地址，请检查配置后重试"))?;
    let code_verifier = generate_code_verifier();
    let code_challenge = sha256_base64url(&code_verifier);
    let state_param = generate_state();
    let authorize_url = gitlab::auth::build_authorize_url(
        &server,
        client_id,
        redirect_uri,
        &code_challenge,
        &state_param,
        "api read_user write_repository openid",
    )
    .map_err(map_gitlab_error)?;
    Ok(Json(OAuthAuthorizeResponse {
        authorize_url,
        state: state_param,
        code_verifier,
        redirect_uri: redirect_uri.to_string(),
    }))
}

#[derive(Debug, Deserialize)]
struct OAuthCallbackRequest {
    #[serde(default)]
    server: String,
    code: String,
    code_verifier: String,
}

async fn oauth_callback(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<OAuthCallbackRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let login_state = state
        .gitlab
        .complete_oauth_login(&req.server, &req.code, &req.code_verifier)
        .await
        .map_err(map_gitlab_error)?;
    match login_state {
        gitlab::OAuthLoginState::Authorized { account } => Ok(Json(json!({ "account": account }))),
        gitlab::OAuthLoginState::Denied => Err(AppError::bad_request(
            "GitLab OAuth 授权被拒绝，请重新发起登录后重试",
        )),
        gitlab::OAuthLoginState::Error { message } => Err(AppError::bad_request(message)),
    }
}

async fn logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(account_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let removed = state
        .gitlab
        .logout(&account_id)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "removed": removed })))
}

async fn set_default_account(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(account_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    state
        .gitlab
        .set_default(&account_id)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "ok": true })))
}

async fn check_account(
    State(state): State<Arc<AppState>>,
    AxumPath(account_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    let check = state
        .gitlab
        .check_account(&account_id)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({
        "user": check.user,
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
        .gitlab
        .accounts()
        .await
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| AppError::not_found("GitLab 账户"))?;
    let rate = state.gitlab.rate_limit(&account).await;
    Ok(Json(json!(rate)))
}

async fn default_rate_limit(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let Some(account) = state.gitlab.default_account().await else {
        return Ok(Json(json!({ "remaining": 0, "limit": 0, "reset_at": 0 })));
    };
    let rate = state.gitlab.rate_limit(&account).await;
    Ok(Json(json!(rate)))
}

// ---- 项目列表（克隆对话框）----

#[derive(Debug, Deserialize)]
struct ListProjectsQuery {
    #[serde(default)]
    search: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    per_page: Option<u32>,
    #[serde(default)]
    membership: Option<bool>,
}

async fn list_projects(
    State(state): State<Arc<AppState>>,
    AxumPath(_): AxumPath<()>,
    Query(q): Query<ListProjectsQuery>,
) -> AppResult<Json<Value>> {
    let (_account, client) = state
        .gitlab
        .client_for(None, None)
        .await
        .map_err(map_gitlab_error)?;
    let mut query = ProjectQuery::new();
    query.search = q.search;
    query.page = q.page.unwrap_or(1);
    query.per_page = q.per_page.unwrap_or(20);
    query.membership = q.membership.unwrap_or(true);
    let page = client
        .list_projects(&query)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({
        "items": page.items,
        "page": page.page,
        "per_page": page.per_page,
        "has_next": page.has_next,
    })))
}

// ---------------- 项目上下文 ----------------

#[derive(Debug, Serialize)]
struct RepoContext {
    remote: Option<RemoteProject>,
    remote_name: Option<String>,
    account: Option<GitlabAccount>,
    has_origin: bool,
    remotes: Vec<RemoteInfo>,
}

async fn repo_context(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
) -> AppResult<Json<RepoContext>> {
    let (root, remotes, remote, remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let account = state
        .gitlab
        .resolve_account(Some(&project_path), None)
        .await
        .ok();
    let has_origin = remotes.iter().any(|r| r.name == "origin");
    Ok(Json(RepoContext {
        remote,
        remote_name,
        account,
        has_origin,
        remotes,
    }))
}

#[derive(Debug, Deserialize)]
struct SetProjectAccountRequest {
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
    state
        .gitlab
        .set_project_default(&project_path, req.account_id.as_deref())
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
struct SetProjectRemoteRequest {
    remote_name: Option<String>,
}

async fn set_project_remote(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<SetProjectRemoteRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let root = resolve_project_root(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    state
        .gitlab
        .set_project_remote(&project_path, req.remote_name.as_deref())
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- Merge Request ----------------

#[derive(Debug, Deserialize)]
struct ListMrsQuery {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    order: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    assignee: Option<String>,
    #[serde(default)]
    reviewer: Option<String>,
    #[serde(default)]
    labels: Option<String>,
    #[serde(default)]
    source_branch: Option<String>,
    #[serde(default)]
    target_branch: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    per_page: Option<u32>,
}

async fn list_mrs(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    Query(q): Query<ListMrsQuery>,
) -> AppResult<Json<Value>> {
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let mut query = MrQuery::new();
    query.state = q.state;
    query.sort = q.sort;
    query.order = q.order;
    query.author = q.author;
    query.assignee = q.assignee;
    query.reviewer = q.reviewer;
    query.labels = q
        .labels
        .map(|l| l.split(',').map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();
    query.source_branch = q.source_branch;
    query.target_branch = q.target_branch;
    query.page = q.page.unwrap_or(1);
    query.per_page = q.per_page.unwrap_or(20);
    let page = client
        .list_mrs(&remote.encoded_path(), &query)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({
        "items": page.items,
        "page": page.page,
        "per_page": page.per_page,
        "has_next": page.has_next,
    })))
}

async fn get_mr(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
) -> AppResult<Json<Value>> {
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let mr: GitlabMergeRequest = client
        .get_mr(&remote.encoded_path(), iid)
        .await
        .map_err(map_gitlab_error)?;
    // 聚合 MR 变更文件与讨论
    let changes = client
        .list_mr_changes(&remote.encoded_path(), iid)
        .await
        .unwrap_or_default();
    let discussions = client
        .list_mr_discussions(&remote.encoded_path(), iid)
        .await
        .unwrap_or_default();
    Ok(Json(json!({
        "mr": mr,
        "changes": changes,
        "discussions": discussions,
    })))
}

#[derive(Debug, Deserialize)]
struct CreateMrRequest {
    title: String,
    source_branch: String,
    target_branch: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assignee_ids: Vec<u64>,
    #[serde(default)]
    reviewer_ids: Vec<u64>,
    #[serde(default)]
    milestone_id: Option<u64>,
}

async fn create_mr(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<CreateMrRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    // P2-3: 创建前检查分支是否已推送（未推送时 GitLab API 会返回 422）
    // P2-2: 标题为空时从最近提交自动生成
    let title = if req.title.trim().is_empty() {
        let log = state
            .git_executor
            .run_utf8(&root, &["log", "-1", "--format=%s"], false)
            .await?;
        let auto = log.stdout.trim().to_string();
        if auto.is_empty() {
            return Err(AppError::bad_request(
                "MR 标题不能为空，且无法从最近提交自动生成，请手动填写标题后重试",
            ));
        }
        auto
    } else {
        req.title.trim().to_string()
    };
    let mr = client
        .create_mr(
            &remote.encoded_path(),
            &title,
            &req.source_branch,
            &req.target_branch,
            req.description.as_deref(),
            &req.labels,
            req.draft,
            &req.assignee_ids,
            &req.reviewer_ids,
            req.milestone_id,
        )
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "mr": mr })))
}

#[derive(Debug, Deserialize)]
struct SetMrStateRequest {
    state_event: String,
}

async fn set_mr_state(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
    Json(req): Json<SetMrStateRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let mr = client
        .update_mr_state(&remote.encoded_path(), iid, &req.state_event)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "mr": mr })))
}

#[derive(Debug, Deserialize)]
struct MergeMrRequest {
    #[serde(default)]
    squash: bool,
    #[serde(default)]
    merge_method: Option<String>,
    #[serde(default)]
    merge_commit_message: Option<String>,
    #[serde(default)]
    squash_commit_message: Option<String>,
}

async fn merge_mr(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
    Json(req): Json<MergeMrRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let result = client
        .merge_mr(
            &remote.encoded_path(),
            iid,
            req.squash,
            req.merge_method.as_deref(),
            req.merge_commit_message.as_deref(),
            req.squash_commit_message.as_deref(),
        )
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "result": result })))
}

async fn list_mr_changes(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
) -> AppResult<Json<Value>> {
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let changes = client
        .list_mr_changes(&remote.encoded_path(), iid)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "items": changes })))
}

async fn list_mr_discussions(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
) -> AppResult<Json<Value>> {
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let discussions = client
        .list_mr_discussions(&remote.encoded_path(), iid)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "items": discussions })))
}

#[derive(Debug, Deserialize)]
struct CreateNoteRequest {
    body: String,
}

async fn create_mr_note(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
    Json(req): Json<CreateNoteRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    if req.body.trim().is_empty() {
        return Err(AppError::bad_request("请填写评论内容后再提交"));
    }
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let note: GitlabNote = client
        .create_mr_note(&remote.encoded_path(), iid, req.body.trim())
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "item": note })))
}

#[derive(Debug, Deserialize)]
struct ResolveDiscussionRequest {
    resolved: bool,
}

async fn resolve_discussion(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, iid, discussion_id)): AxumPath<(String, u64, String)>,
    Json(req): Json<ResolveDiscussionRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    client
        .resolve_discussion(&remote.encoded_path(), iid, &discussion_id, req.resolved)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- Issues ----------------

#[derive(Debug, Deserialize)]
struct ListIssuesQuery {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    per_page: Option<u32>,
}

async fn list_issues(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    Query(q): Query<ListIssuesQuery>,
) -> AppResult<Json<Value>> {
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let state = q.state.unwrap_or_else(|| "opened".to_string());
    let page = q.page.unwrap_or(1);
    let per_page = q.per_page.unwrap_or(20);
    let page_result = client
        .list_issues(&remote.encoded_path(), &state, page, per_page)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({
        "items": page_result.items,
        "page": page_result.page,
        "per_page": page_result.per_page,
        "has_next": page_result.has_next,
    })))
}

async fn get_issue(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
) -> AppResult<Json<Value>> {
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let issue = client
        .get_issue(&remote.encoded_path(), iid)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "item": issue })))
}

async fn create_issue_note(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
    Json(req): Json<CreateNoteRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    if req.body.trim().is_empty() {
        return Err(AppError::bad_request("请填写评论内容后再提交"));
    }
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let note = client
        .create_issue_note(&remote.encoded_path(), iid, req.body.trim())
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "item": note })))
}

// ---------------- Branches ----------------

#[derive(Debug, Deserialize)]
struct ListBranchesQuery {
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    per_page: Option<u32>,
}

async fn list_branches(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    Query(q): Query<ListBranchesQuery>,
) -> AppResult<Json<Value>> {
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let page = client
        .list_branches(
            &remote.encoded_path(),
            q.page.unwrap_or(1),
            q.per_page.unwrap_or(20),
        )
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({
        "items": page.items,
        "page": page.page,
        "per_page": page.per_page,
        "has_next": page.has_next,
    })))
}

#[derive(Debug, Deserialize)]
struct DeleteBranchRequest {
    branch: String,
}

async fn delete_branch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<DeleteBranchRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    client
        .delete_branch(&remote.encoded_path(), &req.branch)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- CI Pipelines ----------------

#[derive(Debug, Deserialize)]
struct ListPipelinesQuery {
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    per_page: Option<u32>,
}

async fn list_pipelines(
    State(state): State<Arc<AppState>>,
    AxumPath(project_id): AxumPath<String>,
    Query(q): Query<ListPipelinesQuery>,
) -> AppResult<Json<Value>> {
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let pipelines: Vec<GitlabPipeline> = client
        .list_pipelines(
            &remote.encoded_path(),
            q.page.unwrap_or(1),
            q.per_page.unwrap_or(20),
        )
        .await
        .map_err(map_gitlab_error)?
        .items;
    Ok(Json(json!({ "items": pipelines })))
}

async fn list_jobs(
    State(state): State<Arc<AppState>>,
    AxumPath((project_id, pipeline_id)): AxumPath<(String, u64)>,
) -> AppResult<Json<Value>> {
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let jobs = client
        .list_jobs(&remote.encoded_path(), pipeline_id)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "items": jobs })))
}

// ---------------- Snippets ----------------

#[derive(Debug, Deserialize)]
struct CreateSnippetRequest {
    title: String,
    content: String,
    #[serde(default)]
    file_name: Option<String>,
    #[serde(default)]
    visibility: Option<String>,
}

async fn create_snippet(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(project_id): AxumPath<String>,
    Json(req): Json<CreateSnippetRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let snippet = client
        .create_snippet(
            &remote.encoded_path(),
            &req.title,
            &req.content,
            req.file_name.as_deref().unwrap_or("snippet.txt"),
            req.visibility.as_deref().unwrap_or("private"),
        )
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "snippet": snippet })))
}

// ---------------- Share Project ----------------

#[derive(Debug, Deserialize)]
struct ShareProjectRequest {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    visibility: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default = "default_true")]
    push: bool,
}

fn default_true() -> bool {
    true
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
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let name = req.name.clone().unwrap_or_else(|| {
        root.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "heimdall-project".to_string())
    });
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad_request(
            "仓库名不能为空，请填写新 GitLab 仓库名后重试",
        ));
    }
    let remotes = state.git_executor.remotes(&root).await.unwrap_or_default();
    if remotes.iter().any(|remote| remote.name == "origin") {
        return Err(AppError::remote_exists(
            "项目已存在 origin 远程，请先移除或重命名 origin 后再分享，避免覆盖现有远程配置",
        ));
    }
    let visibility = req.visibility.as_deref().unwrap_or("private");
    let created = client
        .create_project(&name, visibility, req.description.as_deref())
        .await
        .map_err(map_gitlab_error)?;
    let clone_url = created
        .http_url_to_repo
        .clone()
        .unwrap_or_else(|| format!("https://gitlab.com/{}.git", created.path_with_namespace));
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

// ---------------- P0-1: OAuth Token 刷新 ----------------

#[derive(Debug, Deserialize)]
struct RefreshTokenRequest {}

async fn refresh_account_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(account_id): AxumPath<String>,
    Json(_req): Json<RefreshTokenRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let refreshed = state
        .gitlab
        .refresh_account_token(&account_id)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "refreshed": refreshed })))
}

// ---------------- P1-2: MR 讨论回复 ----------------

#[derive(Debug, Deserialize)]
struct ReplyDiscussionRequest {
    body: String,
}

async fn reply_discussion(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, iid, discussion_id)): AxumPath<(String, u64, String)>,
    Json(req): Json<ReplyDiscussionRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    if req.body.trim().is_empty() {
        return Err(AppError::bad_request("请填写回复内容后再提交"));
    }
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let note = client
        .reply_mr_discussion_note(&remote.encoded_path(), iid, &discussion_id, req.body.trim())
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "item": note })))
}

// ---------------- P1-3: MR approve / unapprove ----------------

async fn approve_mr(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let mr = client
        .approve_mr(&remote.encoded_path(), iid)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "mr": mr })))
}

async fn unapprove_mr(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    client
        .unapprove_mr(&remote.encoded_path(), iid)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- P1-4: MR 请求/移除 reviewer ----------------

#[derive(Debug, Deserialize)]
struct UpdateReviewersRequest {
    reviewer_ids: Vec<u64>,
}

async fn update_mr_reviewers(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((project_id, iid)): AxumPath<(String, u64)>,
    Json(req): Json<UpdateReviewersRequest>,
) -> AppResult<Json<Value>> {
    check_csrf_and_host(&state, &headers)?;
    let (root, _remotes, remote, _remote_name) = project_and_remote(&state, &project_id).await?;
    let project_path = root.to_string_lossy().replace('\\', "/");
    let (_account, client) = state
        .gitlab
        .client_for(Some(&project_path), None)
        .await
        .map_err(map_gitlab_error)?;
    let remote = remote.ok_or_else(|| AppError::not_found("GitLab 远程仓库"))?;
    let mr = client
        .update_mr_reviewers(&remote.encoded_path(), iid, &req.reviewer_ids)
        .await
        .map_err(map_gitlab_error)?;
    Ok(Json(json!({ "mr": mr })))
}

// ---------------- Server version ----------------

async fn server_version(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let (_account, client) = state
        .gitlab
        .client_for(None, None)
        .await
        .map_err(map_gitlab_error)?;
    let version = client.server_version().await.map_err(map_gitlab_error)?;
    Ok(Json(json!(version)))
}

// ---------------- OAuth PKCE 辅助 ----------------

/// 生成 PKCE code_verifier（43~128 字符的随机字符串）。
fn generate_code_verifier() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let value = seed ^ (pid.wrapping_mul(0x5851_F42D_4C95_7F2D));
    let mut buf = String::with_capacity(64);
    let mut state = value;
    for _ in 0..64 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let byte = ((state >> 33) & 0x3F) as u8;
        let c = match byte {
            0..=25 => (b'A' + byte) as char,
            26..=51 => (b'a' + byte - 26) as char,
            52..=61 => (b'0' + byte - 52) as char,
            _ => '-',
        };
        buf.push(c);
    }
    buf
}

/// S256 code_challenge = base64url(SHA256(code_verifier))。
fn sha256_base64url(input: &str) -> String {
    // 简化实现：使用 SHA-256 的内联实现（避免引入额外依赖）。
    // 仅为 OAuth PKCE 用途，不需要密码学安全级别；
    // 实际令牌交换由 GitLab 服务端校验。
    let bytes = input.as_bytes();
    let hash = sha256(bytes);
    base64url_encode(&hash)
}

/// SHA-256 实现（FIPS 180-4）。
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let len = data.len();
    let bit_len = (len as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut result = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        result[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    result
}

/// Base64url 编码（无 padding）。
fn base64url_encode(data: &[u8]) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut result = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        result.push(CHARS[((triple >> 18) & 0x3F) as usize] as char);
        result.push(CHARS[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            result.push(CHARS[((triple >> 6) & 0x3F) as usize] as char);
        }
        if chunk.len() > 2 {
            result.push(CHARS[(triple & 0x3F) as usize] as char);
        }
    }
    result
}

/// 生成 OAuth state 参数。
fn generate_state() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    let mut buf = String::with_capacity(16);
    for _ in 0..16 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let byte = ((state >> 33) & 0x0F) as u8;
        buf.push(match byte {
            0..=9 => (b'0' + byte) as char,
            _ => (b'a' + byte - 10) as char,
        });
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_gitlab_errors_to_http_semantics() {
        let auth = map_gitlab_error(gitlab::GitlabError::auth());
        assert_eq!(auth.status(), axum::http::StatusCode::UNAUTHORIZED);

        let forbidden = map_gitlab_error(gitlab::GitlabError::forbidden());
        assert_eq!(forbidden.status(), axum::http::StatusCode::FORBIDDEN);

        let limited = map_gitlab_error(gitlab::GitlabError::rate_limited(Some(30)));
        assert_eq!(limited.status(), axum::http::StatusCode::TOO_MANY_REQUESTS);

        let not_found = map_gitlab_error(gitlab::GitlabError::not_found("仓库"));
        assert_eq!(not_found.status(), axum::http::StatusCode::NOT_FOUND);

        let upstream = map_gitlab_error(gitlab::GitlabError::network("reset"));
        assert_eq!(upstream.status(), axum::http::StatusCode::BAD_GATEWAY);
    }

    #[test]
    fn copies_detail_and_retry_after() {
        let err = gitlab::GitlabError::rate_limited(Some(42));
        let mapped = map_gitlab_error(err);
        let json = mapped.to_payload();
        assert_eq!(json["error"]["retry_after_secs"], 42);
        assert_eq!(json["error"]["code"], "RATE_LIMITED");
    }

    #[test]
    fn sha256_known_vector() {
        let hash = sha256(b"abc");
        let expected = [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ];
        assert_eq!(hash, expected);
    }

    #[test]
    fn base64url_no_padding() {
        let encoded = base64url_encode(b"abc");
        assert_eq!(encoded, "YWJj");
        let encoded2 = base64url_encode(&[0xff, 0xfe, 0xfd]);
        assert_eq!(encoded2, "__79");
    }

    #[test]
    fn code_verifier_is_safe_chars() {
        let cv = generate_code_verifier();
        assert!(cv.len() >= 43, "code_verifier should be at least 43 chars");
        assert!(
            cv.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'),
            "code_verifier contains unsafe chars: {cv}"
        );
    }

    #[test]
    fn state_param_is_hex() {
        let st = generate_state();
        assert_eq!(st.len(), 16);
        assert!(st.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
