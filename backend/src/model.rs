use serde::{Deserialize, Serialize};

/// Repository status entry (one changed file).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeEntry {
    pub path: String,
    pub status: String,      // M/A/D/R/U/C
    pub staged: bool,
    pub conflicted: bool,
    pub binary: bool,
}

/// Full status response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusResponse {
    pub branch: Option<String>,
    pub detached: bool,
    pub merge_in_progress: bool,
    pub rebase_in_progress: bool,
    pub staged: Vec<ChangeEntry>,
    pub unstaged: Vec<ChangeEntry>,
    pub untracked: Vec<ChangeEntry>,
    pub conflicted: Vec<ChangeEntry>,
    pub clean: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchInfo {
    pub name: String,
    pub current: bool,
    pub remote: Option<String>,
    pub last_commit: Option<String>,
    pub last_author: Option<String>,
    pub last_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitEntry {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub date: String,
    pub relative_date: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: char, // ' ' context, '+' add, '-' delete
    pub left_number: Option<u32>,
    pub right_number: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffResponse {
    pub path: String,
    pub binary: bool,
    pub left_lines: Vec<DiffLine>,
    pub right_lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteInfo {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashEntry {
    pub id: u32, // numeric id (0,1,2...) to avoid stash@{n} path encoding
    pub message: String,
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub id: String,
    pub path: String,
    pub name: String,
    pub branch: Option<String>,
    pub clean: bool,
    pub is_git_repo: bool,
    pub last_opened: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CredentialStatus {
    pub ssh_keys: Vec<String>,
    pub ssh_agent: bool,
    pub credential_helper: Option<String>,
    pub configured: bool,
}

// Request bodies

#[derive(Debug, Clone, Deserialize)]
pub struct OpenProjectReq {
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StageReq {
    pub files: Vec<String>,
}

/// 回滚请求：未跟踪文件的删除需要显式 confirm（前端强确认后传 true）。
#[derive(Debug, Clone, Deserialize)]
pub struct DiscardReq {
    pub files: Vec<String>,
    pub confirm: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CommitReq {
    pub message: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CheckoutReq {
    pub branch: String,
    pub strategy: Option<String>, // smart | force | none
    pub on_conflict: Option<String>, // abort | keep_stashed
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateBranchReq {
    pub name: String,
    pub start_point: Option<String>,
    pub checkout: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PullReq {
    pub remote: Option<String>,
    pub branch: Option<String>,
    pub strategy: Option<String>, // merge | rebase | ff_only
}

#[derive(Debug, Clone, Deserialize)]
pub struct PushReq {
    pub remote: Option<String>,
    pub branch: Option<String>,
    pub force: Option<bool>,
    pub force_with_lease: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MergeReq {
    pub branch: String,
    pub mode: Option<String>, // ff | no_ff | ff_only
}

#[derive(Debug, Clone, Deserialize)]
pub struct ResetReq {
    pub mode: String, // soft | mixed
    pub r#ref: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CloneReq {
    pub url: String,
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StashReq {
    pub message: Option<String>,
    pub include_untracked: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StashApplyReq {
    pub drop: Option<bool>,
}
