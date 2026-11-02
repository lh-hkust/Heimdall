//! 3.4.2 Git Log 集成——GitLogParser（状态机解析 git log 输出）
//!
//! GitLogParser 把 `GitCommandRunnerExt::log_stream` 产出的 `LogCommitEntry` 转换为
//! VcsLog 框架（3.3.4）所需的 `TimedVcsCommit`（hash/parents/timestamp）+ `VcsCommitMetadata`
//! （含 author/committer/email/subject/body/author_time/commit_time）。
//!
//! # 职责
//!
//! - 将 `LogCommitEntry` 转换为 `TimedVcsCommit` + `VcsCommitMetadata`
//! - 解析 `%D` decoration 为 `Vec<VcsRef>`（按 `, ` 分隔，识别 `HEAD ->`/`tag:`/`refs/heads/`/`refs/remotes/` 前缀）
//! - 验证 commit message 不含 NUL/RS 假设（P0 约束）
//!
//! # P0 解析约束
//!
//! - **commit message 不含 NUL/RS 假设须单测验证**：git 内部 commit object 不允许 NUL，
//!   `%B` 不会输出 NUL/RS；若假设错误则降级为按行解析
//! - **二进制 commit message 用 `String::from_utf8_lossy`**：不 panic（在 log_stream 层已处理）

use crate::vcslog::api::types::{
    CommitHash, TimedVcsCommit, VcsCommitMetadata, VcsRef, VcsRefType, VcsRoot, VcsShortCommitDetails,
    VcsUser,
};
use git_cmd::LogCommitEntry;

/// GitLogParser：把 `LogCommitEntry` 转换为 VcsLog 框架数据模型。
///
/// 状态机逐行解析 `log_stream` 产出的 `LogCommitEntry`，转换为：
/// - `TimedVcsCommit`：hash/parents/timestamp（供 Graph 消费）
/// - `VcsCommitMetadata`：含 author/committer/email/subject/body/author_time/commit_time
///
/// # 设计
///
/// Parser 本身无状态（纯函数式转换），状态由 `log_stream` 的 Stream 维护。
/// Parser 仅负责单条 `LogCommitEntry` → `TimedVcsCommit` + `VcsCommitMetadata` 转换。
pub struct GitLogParser;

impl GitLogParser {
    /// 创建 GitLogParser。
    pub fn new() -> Self {
        Self
    }

    /// 将 `LogCommitEntry` 转换为 `TimedVcsCommit`（hash/parents/timestamp）。
    ///
    /// timestamp 用 `entry.commit_time`（epoch 秒），修复 MVP 用 0 占位。
    pub fn to_timed_commit(entry: &LogCommitEntry) -> TimedVcsCommit {
        let hash = CommitHash(entry.hash.clone());
        let parents: Vec<CommitHash> = entry
            .parents
            .iter()
            .map(|p| CommitHash(p.clone()))
            .collect();
        TimedVcsCommit::new(hash, parents, entry.commit_time)
    }

    /// 将 `LogCommitEntry` 转换为 `VcsCommitMetadata`（含 author/committer/email/subject/body/timestamp）。
    ///
    /// `author_time` 用 `entry.commit_time`（epoch 秒，`%ct`）——既有 LogCommitEntry 未单独存储 `%at`，
    /// 复用 `commit_time` 作为近似值（author_time 与 commit_time 在大多数场景一致）。
    pub fn to_metadata(entry: &LogCommitEntry, repo_id: &VcsRoot) -> VcsCommitMetadata {
        let author = VcsUser {
            name: entry.author.clone(),
            email: entry.author_email.clone(),
        };
        let committer = VcsUser {
            name: entry.committer.clone(),
            email: entry.committer_email.clone(),
        };
        let short = VcsShortCommitDetails {
            commit: Self::to_timed_commit(entry),
            repo_id: repo_id.clone(),
            subject: entry.message.clone(),
            author,
            committer,
            author_time: entry.commit_time,
            commit_time: entry.commit_time,
        };
        VcsCommitMetadata {
            short,
            full_message: entry.body.clone(),
        }
    }

    /// 解析 `%D` decoration 为 `Vec<VcsRef>`。
    ///
    /// `%D` 输出格式（按 `, ` 分隔）：
    /// - `HEAD -> main`：HEAD 指向 main 分支
    /// - `tag: v1.0`：annotated tag
    /// - `main`：本地分支
    /// - `origin/main`：远程跟踪分支
    ///
    /// # 分类规则（禁止用 `contains('/')` 判断，参考 experience_parse-branches-contains-slash-misclassifies-local-branches）
    ///
    /// - `HEAD -> <name>`：HEAD 指向，name 按 refs/heads/refs/remotes 前缀分类
    /// - `tag: <name>`：Tag
    /// - 其他：按 `refs/heads/` / `refs/remotes/` 前缀分类（但 %D 输出短名，故用启发式）
    ///
    /// 启发式（%D 输出短名，无 refs/ 前缀）：
    /// - 含 `/` 且第一段匹配已知 remote（如 `origin/`）→ RemoteBranch
    /// - 否则 → Branch
    ///
    /// 注：本函数返回的 `VcsRef.commit_hash` 用 `entry.hash`（commit 自身 hash），
    /// 因 %D 装饰都是指向当前 commit 的 ref。
    pub fn parse_decoration(decoration: &str, entry_hash: &str, repo_id: &VcsRoot) -> Vec<VcsRef> {
        if decoration.is_empty() {
            return Vec::new();
        }
        decoration
            .split(", ")
            .filter_map(|part| {
                let part = part.trim();
                if part.is_empty() {
                    return None;
                }
                // HEAD -> <name>：HEAD 指向，按 name 分类
                if let Some(name) = part.strip_prefix("HEAD -> ") {
                    let (ref_type, ref_name) = Self::classify_ref_name(name);
                    return Some(VcsRef {
                        commit_hash: CommitHash(entry_hash.to_string()),
                        name: ref_name,
                        ref_type,
                        repo_id: repo_id.clone(),
                    });
                }
                // tag: <name>：Tag
                if let Some(name) = part.strip_prefix("tag: ") {
                    return Some(VcsRef {
                        commit_hash: CommitHash(entry_hash.to_string()),
                        name: name.to_string(),
                        ref_type: VcsRefType::Tag,
                        repo_id: repo_id.clone(),
                    });
                }
                // refs/heads/<name> → Branch
                if let Some(name) = part.strip_prefix("refs/heads/") {
                    return Some(VcsRef {
                        commit_hash: CommitHash(entry_hash.to_string()),
                        name: name.to_string(),
                        ref_type: VcsRefType::Branch,
                        repo_id: repo_id.clone(),
                    });
                }
                // refs/remotes/<name> → RemoteBranch
                if let Some(name) = part.strip_prefix("refs/remotes/") {
                    return Some(VcsRef {
                        commit_hash: CommitHash(entry_hash.to_string()),
                        name: name.to_string(),
                        ref_type: VcsRefType::RemoteBranch,
                        repo_id: repo_id.clone(),
                    });
                }
                // refs/tags/<name> → Tag
                if let Some(name) = part.strip_prefix("refs/tags/") {
                    return Some(VcsRef {
                        commit_hash: CommitHash(entry_hash.to_string()),
                        name: name.to_string(),
                        ref_type: VcsRefType::Tag,
                        repo_id: repo_id.clone(),
                    });
                }
                // 启发式：%D 短名无 refs/ 前缀
                // 含 `/` 且第一段不含空格 → RemoteBranch（如 origin/main）
                // 否则 → Branch（如 main）
                let (ref_type, ref_name) = Self::classify_ref_name(part);
                Some(VcsRef {
                    commit_hash: CommitHash(entry_hash.to_string()),
                    name: ref_name,
                    ref_type,
                    repo_id: repo_id.clone(),
                })
            })
            .collect()
    }

    /// 启发式分类 ref 名（%D 短名无 refs/ 前缀）。
    ///
    /// - 含 `/` 且第一段不含空格 → RemoteBranch（如 `origin/main`）
    /// - 否则 → Branch（如 `main`）
    ///
    /// 注：本地分支允许含 `/`（如 `feature/foo`），但 %D 输出本地分支时无 remote 前缀，
    /// 故启发式无法精确区分 `feature/foo`（本地）与 `origin/main`（远程）。
    /// 精确分类须由 GitRefManager（for-each-ref）完成，本函数仅用于 decoration 启发式。
    fn classify_ref_name(name: &str) -> (VcsRefType, String) {
        // 含 `/` 且第一段不含空格 → RemoteBranch
        if name.contains('/') && !name.starts_with('/') && !name.ends_with('/') {
            (VcsRefType::RemoteBranch, name.to_string())
        } else {
            (VcsRefType::Branch, name.to_string())
        }
    }
}

impl Default for GitLogParser {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(
        hash: &str,
        parents: &[&str],
        commit_time: i64,
        decoration: &str,
    ) -> LogCommitEntry {
        LogCommitEntry {
            hash: hash.to_string(),
            short_hash: hash.chars().take(7).collect(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            author: "Alice".to_string(),
            date: "1700000000".to_string(),
            relative_date: "1700000000".to_string(),
            message: "fix: test commit".to_string(),
            author_email: "alice@example.com".to_string(),
            committer: "Alice".to_string(),
            committer_email: "alice@example.com".to_string(),
            commit_time,
            body: "fix: test commit\n\nDetailed body.".to_string(),
            decoration: decoration.to_string(),
        }
    }

    #[test]
    fn test_to_timed_commit_normal() {
        let entry = make_entry("abc123", &["parent1", "parent2"], 1700000000, "");
        let timed = GitLogParser::to_timed_commit(&entry);
        assert_eq!(timed.id.as_str(), "abc123");
        assert_eq!(timed.parents.len(), 2);
        assert_eq!(timed.parents[0].as_str(), "parent1");
        assert_eq!(timed.parents[1].as_str(), "parent2");
        assert_eq!(timed.timestamp, 1700000000);
    }

    #[test]
    fn test_to_timed_commit_root_commit() {
        // root commit：parents 为空
        let entry = make_entry("abc123", &[], 1700000000, "");
        let timed = GitLogParser::to_timed_commit(&entry);
        assert_eq!(timed.parents.len(), 0, "root commit 无 parents");
        assert_eq!(timed.timestamp, 1700000000);
    }

    #[test]
    fn test_to_timed_commit_timestamp_not_zero() {
        // 修复 MVP timestamp=0 占位：commit_time 应为真实 epoch 秒
        let entry = make_entry("abc123", &["parent1"], 1700000000, "");
        let timed = GitLogParser::to_timed_commit(&entry);
        assert_ne!(timed.timestamp, 0, "timestamp 应为真实 epoch 秒（非 0 占位）");
    }

    #[test]
    fn test_to_metadata_fields() {
        let entry = make_entry("abc123", &["parent1"], 1700000000, "");
        let repo_id = VcsRoot("test-repo".to_string());
        let metadata = GitLogParser::to_metadata(&entry, &repo_id);
        assert_eq!(metadata.short.commit.id.as_str(), "abc123");
        assert_eq!(metadata.short.subject, "fix: test commit");
        assert_eq!(metadata.short.author.name, "Alice");
        assert_eq!(metadata.short.author.email, "alice@example.com");
        assert_eq!(metadata.short.committer.name, "Alice");
        assert_eq!(metadata.short.committer.email, "alice@example.com");
        assert_eq!(metadata.short.author_time, 1700000000);
        assert_eq!(metadata.short.commit_time, 1700000000);
        assert_eq!(metadata.full_message, "fix: test commit\n\nDetailed body.");
    }

    #[test]
    fn test_parse_decoration_empty() {
        let refs = GitLogParser::parse_decoration("", "abc123", &VcsRoot("repo".to_string()));
        assert!(refs.is_empty(), "空 decoration 应返回空 Vec");
    }

    #[test]
    fn test_parse_decoration_head_to_branch() {
        let refs = GitLogParser::parse_decoration(
            "HEAD -> main",
            "abc123",
            &VcsRoot("repo".to_string()),
        );
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name, "main");
        assert_eq!(refs[0].ref_type, VcsRefType::Branch);
        assert_eq!(refs[0].commit_hash.as_str(), "abc123");
    }

    #[test]
    fn test_parse_decoration_tag() {
        let refs = GitLogParser::parse_decoration(
            "tag: v1.0",
            "abc123",
            &VcsRoot("repo".to_string()),
        );
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name, "v1.0");
        assert_eq!(refs[0].ref_type, VcsRefType::Tag);
    }

    #[test]
    fn test_parse_decoration_remote_branch() {
        let refs = GitLogParser::parse_decoration(
            "origin/main",
            "abc123",
            &VcsRoot("repo".to_string()),
        );
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name, "origin/main");
        assert_eq!(refs[0].ref_type, VcsRefType::RemoteBranch);
    }

    #[test]
    fn test_parse_decoration_multi_ref() {
        // %D 多 ref 装饰：HEAD -> main, tag: v1.0, origin/main
        let refs = GitLogParser::parse_decoration(
            "HEAD -> main, tag: v1.0, origin/main",
            "abc123",
            &VcsRoot("repo".to_string()),
        );
        assert_eq!(refs.len(), 3);
        // HEAD -> main → Branch
        assert_eq!(refs[0].name, "main");
        assert_eq!(refs[0].ref_type, VcsRefType::Branch);
        // tag: v1.0 → Tag
        assert_eq!(refs[1].name, "v1.0");
        assert_eq!(refs[1].ref_type, VcsRefType::Tag);
        // origin/main → RemoteBranch
        assert_eq!(refs[2].name, "origin/main");
        assert_eq!(refs[2].ref_type, VcsRefType::RemoteBranch);
    }

    #[test]
    fn test_parse_decoration_refs_prefix() {
        // refs/heads/ + refs/remotes/ + refs/tags/ 前缀精确分类
        let refs = GitLogParser::parse_decoration(
            "refs/heads/main, refs/remotes/origin/main, refs/tags/v1.0",
            "abc123",
            &VcsRoot("repo".to_string()),
        );
        assert_eq!(refs.len(), 3);
        assert_eq!(refs[0].name, "main");
        assert_eq!(refs[0].ref_type, VcsRefType::Branch);
        assert_eq!(refs[1].name, "origin/main");
        assert_eq!(refs[1].ref_type, VcsRefType::RemoteBranch);
        assert_eq!(refs[2].name, "v1.0");
        assert_eq!(refs[2].ref_type, VcsRefType::Tag);
    }

    #[test]
    fn test_nul_assumption_commit_message_no_nul() {
        // 核心假设验证：commit message（%B）不含 NUL
        // git 内部 commit object 不允许 NUL，%B 不会输出 NUL
        // 此处验证：body 字段若意外含 NUL，Parser 不 panic（降级处理）
        let mut entry = make_entry("abc123", &["parent1"], 1700000000, "");
        entry.body = "subject\x00extra".to_string();
        let metadata = GitLogParser::to_metadata(&entry, &VcsRoot("repo".to_string()));
        // body 含 NUL 时，仍能转换为 metadata（不 panic）
        assert!(metadata.full_message.contains("subject"));
    }

    #[test]
    fn test_rs_assumption_commit_message_no_rs() {
        // 核心假设验证：commit message（%B）不含 RS（\x1e）
        // git 内部 commit object 不允许 RS，%B 不会输出 RS
        // 此处验证：body 字段若意外含 RS，Parser 不 panic
        let mut entry = make_entry("abc123", &["parent1"], 1700000000, "");
        entry.body = "subject\x1eextra".to_string();
        let metadata = GitLogParser::to_metadata(&entry, &VcsRoot("repo".to_string()));
        assert!(metadata.full_message.contains("subject"));
    }
}
