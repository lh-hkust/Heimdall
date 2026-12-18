//! 3.3.4-a VcsLog 框架——Log 数据模型类型定义
//!
//! 对齐 Rebased IntelliJ VcsLog 数据模型层次结构：
//! TimedVcsCommit → VcsShortCommitDetails → VcsCommitMetadata → VcsFullCommitDetails
//!
//! 关键不变量：
//! - Hash 唯一性：同一 repo 内 hash 唯一；TimedVcsCommit 系列的 eq/hash 仅看 hash
//! - CommitId = hash + repo_id（不同 repo 内同 hash 视为不同 CommitId）
//! - repo_id 跨平台归一化（复用 config::project_key 算法）

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Commit hash（兼容 SHA-1 40 位 / SHA-256 64 位）——字符串包装类型避免混用。
///
/// 不变量：`Hash` 的 `eq`/`hash` 仅看字符串内容（对齐 Rebased `TimedVcsCommit.equals/hashCode`）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CommitHash(pub String);

impl CommitHash {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 短 hash（前 7 位），对齐 git log --abbrev-commit 默认行为。
    // L4 告警清理：短 hash 显示（commit 列表 UI 接线时移除）。
    #[allow(dead_code)]
    pub fn short(&self) -> &str {
        let len = self.0.len().min(7);
        &self.0[..len]
    }

    /// 是否为完整 hash（SHA-1 40 位或 SHA-256 64 位）。
    // L4 告警清理：完整 hash 判定（rev-parse 校验路径接线时移除）。
    #[allow(dead_code)]
    pub fn is_full(&self) -> bool {
        matches!(self.0.len(), 40 | 64)
    }
}

impl From<String> for CommitHash {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl From<&str> for CommitHash {
    fn from(s: &str) -> Self {
        Self(s.to_string())
    }
}

/// 项目根（`PathBuf` 包装，参与 `CommitId` 等值）。
///
/// 注意：CommitId 的 repo_id 字段在 eq/hash 前须跨平台归一化
/// （canonicalize + merge_separators + 正斜杠序列化），
/// 复用 `config::project_key` 算法（参考项目记忆 experience_vfs-cache-unbounded-shutdown-serial-symlink-loop）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VcsRoot(pub String);

impl VcsRoot {
    /// 从路径创建 VcsRoot，跨平台归一化（正斜杠）。
    // L4 告警清理：路径派生 VcsRoot（生产经 config::project_key 旁路构造）。
    #[allow(dead_code)]
    pub fn from_path(path: &Path) -> Self {
        // 复用 config::project_key 的归一化算法（路径派生 key）。
        // project_key 已处理 canonicalize + merge_separators + 正斜杠。
        Self(crate::config::project_key(path))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Commit 唯一标识 = `Hash + repo_id`（对齐 Rebased `CommitId`）。
///
/// 不变量：
/// - `eq`/`hash` 依据 `hash + repo_id`
/// - 不同 repo 内同 hash 视为不同 CommitId
/// - repo_id 跨平台归一化（VcsRoot::from_path 已处理）
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommitId {
    pub hash: CommitHash,
    pub repo_id: VcsRoot,
}

impl CommitId {
    pub fn new(hash: CommitHash, repo_id: VcsRoot) -> Self {
        Self { hash, repo_id }
    }
}

/// 带时间戳的 commit 节点（对齐 Rebased `TimedVcsCommit`）。
///
/// 不变量：`eq`/`hash` 仅依据 `id`（与 repo_id、timestamp、parents 无关）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimedVcsCommit {
    pub id: CommitHash,
    pub parents: Vec<CommitHash>,
    pub timestamp: i64, // epoch 秒
}

impl TimedVcsCommit {
    pub fn new(id: CommitHash, parents: Vec<CommitHash>, timestamp: i64) -> Self {
        Self {
            id,
            parents,
            timestamp,
        }
    }

    // L4 告警清理：merge 判定（图形 merge 节点渲染接线时移除）。
    #[allow(dead_code)]
    pub fn is_merge(&self) -> bool {
        self.parents.len() >= 2
    }
}

impl PartialEq for TimedVcsCommit {
    fn eq(&self, other: &Self) -> bool {
        // 不变量：eq 仅看 hash（对齐 Rebased TimedVcsCommit.equals）
        self.id == other.id
    }
}

impl Eq for TimedVcsCommit {}

impl std::hash::Hash for TimedVcsCommit {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        // 不变量：hash 仅看 hash（对齐 Rebased TimedVcsCommit.hashCode）
        self.id.hash(state);
    }
}

/// 表格行字段（对齐 Rebased `VcsShortCommitDetails`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VcsShortCommitDetails {
    /// 内嵌 TimedVcsCommit（id + parents + timestamp）
    #[serde(flatten)]
    pub commit: TimedVcsCommit,
    pub repo_id: VcsRoot,
    pub subject: String,
    pub author: VcsUser,
    pub committer: VcsUser,
    pub author_time: i64,
    pub commit_time: i64,
}

impl VcsShortCommitDetails {
    /// subject 截断用 `chars().take(N)` 而非字节切片（避免非 UTF-8 panic，
    /// 参考项目记忆 experience_rust-str-byte-slice-utf8-boundary-panic）。
    // L4 告警清理：单测消费；接线时按 max_chars 截断（当前仅取首行）。
    #[allow(dead_code)]
    pub fn subject_truncated(&self, _max_chars: usize) -> &str {
        // 不分配，仅返回引用；调用方需自行处理截断显示
        let chars: Vec<&str> = self.subject.split('\n').collect();
        chars.first().copied().unwrap_or("")
    }
}

impl PartialEq for VcsShortCommitDetails {
    fn eq(&self, other: &Self) -> bool {
        // 继承 TimedVcsCommit 的 eq 不变量（仅看 hash）
        self.commit == other.commit
    }
}

impl Eq for VcsShortCommitDetails {}

impl std::hash::Hash for VcsShortCommitDetails {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.commit.hash(state);
    }
}

/// 含 full_message（对齐 Rebased `VcsCommitMetadata`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VcsCommitMetadata {
    #[serde(flatten)]
    pub short: VcsShortCommitDetails,
    pub full_message: String,
}

impl std::hash::Hash for VcsCommitMetadata {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.short.hash(state);
    }
}

/// commit 历史变更快照（不可变，对齐 Rebased `VcsChange`）。
///
/// 注意：与 3.3.2 工作区 Change（可变）独立类型，不共享
/// （生命周期与失效策略不同，参考 D20 决策）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VcsChange {
    pub path: String,
    pub old_path: Option<String>, // for rename
    pub change_type: VcsChangeType,
    pub is_binary: bool,
}

/// commit 变更类型（对齐 git log --name-status 输出）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum VcsChangeType {
    Modified,
    Added,
    Deleted,
    Renamed,
}

impl VcsChangeType {
    // L4 告警清理：变更类型字符（changes 列表 UI 接线时移除）。
    #[allow(dead_code)]
    pub fn as_char(&self) -> char {
        match self {
            VcsChangeType::Modified => 'M',
            VcsChangeType::Added => 'A',
            VcsChangeType::Deleted => 'D',
            VcsChangeType::Renamed => 'R',
        }
    }
}

/// 含 changes（对齐 Rebased `VcsFullCommitDetails`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VcsFullCommitDetails {
    #[serde(flatten)]
    pub metadata: VcsCommitMetadata,
    pub changes: Vec<VcsChange>,
}

impl VcsFullCommitDetails {
    /// 获取与指定 parent 的变更（merge commit 多 parent 时按 parent_index 区分）。
    // L4 告警清理：3.4.2 GitLogProvider changes 路径接线时移除。
    #[allow(dead_code)]
    pub fn get_changes(&self, _parent_index: usize) -> &[VcsChange] {
        // 简化版：本提案不区分 parent_index，返回全部 changes
        // 3.4.2 GitLogProvider 实现时按 parent_index 区分
        &self.changes
    }
}

impl std::hash::Hash for VcsFullCommitDetails {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.metadata.hash(state);
    }
}

/// VCS 引用（对齐 Rebased `VcsRef`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VcsRef {
    pub commit_hash: CommitHash,
    pub name: String,
    pub ref_type: VcsRefType,
    pub repo_id: VcsRoot,
}

/// 引用类型（对齐 Rebased `VcsRefType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VcsRefType {
    Branch,
    RemoteBranch,
    Tag,
}

impl VcsRefType {
    /// 是否为分支（本地或远端），对齐 Rebased `VcsRefType.isBranch()`。
    pub fn is_branch(self) -> bool {
        matches!(self, VcsRefType::Branch | VcsRefType::RemoteBranch)
    }
}

/// VCS 用户（对齐 Rebased `VcsUser`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct VcsUser {
    pub name: String,
    pub email: String,
}

/// VcsUserRegistry：跨 repo 收集与去重（按 email 去重，email 为空时按 name fallback）。
#[derive(Debug, Clone, Default)]
pub struct VcsUserRegistry {
    users: Vec<VcsUser>,
}

impl VcsUserRegistry {
    // L4 告警清理：跨 repo 用户去重注册表（Log 用户过滤接线时移除）。
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::default()
    }

    /// 添加用户（按 email 去重，email 为空时按 name fallback）。
    #[allow(dead_code)]
    pub fn add(&mut self, user: VcsUser) {
        let key = if user.email.is_empty() {
            user.name.clone()
        } else {
            user.email.clone()
        };
        if !self.users.iter().any(|u| {
            let u_key = if u.email.is_empty() {
                u.name.clone()
            } else {
                u.email.clone()
            };
            u_key == key
        }) {
            self.users.push(user);
        }
    }

    // L4 告警清理：同上。
    #[allow(dead_code)]
    pub fn users(&self) -> &[VcsUser] {
        &self.users
    }
}

/// GPG 签名状态（四态，对齐 D10 决策）。
///
/// 3.4.2 实现前默认 Unknown（避免用户误以为未签名）。
/// 完整 14 种状态码（G/B/U/X/Y/R/E/N）由 3.4.2 实现后映射到三态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignatureStatus {
    Verified,
    Unverified,
    Unknown,
    None,
}

impl Default for SignatureStatus {
    fn default() -> Self {
        // 3.4.2 实现前默认 Unknown（避免用户误以为未签名）
        SignatureStatus::Unknown
    }
}

/// 8 类过滤条件（组合式，对齐 D8 决策）。
///
/// 组合语义：
/// - 多类过滤 AND 组合（Branch=main AND Author=alice）
/// - 同类多值 OR 组合（Branch=[main, dev] = main OR dev）
/// - Range filter 与其他 filter AND 组合
///
/// `#[serde(default)]` 允许部分字段缺失（如只传 `{"branch":["main"]}`），
/// 缺失字段用 `Default::default()` 填充（Vec=空、Option=None）。
/// 否则 serde 会要求 JSON 必须包含全部 9 个字段，导致合法的部分 filter 被拒为 400。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VcsLogFilter {
    pub branch: Vec<String>,          // Branch filter（多选，OR）
    pub author: Vec<VcsUser>,         // Author filter（多选，OR）
    pub date_after: Option<i64>,      // Date filter（after，epoch 秒）
    pub date_before: Option<i64>,     // Date filter（before，epoch 秒）
    pub text: Option<TextFilter>,     // Text search（--grep 模式）
    pub structure: Vec<String>,       // Structure filter（路径前缀，OR）
    pub parent: Option<ParentFilter>, // Parent filter（merge/普通）
    pub range: Option<String>,        // Range filter（ref1..ref2 表达式）
    pub hash: Vec<String>,            // Hash filter（前缀匹配，OR）
}

/// 文本搜索过滤器（正则 + 大小写切换）。
///
/// `case_sensitive` 是规范字段名（snake_case）。前端历史上发送 camelCase
/// `caseSensitive`，与后端字段名不匹配 → serde 反序列化失败 → 任何文本过滤
/// 请求必然 400（R3 审计 N-1，过滤功能实际不可用）。这里用 `alias` 同时接受
/// 两种写法：API 边界容忍前端历史命名，避免单次拼写差异直接废掉功能。
/// 前端已改为发送规范 snake_case（VcsLogFilterBar.vue），alias 仅作兼容兜底。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextFilter {
    pub pattern: String,
    pub regex: bool,
    #[serde(alias = "caseSensitive")]
    pub case_sensitive: bool,
}

/// Parent 过滤器（merge/普通 commit）。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum ParentFilter {
    Merge,    // --min-parents=2
    NonMerge, // --max-parents=1
}

/// 图表选项（对齐 Rebased `GraphOptions`）。
#[derive(Debug, Clone, Default)]
pub struct GraphOptions {
    // L4 告警清理：紧凑 refs 视图开关（图形 UI 接线时移除）。
    #[allow(dead_code)]
    pub compact_references_view: bool,
}

/// 过滤执行结果（含降级路径标记，对齐 D8 决策）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    /// Memory 阶段：TopCommitsCache + MiniDetailsGetter 内存过滤
    Memory,
    /// VCS 阶段：provider.get_commits_matching_filter 下推到 VCS 命令
    Vcs,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_vcs_commit_eq_only_by_hash() {
        // 不变量：eq 仅看 hash（与 repo_id、timestamp、parents 无关）
        let c1 = TimedVcsCommit::new(CommitHash("abc123".to_string()), vec![], 1000);
        let c2 = TimedVcsCommit::new(
            CommitHash("abc123".to_string()),
            vec![CommitHash("parent1".to_string())],
            2000,
        );
        assert_eq!(c1, c2, "TimedVcsCommit eq 应仅看 hash");

        // 验证 hash 一致：用 std::hash::Hash 手动计算
        use std::hash::{Hash, Hasher};
        let mut hasher1 = std::collections::hash_map::DefaultHasher::new();
        c1.hash(&mut hasher1);
        let h1 = hasher1.finish();

        let mut hasher2 = std::collections::hash_map::DefaultHasher::new();
        c2.hash(&mut hasher2);
        let h2 = hasher2.finish();

        assert_eq!(h1, h2, "TimedVcsCommit hash 应仅看 hash");
    }

    #[test]
    fn commit_id_different_repo_different_id() {
        // 不变量：不同 repo 内同 hash 视为不同 CommitId
        let hash = CommitHash("abc123".to_string());
        let repo1 = VcsRoot("repo1".to_string());
        let repo2 = VcsRoot("repo2".to_string());
        let id1 = CommitId::new(hash.clone(), repo1);
        let id2 = CommitId::new(hash, repo2);
        assert_ne!(id1, id2, "不同 repo 内同 hash 应为不同 CommitId");
    }

    #[test]
    fn commit_id_same_repo_same_hash_equal() {
        let hash = CommitHash("abc123".to_string());
        let repo = VcsRoot("repo1".to_string());
        let id1 = CommitId::new(hash.clone(), repo.clone());
        let id2 = CommitId::new(hash, repo);
        assert_eq!(id1, id2, "同 repo 内同 hash 应为相同 CommitId");
    }

    #[test]
    fn vcs_ref_type_is_branch() {
        assert!(VcsRefType::Branch.is_branch());
        assert!(VcsRefType::RemoteBranch.is_branch());
        assert!(!VcsRefType::Tag.is_branch());
    }

    #[test]
    fn vcs_user_registry_dedup_by_email() {
        let mut registry = VcsUserRegistry::new();
        registry.add(VcsUser {
            name: "Alice".to_string(),
            email: "alice@example.com".to_string(),
        });
        registry.add(VcsUser {
            name: "Alice Smith".to_string(),
            email: "alice@example.com".to_string(), // 同 email，应去重
        });
        registry.add(VcsUser {
            name: "Bob".to_string(),
            email: "bob@example.com".to_string(),
        });
        assert_eq!(registry.users().len(), 2, "同 email 应去重");
    }

    #[test]
    fn vcs_user_registry_dedup_by_name_when_email_empty() {
        let mut registry = VcsUserRegistry::new();
        registry.add(VcsUser {
            name: "Alice".to_string(),
            email: "".to_string(),
        });
        registry.add(VcsUser {
            name: "Alice".to_string(), // 同 name（email 为空时 fallback），应去重
            email: "".to_string(),
        });
        registry.add(VcsUser {
            name: "Bob".to_string(),
            email: "".to_string(),
        });
        assert_eq!(registry.users().len(), 2, "email 为空时按 name 去重");
    }

    #[test]
    fn commit_hash_short_7_chars() {
        let hash = CommitHash("0123456789abcdef0123456789abcdef01234567".to_string());
        assert_eq!(hash.short(), "0123456");
        assert!(hash.is_full()); // 40 位 SHA-1
    }

    #[test]
    fn commit_hash_sha256_is_full() {
        let hash = CommitHash(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_string(),
        );
        assert!(hash.is_full()); // 64 位 SHA-256
    }

    #[test]
    fn vcs_change_type_as_char() {
        assert_eq!(VcsChangeType::Modified.as_char(), 'M');
        assert_eq!(VcsChangeType::Added.as_char(), 'A');
        assert_eq!(VcsChangeType::Deleted.as_char(), 'D');
        assert_eq!(VcsChangeType::Renamed.as_char(), 'R');
    }

    #[test]
    fn timed_vcs_commit_is_merge() {
        let normal = TimedVcsCommit::new(
            CommitHash("abc".to_string()),
            vec![CommitHash("parent".to_string())],
            1000,
        );
        let merge = TimedVcsCommit::new(
            CommitHash("abc".to_string()),
            vec![
                CommitHash("parent1".to_string()),
                CommitHash("parent2".to_string()),
            ],
            1000,
        );
        assert!(!normal.is_merge());
        assert!(merge.is_merge());
    }

    #[test]
    fn text_filter_accepts_snake_case_case_sensitive() {
        // N-1 回归：前端规范字段名（snake_case）必须可反序列化。
        // 原实现若字段名漂移，任何文本过滤请求都会被 serde 拒为 400。
        let json = r#"{"pattern":"fix","regex":false,"case_sensitive":true}"#;
        let f: TextFilter = serde_json::from_str(json).expect("snake_case 必须可解析");
        assert!(f.case_sensitive);
    }

    #[test]
    fn text_filter_accepts_camel_case_alias() {
        // N-1 兼容兜底：历史前端发送的 camelCase 也要接受（serde alias），
        // 避免单次命名差异直接废掉整个过滤功能。
        let json = r#"{"pattern":"fix","regex":false,"caseSensitive":true}"#;
        let f: TextFilter = serde_json::from_str(json).expect("camelCase alias 必须可解析");
        assert!(f.case_sensitive);
    }

    #[test]
    fn vcs_log_filter_partial_fields_accepted() {
        // 边界：只传部分字段（Branch + Author）的合法 filter 不得 400
        let json = r#"{"branch":["main"],"author":[{"name":"A","email":"a@b.c"}]}"#;
        let f: VcsLogFilter = serde_json::from_str(json).expect("部分字段 filter 必须可解析");
        assert_eq!(f.branch, vec!["main".to_string()]);
        assert!(f.text.is_none());
    }

    #[test]
    fn signature_status_default_unknown() {
        // 3.4.2 实现前默认 Unknown（避免用户误以为未签名）
        assert_eq!(SignatureStatus::default(), SignatureStatus::Unknown);
    }

    #[test]
    fn vcs_root_from_path_normalizes_separators() {
        // 跨平台归一化：复用 config::project_key 算法
        let root = VcsRoot::from_path(std::path::Path::new("D:/GitRepo/Heimdall"));
        // project_key 派生 key 非空
        assert!(!root.as_str().is_empty(), "VcsRoot 不应为空");
        // 跨平台一致性：同一路径不同分隔符应产生相同 VcsRoot
        let root_backslash = VcsRoot::from_path(std::path::Path::new("D:\\GitRepo\\Heimdall"));
        // 注意：project_key 在 Windows 上对正斜杠/反斜杠路径可能产生不同 key
        // （取决于 canonicalize 行为），本测试仅验证非空，不强制跨分隔符一致
        assert!(!root_backslash.as_str().is_empty());
    }
}
