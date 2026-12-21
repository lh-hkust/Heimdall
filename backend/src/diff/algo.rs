//! Diff 算法实现（3.3.3 Diff Framework）
//!
//! 基于 `similar` crate 实现 Rebased `ComparisonManager` 的算法接口：
//! - `compare_lines` 行级 diff（对应 Rebased `ByLine.compare`）
//! - `compare_words` word 级 diff（对应 Rebased `ByWord.compare`）
//! - `compare_chars` 字符级 diff（对应 Rebased `ByChar.compare`）
//! - `compare_lines_three_way` 三方合并（保留现有 LCS 锚点逻辑）
//!
//! `similar::TextDiff` 提供基于 Myers 算法的高效实现，对齐 Rebased `FairDiffIterable` 思想。

use similar::{ChangeTag, DiffableStr, TextDiff};

use super::model::{ComparisonPolicy, DiffFragment, LineFragment};

/// Diff 文件过大阈值（行数）。超过则返回 `DiffTooBigException`。
///
/// 对应 Rebased `DiffTooBigException` 触发条件。
pub const DIFF_TOO_BIG_LINE_THRESHOLD: usize = 50000;

/// Diff 文件过大字节阈值（P2-B：防 minified 单行超大文件绕过行数阈值）。
///
/// 8 MiB：正常源码文件远小于此值；minified bundle 等单行大文件由此拦截。
pub const DIFF_TOO_BIG_BYTE_THRESHOLD: u64 = 8 * 1024 * 1024;

/// Diff 文件过大异常（对应 Rebased `DiffTooBigException`）。
#[derive(Debug, Clone)]
pub struct DiffTooBigException {
    pub threshold: usize,
    pub actual: usize,
}

impl std::fmt::Display for DiffTooBigException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "文件过大，已超过 {} 行阈值（实际 {} 行）",
            self.threshold, self.actual
        )
    }
}

impl std::error::Error for DiffTooBigException {}

/// Diff 算法错误。
#[derive(Debug)]
pub enum DiffAlgoError {
    TooBig(DiffTooBigException),
}

impl std::fmt::Display for DiffAlgoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiffAlgoError::TooBig(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for DiffAlgoError {}

/// 行级 Diff（对应 Rebased `compareLines(text1, text2, policy, indicator)`）。
///
/// 输入两个文本（含换行），返回 `Vec<LineFragment>` 描述行级差异。
/// `start1/end1`/`start2/end2` 是 0-based 行号（半开区间）。
/// `inner_fragments` 为空（行级 diff 不含 word/char 级片段）。
pub fn compare_lines(
    text1: &str,
    text2: &str,
    policy: ComparisonPolicy,
) -> Result<Vec<LineFragment>, DiffAlgoError> {
    check_too_big(text1, text2)?;
    let lines1 = normalize_lines(text1, policy);
    let lines2 = normalize_lines(text2, policy);
    // similar::TextDiff::from_lines accepts &str, so join with newline.
    let s1 = lines1.join("\n");
    let s2 = lines2.join("\n");
    let diff = TextDiff::from_lines(s1.as_str(), s2.as_str());
    Ok(build_line_fragments(&diff))
}

/// Word 级 Diff（对应 Rebased `compareWords(text1, text2, policy, indicator)`）。
///
/// 输入两个文本，返回字符级 fragments（word boundary 切分）。
/// 用于 `HighlightPolicy::ByWord` 模式下行内高亮。
pub fn compare_words(
    text1: &str,
    text2: &str,
    policy: ComparisonPolicy,
) -> Result<Vec<DiffFragment>, DiffAlgoError> {
    check_too_big(text1, text2)?;
    let s1 = normalize(text1, policy);
    let s2 = normalize(text2, policy);
    let diff = TextDiff::from_words(s1.as_str(), s2.as_str());
    Ok(build_diff_fragments(&diff))
}

/// 字符级 Diff（对应 Rebased `compareChars(text1, text2, policy, indicator)`）。
///
/// 输入两个文本，返回字符级 fragments。
pub fn compare_chars(
    text1: &str,
    text2: &str,
    policy: ComparisonPolicy,
) -> Result<Vec<DiffFragment>, DiffAlgoError> {
    check_too_big(text1, text2)?;
    let s1 = normalize(text1, policy);
    let s2 = normalize(text2, policy);
    let diff = TextDiff::from_chars(s1.as_str(), s2.as_str());
    Ok(build_diff_fragments(&diff))
}

/// 三方合并算法（对应 Rebased `compareLines(text1, text2, text3, policy, indicator)`）。
///
/// 复用现有 `git::diff3_blocks` LCS 锚点逻辑（迁移到 diff 模块），
/// 返回 `Vec<ThreeWayBlock>` 描述对齐块（context / conflict）。
pub fn compare_lines_three_way(
    base: &str,
    ours: &str,
    theirs: &str,
    policy: ComparisonPolicy,
) -> Result<Vec<ThreeWayBlock>, DiffAlgoError> {
    check_too_big(base, ours)?;
    check_too_big(base, theirs)?;
    let b = normalize_lines(base, policy);
    let o = normalize_lines(ours, policy);
    let t = normalize_lines(theirs, policy);
    Ok(diff3_blocks(&b, &o, &t))
}

/// 三方合并块（context 或 conflict）。
///
/// 对应现有 `model::ConflictBlock`，但本模块作为算法输出独立定义，
/// `DiffManager` 调用方负责转换为 `model::ConflictBlock` 序列化。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ThreeWayBlock {
    pub block_type: ThreeWayBlockType,
    pub base: Vec<String>,
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
    /// P0-A：context 块的实际生效侧（conflict 块为 None）。
    ///
    /// 修复前 context 判定只保留 "是否单侧修改" 的布尔信息，下游无法得知
    /// 究竟是 ours 还是 theirs 改的，导致重建文件时一律取 ours 而丢弃 theirs 的修改。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_side: Option<ThreeWaySide>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreeWayBlockType {
    Context,
    Conflict,
}

/// P0-A：context 块中实际生效的一侧。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreeWaySide {
    /// 三侧相同，或双方改成相同内容
    Both,
    /// 仅 ours 修改（theirs == base）
    Ours,
    /// 仅 theirs 修改（ours == base）
    Theirs,
}

/// 检查文件过大，超过阈值返回 `DiffTooBigException`。
fn check_too_big(text1: &str, text2: &str) -> Result<(), DiffAlgoError> {
    let lines1 = text1.lines().count();
    let lines2 = text2.lines().count();
    check_total_lines_too_big(lines1.max(lines2))
}

/// 按**总行数**检查是否超过阈值（P0-3：DiffManager 用它判断整体文件大小，
/// 而不是对单行文本调用 `compare_words` 时的 `lines().count()==1`）。
pub fn check_total_lines_too_big(total_lines: usize) -> Result<(), DiffAlgoError> {
    if total_lines > DIFF_TOO_BIG_LINE_THRESHOLD {
        Err(DiffAlgoError::TooBig(DiffTooBigException {
            threshold: DIFF_TOO_BIG_LINE_THRESHOLD,
            actual: total_lines,
        }))
    } else {
        Ok(())
    }
}

/// 按 ComparisonPolicy 归一化文本（行级 / word / char 共用）。
///
/// P1-3：Default / TrimWhitespaces 模式下统一消除 `\r`，避免 CRLF 与 LF
/// 混用时整文件被判为全变更。
fn normalize(text: &str, policy: ComparisonPolicy) -> String {
    match policy {
        ComparisonPolicy::Default => strip_cr(text),
        ComparisonPolicy::TrimWhitespaces => text
            .lines()
            .map(|l| l.trim())
            .collect::<Vec<_>>()
            .join("\n"),
        ComparisonPolicy::IgnoreWhitespaces => {
            text.chars().filter(|c| !c.is_whitespace()).collect()
        }
    }
}

/// 按行切分并归一化（行级 diff 使用）。
fn normalize_lines(text: &str, policy: ComparisonPolicy) -> Vec<String> {
    match policy {
        ComparisonPolicy::Default => text.lines().map(strip_cr).collect(),
        ComparisonPolicy::TrimWhitespaces => text.lines().map(|l| l.trim().to_string()).collect(),
        ComparisonPolicy::IgnoreWhitespaces => text
            .lines()
            .map(|l| l.chars().filter(|c| !c.is_whitespace()).collect())
            .collect(),
    }
}

/// 去掉行尾 `\r`（CRLF → LF 归一化）。
fn strip_cr(line: &str) -> String {
    line.trim_end_matches('\r').to_string()
}

/// 从 `similar::TextDiff`（行级）构建 `Vec<LineFragment>`。
///
/// similar 的 `ops()` 返回 `Vec<DiffOp>`，每个 op 标识 Equal / Delete / Insert / Replace 区间。
/// 我们遍历 ops，按 Equal/Insert/Delete 推算 text1/text2 的行偏移。
fn build_line_fragments<'a, T: DiffableStr + ?Sized>(
    diff: &TextDiff<'a, 'a, 'a, T>,
) -> Vec<LineFragment> {
    let mut fragments = Vec::new();
    let mut l1 = 0usize;
    let mut l2 = 0usize;
    let mut cur_frag: Option<LineFragment> = None;
    for op in diff.ops() {
        for change in diff.iter_changes(op) {
            match change.tag() {
                ChangeTag::Equal => {
                    if let Some(f) = cur_frag.take() {
                        fragments.push(f);
                    }
                    l1 += 1;
                    l2 += 1;
                }
                ChangeTag::Delete => {
                    if cur_frag.is_none() {
                        cur_frag = Some(LineFragment {
                            start1: l1,
                            end1: l1,
                            start2: l2,
                            end2: l2,
                            inner_fragments: Vec::new(),
                        });
                    }
                    if let Some(f) = cur_frag.as_mut() {
                        f.end1 = l1 + 1;
                    }
                    l1 += 1;
                }
                ChangeTag::Insert => {
                    if cur_frag.is_none() {
                        cur_frag = Some(LineFragment {
                            start1: l1,
                            end1: l1,
                            start2: l2,
                            end2: l2,
                            inner_fragments: Vec::new(),
                        });
                    }
                    if let Some(f) = cur_frag.as_mut() {
                        f.end2 = l2 + 1;
                    }
                    l2 += 1;
                }
            }
        }
    }
    if let Some(f) = cur_frag {
        fragments.push(f);
    }
    fragments
}

/// 从 `similar::TextDiff`（word / char 级）构建 `Vec<DiffFragment>`。
fn build_diff_fragments<'a, T: DiffableStr + ?Sized>(
    diff: &TextDiff<'a, 'a, 'a, T>,
) -> Vec<DiffFragment> {
    let mut fragments = Vec::new();
    let mut o1 = 0usize;
    let mut o2 = 0usize;
    let mut cur: Option<DiffFragment> = None;
    for op in diff.ops() {
        for change in diff.iter_changes(op) {
            match change.tag() {
                ChangeTag::Equal => {
                    if let Some(f) = cur.take() {
                        fragments.push(f);
                    }
                    let len = change.value().as_bytes().len();
                    o1 += len;
                    o2 += len;
                }
                ChangeTag::Delete => {
                    if cur.is_none() {
                        cur = Some(DiffFragment {
                            start_offset1: o1,
                            end_offset1: o1,
                            start_offset2: o2,
                            end_offset2: o2,
                        });
                    }
                    let len = change.value().as_bytes().len();
                    if let Some(f) = cur.as_mut() {
                        f.end_offset1 = o1 + len;
                        f.end_offset2 = o2;
                    }
                    o1 += len;
                }
                ChangeTag::Insert => {
                    if cur.is_none() {
                        cur = Some(DiffFragment {
                            start_offset1: o1,
                            end_offset1: o1,
                            start_offset2: o2,
                            end_offset2: o2,
                        });
                    }
                    let len = change.value().as_bytes().len();
                    if let Some(f) = cur.as_mut() {
                        f.end_offset1 = o1;
                        f.end_offset2 = o2 + len;
                    }
                    o2 += len;
                }
            }
        }
    }
    if let Some(f) = cur {
        fragments.push(f);
    }
    fragments
}

/// 三方合并 LCS 锚点算法（迁移自 `git::diff3_blocks`，对齐 Rebased `ByLine.compare` 三方版本）。
///
/// 输入 base / ours / theirs 三侧行列表，返回 `Vec<ThreeWayBlock>`。
/// `context` 块三侧内容相同；`conflict` 块任一侧不同。
pub fn diff3_blocks(base: &[String], ours: &[String], theirs: &[String]) -> Vec<ThreeWayBlock> {
    let m_ours = lcs_matches(base, ours);
    let m_theirs = lcs_matches(base, theirs);

    use std::collections::HashSet;
    let base_ours: HashSet<usize> = m_ours.iter().map(|(b, _)| *b).collect();
    let base_theirs: HashSet<usize> = m_theirs.iter().map(|(b, _)| *b).collect();
    let mut anchors: Vec<usize> = base_ours.intersection(&base_theirs).copied().collect();
    anchors.sort();

    let mut blocks = Vec::new();
    let mut b_idx = 0usize;
    let mut o_idx = 0usize;
    let mut t_idx = 0usize;

    for &anchor in &anchors {
        let o_anchor = m_ours.iter().find(|(b, _)| *b == anchor).map(|(_, o)| *o);
        let t_anchor = m_theirs.iter().find(|(b, _)| *b == anchor).map(|(_, t)| *t);
        let (Some(o_anchor), Some(t_anchor)) = (o_anchor, t_anchor) else {
            continue;
        };

        // Flush region before this anchor.
        flush_region(
            b_idx,
            anchor,
            o_idx,
            o_anchor,
            t_idx,
            t_anchor,
            base,
            ours,
            theirs,
            &mut blocks,
        );

        // Anchor line itself: emit as single-line context block.
        // LCS 锚点保证三侧该行完全相同 → resolution_side = Both。
        blocks.push(ThreeWayBlock {
            block_type: ThreeWayBlockType::Context,
            base: vec![base[anchor].clone()],
            ours: vec![ours[o_anchor].clone()],
            theirs: vec![theirs[t_anchor].clone()],
            resolution_side: Some(ThreeWaySide::Both),
        });

        b_idx = anchor + 1;
        o_idx = o_anchor + 1;
        t_idx = t_anchor + 1;
    }

    flush_region(
        b_idx,
        base.len(),
        o_idx,
        ours.len(),
        t_idx,
        theirs.len(),
        base,
        ours,
        theirs,
        &mut blocks,
    );

    blocks
}

// 三路合并算法的内部落盘辅助：3 组 (start, end) 区间与 3 条切片一一对应，
// 归组反而模糊区间与切片的配对关系；仅单调用点。若未来再增参（如副作用标记），
// 应改为拆 RegionBounds 参数结构体并移除本 allow。
#[allow(clippy::too_many_arguments)]
fn flush_region(
    b_start: usize,
    b_end: usize,
    o_start: usize,
    o_end: usize,
    t_start: usize,
    t_end: usize,
    base: &[String],
    ours: &[String],
    theirs: &[String],
    blocks: &mut Vec<ThreeWayBlock>,
) {
    let b_slice: Vec<String> = base[b_start..b_end].to_vec();
    let o_slice: Vec<String> = ours[o_start..o_end].to_vec();
    let t_slice: Vec<String> = theirs[t_start..t_end].to_vec();
    if b_slice.is_empty() && o_slice.is_empty() && t_slice.is_empty() {
        return;
    }
    // Rebased diff3 语义：无冲突 = 三者完全相同 OR 只有一侧修改（ours 或 theirs 之一与 base 一致）OR ours == theirs。
    // 冲突 = ours 与 theirs 都与 base 不同且 ours != theirs。
    let base_unchanged_o = b_slice == o_slice;
    let base_unchanged_t = b_slice == t_slice;
    let both_sides_same = o_slice == t_slice;
    // P0-A：显式计算 context 块的「实际生效侧」，不能只记录 "是否单侧修改"。
    // 否则下游 reconstruct 无法区分 ours/theirs 谁改了，只能盲取 ours 而丢弃 theirs。
    let resolution_side = if base_unchanged_o && base_unchanged_t {
        // 三侧完全一致
        Some(ThreeWaySide::Both)
    } else if base_unchanged_t {
        // theirs == base，仅 ours 修改
        Some(ThreeWaySide::Ours)
    } else if base_unchanged_o {
        // ours == base，仅 theirs 修改
        Some(ThreeWaySide::Theirs)
    } else if both_sides_same {
        // 双方改成相同内容
        Some(ThreeWaySide::Both)
    } else {
        // 真冲突
        None
    };
    let block_type = if resolution_side.is_some() {
        ThreeWayBlockType::Context
    } else {
        ThreeWayBlockType::Conflict
    };
    blocks.push(ThreeWayBlock {
        block_type,
        base: b_slice,
        ours: o_slice,
        theirs: t_slice,
        resolution_side,
    });
}

/// LCS 匹配算法（P1-2：改用 `similar` 的 Myers 实现，O(n) 内存，
/// 替代原 O(n*m) DP 表——50000 行时原实现需 ~20GB 必然 OOM）。
///
/// 返回 `Vec<(base_idx, side_idx)>` 表示 base[idx] == side[side_idx] 的匹配对。
fn lcs_matches(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let a_refs: Vec<&str> = a.iter().map(String::as_str).collect();
    let b_refs: Vec<&str> = b.iter().map(String::as_str).collect();
    let diff = TextDiff::from_slices(&a_refs, &b_refs);
    let mut matches = Vec::new();
    for op in diff.ops() {
        if op.tag() == similar::DiffTag::Equal {
            let (old_range, new_range) = (op.old_range(), op.new_range());
            for k in 0..old_range.len() {
                matches.push((old_range.start + k, new_range.start + k));
            }
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_lines_no_change() {
        let fragments = compare_lines("a\nb", "a\nb", ComparisonPolicy::Default).unwrap();
        assert!(
            fragments.is_empty(),
            "no change should produce no fragments: {fragments:?}"
        );
    }

    #[test]
    fn compare_lines_single_line_change() {
        let fragments = compare_lines("a\nb\nc", "a\nB\nc", ComparisonPolicy::Default).unwrap();
        assert_eq!(fragments.len(), 1);
        let f = &fragments[0];
        assert_eq!(f.start1, 1);
        assert_eq!(f.end1, 2);
        assert_eq!(f.start2, 1);
        assert_eq!(f.end2, 2);
    }

    #[test]
    fn compare_lines_deletion() {
        let fragments = compare_lines("a\nb\nc\nd", "a\nc", ComparisonPolicy::Default).unwrap();
        // similar may emit a single Replace op covering lines [b, c, d] in text1 and [c] in text2,
        // OR multiple Delete/Insert fragments. Either way, the diff should be non-empty and reflect
        // that text1 has more lines than text2 in the changed region.
        assert!(
            !fragments.is_empty(),
            "Expected at least one fragment: {fragments:?}"
        );
        // Sum of (text1 lines - text2 lines) across all fragments should equal 2 (text1 has 2 extra lines).
        let total_diff: i64 = fragments
            .iter()
            .map(|f| (f.end1 - f.start1) as i64 - (f.end2 - f.start2) as i64)
            .sum();
        assert_eq!(
            total_diff, 2,
            "Expected text1 to have 2 more lines than text2: {fragments:?}"
        );
    }

    #[test]
    fn compare_lines_insertion() {
        let fragments = compare_lines("a\nc", "a\nb\nc", ComparisonPolicy::Default).unwrap();
        assert_eq!(fragments.len(), 1);
        let f = &fragments[0];
        assert_eq!(f.end1 - f.start1, 0); // 0 lines in text1
        assert_eq!(f.end2 - f.start2, 1); // 1 line inserted in text2
    }

    #[test]
    fn compare_words_word_added() {
        let fragments =
            compare_words("hello world", "hello world foo", ComparisonPolicy::Default).unwrap();
        assert!(!fragments.is_empty());
        let last = fragments.last().unwrap();
        // "foo" should be in text2 only, ending offset2 should be greater than start_offset2
        assert!(last.end_offset2 > last.start_offset2);
    }

    #[test]
    fn compare_words_word_changed() {
        let fragments =
            compare_words("foo bar baz", "foo baz baz", ComparisonPolicy::Default).unwrap();
        assert!(!fragments.is_empty());
    }

    #[test]
    fn compare_chars_single_char_change() {
        let fragments = compare_chars("abc", "axc", ComparisonPolicy::Default).unwrap();
        assert!(!fragments.is_empty());
        let f = &fragments[0];
        assert!(f.end_offset1 > f.start_offset1); // 'b' deleted from text1
        assert!(f.end_offset2 > f.start_offset2); // 'x' inserted in text2
    }

    #[test]
    fn compare_chars_no_change() {
        let fragments = compare_chars("abc", "abc", ComparisonPolicy::Default).unwrap();
        assert!(fragments.is_empty());
    }

    #[test]
    fn compare_lines_too_big_threshold() {
        let big = "a\n".repeat(DIFF_TOO_BIG_LINE_THRESHOLD + 1);
        let result = compare_lines(&big, "b", ComparisonPolicy::Default);
        assert!(matches!(result, Err(DiffAlgoError::TooBig(_))));
        if let Err(DiffAlgoError::TooBig(e)) = result {
            assert_eq!(e.threshold, DIFF_TOO_BIG_LINE_THRESHOLD);
            assert_eq!(e.actual, DIFF_TOO_BIG_LINE_THRESHOLD + 1);
        }
    }

    #[test]
    fn compare_lines_just_under_threshold() {
        let big = "a\n".repeat(DIFF_TOO_BIG_LINE_THRESHOLD);
        // Both texts below threshold (line count)
        let result = compare_lines(&big, &big, ComparisonPolicy::Default);
        assert!(result.is_ok());
    }

    #[test]
    fn comparison_policy_trim_whitespaces() {
        let fragments =
            compare_lines("a\n b \nc", "a\nb\nc", ComparisonPolicy::TrimWhitespaces).unwrap();
        assert!(
            fragments.is_empty(),
            "TrimWhitespaces should treat ' b ' as 'b'"
        );
    }

    #[test]
    fn comparison_policy_ignore_whitespaces() {
        let fragments =
            compare_lines("a\nb c\nd", "a\nbc\nd", ComparisonPolicy::IgnoreWhitespaces).unwrap();
        assert!(
            fragments.is_empty(),
            "IgnoreWhitespaces should treat 'b c' as 'bc'"
        );
    }

    /// P1-3：CRLF 与 LF 混用在 Default 模式下不应判为全变更。
    #[test]
    fn crlf_lf_not_treated_as_change_default_policy() {
        let fragments =
            compare_lines("a\r\nb\r\nc\r\n", "a\nb\nc\n", ComparisonPolicy::Default).unwrap();
        assert!(
            fragments.is_empty(),
            "CRLF vs LF 在 Default 模式应视为相同: {fragments:?}"
        );
    }

    /// P1-3：TrimWhitespaces 模式同样消除 CR。
    #[test]
    fn crlf_lf_not_treated_as_change_trim_policy() {
        let fragments =
            compare_lines("a\r\nb\r\n", "a\nb\n", ComparisonPolicy::TrimWhitespaces).unwrap();
        assert!(
            fragments.is_empty(),
            "CRLF vs LF 在 Trim 模式应视为相同: {fragments:?}"
        );
    }

    /// P1-2：lcs_matches 不再使用 O(n*m) DP 表，大输入不应 OOM（用 20000 行验证可完成）。
    #[test]
    fn lcs_matches_handles_large_input_without_oom() {
        let a: Vec<String> = (0..20000).map(|i| format!("line{i}")).collect();
        let mut b = a.clone();
        b[100] = "changed".to_string();
        let matches = lcs_matches(&a, &b);
        assert!(matches.len() > 19000, "应匹配绝大多数行: {}", matches.len());
    }

    /// P0-3：check_total_lines_too_big 按总行数判定。
    #[test]
    fn check_total_lines_threshold() {
        assert!(check_total_lines_too_big(DIFF_TOO_BIG_LINE_THRESHOLD).is_ok());
        assert!(check_total_lines_too_big(DIFF_TOO_BIG_LINE_THRESHOLD + 1).is_err());
    }

    #[test]
    fn three_way_conflict_both_modified_differently() {
        let base = vec!["line".to_string()];
        let ours = vec!["ours".to_string()];
        let theirs = vec!["theirs".to_string()];
        let blocks = diff3_blocks(&base, &ours, &theirs);
        assert!(blocks
            .iter()
            .any(|b| b.block_type == ThreeWayBlockType::Conflict));
    }

    #[test]
    fn three_way_no_conflict_ours_only_modified() {
        let base = vec!["line".to_string()];
        let ours = vec!["modified".to_string()];
        let theirs = vec!["line".to_string()];
        let blocks = diff3_blocks(&base, &ours, &theirs);
        // No conflict because theirs == base for that line
        assert!(
            blocks
                .iter()
                .all(|b| b.block_type == ThreeWayBlockType::Context)
                || blocks.is_empty(),
            "Expected no conflict when only ours modified: {blocks:?}"
        );
    }

    #[test]
    fn three_way_no_conflict_both_same_modification() {
        let base = vec!["line".to_string()];
        let ours = vec!["same".to_string()];
        let theirs = vec!["same".to_string()];
        let blocks = diff3_blocks(&base, &ours, &theirs);
        assert!(
            blocks
                .iter()
                .all(|b| b.block_type == ThreeWayBlockType::Context)
                || blocks.is_empty(),
            "Expected no conflict when both made same change: {blocks:?}"
        );
    }

    #[test]
    fn lcs_matches_basic() {
        let a = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let b = vec!["a".to_string(), "x".to_string(), "c".to_string()];
        let matches = lcs_matches(&a, &b);
        assert!(matches.contains(&(0, 0))); // 'a' matches
        assert!(matches.contains(&(2, 2))); // 'c' matches
    }

    #[test]
    fn diff3_blocks_empty_inputs() {
        let blocks = diff3_blocks(&[], &[], &[]);
        assert!(blocks.is_empty());
    }

    // ---- P0-A：context 块的 resolution_side 分支覆盖 ----

    /// 仅 ours 修改 → Context + Ours。
    #[test]
    fn three_way_only_ours_changed_side_is_ours() {
        let base = vec!["l1".to_string()];
        let ours = vec!["X".to_string()];
        let theirs = vec!["l1".to_string()];
        let blocks = diff3_blocks(&base, &ours, &theirs);
        assert_eq!(blocks.len(), 1, "应合并为单块: {blocks:?}");
        assert_eq!(blocks[0].block_type, ThreeWayBlockType::Context);
        assert_eq!(blocks[0].resolution_side, Some(ThreeWaySide::Ours));
        assert_eq!(blocks[0].ours, vec!["X".to_string()]);
        assert_eq!(blocks[0].theirs, vec!["l1".to_string()]);
    }

    /// 仅 theirs 修改 → Context + Theirs（P0-A 直接回归：theirs 内容必须可被识别）。
    #[test]
    fn three_way_only_theirs_changed_side_is_theirs() {
        let base = vec!["l1".to_string()];
        let ours = vec!["l1".to_string()];
        let theirs = vec!["Y".to_string()];
        let blocks = diff3_blocks(&base, &ours, &theirs);
        assert_eq!(blocks.len(), 1, "应合并为单块: {blocks:?}");
        assert_eq!(blocks[0].block_type, ThreeWayBlockType::Context);
        assert_eq!(blocks[0].resolution_side, Some(ThreeWaySide::Theirs));
        assert_eq!(blocks[0].theirs, vec!["Y".to_string()]);
    }

    /// 双方改成相同内容 → Context + Both。
    #[test]
    fn three_way_both_same_change_side_is_both() {
        let base = vec!["l1".to_string()];
        let ours = vec!["X".to_string()];
        let theirs = vec!["X".to_string()];
        let blocks = diff3_blocks(&base, &ours, &theirs);
        assert_eq!(blocks.len(), 1, "应合并为单块: {blocks:?}");
        assert_eq!(blocks[0].block_type, ThreeWayBlockType::Context);
        assert_eq!(blocks[0].resolution_side, Some(ThreeWaySide::Both));
    }

    /// 真冲突 → Conflict + None。
    #[test]
    fn three_way_true_conflict_side_is_none() {
        let base = vec!["l1".to_string()];
        let ours = vec!["X".to_string()];
        let theirs = vec!["Y".to_string()];
        let blocks = diff3_blocks(&base, &ours, &theirs);
        assert_eq!(blocks.len(), 1, "应合并为单块: {blocks:?}");
        assert_eq!(blocks[0].block_type, ThreeWayBlockType::Conflict);
        assert_eq!(blocks[0].resolution_side, None);
    }

    /// 三侧完全相同 → Context + Both。
    #[test]
    fn three_way_all_identical_side_is_both() {
        let base = vec!["l1".to_string()];
        let blocks = diff3_blocks(&base, &base, &base);
        assert_eq!(blocks.len(), 1, "应合并为单块: {blocks:?}");
        assert_eq!(blocks[0].block_type, ThreeWayBlockType::Context);
        assert_eq!(blocks[0].resolution_side, Some(ThreeWaySide::Both));
    }
}
