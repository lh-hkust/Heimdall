//! 文件树构建（T0: 3.1.2）
//!
//! 对齐 Rebased「项目打开后的文件树构建」（platform-core/README.md §3.5）。
//! 裁剪 LocalFileSystem/VFS 抽象，直接用 std::fs 遍历；裁剪 ProjectViewPaneService 视图层（属 3.2.1）。
//!
//! - D4 lazy expansion：默认返回单层目录，子目录通过 path 参数按需展开
//! - D5 轻量 porcelain 解析：不复用 status_with_branch（含 binary 检测冗余），新增 git status --porcelain=v1 -z
//! - D10 条目数上限：单层遍历上限 1000，超出返回 truncated: true
//! - D11 symlink 跳过：不跟随不展开，避免循环
//! - D12 权限不足：子目录无权限跳过，根目录无权限返回 403

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::project::file_index;
use crate::project::model::ContentRootInfo;

/// 文件树节点。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreeNode {
    /// 文件/目录名
    pub name: String,
    /// 相对项目根的相对路径（`/` 分隔，如 `src/main.rs`）
    pub path: String,
    /// 是否目录
    pub is_dir: bool,
    /// Git 状态标注：staged/unstaged/untracked/conflicted/clean/untracked-dir
    pub git_status: String,
}

/// 文件树响应。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreeResponse {
    /// 当前目录相对路径（`.` 表示根）
    pub path: String,
    /// 父目录相对路径（根目录为 null）
    pub parent: Option<String>,
    /// 目录条目列表
    pub entries: Vec<TreeNode>,
    /// 是否因条目数上限截断（D10）
    #[serde(default)]
    pub truncated: bool,
}

/// 单层遍历的条目数上限（D10）。
pub const MAX_ENTRIES: usize = 1000;

/// 收集阶段软上限：超过此值停止读取目录（R2 审查问题 3.3：防止 10 万+ 文件目录全量读入内存）。
/// 软上限 > MAX_ENTRIES，确保排序后截断仍保留足够条目。
const COLLECT_SOFT_LIMIT: usize = 5000;

/// Git 状态映射：从 `git status --porcelain=v1 -z` 输出解析路径到状态字符串。
///
/// 返回 (path → git_status) 映射，path 为相对仓库根的相对路径（`/` 分隔）。
/// 状态值：staged/unstaged/untracked/conflicted。
///
/// 轻量解析（D5）：仅 XY + path，不跑 binary 检测/分支解析/op_in_progress 检测。
///
/// porcelain v1 `-z` 格式（git-status 文档）：
/// - 普通条目：`XY<space>path\0`（XY 状态码 + 空格 + 路径 + NUL）
/// - rename/copy 条目：`XY<space>new\0old\0`（两个 NUL 分隔的路径，只取第一个）
/// - 路径含特殊字符时由 `core.quotePath` 决定是否引号转义
pub fn parse_porcelain_status(output: &[u8]) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let text = String::from_utf8_lossy(output);
    // 按 NUL 分隔；用索引遍历以便跳过 rename/copy 的第二个路径
    let parts: Vec<&str> = text.split('\0').collect();
    let mut i = 0;
    while i < parts.len() {
        let entry = parts[i];
        i += 1;
        if entry.len() < 3 {
            continue;
        }
        let xy = &entry[..2];
        // porcelain v1 -z：第 3 个字符是空格分隔符，路径从第 4 字符开始
        let path = &entry[3..];
        if path.is_empty() {
            continue;
        }
        let status = xy_to_status(xy);
        if status != "clean" {
            map.insert(path.replace('\\', "/"), status.to_string());
        }
        // rename (R) / copy (C) 条目：第二个 NUL 后是旧路径，跳过
        if xy.as_bytes().first() == Some(&b'R') || xy.as_bytes().first() == Some(&b'C') {
            if i < parts.len() {
                i += 1; // 跳过旧路径
            }
        }
    }
    map
}

/// 将 porcelain v1 的 XY 状态码转换为状态字符串。
///
/// porcelain v1 冲突状态：`UU`、`AA`、`DD`、`AU`、`UA`、`DU`、`UD`（至少一个 U，或 DD/AA/CC 双方删除/新增/复制）。
/// `C`（copy）与 `R`（rename）在 X 位置是 staged 操作，不是冲突。
fn xy_to_status(xy: &str) -> &'static str {
    let (x, y) = (xy.as_bytes().first().copied().unwrap_or(b' '), xy.as_bytes().get(1).copied().unwrap_or(b' '));
    // 冲突状态：任一位置为 U；或 DD（双方删除）；或 AA（双方新增，merge 双方 added 同一路径）；或 CC（双方复制）
    // —— 与 git.rs parse_status 的冲突判定保持一致（避免同一逻辑两处实现漂移）。
    if x == b'U'
        || y == b'U'
        || (x == b'D' && y == b'D')
        || (x == b'A' && y == b'A')
        || (x == b'C' && y == b'C')
    {
        return "conflicted";
    }
    // 未跟踪
    if x == b'?' && y == b'?' {
        return "untracked";
    }
    // 已暂存（index 有变更；含 R/C/A/D/M 在 X 位置）
    if x != b' ' && x != b'?' {
        return "staged";
    }
    // 未暂存（working tree 有变更）
    if y != b' ' && y != b'?' {
        return "unstaged";
    }
    "clean"
}

/// 判断目录节点是否含未跟踪内容（D5：untracked-dir）。
///
/// `untracked_paths` 是所有未跟踪文件的相对路径集合。
/// `dir_rel_path` 是目录的相对路径（如 `src`）。
/// 返回 true 表示该目录下有未跟踪文件。
pub fn dir_has_untracked(
    untracked_paths: &std::collections::HashSet<String>,
    dir_rel_path: &str,
) -> bool {
    let prefix = if dir_rel_path == "." || dir_rel_path.is_empty() {
        String::new()
    } else {
        format!("{}/", dir_rel_path)
    };
    untracked_paths.iter().any(|p| p.starts_with(&prefix))
}

/// 构建文件树响应（单层遍历）。
///
/// 参数：
/// - `base_path`：项目根 canonical 路径
/// - `content_roots`：内容根列表（用于排除判定）
/// - `sub_path`：相对项目根的子路径（`.` 表示根）
/// - `status_map`：git status 路径到状态的映射（Git 项目），空表示非 Git 项目
/// - `untracked_paths`：所有未跟踪文件路径集合（用于目录节点 untracked-dir 判定）
pub fn build_tree(
    base_path: &Path,
    content_roots: &[ContentRootInfo],
    sub_path: &str,
    status_map: &std::collections::HashMap<String, String>,
    untracked_paths: &std::collections::HashSet<String>,
) -> AppResult<TreeResponse> {
    // 解析子路径：空或 "." 表示根
    let rel = if sub_path.is_empty() || sub_path == "." {
        String::new()
    } else {
        sub_path.replace('\\', "/")
    };

    // 检查子路径是否在内容根内（路径穿越防护由调用方 sanitize_path + ensure_within 处理）
    let target_dir = if rel.is_empty() {
        base_path.to_path_buf()
    } else {
        base_path.join(&rel)
    };

    if !target_dir.is_dir() {
        return Err(AppError::not_found("路径不存在"));
    }

    // 收集所有 excluded_folders（从所有 content_roots）
    let excluded_folders: Vec<String> = content_roots
        .iter()
        .flat_map(|cr| cr.excluded_folders.iter().cloned())
        .collect();

    // 读取目录条目
    let read = std::fs::read_dir(&target_dir).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            AppError::forbidden("无权限读取目录")
        } else {
            AppError::internal(format!("读取目录失败: {e}"))
        }
    })?;

    // 先收集全部条目再排序后截断（P2 审查问题 2.2.1：截断在排序前非确定）。
    // 收集阶段设软上限（COLLECT_SOFT_LIMIT），防止超大目录全量读入内存（R2 审查问题 3.3）。
    let mut entries: Vec<TreeNode> = Vec::new();
    let mut truncated = false;

    for entry in read.flatten() {
        // 软上限：超过后停止收集，标记 truncated
        if entries.len() >= COLLECT_SOFT_LIMIT {
            truncated = true;
            break;
        }

        let file_type = entry.file_type().ok();
        let is_dir = file_type.map(|t| t.is_dir()).unwrap_or(false);

        // D11: 跳过 symlink（不跟随不展开）
        let is_symlink = entry
            .file_type()
            .ok()
            .map(|t| t.is_symlink())
            .unwrap_or(false);
        if is_symlink {
            continue;
        }

        let name = entry.file_name().to_string_lossy().to_string();

        // 排除规则：检查该条目是否在 excluded_folders 中
        let entry_path = entry.path();
        if is_excluded_entry(base_path, &entry_path, &excluded_folders) {
            continue;
        }

        // 计算相对路径
        let rel_path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{}/{}", rel, name)
        };

        // 计算 git_status
        let git_status = if is_dir {
            // 目录节点：检查是否含未跟踪文件（D5）
            if dir_has_untracked(untracked_paths, &rel_path) {
                "untracked-dir".to_string()
            } else {
                "clean".to_string()
            }
        } else {
            // 文件节点：从 status_map 查找
            status_map.get(&rel_path).cloned().unwrap_or_else(|| "clean".to_string())
        };

        entries.push(TreeNode {
            name,
            path: rel_path,
            is_dir,
            git_status,
        });
    }

    // 排序：目录优先，然后按名称（不区分大小写）
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    // 排序后截断（D10 条目数上限；确定性：保留目录优先 + 名称序的前 N 项）
    if entries.len() > MAX_ENTRIES {
        entries.truncate(MAX_ENTRIES);
        truncated = true;
    }

    // 计算父目录：单层子路径（如 `src`）的父是 `.`（根）；多级子路径（如 `src/main`）的父是 `src`
    let parent = if rel.is_empty() {
        None
    } else {
        match Path::new(&rel).parent() {
            Some(pp) if pp.as_os_str().is_empty() => Some(".".to_string()),
            Some(pp) => Some(pp.to_string_lossy().to_string()),
            None => Some(".".to_string()),
        }
    };

    Ok(TreeResponse {
        path: if rel.is_empty() {
            ".".to_string()
        } else {
            rel
        },
        parent,
        entries,
        truncated,
    })
}

/// 检查条目是否被排除（复用 file_index::is_excluded 逻辑）。
fn is_excluded_entry(base_path: &Path, entry_path: &Path, excluded_folders: &[String]) -> bool {
    file_index::is_excluded(base_path, entry_path, excluded_folders)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_porcelain_normal() {
        // porcelain v1 状态码：XY（X=index，Y=worktree）
        // " M"（x=' '，y='M'）= unstaged modification
        // "M "（x='M'，y=' '）= staged modification（index 有变更）
        // "??" = untracked
        let out = b" M file.txt\x00?? new.txt\x00M  staged.txt\x00";
        let map = parse_porcelain_status(out);
        assert_eq!(map.get("file.txt").map(|s| s.as_str()), Some("unstaged"));
        assert_eq!(map.get("new.txt").map(|s| s.as_str()), Some("untracked"));
        assert_eq!(map.get("staged.txt").map(|s| s.as_str()), Some("staged"));
    }

    #[test]
    fn test_parse_porcelain_rename_skips_old_path() {
        // rename：R  new-name.txt\0old-name.txt\0 —— 只取新路径，不把 old 当独立条目
        let out = b"R  new-name.txt\x00old-name.txt\x00";
        let map = parse_porcelain_status(out);
        assert_eq!(map.get("new-name.txt").map(|s| s.as_str()), Some("staged"));
        assert!(!map.contains_key("old-name.txt"));
        assert!(!map.contains_key("-name.txt")); // 旧路径不应被误解析
    }

    #[test]
    fn test_parse_porcelain_copy_skips_old_path() {
        // copy：C  new-file.txt\0orig-file.txt\0
        let out = b"C  new-file.txt\x00orig-file.txt\x00";
        let map = parse_porcelain_status(out);
        assert_eq!(map.get("new-file.txt").map(|s| s.as_str()), Some("staged"));
        assert!(!map.contains_key("orig-file.txt"));
    }

    #[test]
    fn test_parse_porcelain_clean_entries_excluded() {
        // 已暂存且工作区一致：XY 前后均空格（如 "  " 不存在；这里用空格+空格不产生条目）
        let out = b"";
        let map = parse_porcelain_status(out);
        assert!(map.is_empty());
    }

    #[test]
    fn test_xy_to_status_conflict_u_variants() {
        // 冲突状态：任一位置为 U（UU/AU/UA/DU/UD）
        assert_eq!(xy_to_status("UU"), "conflicted");
        assert_eq!(xy_to_status("AU"), "conflicted");
        assert_eq!(xy_to_status("UA"), "conflicted");
        assert_eq!(xy_to_status("DU"), "conflicted");
        assert_eq!(xy_to_status("UD"), "conflicted");
    }

    #[test]
    fn test_xy_to_status_conflict_dd_aa_cc() {
        // DD（双方删除）、AA（双方新增）、CC（双方复制）都是冲突
        assert_eq!(xy_to_status("DD"), "conflicted");
        assert_eq!(xy_to_status("AA"), "conflicted");
        assert_eq!(xy_to_status("CC"), "conflicted");
    }

    #[test]
    fn test_xy_to_status_staged_vs_unstaged() {
        // X=index 状态，Y=worktree 状态
        assert_eq!(xy_to_status(" M"), "unstaged");
        assert_eq!(xy_to_status("M "), "staged");
        assert_eq!(xy_to_status("MM"), "staged"); // index 优先
        assert_eq!(xy_to_status("A "), "staged");
        assert_eq!(xy_to_status("D "), "staged");
        assert_eq!(xy_to_status("R "), "staged"); // rename 是 staged 操作
        assert_eq!(xy_to_status("??"), "untracked");
        assert_eq!(xy_to_status("  "), "clean");
    }

    #[test]
    fn test_parse_porcelain_conflict_entries() {
        // 冲突文件：UU 型（双方修改）与 AA 型（双方新增）
        let out = b"UU conflict.txt\x00AA both-added.txt\x00";
        let map = parse_porcelain_status(out);
        assert_eq!(map.get("conflict.txt").map(|s| s.as_str()), Some("conflicted"));
        assert_eq!(map.get("both-added.txt").map(|s| s.as_str()), Some("conflicted"));
    }

    #[test]
    fn test_dir_has_untracked() {
        let mut untracked = std::collections::HashSet::new();
        untracked.insert("src/new.rs".to_string());
        untracked.insert("README.md".to_string());
        assert!(dir_has_untracked(&untracked, "src"));
        assert!(!dir_has_untracked(&untracked, "docs"));
        // 根目录
        assert!(dir_has_untracked(&untracked, "."));
    }
}
