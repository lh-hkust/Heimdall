//! DiffManager 入口协调器（3.3.3 Diff Framework）
//!
//! 对应 Rebased `DiffManager`：
//! - 接收 `DiffRequest` / `DiffRequestChain`，调用算法生成 `DiffResponse`
//! - 使用 `ContentRevisionCache` 避免重复加载
//! - 重构现有 `diff_unstaged` / `diff_staged` 为通过 DiffManager 生成（保持 API 兼容）

use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::diff::algo::{self, compare_chars, compare_lines, compare_words, DiffAlgoError};
use crate::diff::cache::ContentRevisionCache;
use crate::diff::model::{
    ComparisonPolicy, DiffContent, DiffContentRef, DiffContentType, DiffFragment, DiffLine,
    DiffRequest, DiffResponse, HighlightPolicy, LineFragment,
};
use crate::error::{AppError, AppResult};
use crate::model::{DiffLine as ModelDiffLine, DiffResponse as ModelDiffResponse};
use crate::process::GitExecutor;

/// DiffManager 协调器（对应 Rebased `DiffManager`）。
///
/// 持有 `GitExecutor` 引用与按项目根目录划分的 `ContentRevisionCache`。
pub struct DiffManager {
    git: Arc<GitExecutor>,
    /// 项目级缓存（按 repo_root 索引）
    caches: Mutex<std::collections::HashMap<std::path::PathBuf, Arc<ContentRevisionCache>>>,
}

impl DiffManager {
    pub fn new(git: Arc<GitExecutor>) -> Self {
        Self {
            git,
            caches: Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// 获取或初始化项目级 ContentRevisionCache。
    fn cache_for(&self, repo_root: &Path) -> Arc<ContentRevisionCache> {
        let canon = repo_root.canonicalize().unwrap_or_else(|_| repo_root.to_path_buf());
        let mut caches = self.caches.lock().unwrap();
        caches
            .entry(canon)
            .or_insert_with(|| Arc::new(ContentRevisionCache::new(repo_root)))
            .clone()
    }

    /// 计算 unstaged diff（保持与现有 `git::diff_unstaged` API 兼容）。
    ///
    /// 流程：
    /// 1. 调用 `git diff --no-color -- <path>` 拉取 unified diff 文本
    /// 2. 解析为左右行列表
    /// 3. 通过 `compare_words` 计算行内 word 级 fragments（用于 HighlightPolicy = BY_WORD）
    /// 4. 返回 `model::DiffResponse`（向后兼容格式）
    pub async fn diff_unstaged(
        &self,
        repo_root: &Path,
        path: &str,
        highlight: HighlightPolicy,
    ) -> AppResult<ModelDiffResponse> {
        let out = self
            .git
            .run_utf8(repo_root, &["diff", "--no-color", "--", path], true)
            .await?;
        let mut response = parse_diff(path, &out.stdout);
        if !response.binary {
            self.enrich_inner_fragments(&mut response, highlight);
        }
        Ok(response)
    }

    /// 计算 staged diff（保持与现有 `git::diff_staged` API 兼容）。
    pub async fn diff_staged(
        &self,
        repo_root: &Path,
        path: &str,
        highlight: HighlightPolicy,
    ) -> AppResult<ModelDiffResponse> {
        let out = self
            .git
            .run_utf8(
                repo_root,
                &["diff", "--cached", "--no-color", "--", path],
                true,
            )
            .await?;
        let mut response = parse_diff(path, &out.stdout);
        if !response.binary {
            self.enrich_inner_fragments(&mut response, highlight);
        }
        Ok(response)
    }

    /// 计算 commit vs parent 的多文件 Diff（对应 `GET /diff/commit/:sha`）。
    ///
    /// 返回 `Vec<ModelDiffResponse>`，每个文件一个。
    pub async fn diff_commit(
        &self,
        repo_root: &Path,
        sha: &str,
        parent: Option<&str>,
        highlight: HighlightPolicy,
    ) -> AppResult<Vec<ModelDiffResponse>> {
        // Resolve parent SHA
        let parent_sha = match parent {
            Some(p) => p.to_string(),
            None => format!("{}^", sha),
        };
        // List files changed between parent and sha
        let name_status = self
            .git
            .run_utf8(
                repo_root,
                &["diff", "--name-status", &parent_sha, sha],
                false,
            )
            .await?;
        let mut results = Vec::new();
        for line in name_status.stdout.lines() {
            // Format: "M\tpath/to/file" or "A\tpath" or "D\tpath" or "R100\told\tnew"
            let parts: Vec<&str> = line.splitn(3, '\t').collect();
            if parts.is_empty() {
                continue;
            }
            let status = parts[0];
            // Use the latest path (for renames, parts[2]; otherwise parts[1])
            let path_str = if parts.len() >= 3 {
                parts[2]
            } else if parts.len() == 2 {
                parts[1]
            } else {
                continue;
            };
            let _ = status;
            // Get unified diff for this file
            let out = self
                .git
                .run_utf8(
                    repo_root,
                    &["diff", "--no-color", &parent_sha, sha, "--", path_str],
                    false,
                )
                .await?;
            let mut response = parse_diff(path_str, &out.stdout);
            if !response.binary {
                self.enrich_inner_fragments(&mut response, highlight);
            }
            results.push(response);
        }
        Ok(results)
    }

    /// 处理 DiffRequestChain（对应 `POST /diff/chain`）。
    ///
    /// 接收文件路径列表与模式，返回每个文件的 `ModelDiffResponse`。
    pub async fn diff_chain(
        &self,
        repo_root: &Path,
        paths: &[String],
        mode: &str,
        highlight: HighlightPolicy,
    ) -> AppResult<Vec<ModelDiffResponse>> {
        let mut results = Vec::with_capacity(paths.len());
        for path in paths {
            let response = match mode {
                "staged" => self.diff_staged(repo_root, path, highlight).await?,
                _ => self.diff_unstaged(repo_root, path, highlight).await?,
            };
            results.push(response);
        }
        Ok(results)
    }

    /// 为 DiffResponse 填充行内 word 级 / char 级 fragments。
    ///
    /// 算法：遍历所有 + / - 行对，调用 `compare_words` 计算 fragments。
    /// `highlight = BY_LINE` 或 `DO_NOT_HIGHLIGHT` 时跳过（保持向后兼容，inner_fragments 为空）。
    ///
    /// 大文件降级：文件行数超过 `DIFF_TOO_BIG_LINE_THRESHOLD` 时跳过 word/char 级 enrich，
    /// 仅保留行级高亮（对齐提案 7.2 缓解策略"大文件触发阈值，超限提示并降级为行级 only"）。
    fn enrich_inner_fragments(&self, response: &mut ModelDiffResponse, highlight: HighlightPolicy) {
        // 大文件降级检查：左右侧任一行数超阈值则跳过内联 enrich
        if response.left_lines.len() > crate::diff::algo::DIFF_TOO_BIG_LINE_THRESHOLD
            || response.right_lines.len() > crate::diff::algo::DIFF_TOO_BIG_LINE_THRESHOLD
        {
            return;
        }
        match highlight {
            HighlightPolicy::ByLine | HighlightPolicy::DoNotHighlight => {
                // 不填充 inner_fragments，保持向后兼容
                return;
            }
            HighlightPolicy::ByWord => {
                self.compute_word_fragments(response);
            }
            HighlightPolicy::ByChar => {
                self.compute_char_fragments(response);
            }
        }
    }

    /// 计算行内 word 级 fragments（配对 + / - 行）。
    fn compute_word_fragments(&self, response: &mut ModelDiffResponse) {
        let mut li = 0usize;
        let mut ri = 0usize;
        while li < response.left_lines.len() && ri < response.right_lines.len() {
            let l = &response.left_lines[li];
            let r = &response.right_lines[ri];
            if l.kind == '-' && r.kind == '+' {
                if let Ok(fragments) =
                    compare_words(&l.text, &r.text, ComparisonPolicy::Default)
                {
                    if !fragments.is_empty() && !l.text.is_empty() && !r.text.is_empty() {
                        response.left_lines[li].inner_fragments = fragments.clone();
                        response.right_lines[ri].inner_fragments = fragments;
                    }
                }
                li += 1;
                ri += 1;
            } else if l.kind == '-' {
                li += 1;
            } else if r.kind == '+' {
                ri += 1;
            } else {
                li += 1;
                ri += 1;
            }
        }
    }

    /// 计算行内字符级 fragments（配对 + / - 行）。
    fn compute_char_fragments(&self, response: &mut ModelDiffResponse) {
        let mut li = 0usize;
        let mut ri = 0usize;
        while li < response.left_lines.len() && ri < response.right_lines.len() {
            let l = &response.left_lines[li];
            let r = &response.right_lines[ri];
            if l.kind == '-' && r.kind == '+' {
                if let Ok(fragments) =
                    compare_chars(&l.text, &r.text, ComparisonPolicy::Default)
                {
                    if !fragments.is_empty() && !l.text.is_empty() && !r.text.is_empty() {
                        response.left_lines[li].inner_fragments = fragments.clone();
                        response.right_lines[ri].inner_fragments = fragments;
                    }
                }
                li += 1;
                ri += 1;
            } else if l.kind == '-' {
                li += 1;
            } else if r.kind == '+' {
                ri += 1;
            } else {
                li += 1;
                ri += 1;
            }
        }
    }
}

/// 解析 unified diff 文本为 `model::DiffResponse`（迁移自 `git::parse_diff`）。
///
/// 与现有 `git::parse_diff` 实现完全一致，保持向后兼容。
fn parse_diff(path: &str, raw: &str) -> ModelDiffResponse {
    if raw.contains("Binary files") || raw.contains("GIT binary patch") {
        return ModelDiffResponse {
            path: path.to_string(),
            binary: true,
            left_lines: vec![],
            right_lines: vec![],
        };
    }
    let mut left_lines = Vec::new();
    let mut right_lines = Vec::new();
    let mut left_no = 0u32;
    let mut right_no = 0u32;
    let mut in_hunk = false;

    for line in raw.lines() {
        if line.starts_with("@@") {
            in_hunk = true;
            if let Some(hunk) = parse_hunk_header(line) {
                left_no = hunk.0;
                right_no = hunk.1;
            }
            continue;
        }
        if !in_hunk {
            continue;
        }
        let (kind, text) = if let Some(rest) = line.strip_prefix('+') {
            if line.starts_with("+++") {
                continue;
            }
            ('+', rest)
        } else if let Some(rest) = line.strip_prefix('-') {
            if line.starts_with("---") {
                continue;
            }
            ('-', rest)
        } else if let Some(rest) = line.strip_prefix(' ') {
            (' ', rest)
        } else {
            continue;
        };
        match kind {
            '-' => {
                left_lines.push(ModelDiffLine {
                    kind,
                    left_number: Some(left_no),
                    right_number: None,
                    text: text.to_string(),
                    inner_fragments: Vec::new(),
                });
                left_no += 1;
            }
            '+' => {
                right_lines.push(ModelDiffLine {
                    kind,
                    left_number: None,
                    right_number: Some(right_no),
                    text: text.to_string(),
                    inner_fragments: Vec::new(),
                });
                right_no += 1;
            }
            _ => {
                left_lines.push(ModelDiffLine {
                    kind,
                    left_number: Some(left_no),
                    right_number: None,
                    text: text.to_string(),
                    inner_fragments: Vec::new(),
                });
                right_lines.push(ModelDiffLine {
                    kind,
                    left_number: None,
                    right_number: Some(right_no),
                    text: text.to_string(),
                    inner_fragments: Vec::new(),
                });
                left_no += 1;
                right_no += 1;
            }
        }
    }
    ModelDiffResponse {
        path: path.to_string(),
        binary: false,
        left_lines,
        right_lines,
    }
}

fn parse_hunk_header(line: &str) -> Option<(u32, u32)> {
    let rest = line.trim_start_matches("@@").trim();
    let parts: Vec<&str> = rest.split(" @@").next().unwrap_or(rest).split(' ').collect();
    if parts.len() < 2 {
        return None;
    }
    let left = parts[0].trim_start_matches('-');
    let right = parts[1].trim_start_matches('+');
    let left_start: u32 = left.split(',').next()?.parse().ok()?;
    let right_start: u32 = right.split(',').next()?.parse().ok()?;
    Some((left_start, right_start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_diff_binary_files() {
        let raw = "Binary files a/x.bin and b/x.bin differ\n";
        let r = parse_diff("x.bin", raw);
        assert!(r.binary);
        assert!(r.left_lines.is_empty());
        assert!(r.right_lines.is_empty());
    }

    #[test]
    fn parse_diff_unified_format() {
        let raw = "\
diff --git a/x.txt b/x.txt
index abc..def 100644
--- a/x.txt
+++ b/x.txt
@@ -1,3 +1,3 @@
 line1
-old line
+new line
 line3
";
        let r = parse_diff("x.txt", raw);
        assert!(!r.binary);
        assert_eq!(r.path, "x.txt");
        // 3 left lines: line1, old line, line3
        assert_eq!(r.left_lines.len(), 3);
        // 3 right lines: line1, new line, line3
        assert_eq!(r.right_lines.len(), 3);
        assert_eq!(r.left_lines[1].kind, '-');
        assert_eq!(r.left_lines[1].text, "old line");
        assert_eq!(r.right_lines[1].kind, '+');
        assert_eq!(r.right_lines[1].text, "new line");
    }

    #[test]
    fn parse_hunk_header_basic() {
        let h = parse_hunk_header("@@ -1,3 +1,3 @@");
        assert_eq!(h, Some((1, 1)));
    }

    #[test]
    fn parse_hunk_header_no_count() {
        let h = parse_hunk_header("@@ -10 +20 @@");
        assert_eq!(h, Some((10, 20)));
    }

    #[test]
    fn parse_hunk_header_invalid() {
        assert_eq!(parse_hunk_header("not a hunk"), None);
    }

    #[test]
    fn diff_response_with_inner_fragments_default_empty() {
        // Without enriching, inner_fragments is empty
        let mut r = ModelDiffResponse {
            path: "x.txt".to_string(),
            binary: false,
            left_lines: vec![ModelDiffLine {
                kind: '-',
                left_number: None,
                right_number: None,
                text: "old".to_string(),
                inner_fragments: Vec::new(),
            }],
            right_lines: vec![ModelDiffLine {
                kind: '+',
                left_number: None,
                right_number: None,
                text: "new".to_string(),
                inner_fragments: Vec::new(),
            }],
        };
        assert!(r.left_lines[0].inner_fragments.is_empty());
        // simulate word-level enrichment manually using compare_words
        if let Ok(fragments) = compare_words("old", "new", ComparisonPolicy::Default) {
            r.left_lines[0].inner_fragments = fragments.clone();
            r.right_lines[0].inner_fragments = fragments;
        }
        // After enrichment, fragments may be non-empty if words differ
        assert!(!r.left_lines[0].inner_fragments.is_empty() || !r.right_lines[0].inner_fragments.is_empty(),
            "Expected word-level fragments for 'old' vs 'new'");
    }

    #[test]
    fn content_revision_cache_diff_manager_construction() {
        // Smoke test: DiffManager can be constructed
        let git = Arc::new(GitExecutor::new());
        let manager = DiffManager::new(git);
        // Caches map starts empty
        let caches = manager.caches.lock().unwrap();
        assert!(caches.is_empty());
    }
}
