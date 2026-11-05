//! 3.4.2 Git Log 集成——GitLogDiffHandler（复用 DiffManager，D7+D8 决策）
//!
//! GitLogDiffHandler 复用 diff-framework（3.3.3）的 `DiffManager::diff_commit` 生成
//! `Vec<DiffResponse>`（`backend/src/diff/model.rs:432`），处理 commit 的完整 Diff。
//!
//! # 职责
//!
//! - 复用 `DiffManager::diff_commit` 生成 `Vec<DiffResponse>`
//! - root commit 用 `git show <root>`（禁止 `<root>^..<root>`）
//! - merge commit 用 `git show -m <merge>`
//! - 二进制文件标记"二进制文件"
//! - Diff 文件数上限 1000，超限截断
//! - `git show` 加 `--find-renames`
//!
//! # D7+D8 决策
//!
//! - **D7**：仅实现"commit 完整 Diff"（`git show <hash>`）+ "单文件在某 commit 的 Diff"（`git show <hash> -- <file>`）
//!   - "两 commit 间 Diff"留给 3.4.9 文件历史
//!   - root commit 用 `git show <root>`（禁止 `<root>^..<root>`）
//!   - merge commit 用 `git show -m <merge>`
//!   - 二进制文件标记"二进制文件"不显示内容
//!   - Diff 文件数上限 1000，超限截断
//!   - `git show` 加 `--find-renames`
//! - **D8**：复用 `Vec<DiffResponse>` + `DiffManager`（避免类型爆炸与两套 Diff 路径）
//!   - 新端点 `/vcslog/:project_id/commit/:hash/diff` 作为既有 `/repos/:id/diff/commit/:sha` 的 alias
//!   - handler 内调 `state.diff_manager.diff_commit`
//!
//! # P0 约束
//!
//! - **所有 spawn 路径设 `CREATE_NO_WINDOW`**（Windows）
//! - **`run_utf8` 须读 `out.success`** 而非假设 exit 0
//! - **stderr 与 stdout 分离**：只解析 stdout

use std::path::Path;
use std::sync::Arc;

use crate::diff::DiffManager;
use crate::diff::HighlightPolicy;
use crate::error::{AppError, AppResult};
use crate::model::DiffResponse;
use crate::process::GitExecutor;

/// Diff 文件数上限（1000），超限截断（D7 决策）。
pub const MAX_DIFF_FILES: usize = 1000;

/// GitLogDiffHandler：复用 `DiffManager::diff_commit` 生成 commit 的完整 Diff。
///
/// # 设计
///
/// - `diff_commit`：复用 `DiffManager::diff_commit`（root commit 用 `git show <root>`）
/// - `diff_file_at_commit`：单文件在某 commit 的 Diff（`git show <hash> -- <file>`）
///
/// # D8 决策
///
/// 不新建 `DiffData` 类型，复用 `Vec<DiffResponse>`（`backend/src/model.rs:76`）。
/// 新端点 `/vcslog/:project_id/commit/:hash/diff` 作为既有 `/repos/:id/diff/commit/:sha` 的 alias。
pub struct GitLogDiffHandler {
    /// DiffManager（复用既有 diff_commit，D8 决策）
    diff_manager: Arc<DiffManager>,
    /// 命令执行器（用于 root commit / merge commit 的 `git show` 路径）
    runner: Arc<GitExecutor>,
}

impl GitLogDiffHandler {
    /// 创建 GitLogDiffHandler。
    pub fn new(diff_manager: Arc<DiffManager>, runner: Arc<GitExecutor>) -> Self {
        Self {
            diff_manager,
            runner,
        }
    }

    /// commit 的完整 Diff（复用 `DiffManager::diff_commit`，D8 决策）。
    ///
    /// # root commit 处理（B4 修复）
    ///
    /// root commit 无 parent，`DiffManager::diff_commit` 内部用 `<sha>^` 作为 parent，
    /// 若 `<sha>^` 不存在则返回空 Vec。本函数检测 root commit 后用 `git show <root>`
    /// 路径处理（禁止 `<root>^..<root>`，D7 spec 违规修复）。
    ///
    /// # merge commit 处理（B3 修复）
    ///
    /// merge commit 用 `git show -m <merge>` 显示每个 parent 的合并 diff。
    /// `DiffManager::diff_commit` 用第一个 parent（`<sha>^`），本函数检测 merge commit
    /// 后用 `git show -m` 路径（D7 spec 违规修复）。
    ///
    /// # Diff 文件数上限 1000（D7 决策）
    ///
    /// 超限截断，返回前 1000 个文件的 Diff。
    pub async fn diff_commit(
        &self,
        repo_root: &Path,
        hash: &str,
        parent: Option<&str>,
        highlight: HighlightPolicy,
    ) -> AppResult<Vec<DiffResponse>> {
        // 审计 L-15 / A21：显式 `parent` 即“两个 commit 之间的 Diff”
        // （git diff <parent>..<hash>），直接复用 DiffManager 的 parent 形参，
        // 不再像旧实现那样校验后丢弃。
        if let Some(p) = parent {
            let mut results = self
                .diff_manager
                .diff_commit(repo_root, hash, Some(p), highlight)
                .await?;
            if results.len() > MAX_DIFF_FILES {
                results.truncate(MAX_DIFF_FILES);
            }
            return Ok(results);
        }
        // B3/B4 修复：检测 root/merge commit，走 git show 路径
        if self.is_root_commit(repo_root, hash).await? {
            // root commit：用 git show <root>（禁止 <root>^..<root>，D7 spec）
            return self.diff_via_git_show(repo_root, hash, &[hash]).await;
        }
        if self.is_merge_commit(repo_root, hash).await? {
            // merge commit：用 git show -m <merge>（显示每个 parent 的合并 diff，D7 spec）
            return self.diff_via_git_show(repo_root, hash, &["-m", hash]).await;
        }
        // 普通 commit：复用 DiffManager::diff_commit（D8 决策）
        let mut results = self
            .diff_manager
            .diff_commit(repo_root, hash, None, highlight)
            .await?;
        // Diff 文件数上限 1000，超限截断（D7 决策）
        if results.len() > MAX_DIFF_FILES {
            results.truncate(MAX_DIFF_FILES);
        }
        Ok(results)
    }

    /// 用 `git show` 路径获取 Diff（root/merge commit 专用，B3/B4 修复）。
    ///
    /// 获取 `git show --name-status <args>` 的文件列表，再用 `git show <args> -- <file>`
    /// 逐文件获取 Diff 内容。Diff 文件数上限 1000。
    async fn diff_via_git_show(
        &self,
        repo_root: &Path,
        hash: &str,
        show_args: &[&str],
    ) -> AppResult<Vec<DiffResponse>> {
        // 获取文件列表
        let mut name_status_args: Vec<&str> = vec!["show", "--name-status", "--no-color"];
        name_status_args.extend_from_slice(show_args);
        let name_status = self
            .runner
            .run_utf8(repo_root, &name_status_args, false)
            .await?;
        if !name_status.success {
            return Err(AppError::git_error(format!(
                "git show --name-status {} 失败: {}",
                hash,
                name_status.stderr
            )));
        }
        // 解析文件列表（M/A/D/R\t<path>）——去重（N5 修复：-m 文件列表重复计数）
        // P1-1 修复：octopus merge（>2 parents）HashSet 去重不会丢失多 parent diff 视图——
        // `git show -m <merge> -- <file>` 对每 parent 各输出一次 diff，
        // 去重仅避免重复获取同一文件的 diff，不丢失多 parent 视图。
        let mut seen = std::collections::HashSet::new();
        let mut files: Vec<String> = Vec::new();
        for line in name_status.stdout.lines() {
            let parts: Vec<&str> = line.splitn(3, '\t').collect();
            if parts.is_empty() {
                continue;
            }
            let path_str = if parts.len() >= 3 {
                parts[2]
            } else if parts.len() == 2 {
                parts[1]
            } else {
                continue;
            };
            // N5 修复：-m 模式下同一文件在 P1/P2 各列一次，去重
            // P1-1：去重不丢失多 parent diff 视图（git show -m <merge> -- <file> 显示所有 parent diff）
            if seen.insert(path_str.to_string()) {
                files.push(path_str.to_string());
            }
            if files.len() >= MAX_DIFF_FILES {
                break;
            }
        }
        // 逐文件获取 diff 内容（N2 修复：merge commit 逐文件 diff 传 show_args 含 -m）
        let mut results = Vec::new();
        for file in &files {
            let diff = self.diff_file_at_commit_with_args(repo_root, hash, file, show_args).await?;
            results.push(diff);
        }
        Ok(results)
    }

    /// 单文件在某 commit 的 Diff，支持额外 show_args（如 -m 用于 merge commit）。
    ///
    /// N2 修复：merge commit 逐文件 diff 需传 -m，与文件列表语义一致。
    async fn diff_file_at_commit_with_args(
        &self,
        repo_root: &Path,
        _hash: &str,
        file_path: &str,
        show_args: &[&str],
    ) -> AppResult<DiffResponse> {
        // 用 git show <show_args> -- <file> 获取单文件 diff
        // 加 --find-renames 启用 rename 检测（D7 决策）
        let mut args: Vec<&str> = vec!["show", "--find-renames", "--no-color"];
        args.extend_from_slice(show_args);
        args.push("--");
        args.push(file_path);
        let out = self
            .runner
            .run_utf8(repo_root, &args, false)
            .await?;
        // P0 约束：读 out.success 而非假设 exit 0
        if !out.success {
            return Err(AppError::git_error(format!(
                "git show {:?} -- {} 失败: {}",
                show_args,
                file_path,
                out.stderr
            )));
        }
        // 解析 git show 输出为 DiffResponse
        Ok(parse_show_diff(file_path, &out.stdout))
    }

    /// 单文件在某 commit 的 Diff（`git show <hash> -- <file>`，D7 决策）。
    ///
    /// 用 `git show <hash> -- <file>` 获取单文件在某 commit 的 Diff。
    /// 二进制文件标记"二进制文件"不显示内容。
    pub async fn diff_file_at_commit(
        &self,
        repo_root: &Path,
        hash: &str,
        file_path: &str,
    ) -> AppResult<DiffResponse> {
        // 用 git show <hash> -- <file> 获取单文件 diff
        // 加 --find-renames 启用 rename 检测（D7 决策）
        let out = self
            .runner
            .run_utf8(
                repo_root,
                &[
                    "show",
                    "--find-renames",
                    "--no-color",
                    hash,
                    "--",
                    file_path,
                ],
                false,
            )
            .await?;
        // P0 约束：读 out.success 而非假设 exit 0
        if !out.success {
            return Err(AppError::git_error(format!(
                "git show {} -- {} 失败: {}",
                hash,
                file_path,
                out.stderr
            )));
        }
        // 只解析 stdout（stderr 与 stdout 分离）
        let response = parse_show_diff(file_path, &out.stdout);
        Ok(response)
    }

    /// 判断 commit 是否为 root commit（无 parent）。
    pub async fn is_root_commit(&self, repo_root: &Path, hash: &str) -> AppResult<bool> {
        // 用 git rev-parse <hash>^ 检查是否有 parent
        let rev = format!("{}^", hash);
        let out = self
            .runner
            .run_utf8(repo_root, &["rev-parse", "--verify", &rev], false)
            .await?;
        // rev-parse 失败（非零退出码）表示无 parent（root commit）
        Ok(!out.success)
    }

    /// 判断 commit 是否为 merge commit（2+ parents）。
    pub async fn is_merge_commit(&self, repo_root: &Path, hash: &str) -> AppResult<bool> {
        // 用 git rev-parse <hash>^2 检查是否有第二个 parent
        let rev = format!("{}^2", hash);
        let out = self
            .runner
            .run_utf8(repo_root, &["rev-parse", "--verify", &rev], false)
            .await?;
        // rev-parse 成功（零退出码）表示有第二个 parent（merge commit）
        Ok(out.success)
    }
}

/// 解析 `git show <hash> -- <file>` 输出为 `DiffResponse`。
///
/// 简化解析：识别 `diff --git`/`Binary files differ` 等标记，
/// 完整解析复用 `diff::manager::parse_diff`（但该函数为私有，此处用简化版）。
fn parse_show_diff(path: &str, raw: &str) -> DiffResponse {
    use crate::model::DiffLine;

    // 二进制文件检测
    if raw.contains("Binary files differ") || raw.contains("Binary files") {
        return DiffResponse {
            path: path.to_string(),
            binary: true,
            left_lines: Vec::new(),
            right_lines: Vec::new(),
        };
    }

    // 简化解析：按行解析 unified diff
    let mut left_lines: Vec<DiffLine> = Vec::new();
    let mut right_lines: Vec<DiffLine> = Vec::new();
    let mut left_num: u32 = 0;
    let mut right_num: u32 = 0;

    for line in raw.lines() {
        if line.starts_with("@@") {
            // 解析 hunk header：@@ -l,s +l,s @@
            if let Some(start) = line.find('-') {
                let rest = &line[start + 1..];
                if let Some(comma) = rest.find(',') {
                    left_num = rest[..comma].parse().unwrap_or(0);
                } else if let Some(plus) = rest.find(' ') {
                    left_num = rest[..plus].parse().unwrap_or(0);
                }
            }
            if let Some(start) = line.find('+') {
                let rest = &line[start + 1..];
                if let Some(comma) = rest.find(',') {
                    right_num = rest[..comma].parse().unwrap_or(0);
                } else if let Some(space) = rest.find(' ') {
                    right_num = rest[..space].parse().unwrap_or(0);
                }
            }
            continue;
        }
        if line.starts_with("---") || line.starts_with("+++ ") || line.starts_with("diff --git") {
            continue;
        }
        if line.starts_with('-') {
            left_lines.push(DiffLine {
                kind: '-',
                left_number: Some(left_num),
                right_number: None,
                text: line[1..].to_string(),
                inner_fragments: Vec::new(),
            });
            left_num += 1;
        } else if line.starts_with('+') {
            right_lines.push(DiffLine {
                kind: '+',
                left_number: None,
                right_number: Some(right_num),
                text: line[1..].to_string(),
                inner_fragments: Vec::new(),
            });
            right_num += 1;
        } else if line.starts_with(' ') {
            left_lines.push(DiffLine {
                kind: ' ',
                left_number: Some(left_num),
                right_number: Some(right_num),
                text: line[1..].to_string(),
                inner_fragments: Vec::new(),
            });
            right_lines.push(DiffLine {
                kind: ' ',
                left_number: Some(left_num),
                right_number: Some(right_num),
                text: line[1..].to_string(),
                inner_fragments: Vec::new(),
            });
            left_num += 1;
            right_num += 1;
        }
    }

    DiffResponse {
        path: path.to_string(),
        binary: false,
        left_lines,
        right_lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_show_diff_binary() {
        let raw = "diff --git a/file b/file\nBinary files differ\n";
        let response = parse_show_diff("file", raw);
        assert!(response.binary, "应识别为二进制文件");
        assert_eq!(response.path, "file");
    }

    #[test]
    fn test_parse_show_diff_text() {
        let raw = "diff --git a/file b/file\n--- a/file\n+++ b/file\n@@ -1,2 +1,2 @@\n line1\n-old line\n+new line\n";
        let response = parse_show_diff("file", raw);
        assert!(!response.binary, "应识别为文本文件");
        assert_eq!(response.path, "file");
        // 验证 left/right lines 解析
        assert!(!response.left_lines.is_empty());
        assert!(!response.right_lines.is_empty());
    }

    #[test]
    fn test_parse_show_diff_empty() {
        let raw = "";
        let response = parse_show_diff("file", raw);
        assert!(!response.binary);
        assert!(response.left_lines.is_empty());
        assert!(response.right_lines.is_empty());
    }

    #[test]
    fn test_max_diff_files_constant() {
        // D7 决策：Diff 文件数上限 1000
        assert_eq!(MAX_DIFF_FILES, 1000);
    }
}
