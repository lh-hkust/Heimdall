//! 文件归属查询（ProjectFileIndex 等价）（T0: 3.1.2）
//!
//! 对齐 Rebased `ProjectFileIndex`（platform-core/README.md §3.2），
//! 判定文件是否在内容根内、是否被排除。
//!
//! 纯函数模块（D6），不引入服务容器/依赖注入。
//! 文件树 API 与 ProjectFileIndex 共用同一 is_excluded 逻辑，避免两套排除规则漂移。

use std::path::Path;

/// 判定文件是否在内容根内。
///
/// `base_path` 是项目根 canonical 路径，`file` 是待查询的文件绝对路径。
/// 返回 true 表示文件在内容根内（base_path 是 file 的前缀或 file 等于 base_path）。
#[allow(dead_code)]
pub fn is_in_content(base_path: &Path, file: &Path) -> bool {
    file.starts_with(base_path)
}

/// 判定文件是否被排除。
///
/// `excluded_folders` 是相对路径模式（如 `.git`）。
/// 判定规则：文件的相对路径（相对 base_path）等于任一 excluded_folder，或以任一 excluded_folder 为前缀时，视为被排除。
/// 例如：base_path=/repo，file=/repo/.git → 相对路径 `.git` 等于 `.git` → 被排除（目录本身）。
///       base_path=/repo，file=/repo/.git/config → 相对路径 `.git/config` 以 `.git/` 为前缀 → 被排除。
pub fn is_excluded(base_path: &Path, file: &Path, excluded_folders: &[String]) -> bool {
    let rel = file_relative_to(base_path, file);
    match rel {
        Some(rel_path) => excluded_folders.iter().any(|folder| {
            let folder_prefix = format!("{}/", folder);
            rel_path == *folder || rel_path.starts_with(&folder_prefix)
        }),
        None => false,
    }
}

/// 将绝对文件路径转换为相对 base_path 的相对路径（使用 `/` 分隔符）。
///
/// 返回 None 表示文件不在 base_path 下。
pub fn file_relative_to(base_path: &Path, file: &Path) -> Option<String> {
    let stripped = file.strip_prefix(base_path).ok()?;
    let s = stripped.to_string_lossy().replace('\\', "/");
    Some(s)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn test_is_in_content_inside() {
        let base = PathBuf::from("/home/user/my-repo");
        assert!(is_in_content(&base, &base.join("src/main.rs")));
        assert!(is_in_content(
            &base,
            &base.join("src").join("nested").join("file.rs")
        ));
    }

    #[test]
    fn test_is_in_content_outside() {
        let base = PathBuf::from("/home/user/my-repo");
        assert!(!is_in_content(
            &base,
            &PathBuf::from("/home/user/other/file.txt")
        ));
    }

    #[test]
    fn test_is_excluded_dot_git() {
        let base = PathBuf::from("/home/user/my-repo");
        let excluded = vec![".git".to_string()];
        assert!(is_excluded(
            &base,
            &base.join(".git").join("config"),
            &excluded
        ));
    }

    #[test]
    fn test_is_excluded_src_not_excluded() {
        let base = PathBuf::from("/home/user/my-repo");
        let excluded = vec![".git".to_string()];
        assert!(!is_excluded(
            &base,
            &base.join("src").join("main.rs"),
            &excluded
        ));
    }

    #[test]
    fn test_file_relative_to() {
        let base = PathBuf::from("/home/user/my-repo");
        assert_eq!(
            file_relative_to(&base, &base.join("src/main.rs")),
            Some("src/main.rs".to_string())
        );
        assert_eq!(
            file_relative_to(&base, &base.join(".git").join("config")),
            Some(".git/config".to_string())
        );
    }

    #[test]
    fn test_file_relative_to_outside() {
        let base = PathBuf::from("/home/user/my-repo");
        assert_eq!(
            file_relative_to(&base, &PathBuf::from("/home/user/other/file.txt")),
            None
        );
    }
}
