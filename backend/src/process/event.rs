//! 事件检测框架
//!
//! - [`EventDetector`] trait — 统一的事件检测接口，对齐 Rebased `GitLineEventDetector` /
//!   `GitSimpleEventDetector` / `GitMessageWithFilesDetector` 概念。
//! - [`ConflictDetector`] — 检测 `CONFLICT_SIGNALS`（合并 / stash / apply 冲突信号）。
//! - [`CONFLICT_SIGNALS`] — 冲突信号常量（从 `git.rs` 迁移）。

/// Substrings that indicate a merge/stash/apply conflict in git stderr.
/// Union of the signals historically checked in stash_pop / pull / merge.
pub(crate) const CONFLICT_SIGNALS: &[&str] = &[
    "CONFLICT",
    "conflict",
    "fix conflicts",
    "Merge conflict",
    "Automatic merge failed",
    "merge failed",
    "Index was not unstashed",
    "already exists",
    "would be overwritten",
    "Pull is not possible",
];

/// 事件检测器 trait：从 git stderr 检测特定事件。
///
/// 对齐 Rebased `GitLineEventDetector` / `GitSimpleEventDetector` /
/// `GitMessageWithFilesDetector` 概念，但简化为 Rust trait。
pub trait EventDetector {
    /// 检测 stderr 中是否包含冲突信号。
    /// 返回匹配的信号字符串，调用方可据此返回 409 CONFLICT。
    fn detect_conflict(stderr: &str) -> Option<&'static str>;
}

/// 冲突检测器：检测 `CONFLICT_SIGNALS` 中的信号。
pub struct ConflictDetector;

impl EventDetector for ConflictDetector {
    fn detect_conflict(stderr: &str) -> Option<&'static str> {
        CONFLICT_SIGNALS
            .iter()
            .copied()
            .find(|signal| stderr.contains(signal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_conflict_conlict_uppercase() {
        let stderr = "CONFLICT (content): Merge conflict in src/main.rs";
        assert_eq!(ConflictDetector::detect_conflict(stderr), Some("CONFLICT"));
    }

    #[test]
    fn detect_conflict_merge_conflict() {
        let stderr = "error: Automatic merge failed; fix conflicts and then commit the result.";
        // "conflict" appears in "conflicts" and is matched first in CONFLICT_SIGNALS
        let result = ConflictDetector::detect_conflict(stderr);
        assert!(result.is_some(), "should detect conflict signal");
        assert!(result == Some("conflict") || result == Some("Automatic merge failed"));
    }

    #[test]
    fn detect_conflict_would_be_overwritten() {
        let stderr = "error: Your local changes would be overwritten by checkout.";
        assert_eq!(
            ConflictDetector::detect_conflict(stderr),
            Some("would be overwritten")
        );
    }

    #[test]
    fn detect_conflict_no_signal() {
        let stderr = "On branch main\nnothing to commit, working tree clean";
        assert_eq!(ConflictDetector::detect_conflict(stderr), None);
    }

    #[test]
    fn detect_conflict_empty() {
        assert_eq!(ConflictDetector::detect_conflict(""), None);
    }

    #[test]
    fn detect_conflict_pull_not_possible() {
        let stderr = "Pull is not possible because you have unmerged files.";
        assert_eq!(
            ConflictDetector::detect_conflict(stderr),
            Some("Pull is not possible")
        );
    }
}
