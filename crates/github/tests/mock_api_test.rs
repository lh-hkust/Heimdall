//! GitHub 客户端集成测试（本地 axum mock，不发真实 GitHub 请求）。
//!
//! 覆盖提案 §4.5 决策 12「Mock API」与 §5 验收标准的核心链路，并覆盖审计修复：
//! - 令牌校验（登录名 + scopes）；
//! - 仓库分页（`Link` 头）与 ETag 条件请求；
//! - **写后缓存失效（W-03）**：创建 PR/评论后列表立即可见；
//! - **幂等重试策略（W-07）**：GET 5xx 重试一次、POST 5xx 不重试；
//! - **元信息专用端点（W-05）**：requested_reviewers / labels / assignees；
//! - **限流实时查询（W-06）**；
//! - PR 列表 / 创建 / 合并、Issue 列表/详情、check-runs；
//! - 限流错误分类与 401 鉴权错误分类。

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{OriginalUri, Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use github::{GithubClient, GithubErrorKind, GithubServer, PullQuery};

#[derive(Default)]
struct MockState {
    /// 每个 `METHOD path` 的请求次数
    calls: std::sync::Mutex<HashMap<String, u32>>,
    /// PR 列表（创建 PR 后变化，用于验证缓存失效）
    pulls: std::sync::Mutex<Vec<Value>>,
    /// 行内评审评论（发表后变化）
    review_comments: std::sync::Mutex<Vec<Value>>,
    /// 元信息端点命中记录（requested_reviewers / labels / assignees）
    meta_hits: std::sync::Mutex<Vec<String>>,
    rate_requests: std::sync::Mutex<u32>,
    fail_get_seen: std::sync::Mutex<u32>,
    fail_post_seen: std::sync::Mutex<u32>,
    /// PR 上的 reactions（REST 原始条目）
    reactions: std::sync::Mutex<Vec<Value>>,
    /// 被删除的 pending review id
    deleted_reviews: std::sync::Mutex<Vec<u64>>,
    /// 最近一次搜索 query（断言过滤词被正确拼进 q）
    search_query: std::sync::Mutex<String>,
    /// compare 请求路径（断言 base...head 编码）
    compare_path: std::sync::Mutex<String>,
    /// GHE /meta 请求次数
    meta_requests: std::sync::Mutex<u32>,
}

impl MockState {
    fn new() -> Self {
        let state = Self::default();
        *state.pulls.lock().unwrap() = vec![json!({
            "number": 7,
            "title": "Add feature",
            "state": "open",
            "user": {"login": "octocat"},
            "head": {"ref": "feature/x", "sha": "headsha", "label": "acme:feature/x"},
            "base": {"ref": "main", "sha": "basesha"},
            "labels": [{"name": "enhancement", "color": "84b6eb"}],
            "additions": 10,
            "deletions": 2,
            "changed_files": 3
        })];
        *state.reactions.lock().unwrap() = vec![json!({
            "id": 501,
            "content": "+1",
            "user": {"login": "octocat"}
        })];
        state
    }

    fn bump(&self, key: &str) -> u32 {
        let mut calls = self.calls.lock().unwrap();
        let entry = calls.entry(key.to_string()).or_insert(0);
        *entry += 1;
        *entry
    }

    fn count(&self, key: &str) -> u32 {
        self.calls.lock().unwrap().get(key).copied().unwrap_or(0)
    }
}

async fn user(headers: HeaderMap) -> Response {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if auth != "Bearer good-token" {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Bad credentials"})),
        )
            .into_response();
    }
    let mut response = Json(json!({
        "login": "octocat",
        "id": 1,
        "name": "The Octocat",
        "avatar_url": "https://avatars.example.com/u/1",
    }))
    .into_response();
    let headers = response.headers_mut();
    headers.insert(
        "x-oauth-scopes",
        axum::http::HeaderValue::from_static("repo, read:user"),
    );
    headers.insert(
        "x-ratelimit-remaining",
        axum::http::HeaderValue::from_static("4999"),
    );
    headers.insert(
        "x-ratelimit-limit",
        axum::http::HeaderValue::from_static("5000"),
    );
    response
}

async fn repos(State(state): State<Arc<MockState>>, headers: HeaderMap) -> Response {
    state.bump("GET /user/repos");
    if headers.get("if-none-match").and_then(|v| v.to_str().ok()) == Some("\"repos-v1\"") {
        return (StatusCode::NOT_MODIFIED, Json(Value::Null)).into_response();
    }
    let mut response = Json(json!([
        {
            "id": 1,
            "full_name": "acme/app",
            "name": "app",
            "owner": {"login": "acme"},
            "private": false,
            "default_branch": "main",
            "clone_url": "https://github.com/acme/app.git"
        },
        {
            "id": 2,
            "full_name": "acme/lib",
            "name": "lib",
            "owner": {"login": "acme"},
            "private": true
        }
    ]))
    .into_response();
    let h = response.headers_mut();
    h.insert("etag", axum::http::HeaderValue::from_static("\"repos-v1\""));
    h.insert(
        "link",
        axum::http::HeaderValue::from_static("<http://mock/user/repos?page=2>; rel=\"next\""),
    );
    response
}

async fn rate_limit(State(state): State<Arc<MockState>>) -> Json<Value> {
    *state.rate_requests.lock().unwrap() += 1;
    Json(json!({
        "resources": {"core": {"remaining": 1234, "limit": 5000, "reset": 1893456000}}
    }))
}

async fn pulls_list(State(state): State<Arc<MockState>>) -> Json<Value> {
    state.bump("GET /repos/acme/app/pulls");
    Json(Value::Array(state.pulls.lock().unwrap().clone()))
}

async fn pull_create(State(state): State<Arc<MockState>>, Json(body): Json<Value>) -> Response {
    state.bump("POST /repos/acme/app/pulls");
    if body
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .is_empty()
    {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "message": "Validation Failed",
                "errors": [{"field": "title", "message": "title is required"}]
            })),
        )
            .into_response();
    }
    let pr = json!({
        "number": 42,
        "title": body.get("title"),
        "state": "open",
        "draft": body.get("draft"),
        "head": {"ref": body.get("head")},
        "base": {"ref": body.get("base")}
    });
    state.pulls.lock().unwrap().insert(0, pr.clone());
    (StatusCode::CREATED, Json(pr)).into_response()
}

async fn pull_get() -> Json<Value> {
    Json(json!({
        "number": 7,
        "title": "Add feature",
        "state": "open",
        "mergeable": true,
        "head": {"ref": "feature/x", "sha": "headsha"},
        "base": {"ref": "main", "sha": "basesha"}
    }))
}

async fn pull_merge(State(state): State<Arc<MockState>>) -> Json<Value> {
    state.bump("PUT /repos/acme/app/pulls/7/merge");
    Json(json!({"merged": true, "sha": "mergesha", "message": "Pull Request merged"}))
}

async fn empty_list() -> Json<Value> {
    Json(json!([]))
}

async fn comments_list(State(state): State<Arc<MockState>>) -> Json<Value> {
    state.bump("GET /repos/acme/app/pulls/7/comments");
    Json(Value::Array(state.review_comments.lock().unwrap().clone()))
}

async fn comment_create(
    State(state): State<Arc<MockState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    state.bump("POST /repos/acme/app/pulls/7/comments");
    let comment = json!({
        "id": 900,
        "body": body.get("body"),
        "path": body.get("path"),
        "line": body.get("line"),
        "user": {"login": "octocat"}
    });
    state.review_comments.lock().unwrap().push(comment.clone());
    Json(comment)
}

async fn meta_hit(
    State(state): State<Arc<MockState>>,
    req: axum::extract::OriginalUri,
) -> Json<Value> {
    state
        .meta_hits
        .lock()
        .unwrap()
        .push(req.0.path().to_string());
    Json(json!({}))
}

async fn issues_list() -> Json<Value> {
    Json(json!([
        {"number": 1, "title": "Bug", "state": "open"},
        {"number": 2, "title": "PR disguised", "state": "open", "pull_request": {"url": "x"}}
    ]))
}

async fn issue_get() -> Json<Value> {
    Json(json!({
        "number": 42,
        "title": "Issue detail",
        "state": "open",
        "body": "body",
        "user": {"login": "octocat"}
    }))
}

async fn checks() -> Json<Value> {
    Json(json!({"total_count": 0, "check_runs": []}))
}

async fn pull_reviews() -> Json<Value> {
    Json(json!([{
        "id": 9,
        "state": "PENDING",
        "user": {"login": "octocat"},
        "body": null
    }]))
}

async fn delete_review(
    State(state): State<Arc<MockState>>,
    AxumPath(id): AxumPath<u64>,
) -> StatusCode {
    state.deleted_reviews.lock().unwrap().push(id);
    StatusCode::NO_CONTENT
}

async fn reactions_list(State(state): State<Arc<MockState>>) -> Json<Value> {
    Json(Value::Array(state.reactions.lock().unwrap().clone()))
}

async fn reaction_create(
    State(state): State<Arc<MockState>>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let reaction = json!({
        "id": 502,
        "content": body.get("content"),
        "user": {"login": "octocat"}
    });
    state.reactions.lock().unwrap().push(reaction.clone());
    (StatusCode::CREATED, Json(reaction))
}

async fn reaction_delete(
    State(state): State<Arc<MockState>>,
    AxumPath(id): AxumPath<u64>,
) -> StatusCode {
    state
        .reactions
        .lock()
        .unwrap()
        .retain(|reaction| reaction.get("id").and_then(|value| value.as_u64()) != Some(id));
    StatusCode::NO_CONTENT
}

async fn comment_get() -> Json<Value> {
    Json(json!({
        "id": 555,
        "body": "please change\n```suggestion\nreplacement line\n```",
        "path": "a.txt",
        "line": 3,
        "side": "RIGHT",
        "user": {"login": "octocat"}
    }))
}

async fn compare(
    State(state): State<Arc<MockState>>,
    AxumPath(basehead): AxumPath<String>,
    OriginalUri(uri): OriginalUri,
) -> Json<Value> {
    *state.compare_path.lock().unwrap() = format!("{basehead} {uri}");
    Json(json!({
        "status": "ahead",
        "ahead_by": 1,
        "behind_by": 0,
        "total_commits": 1,
        "files": [{
            "filename": "a.txt",
            "status": "modified",
            "additions": 1,
            "deletions": 1,
            "changes": 2,
            "patch": "@@ -1 +1 @@\n-old\n+new"
        }]
    }))
}

async fn meta(State(state): State<Arc<MockState>>) -> Json<Value> {
    *state.meta_requests.lock().unwrap() += 1;
    Json(json!({"installed_version": "3.12.0", "verifiable_password_authentication": true}))
}

async fn search_issues(
    State(state): State<Arc<MockState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Json<Value> {
    *state.search_query.lock().unwrap() = params.get("q").cloned().unwrap_or_default();
    Json(json!({
        "total_count": 1,
        "items": [{
            "number": 42,
            "title": "Filtered PR",
            "state": "open",
            "user": {"login": "octocat"},
            "labels": [{"name": "bug"}],
            "pull_request": {"merged_at": null}
        }]
    }))
}

async fn graphql(Json(body): Json<Value>) -> Json<Value> {
    let query = body
        .get("query")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if query.contains("reactionGroups") {
        return Json(json!({
            "data": {"repository": {"pullRequest": {
                "reactionGroups": [
                    {"content": "+1", "users": {"totalCount": 2, "viewerHasReacted": true}}
                ],
                "comments": {"nodes": [
                    {"databaseId": 555, "reactionGroups": [
                        {"content": "heart", "users": {"totalCount": 1, "viewerHasReacted": false}}
                    ]}
                ]}
            }}}
        }));
    }
    Json(json!({"data": {"repository": {"pullRequest": {"reviewThreads": {"nodes": []}}}}}))
}

async fn rate_limited() -> Response {
    (
        StatusCode::FORBIDDEN,
        [
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", "1893456000"),
        ],
        Json(json!({"message": "API rate limit exceeded"})),
    )
        .into_response()
}

/// GET 首次 500、之后 200（验证 GET 重试）。
async fn flaky_get(State(state): State<Arc<MockState>>) -> Response {
    let seen = {
        let mut guard = state.fail_get_seen.lock().unwrap();
        *guard += 1;
        *guard
    };
    state.bump("GET /repos/retry/app/pulls");
    if seen == 1 {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"message": "boom"})),
        )
            .into_response()
    } else {
        Json(json!([])).into_response()
    }
}

/// POST 始终 500（验证 POST 不重试）。
async fn failing_post(State(state): State<Arc<MockState>>) -> Response {
    *state.fail_post_seen.lock().unwrap() += 1;
    state.bump("POST /repos/retry/app/pulls");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"message": "boom"})),
    )
        .into_response()
}

async fn start_mock() -> (SocketAddr, Arc<MockState>, tokio::task::JoinHandle<()>) {
    let state = Arc::new(MockState::new());
    let app = Router::new()
        .route("/user", get(user))
        .route("/user/repos", get(repos))
        .route("/rate_limit", get(rate_limit))
        .route("/repos/acme/app/pulls", get(pulls_list).post(pull_create))
        .route("/repos/acme/app/pulls/7", get(pull_get))
        .route("/repos/acme/app/pulls/7/merge", put(pull_merge))
        .route("/repos/acme/app/pulls/7/files", get(empty_list))
        .route("/repos/acme/app/pulls/7/reviews", get(empty_list))
        .route(
            "/repos/acme/app/pulls/7/comments",
            get(comments_list).post(comment_create),
        )
        .route(
            "/repos/acme/app/pulls/42/requested_reviewers",
            post(meta_hit),
        )
        .route("/repos/acme/app/issues/42/labels", post(meta_hit))
        .route("/repos/acme/app/issues/42/assignees", post(meta_hit))
        .route("/repos/acme/app/issues", get(issues_list))
        .route("/repos/acme/app/issues/42", get(issue_get))
        .route("/repos/acme/app/issues/42/comments", get(empty_list))
        .route("/repos/acme/app/issues/42/timeline", get(empty_list))
        .route("/repos/acme/app/commits/headsha/check-runs", get(checks))
        .route("/repos/acme/app/pulls/42/reviews", get(pull_reviews))
        .route(
            "/repos/acme/app/pulls/42/reviews/:review_id",
            axum::routing::delete(delete_review),
        )
        .route(
            "/repos/acme/app/issues/42/reactions",
            get(reactions_list).post(reaction_create),
        )
        .route(
            "/repos/acme/app/issues/42/reactions/:reaction_id",
            axum::routing::delete(reaction_delete),
        )
        .route("/repos/acme/app/pulls/comments/555", get(comment_get))
        .route(
            "/repos/acme/app/pulls/comments/555/reactions",
            get(reactions_list).post(reaction_create),
        )
        .route(
            "/repos/acme/app/pulls/comments/555/reactions/:reaction_id",
            axum::routing::delete(reaction_delete),
        )
        .route("/repos/acme/app/compare/:basehead", get(compare))
        .route("/search/issues", get(search_issues))
        .route("/meta", get(meta))
        .route("/graphql", post(graphql))
        .route("/repos/acme/limited/pulls", get(rate_limited))
        .route("/repos/retry/app/pulls", get(flaky_get).post(failing_post))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, state, handle)
}

fn client_for(addr: SocketAddr, token: &str) -> GithubClient {
    GithubClient::with_base(
        GithubServer::github_com(),
        token,
        Some(format!("http://{addr}")),
    )
}

#[tokio::test]
async fn verify_token_returns_login_and_scopes() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let check = github::auth::verify_token(&client).await.unwrap();
    assert_eq!(check.user.login, "octocat");
    assert_eq!(check.user.display_name(), "The Octocat");
    assert!(check.can_write);
    assert!(check.scopes.contains(&"repo".to_string()));
    handle.abort();
}

#[tokio::test]
async fn bad_token_maps_to_auth_error() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "bad-token");
    let err = client.get_user().await.unwrap_err();
    assert_eq!(err.kind, GithubErrorKind::Auth);
    assert!(err.message.contains("请重新登录"));
    handle.abort();
}

#[tokio::test]
async fn repo_list_paginates_and_uses_etag_cache() {
    let (addr, state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");

    let first = client.list_repos(1, 30).await.unwrap();
    assert_eq!(first.items.len(), 2);
    assert_eq!(first.items[0].full_name, "acme/app");
    assert!(first.has_next, "Link 头 rel=next 应解析为 has_next");

    // 第二次命中内存 TTL 缓存：不再请求 mock。
    let before = state.count("GET /user/repos");
    let second = client.list_repos(1, 30).await.unwrap();
    assert_eq!(second.items.len(), 2);
    assert_eq!(
        state.count("GET /user/repos"),
        before,
        "TTL 内应直接命中缓存"
    );

    // 清缓存后带 ETag 条件请求：mock 返回 304，客户端复用缓存体。
    client.clear_cache();
    let third = client.list_repos(1, 30).await.unwrap();
    assert_eq!(third.items.len(), 2, "304 应复用缓存而非失败");
    assert_eq!(state.count("GET /user/repos"), before + 1);
    handle.abort();
}

#[tokio::test]
async fn write_operations_invalidate_cache() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");

    let before = client
        .list_pulls("acme", "app", &PullQuery::new())
        .await
        .unwrap();
    assert_eq!(before.items.len(), 1);

    client
        .create_pull("acme", "app", "New PR", "feature/x", "main", None, false)
        .await
        .unwrap();
    // 若写后不失效缓存，这里会命中 30s TTL 返回 1 条旧数据（审计 W-03）。
    let after = client
        .list_pulls("acme", "app", &PullQuery::new())
        .await
        .unwrap();
    assert_eq!(after.items.len(), 2, "创建 PR 后列表必须立即包含新 PR");
    assert!(after.items.iter().any(|pr| pr.number == 42));

    let comments_before = client.list_review_comments("acme", "app", 7).await.unwrap();
    assert!(comments_before.is_empty());
    client
        .create_review_comment("acme", "app", 7, "hello", "headsha", "a.txt", 3, "RIGHT")
        .await
        .unwrap();
    let comments_after = client.list_review_comments("acme", "app", 7).await.unwrap();
    assert_eq!(comments_after.len(), 1, "发表评论后列表必须立即可见");
    handle.abort();
}

#[tokio::test]
async fn meta_uses_dedicated_endpoints() {
    let (addr, state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    client
        .request_reviewers("acme", "app", 42, &["alice".to_string()])
        .await
        .unwrap();
    client
        .add_labels("acme", "app", 42, &["bug".to_string()])
        .await
        .unwrap();
    client
        .add_assignees("acme", "app", 42, &["bob".to_string()])
        .await
        .unwrap();
    let hits = state.meta_hits.lock().unwrap().clone();
    assert_eq!(hits.len(), 3, "三个元信息端点都必须命中: {hits:?}");
    assert!(hits.iter().any(|p| p.ends_with("/requested_reviewers")));
    assert!(hits.iter().any(|p| p.ends_with("/labels")));
    assert!(hits.iter().any(|p| p.ends_with("/assignees")));
    handle.abort();
}

#[tokio::test]
async fn get_is_retried_once_but_post_is_not() {
    let (addr, state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");

    // GET 5xx：重试一次后成功。
    let page = client
        .list_pulls("retry", "app", &PullQuery::new())
        .await
        .unwrap();
    assert!(page.items.is_empty());
    assert_eq!(
        state.count("GET /repos/retry/app/pulls"),
        2,
        "GET 应重试一次（共 2 次请求）"
    );

    // POST 5xx：不重试（避免重复创建），只请求一次并返回 Server 错误。
    let err = client
        .create_pull("retry", "app", "T", "h", "b", None, false)
        .await
        .unwrap_err();
    assert_eq!(err.kind, GithubErrorKind::Server);
    assert_eq!(
        state.count("POST /repos/retry/app/pulls"),
        1,
        "POST 不得自动重试"
    );
    handle.abort();
}

#[tokio::test]
async fn rate_limit_is_queried_from_api() {
    let (addr, state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let rate = client.get_rate_limit().await.unwrap();
    assert_eq!(rate.remaining, 1234);
    assert_eq!(rate.limit, 5000);
    assert_eq!(*state.rate_requests.lock().unwrap(), 1);
    handle.abort();
}

#[tokio::test]
async fn pr_list_filters_by_author_and_label() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let mut query = PullQuery::new();
    query.author = Some("octocat".to_string());
    query.label = Some("enhancement".to_string());
    let page = client.list_pulls("acme", "app", &query).await.unwrap();
    assert_eq!(page.items.len(), 1);

    query.author = Some("someone-else".to_string());
    let page = client.list_pulls("acme", "app", &query).await.unwrap();
    assert!(page.items.is_empty());
    handle.abort();
}

#[tokio::test]
async fn creates_and_merges_pull_request() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let pull = client
        .create_pull(
            "acme",
            "app",
            "Add feature",
            "feature/x",
            "main",
            Some("body"),
            false,
        )
        .await
        .unwrap();
    assert_eq!(pull.number, 42);

    let outcome = client
        .merge_pull("acme", "app", 7, "squash", None, None)
        .await
        .unwrap();
    assert!(outcome.merged);
    assert_eq!(outcome.sha.as_deref(), Some("mergesha"));
    handle.abort();
}

#[tokio::test]
async fn validation_error_is_actionable() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let err = client
        .create_pull("acme", "app", "", "feature/x", "main", None, false)
        .await
        .unwrap_err();
    assert_eq!(err.kind, GithubErrorKind::Validation);
    assert!(err.message.contains('请'), "{}", err.message);
    assert!(err.detail.unwrap_or_default().contains("title is required"));
    handle.abort();
}

#[tokio::test]
async fn issues_list_flags_pull_requests_and_detail_is_available() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let page = client
        .list_issues("acme", "app", "open", 1, 30)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items.iter().filter(|i| i.is_pull_request()).count(), 1);

    let issue = client.get_issue("acme", "app", 42).await.unwrap();
    assert_eq!(issue.number, 42);
    assert_eq!(issue.title, "Issue detail");
    handle.abort();
}

#[tokio::test]
async fn tasks_adapter_filters_pull_requests() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let page = client
        .list_tasks("acme", "app", "open", 1, 30)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, 1);
    assert_eq!(page.items[0].summary, "Bug");
    assert_eq!(page.items[0].state, "OPEN");
    handle.abort();
}

#[tokio::test]
async fn rate_limit_is_classified() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let err = client
        .list_pulls("acme", "limited", &PullQuery::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, GithubErrorKind::RateLimited);
    assert!(err.message.contains('请'));
    handle.abort();
}

#[tokio::test]
async fn detail_endpoints_return_empty_collections() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    assert!(client
        .list_pull_files("acme", "app", 7, 1, 100)
        .await
        .unwrap()
        .items
        .is_empty());
    assert!(client
        .list_reviews("acme", "app", 7)
        .await
        .unwrap()
        .is_empty());
    assert!(client
        .list_review_comments("acme", "app", 7)
        .await
        .unwrap()
        .is_empty());
    assert!(client
        .list_check_runs("acme", "app", "headsha")
        .await
        .unwrap()
        .is_empty());
    handle.abort();
}

#[tokio::test]
async fn pending_review_can_be_found_and_discarded() {
    let (addr, state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let pending = client.pending_review("acme", "app", 42).await.unwrap();
    let pending = pending.expect("应有 pending review");
    assert_eq!(pending.id, 9);
    assert_eq!(pending.state, "PENDING");

    client
        .delete_pending_review("acme", "app", 42, pending.id)
        .await
        .unwrap();
    assert_eq!(*state.deleted_reviews.lock().unwrap(), vec![9]);
    handle.abort();
}

#[tokio::test]
async fn reactions_summary_and_rest_endpoints() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");

    let summary = client.pull_reactions("acme", "app", 42).await.unwrap();
    assert_eq!(summary.pull.len(), 1);
    assert_eq!(summary.pull[0].count, 2);
    assert!(summary.pull[0].viewer_has_reacted);
    assert_eq!(summary.comments.get(&555).map(Vec::len), Some(1));

    let reactions = client.list_pull_reactions("acme", "app", 42).await.unwrap();
    assert_eq!(reactions.len(), 1);
    assert_eq!(reactions[0].content, "+1");
    let created = client
        .create_pull_reaction("acme", "app", 42, "heart")
        .await
        .unwrap();
    assert_eq!(created.id, 502);
    client
        .delete_pull_reaction("acme", "app", 42, created.id)
        .await
        .unwrap();

    let comment_reactions = client
        .list_comment_reactions("acme", "app", 555)
        .await
        .unwrap();
    assert_eq!(comment_reactions.len(), 1);
    handle.abort();
}

#[tokio::test]
async fn search_pulls_builds_filter_query() {
    let (addr, state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let mut query = PullQuery::new();
    query.author = Some("octocat".to_string());
    query.assignee = Some("alice".to_string());
    query.reviewer = Some("bob".to_string());
    query.label = Some("bug".to_string());
    let page = client.search_pulls("acme", "app", &query).await.unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].number, 42);
    let built = state.search_query.lock().unwrap().clone();
    assert!(built.contains("repo:acme/app"));
    assert!(built.contains("assignee:alice"));
    assert!(built.contains("review-requested:bob"));
    assert!(built.contains("author:octocat"));
    assert!(built.contains("label:\"bug\""));
    handle.abort();
}

#[tokio::test]
async fn compare_and_ghe_meta() {
    let (addr, state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let compare = client
        .compare("acme", "app", "main", "feature/x")
        .await
        .unwrap();
    assert_eq!(compare.status, "ahead");
    assert_eq!(compare.files.len(), 1);
    let path = state.compare_path.lock().unwrap().clone();
    assert!(
        path.contains("main..."),
        "compare 路径应包含 base...head: {path}"
    );

    let ghe = GithubClient::with_base(
        GithubServer::parse("ghe.example.com").unwrap(),
        "good-token",
        Some(format!("http://{addr}")),
    );
    let meta = ghe.server_meta().await.unwrap();
    assert_eq!(meta.installed_version.as_deref(), Some("3.12.0"));
    assert_eq!(*state.meta_requests.lock().unwrap(), 1);
    assert!(client.server_meta().await.is_err());
    handle.abort();
}

#[tokio::test]
async fn review_comment_body_is_available() {
    let (addr, _state, handle) = start_mock().await;
    let client = client_for(addr, "good-token");
    let comment = client.get_review_comment("acme", "app", 555).await.unwrap();
    assert!(comment.body.contains("```suggestion"));
    assert_eq!(comment.path.as_deref(), Some("a.txt"));
    assert_eq!(comment.line, Some(3));
    handle.abort();
}
