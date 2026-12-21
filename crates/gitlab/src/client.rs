//! GitLab REST v4 客户端（含 ETag 条件请求缓存与速率限制感知）。
//!
//! 性能与限流设计（对应提案 §7.1）：
//! - **ETag 条件请求**：列表类 GET 首次拿到 `ETag` 后带 `If-None-Match`，304 直接复用缓存体；
//! - **短期 TTL 缓存**：项目列表（120s）/ MR、Issue 列表（30s）在 TTL 内直接命中内存；
//! - **连接池复用**：整个服务共用一个 [`reqwest::Client`]，不做每请求新建；
//! - **限流感知**：解析 `RateLimit-Remaining` 与 `Retry-After`，把「何时可以重试」传给上层。
//!
//! 安全：令牌只作为 `PRIVATE-TOKEN` 头或 `Authorization: Bearer` 头发送，不写入 URL/日志。

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, ACCEPT, ETAG, IF_NONE_MATCH, LINK, USER_AGENT};
use reqwest::{Method, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::error::{GitlabError, GitlabResult};
use crate::models::*;
use crate::server::GitlabServer;

const USER_AGENT_VALUE: &str = "Heimdall/0.2.1";
const LIST_TTL: Duration = Duration::from_secs(30);
const REPO_TTL: Duration = Duration::from_secs(120);
const CACHE_CAPACITY: usize = 256;
const RETRY_BACKOFF: Duration = Duration::from_millis(150);

/// 单个缓存条目。
#[derive(Debug, Clone)]
struct CacheEntry {
    etag: Option<String>,
    body: Value,
    link: Option<String>,
    stored_at: Instant,
}

struct RawResponse {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

/// GitLab REST v4 客户端。
pub struct GitlabClient {
    http: reqwest::Client,
    server: GitlabServer,
    token: String,
    api_base: String,
    graphql_url: String,
    cache: Mutex<HashMap<String, CacheEntry>>,
    rate: Mutex<RateLimit>,
    server_version_cache: Mutex<Option<ServerVersion>>,
}

impl std::fmt::Debug for GitlabClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitlabClient")
            .field("server", &self.server.host())
            .field("token", &"<redacted>")
            .finish()
    }
}

impl GitlabClient {
    pub fn new(server: GitlabServer, token: impl Into<String>) -> Self {
        Self::with_base(server, token, None)
    }

    pub fn with_base(
        server: GitlabServer,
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
            Some(base) => (base.clone(), format!("{base}/../graphql")),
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
            server_version_cache: Mutex::new(None),
        }
    }

    pub fn server(&self) -> &GitlabServer {
        &self.server
    }

    pub fn rate_limit(&self) -> RateLimit {
        self.rate.lock().map(|r| r.clone()).unwrap_or_default()
    }

    pub fn clear_cache(&self) {
        if let Ok(mut cache) = self.cache.lock() {
            cache.clear();
        }
    }

    // ---------------- 账户 ----------------

    pub async fn get_user(&self) -> GitlabResult<GitlabUser> {
        self.request(Method::GET, "/user", None, "账户", None).await
    }

    pub async fn token_scopes(&self) -> GitlabResult<Vec<String>> {
        let resp = self.send(Method::GET, "/user", None, None, None).await?;
        self.ensure_success(&resp, "账户")?;
        let scopes = resp
            .headers
            .get("x-oauth-scopes")
            .and_then(|v| v.to_str().ok())
            .map(|raw| {
                raw.split(' ')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(scopes)
    }

    // ---------------- 项目 ----------------

    pub async fn list_projects(&self, query: &ProjectQuery) -> GitlabResult<Page<GitlabProject>> {
        let mut params = vec![
            ("per_page", query.per_page.clamp(1, 100).to_string()),
            ("page", query.page.max(1).to_string()),
            (
                "order_by",
                query.order.clone().unwrap_or_else(|| "id".to_string()),
            ),
            (
                "sort",
                query.sort.clone().unwrap_or_else(|| "desc".to_string()),
            ),
        ];
        if query.membership {
            params.push(("membership", "true".to_string()));
        }
        if let Some(search) = &query.search {
            params.push(("search", search.clone()));
        }
        if let Some(archived) = query.archived {
            params.push(("archived", archived.to_string()));
        }
        let url = self.endpoint("/projects", &params)?;
        let (items, link) = self
            .get_cached::<Vec<GitlabProject>>(&url, REPO_TTL, "项目", None)
            .await?;
        Ok(Page::new(
            items,
            query.page.max(1),
            query.per_page,
            has_next(link.as_deref()),
        ))
    }

    pub async fn get_project(&self, encoded_path: &str) -> GitlabResult<GitlabProject> {
        let path = format!("/projects/{encoded_path}");
        self.request(Method::GET, &path, None, "项目", None).await
    }

    pub async fn create_project(
        &self,
        name: &str,
        visibility: &str,
        description: Option<&str>,
    ) -> GitlabResult<CreatedProject> {
        let body = json!({
            "name": name,
            "visibility": visibility,
            "description": description,
            "initialize_with_readme": false,
        });
        let result = self
            .request(Method::POST, "/projects", Some(body), "项目", None)
            .await?;
        self.clear_cache();
        Ok(result)
    }

    // ---------------- Merge Request ----------------

    pub async fn list_mrs(
        &self,
        encoded_path: &str,
        query: &MrQuery,
    ) -> GitlabResult<Page<GitlabMergeRequest>> {
        let mut params = vec![
            (
                "state",
                query.state.clone().unwrap_or_else(|| "opened".to_string()),
            ),
            (
                "order_by",
                query
                    .sort
                    .clone()
                    .unwrap_or_else(|| "created_at".to_string()),
            ),
            (
                "sort",
                query.order.clone().unwrap_or_else(|| "desc".to_string()),
            ),
            ("per_page", query.per_page.clamp(1, 100).to_string()),
            ("page", query.page.max(1).to_string()),
        ];
        if let Some(author) = &query.author {
            params.push(("author_username", author.clone()));
        }
        if let Some(assignee) = &query.assignee {
            params.push(("assignee_username", assignee.clone()));
        }
        if let Some(reviewer) = &query.reviewer {
            params.push(("reviewer_username", reviewer.clone()));
        }
        if !query.labels.is_empty() {
            params.push(("labels", query.labels.join(",")));
        }
        if let Some(sb) = &query.source_branch {
            params.push(("source_branch", sb.clone()));
        }
        if let Some(tb) = &query.target_branch {
            params.push(("target_branch", tb.clone()));
        }
        let path = format!("/projects/{encoded_path}/merge_requests");
        let url = self.endpoint(&path, &params)?;
        let (items, link) = self
            .get_cached::<Vec<GitlabMergeRequest>>(&url, LIST_TTL, "合并请求", None)
            .await?;
        Ok(Page::new(
            items,
            query.page.max(1),
            query.per_page,
            has_next(link.as_deref()),
        ))
    }

    pub async fn get_mr(&self, encoded_path: &str, iid: u64) -> GitlabResult<GitlabMergeRequest> {
        let path = format!("/projects/{encoded_path}/merge_requests/{iid}");
        self.request(Method::GET, &path, None, "合并请求", None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_mr(
        &self,
        encoded_path: &str,
        title: &str,
        source_branch: &str,
        target_branch: &str,
        description: Option<&str>,
        labels: &[String],
        draft: bool,
        assignee_ids: &[u64],
        reviewer_ids: &[u64],
        milestone_id: Option<u64>,
    ) -> GitlabResult<GitlabMergeRequest> {
        let mut body = json!({
            "title": if draft { format!("Draft: {title}") } else { title.to_string() },
            "source_branch": source_branch,
            "target_branch": target_branch,
            "description": description,
        });
        if !labels.is_empty() {
            body["labels"] = json!(labels.join(","));
        }
        if !assignee_ids.is_empty() {
            body["assignee_ids"] = json!(assignee_ids);
        }
        if !reviewer_ids.is_empty() {
            body["reviewer_ids"] = json!(reviewer_ids);
        }
        if let Some(mid) = milestone_id {
            body["milestone_id"] = json!(mid);
        }
        let path = format!("/projects/{encoded_path}/merge_requests");
        let mr = self
            .request(Method::POST, &path, Some(body), "合并请求", None)
            .await?;
        self.clear_cache();
        Ok(mr)
    }

    /// 更新 MR 的 reviewer（GitLab `PUT /merge_requests/:iid` 支持 `reviewer_ids`）。
    pub async fn update_mr_reviewers(
        &self,
        encoded_path: &str,
        iid: u64,
        reviewer_ids: &[u64],
    ) -> GitlabResult<GitlabMergeRequest> {
        let path = format!("/projects/{encoded_path}/merge_requests/{iid}");
        let mr = self
            .request(
                Method::PUT,
                &path,
                Some(json!({ "reviewer_ids": reviewer_ids })),
                "合并请求",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(mr)
    }

    /// 批准 MR（GitLab `POST /merge_requests/:iid/approve`）。
    pub async fn approve_mr(
        &self,
        encoded_path: &str,
        iid: u64,
    ) -> GitlabResult<GitlabMergeRequest> {
        let path = format!("/projects/{encoded_path}/merge_requests/{iid}/approve");
        let mr = self
            .request(Method::POST, &path, None, "合并请求审批", None)
            .await?;
        self.clear_cache();
        Ok(mr)
    }

    /// 撤销批准 MR（GitLab `POST /merge_requests/:iid/unapprove`）。
    pub async fn unapprove_mr(&self, encoded_path: &str, iid: u64) -> GitlabResult<()> {
        let path = format!("/projects/{encoded_path}/merge_requests/{iid}/unapprove");
        let resp = self.send(Method::POST, &path, None, None, None).await?;
        self.ensure_success(&resp, "合并请求审批")?;
        self.clear_cache();
        Ok(())
    }

    /// 在讨论内回复评论（GitLab `POST /merge_requests/:iid/discussions/:discussion_id/notes`）。
    pub async fn reply_mr_discussion_note(
        &self,
        encoded_path: &str,
        iid: u64,
        discussion_id: &str,
        body: &str,
    ) -> GitlabResult<GitlabNote> {
        let path = format!(
            "/projects/{encoded_path}/merge_requests/{iid}/discussions/{discussion_id}/notes"
        );
        let note = self
            .request(
                Method::POST,
                &path,
                Some(json!({ "body": body })),
                "评论回复",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(note)
    }

    pub async fn update_mr_state(
        &self,
        encoded_path: &str,
        iid: u64,
        state_event: &str,
    ) -> GitlabResult<GitlabMergeRequest> {
        let path = format!("/projects/{encoded_path}/merge_requests/{iid}");
        let mr = self
            .request(
                Method::PUT,
                &path,
                Some(json!({ "state_event": state_event })),
                "合并请求",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(mr)
    }

    pub async fn merge_mr(
        &self,
        encoded_path: &str,
        iid: u64,
        should_squash: bool,
        merge_method: Option<&str>,
        merge_commit_message: Option<&str>,
        squash_commit_message: Option<&str>,
    ) -> GitlabResult<MergeResult> {
        let path = format!("/projects/{encoded_path}/merge_requests/{iid}/merge");
        let mut body = json!({
            "should_remove_source_branch": false,
        });
        // GitLab merge 支持三种方式：merge / squash / rebase
        // squash=true 时 GitLab 自动 squash；merge_method=rebase 直接 rebase
        if should_squash {
            body["squash"] = json!(true);
        }
        if let Some(method) = merge_method {
            body["merge_method"] = json!(method);
        }
        if let Some(msg) = merge_commit_message {
            body["merge_commit_message"] = json!(msg);
        }
        if let Some(msg) = squash_commit_message {
            body["squash_commit_message"] = json!(msg);
        }
        let resp = self
            .send(Method::PUT, &path, Some(body), None, None)
            .await?;
        if resp.status == StatusCode::METHOD_NOT_ALLOWED
            || resp.status == StatusCode::CONFLICT
            || resp.status == StatusCode::UNPROCESSABLE_ENTITY
        {
            return Err(GitlabError::validation(
                "该合并请求当前不可合并，请先解决冲突或等待检查通过后重试",
                format!(
                    "HTTP {}: {}",
                    resp.status.as_u16(),
                    truncate(&resp.text, 500)
                ),
            ));
        }
        self.ensure_success(&resp, "合并请求")?;
        let result = serde_json::from_str::<MergeResult>(&resp.text)
            .map_err(|e| GitlabError::parse(e.to_string()))?;
        self.clear_cache();
        Ok(result)
    }

    pub async fn list_mr_changes(
        &self,
        encoded_path: &str,
        iid: u64,
    ) -> GitlabResult<Vec<GitlabMrChange>> {
        let path = format!("/projects/{encoded_path}/merge_requests/{iid}/changes");
        let url = self.endpoint(&path, &[])?;
        let (value, _link) = self
            .get_cached::<Value>(&url, LIST_TTL, "变更文件", None)
            .await?;
        let changes = value
            .get("changes")
            .and_then(|c| c.as_array())
            .cloned()
            .unwrap_or_default();
        serde_json::from_value::<Vec<GitlabMrChange>>(Value::Array(changes))
            .map_err(|e| GitlabError::parse(e.to_string()))
    }

    pub async fn list_mr_discussions(
        &self,
        encoded_path: &str,
        iid: u64,
    ) -> GitlabResult<Vec<GitlabDiscussion>> {
        let path = format!("/projects/{encoded_path}/merge_requests/{iid}/discussions");
        let url = self.endpoint(&path, &[("per_page", "100".to_string())])?;
        let (items, _link) = self
            .get_cached::<Vec<GitlabDiscussion>>(&url, LIST_TTL, "讨论", None)
            .await?;
        Ok(items)
    }

    pub async fn create_mr_note(
        &self,
        encoded_path: &str,
        iid: u64,
        body: &str,
    ) -> GitlabResult<GitlabNote> {
        let path = format!("/projects/{encoded_path}/merge_requests/{iid}/notes");
        let note = self
            .request(
                Method::POST,
                &path,
                Some(json!({ "body": body })),
                "评论",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(note)
    }

    pub async fn create_mr_discussion(
        &self,
        encoded_path: &str,
        iid: u64,
        body: &str,
        position: Option<Value>,
    ) -> GitlabResult<GitlabDiscussion> {
        let path = format!("/projects/{encoded_path}/merge_requests/{iid}/discussions");
        let mut payload = json!({ "body": body });
        if let Some(pos) = position {
            payload["position"] = pos;
        }
        let discussion = self
            .request(Method::POST, &path, Some(payload), "讨论", None)
            .await?;
        self.clear_cache();
        Ok(discussion)
    }

    pub async fn resolve_discussion(
        &self,
        encoded_path: &str,
        iid: u64,
        discussion_id: &str,
        resolved: bool,
    ) -> GitlabResult<()> {
        let path =
            format!("/projects/{encoded_path}/merge_requests/{iid}/discussions/{discussion_id}");
        let _: Value = self
            .request(
                Method::PUT,
                &path,
                Some(json!({ "resolved": resolved })),
                "讨论",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(())
    }

    // ---------------- Issues ----------------

    pub async fn list_issues(
        &self,
        encoded_path: &str,
        state: &str,
        page: u32,
        per_page: u32,
    ) -> GitlabResult<Page<GitlabIssue>> {
        let params = vec![
            ("state", state.to_string()),
            ("per_page", per_page.clamp(1, 100).to_string()),
            ("page", page.max(1).to_string()),
        ];
        let path = format!("/projects/{encoded_path}/issues");
        let url = self.endpoint(&path, &params)?;
        let (items, link) = self
            .get_cached::<Vec<GitlabIssue>>(&url, LIST_TTL, "Issue", None)
            .await?;
        Ok(Page::new(
            items,
            page.max(1),
            per_page,
            has_next(link.as_deref()),
        ))
    }

    pub async fn get_issue(&self, encoded_path: &str, iid: u64) -> GitlabResult<GitlabIssue> {
        let path = format!("/projects/{encoded_path}/issues/{iid}");
        self.request(Method::GET, &path, None, "Issue", None).await
    }

    pub async fn create_issue_note(
        &self,
        encoded_path: &str,
        iid: u64,
        body: &str,
    ) -> GitlabResult<GitlabNote> {
        let path = format!("/projects/{encoded_path}/issues/{iid}/notes");
        let note = self
            .request(
                Method::POST,
                &path,
                Some(json!({ "body": body })),
                "评论",
                None,
            )
            .await?;
        self.clear_cache();
        Ok(note)
    }

    // ---------------- Branches ----------------

    pub async fn list_branches(
        &self,
        encoded_path: &str,
        page: u32,
        per_page: u32,
    ) -> GitlabResult<Page<GitlabBranch>> {
        let params = vec![
            ("per_page", per_page.clamp(1, 100).to_string()),
            ("page", page.max(1).to_string()),
        ];
        let path = format!("/projects/{encoded_path}/repository/branches");
        let url = self.endpoint(&path, &params)?;
        let (items, link) = self
            .get_cached::<Vec<GitlabBranch>>(&url, REPO_TTL, "分支", None)
            .await?;
        Ok(Page::new(
            items,
            page.max(1),
            per_page,
            has_next(link.as_deref()),
        ))
    }

    pub async fn delete_branch(&self, encoded_path: &str, branch: &str) -> GitlabResult<()> {
        let path = format!(
            "/projects/{}/repository/branches/{}",
            encoded_path,
            enc(branch)
        );
        let resp = self.send(Method::DELETE, &path, None, None, None).await?;
        self.ensure_success(&resp, "分支")?;
        self.clear_cache();
        Ok(())
    }

    // ---------------- Pipelines ----------------

    pub async fn list_pipelines(
        &self,
        encoded_path: &str,
        page: u32,
        per_page: u32,
    ) -> GitlabResult<Page<GitlabPipeline>> {
        let params = vec![
            ("per_page", per_page.clamp(1, 100).to_string()),
            ("page", page.max(1).to_string()),
        ];
        let path = format!("/projects/{encoded_path}/pipelines");
        let url = self.endpoint(&path, &params)?;
        let (items, link) = self
            .get_cached::<Vec<GitlabPipeline>>(&url, LIST_TTL, "流水线", None)
            .await?;
        Ok(Page::new(
            items,
            page.max(1),
            per_page,
            has_next(link.as_deref()),
        ))
    }

    pub async fn list_jobs(
        &self,
        encoded_path: &str,
        pipeline_id: u64,
    ) -> GitlabResult<Vec<GitlabJob>> {
        let path = format!("/projects/{encoded_path}/pipelines/{pipeline_id}/jobs");
        let url = self.endpoint(&path, &[("per_page", "100".to_string())])?;
        let (items, _link) = self
            .get_cached::<Vec<GitlabJob>>(&url, LIST_TTL, "Job", None)
            .await?;
        Ok(items)
    }

    // ---------------- Snippets ----------------

    pub async fn create_snippet(
        &self,
        encoded_path: &str,
        title: &str,
        content: &str,
        file_name: &str,
        visibility: &str,
    ) -> GitlabResult<GitlabSnippet> {
        let path = format!("/projects/{encoded_path}/snippets");
        let body = json!({
            "title": title,
            "file_name": file_name,
            "content": content,
            "visibility": visibility,
        });
        let snippet = self
            .request(Method::POST, &path, Some(body), "Snippet", None)
            .await?;
        self.clear_cache();
        Ok(snippet)
    }

    // ---------------- 服务器元信息 ----------------

    pub async fn server_version(&self) -> GitlabResult<ServerVersion> {
        if let Some(cached) = self
            .server_version_cache
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
        {
            return Ok(cached);
        }
        let version: ServerVersion = self
            .request(Method::GET, "/version", None, "服务器版本", None)
            .await?;
        if let Ok(mut guard) = self.server_version_cache.lock() {
            *guard = Some(version.clone());
        }
        Ok(version)
    }

    // ---------------- GraphQL ----------------

    pub async fn graphql<T: DeserializeOwned>(
        &self,
        query: &str,
        variables: Value,
    ) -> GitlabResult<T> {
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
            serde_json::from_str(&resp.text).map_err(|e| GitlabError::parse(e.to_string()))?;
        if let Some(errors) = value.get("errors").and_then(|e| e.as_array()) {
            if let Some(first) = errors.first() {
                let message = first
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("GraphQL 调用失败");
                return Err(GitlabError::validation(
                    "该 GitLab 操作未成功，请稍后重试",
                    message,
                ));
            }
        }
        serde_json::from_value(value.get("data").cloned().unwrap_or(Value::Null))
            .map_err(|e| GitlabError::parse(e.to_string()))
    }

    // ---------------- 内部实现 ----------------

    fn endpoint(&self, path: &str, params: &[(&str, String)]) -> GitlabResult<String> {
        let raw = format!("{}{}", self.api_base, path);
        let mut url = Url::parse(&raw).map_err(|e| {
            GitlabError::config(format!("GitLab 接口地址不合法，请检查服务器配置（{e}）"))
        })?;
        if !params.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in params {
                pairs.append_pair(key, value);
            }
        }
        Ok(url.into())
    }

    async fn get_cached<T: DeserializeOwned>(
        &self,
        url: &str,
        ttl: Duration,
        what: &str,
        accept: Option<&str>,
    ) -> GitlabResult<(T, Option<String>)> {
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
                    .map_err(|e| GitlabError::parse(e.to_string()))?;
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
                    serde_json::from_value(body).map_err(|e| GitlabError::parse(e.to_string()))?;
                return Ok((typed, link));
            }
            return Err(GitlabError::parse("收到 304 但本地缓存为空"));
        }

        self.ensure_success(&resp, what)?;
        let value: Value = serde_json::from_str(&resp.text)
            .map_err(|e| GitlabError::parse(format!("{e}: {}", truncate(&resp.text, 200))))?;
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
        let typed = serde_json::from_value(value).map_err(|e| GitlabError::parse(e.to_string()))?;
        Ok((typed, link))
    }

    async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        what: &str,
        accept: Option<&str>,
    ) -> GitlabResult<T> {
        let url = if path.starts_with("http") {
            path.to_string()
        } else {
            format!("{}{}", self.api_base, path)
        };
        let resp = self.send(method, &url, body, accept, None).await?;
        self.ensure_success(&resp, what)?;
        serde_json::from_str::<T>(&resp.text)
            .map_err(|e| GitlabError::parse(format!("{e}: {}", truncate(&resp.text, 200))))
    }

    async fn send(
        &self,
        method: Method,
        url: &str,
        body: Option<Value>,
        accept: Option<&str>,
        etag: Option<&str>,
    ) -> GitlabResult<RawResponse> {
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
                .header(ACCEPT, accept.unwrap_or("application/json"))
                .bearer_auth(&self.token)
                .header("PRIVATE-TOKEN", &self.token);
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
                    .map_err(|e| GitlabError::network(e.to_string()))?
            };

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

    fn ensure_success(&self, resp: &RawResponse, what: &str) -> GitlabResult<()> {
        if resp.status.is_success() {
            return Ok(());
        }
        let detail = format!(
            "HTTP {}: {}",
            resp.status.as_u16(),
            truncate(&resp.text, 500)
        );
        match resp.status.as_u16() {
            401 => Err(GitlabError::auth().with_status(401).with_detail(detail)),
            403 | 429 => {
                let retry_after =
                    header_string(&resp.headers, "retry-after").and_then(|v| v.parse::<u64>().ok());
                let remaining = header_string(&resp.headers, "ratelimit-remaining");
                if retry_after.is_some() || remaining.as_deref() == Some("0") {
                    Err(GitlabError::rate_limited(retry_after).with_detail(detail))
                } else {
                    Err(GitlabError::forbidden()
                        .with_status(403)
                        .with_detail(detail))
                }
            }
            404 => Err(GitlabError::not_found(what)
                .with_status(404)
                .with_detail(detail)),
            400 | 422 => {
                let message = parse_validation_message(&resp.text)
                    .unwrap_or_else(|| "GitLab 拒绝了本次请求，请检查填写内容后重试".to_string());
                Err(GitlabError::validation(message, detail))
            }
            status if status >= 500 => Err(GitlabError::server(status, detail)),
            status => Err(GitlabError::parse(format!(
                "意外的 HTTP {status}: {}",
                truncate(&resp.text, 200)
            ))),
        }
    }

    fn capture_rate_limit(&self, headers: &HeaderMap) {
        let remaining =
            header_string(headers, "ratelimit-remaining").and_then(|v| v.parse::<u32>().ok());
        let limit = header_string(headers, "ratelimit-limit").and_then(|v| v.parse::<u32>().ok());
        let reset_at =
            header_string(headers, "ratelimit-reset").and_then(|v| v.parse::<u64>().ok());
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

fn header_string(headers: &HeaderMap, name: impl reqwest::header::AsHeaderName) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
}

fn has_next(link: Option<&str>) -> bool {
    link.map(|l| l.contains("rel=\"next\"")).unwrap_or(false)
}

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

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

fn parse_validation_message(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    if let Some(message) = value.get("message").and_then(|m| m.as_str()) {
        return Some(format!("GitLab 拒绝了本次操作：{message}，请修改后重试"));
    }
    if let Some(errors) = value.get("errors").and_then(|e| e.as_array()) {
        if let Some(first) = errors.first() {
            if let Some(message) = first.as_str() {
                return Some(format!("GitLab 拒绝了本次操作：{message}，请修改后重试"));
            }
        }
    }
    value
        .get("error")
        .and_then(|m| m.as_str())
        .map(|m| format!("GitLab 拒绝了本次操作：{m}，请修改后重试"))
}

fn transport_error(err: reqwest::Error) -> GitlabError {
    let detail = err.to_string();
    if err.is_timeout() {
        GitlabError::network(format!("请求超时：{detail}"))
    } else if err.is_connect() {
        GitlabError::network(format!("连接失败：{detail}"))
    } else {
        GitlabError::network(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_path_segments() {
        assert_eq!(enc("feature/x"), "feature%2Fx");
        assert_eq!(enc("safe_name"), "safe_name");
    }

    #[test]
    fn parses_link_next() {
        let link = "<https://gitlab.com/api/v4/projects?page=2>; rel=\"next\", <https://gitlab.com/api/v4/projects?page=1>; rel=\"prev\"";
        assert!(has_next(Some(link)));
        assert!(!has_next(None));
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
        let client = GitlabClient::new(GitlabServer::gitlab_com(), "glpat-secret-token");
        let debug = format!("{client:?}");
        assert!(!debug.contains("glpat-secret-token"));
        assert!(debug.contains("redacted"));
    }

    #[test]
    fn endpoint_builds_api_base_and_query() {
        let client = GitlabClient::new(GitlabServer::gitlab_com(), "t");
        let url = client
            .endpoint("/projects", &[("search", "test".to_string())])
            .unwrap();
        assert_eq!(url, "https://gitlab.com/api/v4/projects?search=test");
    }

    #[test]
    fn endpoint_uses_self_hosted_api_v4() {
        let client = GitlabClient::new(GitlabServer::parse("gitlab.example.com").unwrap(), "t");
        let url = client.endpoint("/projects", &[]).unwrap();
        assert_eq!(url, "https://gitlab.example.com/api/v4/projects");
    }

    #[test]
    fn extracts_validation_message() {
        let body = r#"{"message":"Validation failed","errors":["Title can't be blank"]}"#;
        let msg = parse_validation_message(body).unwrap();
        assert!(msg.contains("Validation failed"));
        assert!(msg.contains('请'));
    }
}
