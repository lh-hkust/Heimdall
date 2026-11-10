//! GitLab REST v4 数据模型（只声明 Heimdall 用到的字段，其余忽略）。
//!
//! 原则：
//! - 所有可选字段带 `#[serde(default)]`，GitLab 增删字段时不会导致解析失败；
//! - 只返回前端需要的数据，避免把整页 JSON 原样透传（减少内存与 IPC 体积）；
//! - 凭据（token）永不出现在这些模型中。

use serde::{Deserialize, Serialize};

/// GitLab 用户。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabUser {
    pub id: u64,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub web_url: Option<String>,
}

impl GitlabUser {
    /// 展示名：优先真实姓名，回退登录名。
    pub fn display_name(&self) -> &str {
        if !self.name.is_empty() {
            &self.name
        } else {
            &self.username
        }
    }
}

/// 仓库（克隆对话框列表项 / 项目关联信息）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabProject {
    pub id: u64,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub name_with_namespace: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub path_with_namespace: String,
    #[serde(default)]
    pub http_url_to_repo: Option<String>,
    #[serde(default)]
    pub ssh_url_to_repo: Option<String>,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub last_activity_at: Option<String>,
}

/// 标签。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabLabel {
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// 合并请求引用（source / target 分支）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MrRef {
    #[serde(default)]
    pub branch_name: String,
    #[serde(default)]
    pub sha: String,
    #[serde(default)]
    pub url: Option<String>,
}

/// 合并请求。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabMergeRequest {
    pub id: u64,
    pub iid: u64,
    pub project_id: u64,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub merged_at: Option<String>,
    #[serde(default)]
    pub closed_at: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub merged_by: Option<GitlabUser>,
    #[serde(default)]
    pub author: Option<GitlabUser>,
    #[serde(default)]
    pub assignees: Vec<GitlabUser>,
    #[serde(default)]
    pub reviewers: Vec<GitlabUser>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub source_branch: String,
    #[serde(default)]
    pub target_branch: String,
    #[serde(default)]
    pub source_project_id: Option<u64>,
    #[serde(default)]
    pub target_project_id: Option<u64>,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub merge_status: Option<String>,
    #[serde(default)]
    pub detailed_merge_status: Option<String>,
    #[serde(default)]
    pub has_conflicts: bool,
    #[serde(default)]
    pub changes_count: Option<String>,
    #[serde(default)]
    pub user_notes_count: u32,
    #[serde(default)]
    pub upvotes: u32,
    #[serde(default)]
    pub downvotes: u32,
    #[serde(default)]
    pub head_pipeline: Option<GitlabPipeline>,
}

/// MR 变更文件（Diff 视图入口）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabMrChange {
    #[serde(default)]
    pub old_path: String,
    #[serde(default)]
    pub new_path: String,
    #[serde(default, rename = "a_mode")]
    pub a_mode: String,
    #[serde(default, rename = "b_mode")]
    pub b_mode: String,
    #[serde(default)]
    pub diff: Option<String>,
    #[serde(default)]
    pub new_file: bool,
    #[serde(default)]
    pub renamed_file: bool,
    #[serde(default)]
    pub deleted_file: bool,
}

/// MR 评论 / 讨论。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabNote {
    pub id: u64,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub author: Option<GitlabUser>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub system: bool,
    #[serde(default)]
    pub resolvable: bool,
    #[serde(default)]
    pub resolved: bool,
    #[serde(default)]
    pub resolved_by: Option<GitlabUser>,
    #[serde(default, rename = "type")]
    pub note_type: Option<String>,
}

/// MR 讨论（线程）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabDiscussion {
    pub id: String,
    #[serde(default)]
    pub individual_note: bool,
    #[serde(default)]
    pub notes: Vec<GitlabNote>,
}

/// CI 流水线。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabPipeline {
    pub id: u64,
    #[serde(default)]
    pub sha: String,
    #[serde(default)]
    pub ref_name: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub duration: Option<u64>,
}

/// CI Job。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabJob {
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub finished_at: Option<String>,
    #[serde(default)]
    pub duration: Option<u64>,
}

impl GitlabPipeline {
    /// 汇总状态：`success` / `failed` / `pending` / `running` / `canceled`（UI 状态色）。
    pub fn summary_state(&self) -> &'static str {
        match self.status.as_str() {
            "success" => "success",
            "failed" => "failed",
            "canceled" => "canceled",
            "running" | "pending" | "created" | "preparing" => "pending",
            _ => "pending",
        }
    }
}

/// Issue。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabIssue {
    pub id: u64,
    pub iid: u64,
    pub project_id: u64,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub author: Option<GitlabUser>,
    #[serde(default)]
    pub assignees: Vec<GitlabUser>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub closed_at: Option<String>,
    #[serde(default)]
    pub user_notes_count: u32,
}

/// 分支引用。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabBranch {
    pub name: String,
    #[serde(default)]
    pub commit: Option<GitlabCommit>,
    #[serde(default)]
    pub protected: bool,
    #[serde(default)]
    pub merged: bool,
    #[serde(default)]
    pub default: bool,
    #[serde(default)]
    pub can_push: bool,
    #[serde(default)]
    pub web_url: Option<String>,
}

/// 提交引用。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabCommit {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub short_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub author_name: String,
    #[serde(default)]
    pub author_email: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub web_url: Option<String>,
}

/// Snippet。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitlabSnippet {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub author: Option<GitlabUser>,
}

/// 创建仓库结果（Share Project on GitLab）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreatedProject {
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub path_with_namespace: String,
    #[serde(default)]
    pub http_url_to_repo: Option<String>,
    #[serde(default)]
    pub ssh_url_to_repo: Option<String>,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub default_branch: Option<String>,
}

/// 合并结果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MergeResult {
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub merge_commit_sha: Option<String>,
    #[serde(default)]
    pub squash_commit_sha: Option<String>,
    #[serde(default)]
    pub merged_at: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

/// 一页数据（GitLab REST 用 `x-next-page` / `x-total-pages` 头分页）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: u32,
    pub per_page: u32,
    /// 是否还有下一页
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

/// 速率限制快照（GitLab REST 响应头）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RateLimit {
    /// 剩余额度
    pub remaining: u32,
    /// 额度上限
    pub limit: u32,
    /// 重置时刻（Unix 秒）
    pub reset_at: u64,
}

/// MR 列表筛选。
#[derive(Debug, Clone, Default)]
pub struct MrQuery {
    /// open / closed / merged / all
    pub state: Option<String>,
    /// created / updated / popularity / long_running
    pub sort: Option<String>,
    /// asc / desc
    pub order: Option<String>,
    /// 作者登录名（GitLab scope=created_by）
    pub author: Option<String>,
    /// 指派给谁
    pub assignee: Option<String>,
    /// 等待谁评审
    pub reviewer: Option<String>,
    /// 标签
    pub labels: Vec<String>,
    /// source 分支
    pub source_branch: Option<String>,
    /// target 分支
    pub target_branch: Option<String>,
    pub page: u32,
    pub per_page: u32,
}

impl MrQuery {
    /// 默认第一页 20 条。
    pub fn new() -> Self {
        Self {
            state: Some("opened".to_string()),
            sort: Some("created".to_string()),
            order: Some("desc".to_string()),
            per_page: 20,
            page: 1,
            ..Self::default()
        }
    }
}

/// 项目列表筛选。
#[derive(Debug, Clone, Default)]
pub struct ProjectQuery {
    /// 会员 / owned / starred
    pub membership: bool,
    /// 搜索关键词
    pub search: Option<String>,
    /// 排序
    pub sort: Option<String>,
    /// 排序方向
    pub order: Option<String>,
    /// 是否只看已归档
    pub archived: Option<bool>,
    pub page: u32,
    pub per_page: u32,
}

impl ProjectQuery {
    /// 默认第一页 20 条。
    pub fn new() -> Self {
        Self {
            membership: true,
            sort: Some("last_activity_at".to_string()),
            order: Some("desc".to_string()),
            per_page: 20,
            page: 1,
            ..Self::default()
        }
    }
}

/// GitLab 服务器版本信息（`GET /version`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerVersion {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub revision: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerates_missing_fields() {
        let mr: GitlabMergeRequest = serde_json::from_value(serde_json::json!({
            "id": 1,
            "iid": 7,
            "project_id": 42,
            "title": "Fix bug",
            "state": "opened"
        }))
        .unwrap();
        assert_eq!(mr.iid, 7);
        assert_eq!(mr.title, "Fix bug");
        assert!(mr.author.is_none());
    }

    #[test]
    fn pipeline_summary_state() {
        let pipeline = GitlabPipeline {
            status: "success".into(),
            ..Default::default()
        };
        assert_eq!(pipeline.summary_state(), "success");
        let failed = GitlabPipeline {
            status: "failed".into(),
            ..Default::default()
        };
        assert_eq!(failed.summary_state(), "failed");
        let running = GitlabPipeline {
            status: "running".into(),
            ..Default::default()
        };
        assert_eq!(running.summary_state(), "pending");
    }

    #[test]
    fn page_map_preserves_paging() {
        let page = Page::new(vec![1, 2], 2, 30, true).map(|n| n * 2);
        assert_eq!(page.items, vec![2, 4]);
        assert_eq!(page.page, 2);
        assert!(page.has_next);
    }
}
