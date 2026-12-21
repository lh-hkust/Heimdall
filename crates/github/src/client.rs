//! GitHub REST 客户端（含 ETag 条件请求缓存与速率限制感知）。
//!
//! 性能与限流设计（对应提案 §7.1 风险 3/5）：
//! - **ETag 条件请求**：列表类 GET 首次拿到 `ETag` 后带 `If-None-Match`，304 直接复用缓存体，
//!   不消耗 GitHub 速率额度，也避免解析/序列化大 JSON；
//! - **短期 TTL 缓存**：仓库列表（120s）/ PR、Issue 列表（30s）在 TTL 内直接命中内存；
//! - **连接池复用**：整个服务共用一个 [`reqwest::Client`]，不做每请求新建；
//! - **限流感知**：解析 `x-ratelimit-*` 与 `retry-after`，把「何时可以重试」传给上层，
//!   而不是盲目重试放大限流。
//!
//! 安全：令牌只作为 `Authorization: Bearer` 头发送，不写入 URL/日志。

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, ACCEPT, ETAG, IF_NONE_MATCH, LINK, USER_AGENT};
use reqwest::{Method, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::error::{GithubError, GithubResult};
use crate::models::*;
use crate::server::GithubServer;

/// User-Agent（GitHub API 必须提供）。
const USER_AGENT_VALUE: &str = "Heimdall/0.2.1";
/// GitHub 推荐的 API 版本头。
const API_VERSION: &str = "2022-11-28";
/// 列表类结果的短 TTL。
const LIST_TTL: Duration = Duration::from_secs(30);
/// 仓库列表/元数据的较长 TTL（变更频率低）。
const REPO_TTL: Duration = Duration::from_secs(120);
/// 缓存条目上限（超出后整体清空，避免无界增长）。
const CACHE_CAPACITY: usize = 256;
/// 5xx 自动重试一次的时间间隔。
const RETRY_BACKOFF: Duration = Duration::from_millis(150);

/// 单个缓存条目（原始 JSON + ETag + 时间戳 + 分页 Link）。
#[derive(Debug, Clone)]
struct CacheEntry {
    etag: Option<String>,
    body: Value,
    link: Option<String>,
    stored_at: Instant,
}

/// 原始响应（状态/头/文本）。
struct RawResponse {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

/// GitHub REST 客户端。
pub struct GithubClient {
    http: reqwest::Client,
    server: GithubServer,
    token: String,
    /// REST 基址（默认按服务器推导；测试环境可指向本地 mock）
    api_base: String,
    /// GraphQL 端点
    graphql_url: String,
    cache: Mutex<HashMap<String, CacheEntry>>,
    rate: Mutex<RateLimit>,
    /// 当前令牌的登录名缓存（viewer 过滤 pending review / reaction 用）
    viewer: Mutex<Option<String>>,
    /// GHE `/meta` 缓存（版本检测；github.com 不可用）
    server_meta_cache: Mutex<Option<ServerMeta>>,
}

impl std::fmt::Debug for GithubClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 不实现 Debug 泄露令牌：只暴露服务器与缓存规模。
        f.debug_struct("GithubClient")
            .field("server", &self.server.host())
            .field("token", &"<redacted>")
            .finish()
    }
}

impl GithubClient {
    /// 创建客户端（每个账户一个，由 `GithubService` 缓存）。
    pub fn new(server: GithubServer, token: impl Into<String>) -> Self {
        Self::with_base(server, token, None)
    }

    /// 创建客户端并覆盖 REST/GraphQL 基址。
    ///
    /// `api_base_override` 仅用于测试（本地 mock 服务）与自建反代部署；
    /// 生产默认 `None`，按 [`GithubServer`] 推导官方地址。
    pub fn with_base(
        server: GithubServer,
        token: impl Into<String>,
        api_base_override: Option<String>,
    ) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT_VALUE)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(25))
            .build()
            .unwrap_or_default();
        let (api_base, graphql_url) = match api_base_override
            .map(|base| base.trim().trim_end_matches('/').to_string())
            .filter(|base| !base.is_empty())
        {
            Some(base) => (base.clone(), format!("{base}/graphql")),
            None => (server.api_base(), server.graphql_url()),
        };
        Self {
            http,
            server,
            token: token.into(),
            api_base,
            graphql_url,
            cache: Mutex::new(HashMap::new()),
            rate: Mutex::new(RateLimit::default()),
            viewer: Mutex::new(None),
            server_meta_cache: Mutex::new(None),
        }
    }

    /// 所属服务器。
    pub fn server(&self) -> &GithubServer {
        &self.server
    }

    /// 最近一次响应头带回来的限流快照。
    pub fn rate_limit(&self) -> RateLimit {
        self.rate.lock().map(|r| r.clone()).unwrap_or_default()
    }

    /// 清空条件请求缓存（登录切换 / 手动刷新时调用）。
    pub fn clear_cache(&self) {
        if let Ok(mut cache) = self.cache.lock() {
            cache.clear();
        }
    }

    // ---------------- 账户 ----------------

    /// 当前令牌对应的登录用户（令牌校验入口）。
    pub async fn get_user(&self) -> GithubResult<GithubUser> {
        self.request(Method::GET, "/user", None, "账户", None).await
    }

    /// 当前令牌的 OAuth scopes（`x-oauth-scopes` 响应头；细粒度令牌可能为空）。
    pub async fn token_scopes(&self) -> GithubResult<Vec<String>> {
        let resp = self.send(Method::GET, "/user", None, None, None).await?;
        self.ensure_success(&resp, "账户")?;
        let scopes = resp
            .headers
            .get("x-oauth-scopes")
            .and_then(|v| v.to_str().ok())
            .map(|raw| {
                raw.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(scopes)
    }

    /// `GET /rate_limit`（UI 展示剩余额度）。
    pub async fn get_rate_limit(&self) -> GithubResult<RateLimit> {
        let value: Value = self
            .request(Method::GET, "/rate_limit", None, "限流信息", None)
            .await?;
        let core = value.get("resources").and_then(|r| r.get("core"));
        Ok(RateLimit {
            remaining: core
                .and_then(|c| c.get("remaining"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32,
            limit: core
                .and_then(|c| c.get("limit"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32,
            reset_at: core
                .and_then(|c| c.get("reset"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
        })
    }

    // ---------------- 仓库 ----------------

    /// 当前用户可访问的仓库（自有 / 协作 / 组织成员），按最近更新排序。
    pub async fn list_repos(&self, page: u32, per_page: u32) -> GithubResult<Page<GithubRepo>> {
        let params = vec![
            ("per_page", per_page.clamp(1, 100).to_string()),
            ("page", page.max(1).to_string()),
            ("sort", "updated".to_string()),
            (
                "affiliation",
                "owner,collaborator,organization_member".to_string(),
            ),
        ];
        let url = self.endpoint("/user/repos", &params)?;
        let (items, link) = self
            .get_cached::<Vec<GithubRepo>>(&url, REPO_TTL, "仓库", None)
            .await?;
        Ok(Page::new(
            items,
            page.max(1),
            per_page,
            has_next(link.as_deref()),
        ))
    }

    /// 搜索仓库（克隆对话框搜索框）。
    pub async fn search_repos(
        &self,
        query: &str,
        page: u32,
        per_page: u32,
    ) -> GithubResult<Page<GithubRepo>> {
        let params = vec![
            ("q", query.trim().to_string()),
            ("per_page", per_page.clamp(1, 100).to_string()),
            ("page", page.max(1).to_string()),
        ];
        let url = self.endpoint("/search/repositories", &params)?;
        let (value, link) = self
            .get_cached::<Value>(&url, LIST_TTL, "仓库", None)
            .await?;
        let items: Vec<GithubRepo> =
            serde_json::from_value(value.get("items").cloned().unwrap_or_else(|| json!([])))
                .map_err(|e| GithubError::parse(e.to_string()))?;
        Ok(Page::new(
            items,
            page.max(1),
            per_page,
            has_next(link.as_deref()),
        ))
    }

    /// 单个仓库元数据。
    pub async fn get_repo(&self, owner: &str, repo: &str) -> GithubResult<GithubRepo> {
        let path = format!("/repos/{}/{}", enc(owner), enc(repo));
        self.request(Method::GET, &path, None, "仓库", None).await
    }

    /// 在个人名下创建仓库（Share Project on GitHub）。
    pub async fn create_repo(
        &self,
        name: &str,
        private: bool,
        description: Option<&str>,
    ) -> GithubResult<CreatedRepo> {
        let body = json!({
            "name": name,
            "private": private,
            "description": description,
            "auto_init": false,
        });
        let repo_result = self
            .request(Method::POST, "/user/repos", Some(body), "仓库", None)
            .await?;
        self.clear_cache();
        Ok(repo_result)
    }

    /// 删除远程分支（PR 合并后清理）。
    pub async fn delete_branch(&self, owner: &str, repo: &str, branch: &str) -> GithubResult<()> {
        let path = format!(
            "/repos/{}/{}/git/refs/heads/{}",
            enc(owner),
            enc(repo),
            enc(branch)
        );
        let resp = self.send(Method::DELETE, &path, None, None, None).await?;
        self.ensure_success(&resp, "分支")?;
        self.clear_cache();
        Ok(())
    }

    // ---------------- Pull Request ----------------

    /// PR 列表（支持 state/sort/direction/head/base；author/label 本地过滤）。
    pub async fn list_pulls(
        &self,
        owner: &str,
        repo: &str,
        query: &PullQuery,
    ) -> GithubResult<Page<GithubPullRequest>> {
        let mut params = vec![
            (
                "state",
                query.state.clone().unwrap_or_else(|| "open".to_string()),
            ),
            (
                "sort",
                query.sort.clone().unwrap_or_else(|| "created".to_string()),
            ),
            (
                "direction",
                query
                    .direction
                    .clone()
                    .unwrap_or_else(|| "desc".to_string()),
            ),
            ("per_page", query.per_page.clamp(1, 100).to_string()),
            ("page", query.page.max(1).to_string()),
        ];
        if let Some(head) = &query.head {
            params.push(("head", head.clone()));
        }
        if let Some(base) = &query.base {
            params.push(("base", base.clone()));
        }
        let path = format!("/repos/{}/{}/pulls", enc(owner), enc(repo));
        let url = self.endpoint(&path, &params)?;
        let (mut items, link) = self
            .get_cached::<Vec<GithubPullRequest>>(&url, LIST_TTL, "拉取请求", None)
            .await?;
        if let Some(author) = &query.author {
            let author = author.to_ascii_lowercase();
            items.retain(|pr| {
                pr.user
                    .as_ref()
                    .map(|u| u.login.to_ascii_lowercase() == author)
                    .unwrap_or(false)
            });
        }
        if let Some(label) = &query.label {
            items.retain(|pr| pr.labels.iter().any(|l| l.name == *label));
        }
        Ok(Page::new(
            items,
            query.page.max(1),
            query.per_page,
            has_next(link.as_deref()),
        ))
    }

    /// PR 详情。
    pub async fn get_pull(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> GithubResult<GithubPullRequest> {
        let path = format!("/repos/{}/{}/pulls/{}", enc(owner), enc(repo), number);
        self.request(Method::GET, &path, None, "拉取请求", None)
            .await
    }

    /// 创建 PR。
    #[allow(clippy::too_many_arguments)]
    pub async fn create_pull(
        &self,
        owner: &str,
        repo: &str,
        title: &str,
        head: &str,
        base: &str,
        body: Option<&str>,
        draft: bool,
    ) -> GithubResult<GithubPullRequest> {
        let payload = json!({
            "title": title,
            "head": head,
            "base": base,
            "body": body,
            "draft": draft,
        });
        let path = format!("/repos/{}/{}/pulls", enc(owner), enc(repo));
        let pull = self
            .request(Method::POST, &path, Some(payload), "拉取请求", None)
            .await?;
        self.clear_cache();
        Ok(pull)
    }

    /// 关闭 / 重新打开 PR。
    pub async fn update_pull_state(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        state: &str,
    ) -> GithubResult<GithubPullRequest> {
        let path = format!("/repos/{}/{}/pulls/{}", enc(owner), enc(repo), number);
        let pull = self
            .request(
                Method::PATCH,
                &path,
                Some(json!({ "state": state })),
                "拉取请求",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(pull)
    }

    /// 请求 reviewers（**专用端点**：`POST /pulls/{n}/requested_reviewers`）。
    ///
    /// W-05：GitHub 的 `PATCH /pulls/{n}` 不接受 reviewers 字段，必须走该端点。
    pub async fn request_reviewers(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        reviewers: &[String],
    ) -> GithubResult<()> {
        let path = format!(
            "/repos/{}/{}/pulls/{}/requested_reviewers",
            enc(owner),
            enc(repo),
            number
        );
        let _: Value = self
            .request(
                Method::POST,
                &path,
                Some(json!({ "reviewers": reviewers })),
                "评审人",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(())
    }

    /// 给 PR 打 labels（labels 属于 issue 资源：`POST /issues/{n}/labels`）。
    pub async fn add_labels(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        labels: &[String],
    ) -> GithubResult<()> {
        let path = format!(
            "/repos/{}/{}/issues/{}/labels",
            enc(owner),
            enc(repo),
            number
        );
        let _: Value = self
            .request(
                Method::POST,
                &path,
                Some(json!({ "labels": labels })),
                "标签",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(())
    }

    /// 给 PR 指定 assignees（`POST /issues/{n}/assignees`）。
    pub async fn add_assignees(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        assignees: &[String],
    ) -> GithubResult<()> {
        let path = format!(
            "/repos/{}/{}/issues/{}/assignees",
            enc(owner),
            enc(repo),
            number
        );
        let _: Value = self
            .request(
                Method::POST,
                &path,
                Some(json!({ "assignees": assignees })),
                "指派人",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(())
    }

    /// 合并 PR（merge / squash / rebase）。
    pub async fn merge_pull(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        method: &str,
        title: Option<&str>,
        message: Option<&str>,
    ) -> GithubResult<MergeOutcome> {
        let method = match method {
            "squash" => "squash",
            "rebase" => "rebase",
            _ => "merge",
        };
        let path = format!("/repos/{}/{}/pulls/{}/merge", enc(owner), enc(repo), number);
        let resp = self
            .send(
                Method::PUT,
                &path,
                Some(json!({
                    "merge_method": method,
                    "commit_title": title,
                    "commit_message": message,
                })),
                None,
                None,
            )
            .await?;
        // 405 = 不可合并；409 = head 已变更；422 = 校验失败。都转成可操作提示。
        if resp.status == StatusCode::METHOD_NOT_ALLOWED
            || resp.status == StatusCode::CONFLICT
            || resp.status == StatusCode::UNPROCESSABLE_ENTITY
        {
            return Err(GithubError::validation(
                "该拉取请求当前不可合并，请先解决冲突或等待检查通过后重试",
                format!(
                    "HTTP {}: {}",
                    resp.status.as_u16(),
                    truncate(&resp.text, 500)
                ),
            ));
        }
        self.ensure_success(&resp, "拉取请求")?;
        let outcome = serde_json::from_str::<MergeOutcome>(&resp.text)
            .map_err(|e| GithubError::parse(e.to_string()))?;
        self.clear_cache();
        Ok(outcome)
    }

    /// PR 变更文件列表（Diff 视图）。
    pub async fn list_pull_files(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        page: u32,
        per_page: u32,
    ) -> GithubResult<Page<GithubPullFile>> {
        let params = vec![
            ("per_page", per_page.clamp(1, 100).to_string()),
            ("page", page.max(1).to_string()),
        ];
        let path = format!("/repos/{}/{}/pulls/{}/files", enc(owner), enc(repo), number);
        let url = self.endpoint(&path, &params)?;
        let (items, link) = self
            .get_cached::<Vec<GithubPullFile>>(&url, LIST_TTL, "变更文件", None)
            .await?;
        Ok(Page::new(
            items,
            page.max(1),
            per_page,
            has_next(link.as_deref()),
        ))
    }

    /// PR 的 Review 列表。
    pub async fn list_reviews(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> GithubResult<Vec<GithubReview>> {
        let path = format!(
            "/repos/{}/{}/pulls/{}/reviews",
            enc(owner),
            enc(repo),
            number
        );
        self.request(Method::GET, &path, None, "评审", None).await
    }

    /// 提交 Review（APPROVE / REQUEST_CHANGES / COMMENT，可带行内评论）。
    #[allow(clippy::too_many_arguments)]
    pub async fn create_review(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        event: &str,
        body: Option<&str>,
        comments: Vec<Value>,
    ) -> GithubResult<GithubReview> {
        let event = match event {
            "APPROVE" => "APPROVE",
            "REQUEST_CHANGES" => "REQUEST_CHANGES",
            _ => "COMMENT",
        };
        let path = format!(
            "/repos/{}/{}/pulls/{}/reviews",
            enc(owner),
            enc(repo),
            number
        );
        let review = self
            .request(
                Method::POST,
                &path,
                Some(json!({ "event": event, "body": body, "comments": comments })),
                "评审",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(review)
    }

    /// 行内评审评论列表（按文件/行由前端组织成 review thread）。
    pub async fn list_review_comments(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> GithubResult<Vec<GithubReviewComment>> {
        let params = vec![("per_page", "100".to_string())];
        let path = format!(
            "/repos/{}/{}/pulls/{}/comments",
            enc(owner),
            enc(repo),
            number
        );
        let url = self.endpoint(&path, &params)?;
        let (items, _link) = self
            .get_cached::<Vec<GithubReviewComment>>(&url, LIST_TTL, "评审评论", None)
            .await?;
        Ok(items)
    }

    /// 新建行内评论（`path` + `line` + `side`，`side` 为 LEFT/RIGHT）。
    // 8 个业务参数与 GitHub REST「创建行内评论」入参一一对应，与同文件 create_pull/create_review
    // 的既有签名风格保持一致；若未来再增参，应改拆 NewReviewComment 参数结构体并移除本 allow。
    #[allow(clippy::too_many_arguments)]
    pub async fn create_review_comment(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        body: &str,
        commit_id: &str,
        path: &str,
        line: u32,
        side: &str,
    ) -> GithubResult<GithubReviewComment> {
        let endpoint = format!(
            "/repos/{}/{}/pulls/{}/comments",
            enc(owner),
            enc(repo),
            number
        );
        let side = if side.eq_ignore_ascii_case("LEFT") {
            "LEFT"
        } else {
            "RIGHT"
        };
        let comment = self
            .request(
                Method::POST,
                &endpoint,
                Some(json!({
                    "body": body,
                    "commit_id": commit_id,
                    "path": path,
                    "line": line,
                    "side": side,
                })),
                "评审评论",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(comment)
    }

    /// 回复已有行内评论。
    pub async fn reply_review_comment(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        comment_id: u64,
        body: &str,
    ) -> GithubResult<GithubReviewComment> {
        let endpoint = format!(
            "/repos/{}/{}/pulls/{}/comments/{}/replies",
            enc(owner),
            enc(repo),
            number,
            comment_id
        );
        let reply = self
            .request(
                Method::POST,
                &endpoint,
                Some(json!({ "body": body })),
                "评审评论",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(reply)
    }

    /// 解析 / 取消解析 review thread（REST 无此能力，走 GraphQL）。
    pub async fn resolve_review_thread(&self, thread_id: &str, resolved: bool) -> GithubResult<()> {
        let mutation = if resolved {
            "mutation($id:ID!){resolveReviewThread(input:{threadId:$id}){thread{isResolved}}}"
        } else {
            "mutation($id:ID!){unresolveReviewThread(input:{threadId:$id}){thread{isResolved}}}"
        };
        let _: Value = self.graphql(mutation, json!({ "id": thread_id })).await?;
        self.clear_cache();
        Ok(())
    }

    /// 列出 PR 的 review threads（GraphQL，含线程 id 与解析状态）。
    pub async fn list_review_threads(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> GithubResult<Vec<GithubReviewThread>> {
        const QUERY: &str = "query($owner:String!,$repo:String!,$number:Int!){\
            repository(owner:$owner,name:$repo){pullRequest(number:$number){\
            reviewThreads(first:100){nodes{\
            id isResolved isOutdated path line comments(first:100){nodes{databaseId}}\
            }}}}}";
        let data: Value = self
            .graphql(
                QUERY,
                json!({ "owner": owner, "repo": repo, "number": number }),
            )
            .await?;
        let nodes = data
            .get("repository")
            .and_then(|r| r.get("pullRequest"))
            .and_then(|p| p.get("reviewThreads"))
            .and_then(|t| t.get("nodes"))
            .and_then(|n| n.as_array())
            .cloned()
            .unwrap_or_default();
        let mut threads = Vec::with_capacity(nodes.len());
        for node in nodes {
            let comment_ids = node
                .get("comments")
                .and_then(|c| c.get("nodes"))
                .and_then(|n| n.as_array())
                .map(|nodes| {
                    nodes
                        .iter()
                        .filter_map(|c| c.get("databaseId").and_then(|id| id.as_u64()))
                        .collect()
                })
                .unwrap_or_default();
            threads.push(GithubReviewThread {
                id: node
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                is_resolved: node
                    .get("isResolved")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                is_outdated: node
                    .get("isOutdated")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                path: node
                    .get("path")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                line: node.get("line").and_then(|v| v.as_u64()).map(|v| v as u32),
                comment_ids,
            });
        }
        Ok(threads)
    }

    /// 按评论 id 找到所属线程并设置解析状态（前端只有 REST 评论 id）。
    ///
    /// 返回线程 id；未找到时返回 `None`（例如线程已被删除）。
    pub async fn resolve_thread_of_comment(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        comment_id: u64,
        resolved: bool,
    ) -> GithubResult<Option<String>> {
        let threads = self.list_review_threads(owner, repo, number).await?;
        let target = threads
            .iter()
            .find(|thread| thread.comment_ids.contains(&comment_id));
        match target {
            Some(thread) if !thread.id.is_empty() => {
                self.resolve_review_thread(&thread.id, resolved).await?;
                Ok(Some(thread.id.clone()))
            }
            _ => Ok(None),
        }
    }

    // ---------------- Issues ----------------

    /// Issue 列表（含 PR，调用方用 `is_pull_request` 过滤）。
    pub async fn list_issues(
        &self,
        owner: &str,
        repo: &str,
        state: &str,
        page: u32,
        per_page: u32,
    ) -> GithubResult<Page<GithubIssue>> {
        let params = vec![
            ("state", state.to_string()),
            ("per_page", per_page.clamp(1, 100).to_string()),
            ("page", page.max(1).to_string()),
        ];
        let path = format!("/repos/{}/{}/issues", enc(owner), enc(repo));
        let url = self.endpoint(&path, &params)?;
        let (items, link) = self
            .get_cached::<Vec<GithubIssue>>(&url, LIST_TTL, "Issue", None)
            .await?;
        Ok(Page::new(
            items,
            page.max(1),
            per_page,
            has_next(link.as_deref()),
        ))
    }

    /// 搜索 Issue（`GET /search/issues`，支持 `repo:owner/name is:issue ...` 语法）。
    pub async fn search_issues(
        &self,
        query: &str,
        page: u32,
        per_page: u32,
    ) -> GithubResult<Page<GithubIssue>> {
        let params = vec![
            ("q", query.trim().to_string()),
            ("per_page", per_page.clamp(1, 100).to_string()),
            ("page", page.max(1).to_string()),
        ];
        let url = self.endpoint("/search/issues", &params)?;
        let (value, link) = self
            .get_cached::<Value>(&url, LIST_TTL, "Issue", None)
            .await?;
        let items: Vec<GithubIssue> =
            serde_json::from_value(value.get("items").cloned().unwrap_or_else(|| json!([])))
                .map_err(|e| GithubError::parse(e.to_string()))?;
        Ok(Page::new(
            items,
            page.max(1),
            per_page,
            has_next(link.as_deref()),
        ))
    }

    /// 单个 Issue 详情（Issue 详情抽屉复用评论/时间线）。
    pub async fn get_issue(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> GithubResult<GithubIssue> {
        let path = format!("/repos/{}/{}/issues/{}", enc(owner), enc(repo), number);
        self.request(Method::GET, &path, None, "Issue", None).await
    }

    /// 普通评论列表（Issue / PR 会话区）。
    pub async fn list_issue_comments(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> GithubResult<Vec<GithubIssueComment>> {
        let path = format!(
            "/repos/{}/{}/issues/{}/comments",
            enc(owner),
            enc(repo),
            number
        );
        let params = vec![("per_page", "100".to_string())];
        let url = self.endpoint(&path, &params)?;
        let (items, _link) = self
            .get_cached::<Vec<GithubIssueComment>>(&url, LIST_TTL, "评论", None)
            .await?;
        Ok(items)
    }

    /// 发表普通评论。
    pub async fn create_issue_comment(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        body: &str,
    ) -> GithubResult<GithubIssueComment> {
        let path = format!(
            "/repos/{}/{}/issues/{}/comments",
            enc(owner),
            enc(repo),
            number
        );
        let comment = self
            .request(
                Method::POST,
                &path,
                Some(json!({ "body": body })),
                "评论",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(comment)
    }

    /// PR / Issue 时间线（含事件；GitHub 预览媒体类型）。
    pub async fn list_timeline(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> GithubResult<Vec<Value>> {
        let path = format!(
            "/repos/{}/{}/issues/{}/timeline",
            enc(owner),
            enc(repo),
            number
        );
        let params = vec![("per_page", "100".to_string())];
        let url = self.endpoint(&path, &params)?;
        let (items, _link) = self
            .get_cached::<Vec<Value>>(
                &url,
                LIST_TTL,
                "时间线",
                Some("application/vnd.github.mockingbird-preview+json"),
            )
            .await?;
        Ok(items)
    }

    // ---------------- Actions / Checks ----------------

    /// 指定提交的 check runs（PR 详情里的 CI 状态）。
    pub async fn list_check_runs(
        &self,
        owner: &str,
        repo: &str,
        git_ref: &str,
    ) -> GithubResult<Vec<GithubCheckRun>> {
        let path = format!(
            "/repos/{}/{}/commits/{}/check-runs",
            enc(owner),
            enc(repo),
            enc(git_ref)
        );
        let params = vec![("per_page", "100".to_string())];
        let url = self.endpoint(&path, &params)?;
        let (value, _link) = self
            .get_cached::<CheckRunsResponse>(&url, LIST_TTL, "检查项", None)
            .await?;
        Ok(value.check_runs)
    }

    // ---------------- Pending review / Reactions / Compare / Meta ----------------

    /// 当前令牌的登录名（缓存）。
    pub async fn viewer_login(&self) -> GithubResult<String> {
        if let Some(login) = self.viewer.lock().ok().and_then(|guard| guard.clone()) {
            return Ok(login);
        }
        let user = self.get_user().await?;
        let login = user.login.clone();
        if let Ok(mut guard) = self.viewer.lock() {
            *guard = Some(login.clone());
        }
        Ok(login)
    }

    /// 当前用户在该 PR 上的 pending review（未提交评审）。
    pub async fn pending_review(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> GithubResult<Option<GithubReview>> {
        let viewer = self.viewer_login().await?;
        let reviews = self.list_reviews(owner, repo, number).await?;
        Ok(reviews.into_iter().find(|review| {
            review.state.eq_ignore_ascii_case("PENDING")
                && review
                    .user
                    .as_ref()
                    .map(|user| user.login.eq_ignore_ascii_case(&viewer))
                    .unwrap_or(false)
        }))
    }

    /// 丢弃 pending review（REST 仅允许删除未提交的 review）。
    pub async fn delete_pending_review(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        review_id: u64,
    ) -> GithubResult<()> {
        let path = format!(
            "/repos/{}/{}/pulls/{}/reviews/{}",
            enc(owner),
            enc(repo),
            number,
            review_id
        );
        let resp = self.send(Method::DELETE, &path, None, None, None).await?;
        self.ensure_success(&resp, "待提交评审")?;
        self.clear_cache();
        Ok(())
    }

    /// PR + 行内评论的 Reactions 汇总（GraphQL 一次取回，避免 N+1）。
    pub async fn pull_reactions(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> GithubResult<PullReactions> {
        const QUERY: &str = "query($owner:String!,$repo:String!,$number:Int!){\
            repository(owner:$owner,name:$repo){pullRequest(number:$number){\
            reactionGroups{content users{totalCount viewerHasReacted}}\
            comments(first:100){nodes{databaseId reactionGroups{content users{totalCount viewerHasReacted}}}}\
            }}}";
        let data: Value = self
            .graphql(
                QUERY,
                json!({ "owner": owner, "repo": repo, "number": number }),
            )
            .await?;
        let pull = data
            .get("repository")
            .and_then(|value| value.get("pullRequest"));
        let mut reactions = PullReactions {
            pull: pull
                .map(|value| parse_reaction_groups(value.get("reactionGroups")))
                .unwrap_or_default(),
            comments: std::collections::BTreeMap::new(),
        };
        if let Some(nodes) = pull
            .and_then(|value| value.get("comments"))
            .and_then(|value| value.get("nodes"))
            .and_then(|value| value.as_array())
        {
            for node in nodes {
                let Some(comment_id) = node.get("databaseId").and_then(|value| value.as_u64())
                else {
                    continue;
                };
                let groups = parse_reaction_groups(node.get("reactionGroups"));
                if !groups.is_empty() {
                    reactions.comments.insert(comment_id, groups);
                }
            }
        }
        Ok(reactions)
    }

    /// PR 本体的 Reactions（REST；返回原始条目以便删除当前用户的 reaction）。
    pub async fn list_pull_reactions(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> GithubResult<Vec<GithubReaction>> {
        let path = format!(
            "/repos/{}/{}/issues/{}/reactions",
            enc(owner),
            enc(repo),
            number
        );
        let params = vec![("per_page", "100".to_string())];
        let url = self.endpoint(&path, &params)?;
        self.request(Method::GET, &url, None, "Reaction", None)
            .await
    }

    /// 给 PR 添加 Reaction（`+1`/`-1`/`laugh`/`hooray`/`confused`/`heart`/`rocket`/`eyes`）。
    pub async fn create_pull_reaction(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        content: &str,
    ) -> GithubResult<GithubReaction> {
        let path = format!(
            "/repos/{}/{}/issues/{}/reactions",
            enc(owner),
            enc(repo),
            number
        );
        let reaction = self
            .request(
                Method::POST,
                &path,
                Some(json!({ "content": content })),
                "Reaction",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(reaction)
    }

    /// 删除 Reaction（当前用户自己的 reaction）。
    pub async fn delete_pull_reaction(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
        reaction_id: u64,
    ) -> GithubResult<()> {
        let path = format!(
            "/repos/{}/{}/issues/{}/reactions/{}",
            enc(owner),
            enc(repo),
            number,
            reaction_id
        );
        let resp = self.send(Method::DELETE, &path, None, None, None).await?;
        self.ensure_success(&resp, "Reaction")?;
        self.clear_cache();
        Ok(())
    }

    /// 行内评论的 Reactions（REST 原始条目）。
    pub async fn list_comment_reactions(
        &self,
        owner: &str,
        repo: &str,
        comment_id: u64,
    ) -> GithubResult<Vec<GithubReaction>> {
        let path = format!(
            "/repos/{}/{}/pulls/comments/{}/reactions",
            enc(owner),
            enc(repo),
            comment_id
        );
        let params = vec![("per_page", "100".to_string())];
        let url = self.endpoint(&path, &params)?;
        self.request(Method::GET, &url, None, "Reaction", None)
            .await
    }

    /// 给行内评论添加 Reaction。
    pub async fn create_comment_reaction(
        &self,
        owner: &str,
        repo: &str,
        comment_id: u64,
        content: &str,
    ) -> GithubResult<GithubReaction> {
        let path = format!(
            "/repos/{}/{}/pulls/comments/{}/reactions",
            enc(owner),
            enc(repo),
            comment_id
        );
        let reaction = self
            .request(
                Method::POST,
                &path,
                Some(json!({ "content": content })),
                "Reaction",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(reaction)
    }

    /// 删除行内评论的 Reaction。
    pub async fn delete_comment_reaction(
        &self,
        owner: &str,
        repo: &str,
        comment_id: u64,
        reaction_id: u64,
    ) -> GithubResult<()> {
        let path = format!(
            "/repos/{}/{}/pulls/comments/{}/reactions/{}",
            enc(owner),
            enc(repo),
            comment_id,
            reaction_id
        );
        let resp = self.send(Method::DELETE, &path, None, None, None).await?;
        self.ensure_success(&resp, "Reaction")?;
        self.clear_cache();
        Ok(())
    }

    /// 搜索 PR（支持 assignee / reviewer / label / author 过滤）。
    ///
    /// GitHub REST `GET /pulls` 不支持这些过滤，改用 `/search/issues`：
    /// `repo:<o>/<r> is:pr [is:open] [author:] [assignee:] [review-requested:] [label:]`。
    pub async fn search_pulls(
        &self,
        owner: &str,
        repo: &str,
        query: &PullQuery,
    ) -> GithubResult<Page<GithubPullRequest>> {
        let mut terms = vec![format!("repo:{owner}/{repo}"), "is:pr".to_string()];
        match query.state.as_deref() {
            Some("closed") => terms.push("is:closed".to_string()),
            Some("all") => {}
            _ => terms.push("is:open".to_string()),
        }
        if let Some(author) = query.author.as_deref().filter(|value| !value.is_empty()) {
            terms.push(format!("author:{author}"));
        }
        if let Some(assignee) = query.assignee.as_deref().filter(|value| !value.is_empty()) {
            terms.push(format!("assignee:{assignee}"));
        }
        if let Some(reviewer) = query.reviewer.as_deref().filter(|value| !value.is_empty()) {
            terms.push(format!("review-requested:{reviewer}"));
        }
        if let Some(label) = query.label.as_deref().filter(|value| !value.is_empty()) {
            terms.push(format!("label:\"{label}\""));
        }
        let params = vec![
            ("q", terms.join(" ")),
            ("per_page", query.per_page.clamp(1, 100).to_string()),
            ("page", query.page.max(1).to_string()),
            ("sort", "created".to_string()),
            ("order", "desc".to_string()),
        ];
        let url = self.endpoint("/search/issues", &params)?;
        let (value, link) = self
            .get_cached::<Value>(&url, LIST_TTL, "拉取请求", None)
            .await?;
        let items: Vec<GithubPullRequest> = value
            .get("items")
            .and_then(|value| value.as_array())
            .map(|items| {
                items
                    .iter()
                    .map(|item| GithubPullRequest {
                        number: item
                            .get("number")
                            .and_then(|value| value.as_u64())
                            .unwrap_or_default(),
                        title: item
                            .get("title")
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        state: item
                            .get("state")
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        user: item
                            .get("user")
                            .and_then(|value| serde_json::from_value(value.clone()).ok()),
                        labels: item
                            .get("labels")
                            .and_then(|value| serde_json::from_value(value.clone()).ok())
                            .unwrap_or_default(),
                        html_url: item
                            .get("html_url")
                            .and_then(|value| value.as_str())
                            .map(|value| value.to_string()),
                        created_at: item
                            .get("created_at")
                            .and_then(|value| value.as_str())
                            .map(|value| value.to_string()),
                        updated_at: item
                            .get("updated_at")
                            .and_then(|value| value.as_str())
                            .map(|value| value.to_string()),
                        comments: item
                            .get("comments")
                            .and_then(|value| value.as_u64())
                            .unwrap_or_default() as u32,
                        merged: item
                            .get("pull_request")
                            .and_then(|value| value.get("merged_at"))
                            .map(|value| !value.is_null())
                            .unwrap_or(false),
                        ..GithubPullRequest::default()
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Page::new(
            items,
            query.page.max(1),
            query.per_page,
            has_next(link.as_deref()),
        ))
    }

    /// Tasks 平台适配：列出 Issue 并映射为任务实体（过滤 PR）。
    pub async fn list_tasks(
        &self,
        owner: &str,
        repo: &str,
        state: &str,
        page: u32,
        per_page: u32,
    ) -> GithubResult<Page<GithubTask>> {
        let page = self.list_issues(owner, repo, state, page, per_page).await?;
        let items: Vec<GithubTask> = page
            .items
            .iter()
            .filter(|issue| !issue.is_pull_request())
            .map(GithubTask::from_issue)
            .collect();
        Ok(Page::new(items, page.page, page.per_page, page.has_next))
    }

    /// compare base...head（PR 创建前的变更预览）。
    pub async fn compare(
        &self,
        owner: &str,
        repo: &str,
        base: &str,
        head: &str,
    ) -> GithubResult<CompareResult> {
        let path = format!(
            "/repos/{}/{}/compare/{}...{}",
            enc(owner),
            enc(repo),
            enc(base),
            enc(head)
        );
        self.request(Method::GET, &path, None, "变更对比", None)
            .await
    }

    /// GHE 服务器元信息（版本检测；github.com 不支持）。
    pub async fn server_meta(&self) -> GithubResult<ServerMeta> {
        if self.server.is_github_com() {
            return Err(GithubError::config(
                "GitHub.com 不提供企业版元信息（版本检测仅用于 GitHub Enterprise）",
            ));
        }
        if let Some(meta) = self
            .server_meta_cache
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
        {
            return Ok(meta);
        }
        let meta: ServerMeta = self
            .request(Method::GET, "/meta", None, "服务器信息", None)
            .await?;
        if let Ok(mut guard) = self.server_meta_cache.lock() {
            *guard = Some(meta.clone());
        }
        Ok(meta)
    }

    /// 单条行内评论（应用 Suggested Change 需要读取评论体）。
    pub async fn get_review_comment(
        &self,
        owner: &str,
        repo: &str,
        comment_id: u64,
    ) -> GithubResult<GithubReviewComment> {
        let path = format!(
            "/repos/{}/{}/pulls/comments/{}",
            enc(owner),
            enc(repo),
            comment_id
        );
        self.request(Method::GET, &path, None, "评审评论", None)
            .await
    }

    // ---------------- GraphQL ----------------

    /// 执行 GraphQL 查询 / mutation（REST 覆盖不到的 review thread 状态）。
    pub async fn graphql<T: DeserializeOwned>(
        &self,
        query: &str,
        variables: Value,
    ) -> GithubResult<T> {
        let url = self.graphql_url.clone();
        let resp = self
            .send(
                Method::POST,
                &url,
                Some(json!({ "query": query, "variables": variables })),
                None,
                None,
            )
            .await?;
        self.ensure_success(&resp, "接口")?;
        let value: Value =
            serde_json::from_str(&resp.text).map_err(|e| GithubError::parse(e.to_string()))?;
        if let Some(errors) = value.get("errors").and_then(|e| e.as_array()) {
            if let Some(first) = errors.first() {
                let message = first
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("GraphQL 调用失败");
                return Err(GithubError::validation(
                    "该 GitHub 操作未成功，请稍后重试",
                    message,
                ));
            }
        }
        serde_json::from_value(value.get("data").cloned().unwrap_or(Value::Null))
            .map_err(|e| GithubError::parse(e.to_string()))
    }

    // ---------------- 内部实现 ----------------

    /// 拼接 API 地址 + 查询参数。
    fn endpoint(&self, path: &str, params: &[(&str, String)]) -> GithubResult<String> {
        let raw = format!("{}{}", self.api_base, path);
        let mut url = Url::parse(&raw).map_err(|e| {
            GithubError::config(format!("GitHub 接口地址不合法，请检查服务器配置（{e}）"))
        })?;
        if !params.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in params {
                pairs.append_pair(key, value);
            }
        }
        Ok(url.into())
    }

    /// GET + 条件请求缓存。
    async fn get_cached<T: DeserializeOwned>(
        &self,
        url: &str,
        ttl: Duration,
        what: &str,
        accept: Option<&str>,
    ) -> GithubResult<(T, Option<String>)> {
        let cached = self.cache.lock().ok().and_then(|cache| {
            cache.get(url).map(|entry| {
                (
                    entry.etag.clone(),
                    entry.body.clone(),
                    entry.link.clone(),
                    entry.stored_at,
                )
            })
        });

        if let Some((_etag, body, link, stored_at)) = &cached {
            if stored_at.elapsed() < ttl {
                let typed = serde_json::from_value(body.clone())
                    .map_err(|e| GithubError::parse(e.to_string()))?;
                return Ok((typed, link.clone()));
            }
        }

        let etag = cached.as_ref().and_then(|(etag, ..)| etag.clone());
        let resp = self
            .send(Method::GET, url, None, accept, etag.as_deref())
            .await?;

        if resp.status == StatusCode::NOT_MODIFIED {
            if let Some((_etag, body, link, _stored)) = cached {
                if let Ok(mut cache) = self.cache.lock() {
                    if let Some(entry) = cache.get_mut(url) {
                        entry.stored_at = Instant::now();
                    }
                }
                let typed =
                    serde_json::from_value(body).map_err(|e| GithubError::parse(e.to_string()))?;
                return Ok((typed, link));
            }
            return Err(GithubError::parse("收到 304 但本地缓存为空"));
        }

        self.ensure_success(&resp, what)?;
        let value: Value = serde_json::from_str(&resp.text)
            .map_err(|e| GithubError::parse(format!("{e}: {}", truncate(&resp.text, 200))))?;
        let link = header_string(&resp.headers, LINK);
        let etag = header_string(&resp.headers, ETAG);
        if let Ok(mut cache) = self.cache.lock() {
            if cache.len() >= CACHE_CAPACITY {
                cache.clear();
            }
            cache.insert(
                url.to_string(),
                CacheEntry {
                    etag,
                    body: value.clone(),
                    link: link.clone(),
                    stored_at: Instant::now(),
                },
            );
        }
        let typed = serde_json::from_value(value).map_err(|e| GithubError::parse(e.to_string()))?;
        Ok((typed, link))
    }

    /// 普通 JSON 请求（非缓存，用于写操作与详情）。
    async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        what: &str,
        accept: Option<&str>,
    ) -> GithubResult<T> {
        let url = if path.starts_with("http") {
            path.to_string()
        } else {
            format!("{}{}", self.api_base, path)
        };
        let resp = self.send(method, &url, body, accept, None).await?;
        self.ensure_success(&resp, what)?;
        serde_json::from_str::<T>(&resp.text)
            .map_err(|e| GithubError::parse(format!("{e}: {}", truncate(&resp.text, 200))))
    }

    /// 发送一次请求（5xx / 429 自动重试一次）。
    async fn send(
        &self,
        method: Method,
        url: &str,
        body: Option<Value>,
        accept: Option<&str>,
        etag: Option<&str>,
    ) -> GithubResult<RawResponse> {
        // 允许调用方传相对路径（`/repos/...`）：统一补 API 基址，避免 reqwest
        // 因「relative URL without a base」返回 builder error。
        let url = if url.starts_with("http") {
            url.to_string()
        } else {
            format!("{}{}", self.api_base, url)
        };
        let mut attempt = 0;
        loop {
            let mut req = self
                .http
                .request(method.clone(), &url)
                .header(USER_AGENT, USER_AGENT_VALUE)
                .header(ACCEPT, accept.unwrap_or("application/vnd.github+json"))
                .header("X-GitHub-Api-Version", API_VERSION)
                .bearer_auth(&self.token);
            if let Some(etag) = etag {
                req = req.header(IF_NONE_MATCH, etag);
            }
            if let Some(body) = &body {
                req = req.json(body);
            }
            let resp = match req.send().await {
                Ok(resp) => resp,
                Err(err) => return Err(transport_error(err)),
            };
            let status = resp.status();
            let headers = resp.headers().clone();
            self.capture_rate_limit(&headers);
            let text = if status == StatusCode::NO_CONTENT {
                String::new()
            } else {
                resp.text()
                    .await
                    .map_err(|e| GithubError::network(e.to_string()))?
            };

            // 5xx / 显式 429 只对**幂等方法**重试一次。
            // W-07：POST/PATCH（创建 PR、评论、评审）绝不能自动重试——服务端可能已写入，
            // 重试会产生重复数据。
            let idempotent = matches!(
                method,
                Method::GET | Method::HEAD | Method::PUT | Method::DELETE
            );
            let retryable =
                idempotent && (status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS);
            if retryable && attempt == 0 {
                attempt += 1;
                tokio::time::sleep(RETRY_BACKOFF).await;
                continue;
            }
            return Ok(RawResponse {
                status,
                headers,
                text,
            });
        }
    }

    /// 状态码 → 错误映射（带用户可操作文案）。
    fn ensure_success(&self, resp: &RawResponse, what: &str) -> GithubResult<()> {
        if resp.status.is_success() {
            return Ok(());
        }
        let detail = format!(
            "HTTP {}: {}",
            resp.status.as_u16(),
            truncate(&resp.text, 500)
        );
        match resp.status.as_u16() {
            401 => Err(GithubError::auth().with_status(401).with_detail(detail)),
            403 | 429 => {
                let retry_after =
                    header_string(&resp.headers, "retry-after").and_then(|v| v.parse::<u64>().ok());
                let remaining = header_string(&resp.headers, "x-ratelimit-remaining");
                if retry_after.is_some() || remaining.as_deref() == Some("0") {
                    Err(GithubError::rate_limited(retry_after).with_detail(detail))
                } else {
                    Err(GithubError::forbidden()
                        .with_status(403)
                        .with_detail(detail))
                }
            }
            404 => Err(GithubError::not_found(what)
                .with_status(404)
                .with_detail(detail)),
            422 => {
                let message = parse_validation_message(&resp.text)
                    .unwrap_or_else(|| "GitHub 拒绝了本次请求，请检查填写内容后重试".to_string());
                Err(GithubError::validation(message, detail))
            }
            status if status >= 500 => Err(GithubError::server(status, detail)),
            status => Err(GithubError::parse(format!(
                "意外的 HTTP {status}: {}",
                truncate(&resp.text, 200)
            ))),
        }
    }

    /// 记录限流响应头。
    fn capture_rate_limit(&self, headers: &HeaderMap) {
        let remaining =
            header_string(headers, "x-ratelimit-remaining").and_then(|v| v.parse::<u32>().ok());
        let limit = header_string(headers, "x-ratelimit-limit").and_then(|v| v.parse::<u32>().ok());
        let reset_at =
            header_string(headers, "x-ratelimit-reset").and_then(|v| v.parse::<u64>().ok());
        if remaining.is_none() && limit.is_none() {
            return;
        }
        if let Ok(mut rate) = self.rate.lock() {
            if let Some(remaining) = remaining {
                rate.remaining = remaining;
            }
            if let Some(limit) = limit {
                rate.limit = limit;
            }
            if let Some(reset_at) = reset_at {
                rate.reset_at = reset_at;
            }
        }
    }
}

/// 解析 GraphQL `reactionGroups`（只保留 count > 0 的分组）。
fn parse_reaction_groups(value: Option<&Value>) -> Vec<ReactionGroup> {
    value
        .and_then(|value| value.as_array())
        .map(|groups| {
            groups
                .iter()
                .map(|group| ReactionGroup {
                    content: group
                        .get("content")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    count: group
                        .get("users")
                        .and_then(|value| value.get("totalCount"))
                        .and_then(|value| value.as_u64())
                        .unwrap_or_default() as u32,
                    viewer_has_reacted: group
                        .get("users")
                        .and_then(|value| value.get("viewerHasReacted"))
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false),
                })
                .filter(|group| group.count > 0)
                .collect()
        })
        .unwrap_or_default()
}

/// 读取响应头为字符串。
fn header_string(headers: &HeaderMap, name: impl reqwest::header::AsHeaderName) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
}

/// `Link` 头是否包含 `rel="next"`。
fn has_next(link: Option<&str>) -> bool {
    link.map(|l| l.contains("rel=\"next\"")).unwrap_or(false)
}

/// URL 路径段转义（只保留 URL 安全字符；防止 owner/name 注入路径）。
fn enc(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// 截断长文本（避免把整页 HTML/JSON 塞进 detail 日志）。
fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

/// 从 GitHub 422 响应体提取第一条可读原因（`errors[0].message`）。
fn parse_validation_message(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    let errors = value.get("errors")?.as_array()?;
    if let Some(first) = errors.first() {
        if let Some(message) = first.get("message").and_then(|m| m.as_str()) {
            return Some(format!("GitHub 拒绝了本次操作：{message}，请修改后重试"));
        }
        if let Some(message) = first.get("field").and_then(|m| m.as_str()) {
            return Some(format!("GitHub 拒绝了字段 {message}，请修改后重试"));
        }
    }
    value
        .get("message")
        .and_then(|m| m.as_str())
        .map(|m| format!("GitHub 拒绝了本次操作：{m}，请修改后重试"))
}

/// 传输层错误 → 用户可操作文案。
fn transport_error(err: reqwest::Error) -> GithubError {
    let detail = err.to_string();
    if err.is_timeout() {
        GithubError::network(format!("请求超时：{detail}"))
    } else if err.is_connect() {
        GithubError::network(format!("连接失败：{detail}"))
    } else {
        GithubError::network(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_path_segments() {
        assert_eq!(enc("acme-app_1.0"), "acme-app_1.0");
        assert_eq!(enc("a/b c"), "a%2Fb%20c");
        assert_eq!(enc("feature/x"), "feature%2Fx");
    }

    #[test]
    fn parses_link_next() {
        let link = "<https://api.github.com/user/repos?page=2>; rel=\"next\", <https://api.github.com/user/repos?page=1>; rel=\"prev\"";
        assert!(has_next(Some(link)));
        assert!(!has_next(Some("<https://x?page=1>; rel=\"prev\"")));
        assert!(!has_next(None));
    }

    #[test]
    fn extracts_validation_message() {
        let body = r#"{"message":"Validation Failed","errors":[{"resource":"PullRequest","field":"head","message":"No commits between main and feature"}]}"#;
        let msg = parse_validation_message(body).unwrap();
        assert!(msg.contains("No commits between"));
        assert!(msg.contains('请'));
    }

    #[test]
    fn truncates_long_text() {
        let long = "x".repeat(600);
        let cut = truncate(&long, 500);
        assert_eq!(cut.chars().count(), 501);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn debug_does_not_leak_token() {
        let client = GithubClient::new(GithubServer::github_com(), "ghp_secret_token");
        let debug = format!("{client:?}");
        assert!(!debug.contains("ghp_secret_token"));
        assert!(debug.contains("redacted"));
    }

    #[test]
    fn endpoint_builds_api_base_and_query() {
        let client = GithubClient::new(GithubServer::github_com(), "t");
        let url = client
            .endpoint("/repos/o/r/pulls", &[("state", "open".to_string())])
            .unwrap();
        assert_eq!(url, "https://api.github.com/repos/o/r/pulls?state=open");
    }

    #[test]
    fn endpoint_uses_enterprise_api_v3() {
        let client = GithubClient::new(GithubServer::parse("ghe.example.com").unwrap(), "t");
        let url = client.endpoint("/user", &[]).unwrap();
        assert_eq!(url, "https://ghe.example.com/api/v3/user");
    }
}
