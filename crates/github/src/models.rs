//! GitHub REST 数据模型（只声明 Heimdall 用到的字段，其余忽略）。
//!
//! 原则：
//! - 所有可选字段带 `#[serde(default)]`，GitHub 增删字段时不会导致解析失败；
//! - 只返回前端需要的数据，避免把整页 JSON 原样透传（减少内存与 IPC 体积）；
//! - 凭据（token）永不出现在这些模型中。

use serde::{Deserialize, Serialize};

/// GitHub 用户（登录用户 / PR 作者 / 评论作者）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubUser {
    pub login: String,
    #[serde(default)]
    pub id: u64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
}

impl GithubUser {
    /// 展示名：优先真实姓名，回退登录名。
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.login)
    }
}

/// 仓库（克隆对话框列表项 / 项目关联信息）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubRepo {
    #[serde(default)]
    pub id: u64,
    pub full_name: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub owner: Option<GithubUser>,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub fork: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub clone_url: Option<String>,
    #[serde(default)]
    pub ssh_url: Option<String>,
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub pushed_at: Option<String>,
}

/// 标签。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubLabel {
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
}

/// PR 引用（head / base 分支）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PullRef {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default, rename = "ref")]
    pub ref_name: String,
    #[serde(default)]
    pub sha: String,
    #[serde(default)]
    pub repo: Option<PullRepo>,
}

/// PR 引用的仓库（fork PR 的 head.repo 与 base 仓库不同）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PullRepo {
    pub full_name: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub owner: Option<GithubUser>,
    #[serde(default)]
    pub clone_url: Option<String>,
    #[serde(default)]
    pub ssh_url: Option<String>,
}

/// 拉取请求。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubPullRequest {
    pub number: u64,
    #[serde(default)]
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub merged: bool,
    #[serde(default)]
    pub mergeable: Option<bool>,
    #[serde(default)]
    pub mergeable_state: Option<String>,
    #[serde(default)]
    pub user: Option<GithubUser>,
    #[serde(default)]
    pub head: PullRef,
    #[serde(default)]
    pub base: PullRef,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub merged_at: Option<String>,
    #[serde(default)]
    pub closed_at: Option<String>,
    #[serde(default)]
    pub comments: u32,
    #[serde(default)]
    pub commits: u32,
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    #[serde(default)]
    pub changed_files: u32,
    #[serde(default)]
    pub labels: Vec<GithubLabel>,
    #[serde(default)]
    pub requested_reviewers: Vec<GithubUser>,
    #[serde(default)]
    pub assignees: Vec<GithubUser>,
}

/// PR 变更文件（Diff 视图入口）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubPullFile {
    pub filename: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    #[serde(default)]
    pub changes: u32,
    #[serde(default)]
    pub patch: Option<String>,
    #[serde(default)]
    pub previous_filename: Option<String>,
}

/// Review（一次提交的评审）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubReview {
    pub id: u64,
    #[serde(default)]
    pub user: Option<GithubUser>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub submitted_at: Option<String>,
    #[serde(default)]
    pub commit_id: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
}

/// PR 行内评审评论（review thread 的组成单元）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubReviewComment {
    pub id: u64,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub original_line: Option<u32>,
    #[serde(default)]
    pub side: Option<String>,
    #[serde(default)]
    pub start_line: Option<u32>,
    #[serde(default)]
    pub in_reply_to_id: Option<u64>,
    #[serde(default)]
    pub user: Option<GithubUser>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub commit_id: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
}

/// PR Review 线程（GitHub GraphQL 概念；REST 只能看到平铺的评论）。
///
/// 用于「解决/取消解决线程」：GitHub REST 没有该能力，必须拿到 GraphQL 的
/// `thread_id`（形如 `PRRT_...`），因此这里额外返回 `comment_ids` 供前端把
/// REST 评论与线程对应起来。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubReviewThread {
    /// GraphQL node id（`PRRT_...`）
    pub id: String,
    #[serde(default)]
    pub is_resolved: bool,
    #[serde(default)]
    pub is_outdated: bool,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    /// 该线程包含的评论数据库 id（对应 REST 的 `comment.id`）
    #[serde(default)]
    pub comment_ids: Vec<u64>,
}

/// Issue（也覆盖 PR 的 issue 视图；`pull_request` 非空时调用方应过滤）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubIssue {
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub user: Option<GithubUser>,
    #[serde(default)]
    pub labels: Vec<GithubLabel>,
    #[serde(default)]
    pub assignees: Vec<GithubUser>,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub comments: u32,
    /// 非空表示这是 PR 而非纯 Issue。
    #[serde(default)]
    pub pull_request: Option<serde_json::Value>,
}

impl GithubIssue {
    /// 是否为 PR（GitHub Issues API 同时返回 PR）。
    pub fn is_pull_request(&self) -> bool {
        self.pull_request.is_some()
    }
}

/// Issue / PR 普通评论。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubIssueComment {
    pub id: u64,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub user: Option<GithubUser>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
}

/// CI 检查项（GitHub Actions / 第三方 check）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubCheckRun {
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub conclusion: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub output: Option<CheckRunOutput>,
}

/// Check run 输出摘要。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CheckRunOutput {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
}

impl GithubCheckRun {
    /// 汇总状态：`success` / `failure` / `pending`（UI 状态色）。
    pub fn summary_state(&self) -> &'static str {
        if self.status != "completed" {
            return "pending";
        }
        match self.conclusion.as_deref() {
            Some("success") | Some("neutral") | Some("skipped") => "success",
            Some("failure") | Some("timed_out") | Some("cancelled") | Some("action_required") => {
                "failure"
            }
            _ => "pending",
        }
    }
}

/// Check runs 列表响应（`GET /commits/{ref}/check-runs`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CheckRunsResponse {
    #[serde(default)]
    pub total_count: u32,
    #[serde(default)]
    pub check_runs: Vec<GithubCheckRun>,
}

/// create repo 的返回（Share Project）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreatedRepo {
    pub full_name: String,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub clone_url: Option<String>,
    #[serde(default)]
    pub ssh_url: Option<String>,
    #[serde(default)]
    pub default_branch: Option<String>,
}

/// 合并结果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MergeOutcome {
    #[serde(default)]
    pub merged: bool,
    #[serde(default)]
    pub sha: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

/// 一页数据（GitHub REST 用 `Link` 头分页）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: u32,
    pub per_page: u32,
    /// 是否还有下一页（解析 `Link: rel="next"`）
    pub has_next: bool,
}

impl<T> Page<T> {
    /// 构造一页数据。
    pub fn new(items: Vec<T>, page: u32, per_page: u32, has_next: bool) -> Self {
        Self {
            items,
            page,
            per_page,
            has_next,
        }
    }

    /// 映射条目类型（不改变分页信息）。
    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            page: self.page,
            per_page: self.per_page,
            has_next: self.has_next,
        }
    }
}

/// 速率限制快照（`GET /rate_limit` 或响应头）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RateLimit {
    /// 剩余额度
    pub remaining: u32,
    /// 额度上限
    pub limit: u32,
    /// 重置时刻（Unix 秒）
    pub reset_at: u64,
}

/// PR 列表筛选（对应 GitHub `GET /pulls` 查询参数）。
#[derive(Debug, Clone, Default)]
pub struct PullQuery {
    /// open / closed / all
    pub state: Option<String>,
    /// created / updated / popularity / long-running
    pub sort: Option<String>,
    /// asc / desc
    pub direction: Option<String>,
    /// `owner:login` / `team:slug`
    pub head: Option<String>,
    /// base 分支
    pub base: Option<String>,
    /// 作者登录名（REST 下本地过滤；搜索路径下走 `author:`）
    pub author: Option<String>,
    /// 指派给谁（走 `/search/issues?q=assignee:`）
    pub assignee: Option<String>,
    /// 等待谁评审（走 `/search/issues?q=review-requested:`）
    pub reviewer: Option<String>,
    /// 标签（本地过滤）
    pub label: Option<String>,
    pub page: u32,
    pub per_page: u32,
}

impl PullQuery {
    /// 默认第一页 30 条。
    pub fn new() -> Self {
        Self {
            state: Some("open".to_string()),
            sort: Some("created".to_string()),
            direction: Some("desc".to_string()),
            per_page: 30,
            page: 1,
            ..Self::default()
        }
    }
}

/// 单条 Reaction（REST）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubReaction {
    pub id: u64,
    pub content: String,
    #[serde(default)]
    pub user: Option<GithubUser>,
}

/// Reaction 聚合（GraphQL `reactionGroups`）：同一内容的总数与“当前用户是否已回应”。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReactionGroup {
    pub content: String,
    #[serde(default)]
    pub count: u32,
    #[serde(default, rename = "viewerHasReacted")]
    pub viewer_has_reacted: bool,
}

/// PR 的 Reaction 汇总：PR 本体 + 各行内评论（按评论 id）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PullReactions {
    #[serde(default)]
    pub pull: Vec<ReactionGroup>,
    #[serde(default)]
    pub comments: std::collections::BTreeMap<u64, Vec<ReactionGroup>>,
}

/// compare 结果（PR 创建前的变更预览）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompareResult {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub ahead_by: u32,
    #[serde(default)]
    pub behind_by: u32,
    #[serde(default)]
    pub total_commits: u32,
    #[serde(default)]
    pub files: Vec<GithubPullFile>,
}

/// Tasks 平台适配实体（GitHub Issue → 任务）。
///
/// 字段对齐常见 Tasks 平台契约（id/summary/state/url），供提案 5 的 Tasks 平台
/// 直接消费；当前不依赖 Tasks 平台本身，先提供稳定适配层。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubTask {
    /// issue number（项目内唯一 id）
    pub id: u64,
    pub summary: String,
    #[serde(default)]
    pub description: Option<String>,
    /// `OPEN` / `RESOLVED`
    pub state: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

impl GithubTask {
    /// 由 Issue 构造任务实体（PR 由调用方过滤）。
    pub fn from_issue(issue: &GithubIssue) -> Self {
        Self {
            id: issue.number,
            summary: issue.title.clone(),
            description: issue.body.clone(),
            state: if issue.state.eq_ignore_ascii_case("open") {
                "OPEN".to_string()
            } else {
                "RESOLVED".to_string()
            },
            labels: issue
                .labels
                .iter()
                .map(|label| label.name.clone())
                .collect(),
            web_url: issue.html_url.clone(),
            updated_at: issue.updated_at.clone(),
        }
    }
}

/// GHE 元信息（`GET /meta`；github.com 不支持）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerMeta {
    #[serde(default)]
    pub installed_version: Option<String>,
    #[serde(default)]
    pub verifiable_password_authentication: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_ref_maps_reserved_word() {
        let json = serde_json::json!({
            "ref": "feature/x",
            "sha": "abc123",
            "repo": { "full_name": "acme/app" }
        });
        let value: PullRef = serde_json::from_value(json).unwrap();
        assert_eq!(value.ref_name, "feature/x");
        assert_eq!(value.repo.unwrap().full_name, "acme/app");
    }

    #[test]
    fn tolerates_missing_fields() {
        let pr: GithubPullRequest = serde_json::from_value(serde_json::json!({
            "number": 7,
            "title": "Fix bug"
        }))
        .unwrap();
        assert_eq!(pr.number, 7);
        assert!(pr.user.is_none());
        assert_eq!(pr.state, "");
    }

    #[test]
    fn issue_flags_pull_requests() {
        let issue: GithubIssue = serde_json::from_value(serde_json::json!({
            "number": 1,
            "title": "pr",
            "pull_request": { "url": "x" }
        }))
        .unwrap();
        assert!(issue.is_pull_request());
    }

    #[test]
    fn check_run_summary_state() {
        let mut run = GithubCheckRun {
            status: "completed".into(),
            conclusion: Some("failure".into()),
            ..Default::default()
        };
        assert_eq!(run.summary_state(), "failure");
        run.conclusion = Some("success".into());
        assert_eq!(run.summary_state(), "success");
        run.status = "in_progress".into();
        assert_eq!(run.summary_state(), "pending");
    }

    #[test]
    fn page_map_preserves_paging() {
        let page = Page::new(vec![1, 2], 2, 30, true).map(|n| n * 2);
        assert_eq!(page.items, vec![2, 4]);
        assert_eq!(page.page, 2);
        assert!(page.has_next);
    }
}
