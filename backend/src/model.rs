use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// 变更类型枚举（P0-3 修复 spec A8.3：ChangeEntry.status 枚举化）。
///
/// 复用 `git_changes::ChangeType`，序列化为单字符（"M"/"A"/"D"/"R"/"C"/"T"/"U"）
/// 保持与既有 MVP `ChangeEntry.status: String` 的 JSON 向后兼容，前端无需改动。
pub use git_changes::ChangeType;

/// Repository status entry (one changed file).
///
/// P0-3 修复（spec A8.3）：`status` 字段从 `String` 枚举化为 `ChangeType`，
/// 序列化为单字符（"M"/"A"/"D"/"R"/"U"/"C"/"T"）保持 JSON 向后兼容，前端无需改动。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeEntry {
    pub path: String,
    pub status: ChangeType,
    pub staged: bool,
    pub conflicted: bool,
    pub binary: bool,
    /// 3.4.15：冲突类型（`UU/AA/DU/UD/AU/UA/DD`），非冲突为 None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict_type: Option<String>,
    /// 3.4.15：ours 侧是否存在（冲突语义；非冲突恒 true）。
    #[serde(default = "default_true")]
    pub ours_exists: bool,
    /// 3.4.15：theirs 侧是否存在。
    #[serde(default = "default_true")]
    pub theirs_exists: bool,
}

fn default_true() -> bool {
    true
}

/// Full status response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusResponse {
    pub branch: Option<String>,
    pub detached: bool,
    pub merge_in_progress: bool,
    pub rebase_in_progress: bool,
    /// Unified operation-in-progress discriminator: merge | rebase |
    /// cherry-pick | revert | null. Superset of merge_in_progress /
    /// rebase_in_progress; precedence rebase > revert > cherry-pick > merge.
    pub op_in_progress: Option<String>,
    pub staged: Vec<ChangeEntry>,
    pub unstaged: Vec<ChangeEntry>,
    pub untracked: Vec<ChangeEntry>,
    pub conflicted: Vec<ChangeEntry>,
    pub clean: bool,
    /// 领先上游的提交数（无 upstream / 无法解析 → None）。
    pub ahead: Option<u32>,
    /// 落后上游的提交数（无 upstream / 无法解析 → None）。
    pub behind: Option<u32>,
    /// 上游引用（如 `origin/main`）。
    pub upstream: Option<String>,
    /// git 输出是否因超过上限被截断（审计 R2-04）。
    /// 为 true 时解析型调用方必须显式失败，不得把部分结果当完整结果。
    pub truncated: bool,
}

/// R5 U3：每文件 +/- 统计（ChangeFileList 展示，triage 用）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiffStatEntry {
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
    pub binary: bool,
    /// 工作区文件字节数（删除文件为 0；超大文件摘要展示用）。
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiffStatResponse {
    pub files: std::collections::HashMap<String, DiffStatEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchInfo {
    pub name: String,
    pub current: bool,
    pub remote: Option<String>,
    pub last_commit: Option<String>,
    pub last_author: Option<String>,
    pub last_date: Option<String>,
    /// 3.4.4：分支来源（local | remote），供前端分组展示
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitEntry {
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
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
    /// 行内 word / char 级 fragments（3.3.3 Diff 框架新增，HighlightPolicy=BY_WORD/BY_CHAR 时填充）。
    /// 默认空，向后兼容：旧客户端不读取此字段，序列化时也跳过空值。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inner_fragments: Vec<crate::diff::DiffFragment>,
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
    /// 3.4.8：stash 对应 commit hash（git stash list %H）
    #[serde(default)]
    pub commit_hash: Option<String>,
    /// 3.4.8：stash 创建时所在分支（从 "WIP on <branch>:" 解析）
    #[serde(default)]
    pub branch: Option<String>,
}

/// 3.4.9：文件历史条目（git log --follow --name-status）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileHistoryEntry {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub date: String,
    pub message: String,
    /// A/M/D/R/C/T（相对该文件的变更类型）
    pub change_type: String,
    #[serde(default)]
    pub old_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ProjectInfo {
    pub id: String,
    pub path: String,
    pub name: String,
    pub branch: Option<String>,
    pub clean: bool,
    pub is_git_repo: bool,
    pub last_opened: u64,
    /// `.idea` 等价目录路径（3.2.4 配置中心化填充）。
    /// 默认模式 = `<project_root>/.idea/`，配置中心化模式 = `<config_dir>/.idea/<project_key>/`。
    /// `#[serde(alias = "config_dir")]` 保持与旧 `config_dir` 字段的序列化兼容。
    #[serde(default, alias = "config_dir")]
    pub dot_idea: Option<PathBuf>,
    /// Git 仓库根占位（3.3.1 GitRepository 时填充；当前 Git 项目等于 path，非 Git 项目为 None）。
    /// brief 承诺保留的占位字段（审计 1.3）。
    #[serde(default)]
    pub git_repository_root: Option<String>,
    /// 默认单模块（D3：显式 Module 中间层，对齐 Rebased Module/ContentEntry 抽象）
    #[serde(default)]
    pub default_module: Option<crate::project::model::ModuleInfo>,
}

impl Default for ProjectInfo {
    fn default() -> Self {
        Self {
            id: String::new(),
            path: String::new(),
            name: String::new(),
            branch: None,
            clean: true,
            is_git_repo: false,
            last_opened: 0,
            dot_idea: None,
            git_repository_root: None,
            default_module: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CredentialStatus {
    pub ssh_keys: Vec<String>,
    pub ssh_agent: bool,
    pub credential_helper: Option<String>,
    pub configured: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// R2-5 修复：ProjectInfo.dot_idea serde alias 兼容性单测——
    /// 旧字段名 `config_dir` 应能被反序列化到新字段 `dot_idea`（迁移兼容）。
    #[test]
    fn dot_idea_accepts_legacy_config_dir_alias() {
        let json = r#"{
            "id": "abc123",
            "path": "/tmp/project",
            "name": "project",
            "branch": null,
            "clean": true,
            "is_git_repo": false,
            "last_opened": 0,
            "config_dir": "/tmp/heimdall/.idea/home/tmp/project"
        }"#;
        let p: ProjectInfo = serde_json::from_str(json).expect("反序列化旧字段 config_dir 应成功");
        assert_eq!(
            p.dot_idea,
            Some(PathBuf::from("/tmp/heimdall/.idea/home/tmp/project")),
            "旧字段 config_dir 应映射到 dot_idea（serde alias）"
        );
    }

    /// 新字段名 `dot_idea` 反序列化正常。
    #[test]
    fn dot_idea_deserializes_directly() {
        let json = r#"{
            "id": "abc123",
            "path": "/tmp/project",
            "name": "project",
            "branch": null,
            "clean": true,
            "is_git_repo": false,
            "last_opened": 0,
            "dot_idea": "/tmp/heimdall/.idea/home/tmp/project"
        }"#;
        let p: ProjectInfo = serde_json::from_str(json).expect("反序列化新字段 dot_idea 应成功");
        assert_eq!(
            p.dot_idea,
            Some(PathBuf::from("/tmp/heimdall/.idea/home/tmp/project"))
        );
    }

    /// 两个字段都不存在时回退默认值 None（serde(default)）。
    #[test]
    fn dot_idea_defaults_to_none_when_missing() {
        let json = r#"{
            "id": "abc123",
            "path": "/tmp/project",
            "name": "project",
            "branch": null,
            "clean": true,
            "is_git_repo": false,
            "last_opened": 0
        }"#;
        let p: ProjectInfo = serde_json::from_str(json).expect("无 dot_idea 字段应反序列化成功");
        assert_eq!(p.dot_idea, None, "缺省时 dot_idea 应为 None");
    }

    /// 序列化输出新字段名 `dot_idea`（不再输出旧名 config_dir）。
    #[test]
    fn dot_idea_serializes_as_new_field_name() {
        let p = ProjectInfo {
            id: "abc123".to_string(),
            path: "/tmp/project".to_string(),
            name: "project".to_string(),
            branch: None,
            clean: true,
            is_git_repo: false,
            last_opened: 0,
            dot_idea: Some(PathBuf::from("/tmp/heimdall/.idea/home/tmp/project")),
            git_repository_root: None,
            default_module: None,
        };
        let json = serde_json::to_string(&p).expect("序列化");
        assert!(
            json.contains("\"dot_idea\""),
            "应输出新字段名 dot_idea: {json}"
        );
        assert!(
            !json.contains("\"config_dir\""),
            "不应输出旧字段名 config_dir: {json}"
        );
    }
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
    // 3.4.3 提交工作流：amend / fixup / 签名 / signoff / 跳过 hooks
    #[serde(default)]
    pub amend: Option<bool>,
    #[serde(default)]
    pub fixup: Option<String>,
    #[serde(default)]
    pub sign: Option<bool>,
    #[serde(default)]
    pub signoff: Option<bool>,
    #[serde(default)]
    pub no_verify: Option<bool>,
    /// 3.4.12：本次提交覆盖 `user.signingkey`（不写入配置）。
    #[serde(default)]
    pub signing_key: Option<String>,
    /// 3.5.3 Modal Commit：本次提交覆盖作者（`姓名 <邮箱>`），不写入 git 配置。
    ///
    /// 校验在 `git::commit_spec` 内统一进行（API 层与命令行共用同一规则）。
    #[serde(default)]
    pub author: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CheckoutReq {
    pub branch: String,
    pub strategy: Option<String>,    // smart | force | none
    pub on_conflict: Option<String>, // abort | keep_stashed
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateBranchReq {
    pub name: String,
    pub start_point: Option<String>,
    pub checkout: Option<bool>,
    /// 3.4.20：显式 upstream 跟踪（Some(true)=--track，Some(false)=--no-track，
    /// None=沿用 git 的 autoSetupMerge 行为）。
    #[serde(default)]
    pub track: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PullReq {
    pub remote: Option<String>,
    pub branch: Option<String>,
    pub strategy: Option<String>, // merge | rebase | ff_only
    /// 3.4.13：认证失败后前端自动重试一次。
    #[serde(default)]
    pub auth_retry: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PushReq {
    pub remote: Option<String>,
    pub branch: Option<String>,
    pub force: Option<bool>,
    pub force_with_lease: Option<bool>,
    /// 3.4.13：认证失败后前端自动重试一次（第二次失败返回 AUTHENTICATION_FAILED）。
    #[serde(default)]
    pub auth_retry: Option<bool>,
    /// 3.4.13：受保护分支 / 强制推送的二次确认标记。
    #[serde(default)]
    pub confirm_force: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MergeReq {
    pub branch: String,
    pub mode: Option<String>, // ff | no_ff | ff_only | squash
    /// squash 后是否自动提交（默认 false：留在暂存区由用户确认提交消息）
    // L4 告警清理：API 契约字段（serde 反序列化接收但 merge 端点未读取），
    /// squash 自动提交行为接线时移除。
    #[serde(default)]
    #[allow(dead_code)]
    pub autocommit: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ResetReq {
    pub mode: String, // soft | mixed | hard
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
    /// 3.4.8：保留暂存区（git stash push --keep-index）
    #[serde(default)]
    pub keep_index: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashApplyReq {
    pub drop: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagInfo {
    pub name: String,
    pub target: String, // short hash or object id
    pub annotated: bool,
    pub pushed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagCreateReq {
    pub name: String,
    pub r#ref: Option<String>,
    /// 3.4.4：annotated tag（需要 message）
    #[serde(default)]
    pub annotated: Option<bool>,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNode {
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub relative_date: String,
    pub message: String,
    pub is_current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphResponse {
    pub nodes: Vec<GraphNode>,
    pub has_more: bool,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlameLine {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub relative_date: String,
    pub line_number: u32,
    pub content: String,
    /// 3.4.16：commit subject（`blame --line-porcelain` 的 summary 字段），
    /// 供 Annotate Gutter 悬停展示；历史响应兼容（Option）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictFileInfo {
    pub path: String,
    pub kind: String, // UU / DU / UD / DD / AA / RU / ...
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictContent {
    pub path: String,
    pub kind: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    pub binary: bool,
    /// 行级三路对齐块（binary 或读取失败时为空）。前端按块渲染对齐视图 + 行级采纳。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks: Option<Vec<ConflictBlock>>,
    /// 3.4.15：当前工作区中栏内容（含冲突标记；三栏编辑器初值）。二进制/读取失败为 None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<String>,
}

/// 三路合并的对齐块。type=context 时三侧行内容一致；
/// type=conflict 时三侧各异，前端提供 ours/theirs/manual 采纳。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictBlock {
    /// "context" | "conflict"
    #[serde(rename = "type")]
    pub block_type: String,
    /// 该块在 ours 中的起始行号（1-based，0 表示该侧无此块）
    pub ours_start: u32,
    pub ours_end: u32,
    pub theirs_start: u32,
    pub theirs_end: u32,
    pub base_start: u32,
    pub base_end: u32,
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
    pub base: Vec<String>,
    /// P0-A：context 块的实际生效侧。
    ///
    /// - `"both"`：三侧内容相同（或 ours == theirs 的相同修改）
    /// - `"ours"`：仅 ours 修改（theirs == base）
    /// - `"theirs"`：仅 theirs 修改（ours == base）
    /// - `None`：conflict 块（无单一生效侧）
    ///
    /// 修复前 context 块一律取 `ours`，导致「仅 theirs 修改」的内容被静默丢弃。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_side: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LineStageReq {
    pub path: String,
    pub action: String, // stage | unstage | revert
    pub ranges: Vec<LineRange>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LineRange {
    pub side: Option<String>, // "left" | "right" (default "right")
    pub from: u32,
    pub to: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ResolveConflictReq {
    /// Block-level choices: [{ "block": 0, "choice": "ours"|"theirs" }]
    pub choices: Option<Vec<serde_json::Value>>,
    /// Full manual merge content (used when no per-block choices).
    pub content: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashShowEntry {
    pub id: u32,
    pub files: Vec<StashFileEntry>,
    pub diff: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashFileEntry {
    pub path: String,
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
}

// ---- Phase 3 DTOs ----

#[derive(Debug, Clone, Deserialize)]
pub struct CherryPickReq {
    pub commits: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RevertReq {
    pub commits: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RebaseTodoEntry {
    pub action: String, // pick | reword | fixup | squash | drop
    pub hash: String,
    pub message: Option<String>, // new message for reword
    pub subject: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RebaseReq {
    pub upstream: String,
    #[serde(default)]
    pub entries: Vec<RebaseTodoEntry>,
    /// 3.4.14：plain（直接 git rebase）| interactive（默认，沿用 entries）。
    #[serde(default)]
    pub mode: Option<String>,
}

/// 3.4.14：内存内 rebase 预览提交项。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RebasePreviewCommit {
    pub old_hash: String,
    pub subject: String,
    pub action: String,
    pub conflicts_with: Vec<String>,
}

/// 3.4.14：内存内 rebase 预览结果（只读、近似）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RebasePreview {
    pub upstream: String,
    pub base: Option<String>,
    pub commits: Vec<RebasePreviewCommit>,
    pub estimated_conflicts: Vec<String>,
    pub can_apply: bool,
    /// true 表示基于文件重叠的近似探测（非逐 commit merge-tree）。
    pub approximate: bool,
    pub total: usize,
}

/// 3.4.15：三栏编辑器保存请求（PUT /repos/:id/conflict/content）。
#[derive(Debug, Clone, Deserialize)]
pub struct ConflictWriteReq {
    pub path: String,
    pub content: String,
}

/// 3.4.15：冲突内容校验请求。
#[derive(Debug, Clone, Deserialize)]
pub struct ConflictValidateReq {
    #[serde(default)]
    pub path: Option<String>,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreeEntry {
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    /// detached HEAD（R3 D-R3-3：bare 仓库 branch 为 None 但语义上不是 detached）
    pub detached: bool,
    /// 是否已锁定（`git worktree lock`）
    pub locked: bool,
    /// 是否为 prune 候选
    pub prunable: bool,
    /// 是否为 bare 仓库（R3 D-R3-3 新增；`#[serde(default)]` 保持向后兼容）
    #[serde(default)]
    pub bare: bool,
    pub main: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WorktreeCreateReq {
    pub path: String,
    pub r#ref: Option<String>,
    pub new_branch: Option<bool>,
    pub branch_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WorktreePathReq {
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WorktreeDeleteReq {
    pub force: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmoduleEntry {
    pub path: String,
    pub url: Option<String>,
    pub head: Option<String>,
    pub status: String, // normal | uninitialized | out-of-date | conflict
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubmoduleAddReq {
    pub url: String,
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RemoteAddReq {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RemotePatchReq {
    pub new_name: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RemoteTagDeleteReq {
    pub remote: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GitignoreWriteReq {
    pub content: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GitignoreAddReq {
    pub rules: Vec<String>,
    /// 3.4.11: root | info-exclude | <relative subdir>；3.4.19 增加 global
    #[serde(default)]
    pub target: Option<String>,
}

/// 3.4.19：批量 check-ignore（POST /repos/:id/gitignore/check，避免 1000 路径撑爆 URL）。
#[derive(Debug, Clone, Deserialize)]
pub struct GitignoreCheckReq {
    pub paths: Vec<String>,
}

/// 3.4.19：Store Dir ignore 开关（POST /repos/:id/gitignore/store-dir）。
#[derive(Debug, Clone, Deserialize)]
pub struct StoreDirIgnoreReq {
    #[serde(default)]
    pub enabled: bool,
}

/// 3.4.19：全局 ignore 写入（PUT /repos/:id/gitignore/global 或 PUT /gitignore/global）。
#[derive(Debug, Clone, Deserialize)]
pub struct GitignoreGlobalWriteReq {
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchEntry {
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub relative_date: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub results: Vec<SearchEntry>,
    pub has_more: bool,
}

/// 3.4.13：SSH key passphrase 写入凭证存储（不回显）。
#[derive(Debug, Clone, Deserialize)]
pub struct SshPassphraseReq {
    /// `~/.ssh/id_ed25519` 等 key 路径（challenge 中返回）。
    pub key_path: String,
    pub passphrase: String,
}

/// 3.4.13：Fetch 增强选项（`remote` 与 `all` 互斥；默认保持单 remote）。
#[derive(Debug, Clone, Deserialize, Default)]
pub struct FetchReq {
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub all: Option<bool>,
    #[serde(default)]
    pub prune: Option<bool>,
    #[serde(default)]
    pub refspec: Option<String>,
    /// 认证失败后前端自动重试一次。
    #[serde(default)]
    pub auth_retry: Option<bool>,
}

/// 3.4.13：HTTP/HTTPS 凭证写入（host 由 remote URL 解析，前端只填用户名/密码或 token）。
#[derive(Debug, Clone, Deserialize)]
pub struct HttpAuthCredentialReq {
    #[serde(default)]
    pub remote: Option<String>,
    pub username: String,
    pub password: String,
}

/// 3.4.13：Push 预检查询参数（也可用 query string）。
// L4 告警清理：强类型查询参数的备用形态（push_preview 端点当前走
/// Query<HashMap>），端点改用强类型参数时移除。
#[derive(Debug, Clone, Deserialize, Default)]
#[allow(dead_code)]
pub struct PushPreviewReq {
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
}

/// 3.4.14：内存内 rebase 预览请求。
#[derive(Debug, Clone, Deserialize)]
pub struct RebasePreviewReq {
    pub upstream: String,
}
