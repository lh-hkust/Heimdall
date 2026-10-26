//! 项目配置存储路径决策（T0: 3.2.4 配置中心化）
//!
//! 对齐 Rebased `NestedProjectStorePathManager` + `DotIdeaProjectStoreDescriptor`。
//! 核心职责：为给定项目根路径计算 `.idea` 等价目录的物理位置。
//!
//! 两种存储模式：
//! - 默认模式（store_in_project_root=true）：`dot_idea = project_root/.idea/`
//! - 配置中心化模式（store_in_project_root=false）：`dot_idea = config_dir/.idea/<project_key>/`
//!
//! `ProjectStoreDescriptor::new` 纯计算路径，不执行 I/O。
//! 目录创建延迟到首次写入配置文件时（用 `tokio::fs::create_dir_all`）。

use std::path::{Path, PathBuf};

/// `.idea` 目录名常量（对齐 Rebased `Project.DIRECTORY_STORE_FOLDER`）。
pub const DIRECTORY_STORE_FOLDER: &str = ".idea";

/// 项目配置存储描述符。
///
/// 核心字段 `dot_idea` 是 `.idea` 等价目录的物理路径，
/// 由 `NestedProjectStorePathManager::get_store_descriptor` 计算。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectStoreDescriptor {
    /// `.idea` 等价目录的物理路径。
    pub dot_idea: PathBuf,
}

impl ProjectStoreDescriptor {
    /// 计算项目配置存储路径（纯计算，无 I/O 副作用）。
    ///
    /// 参数：
    /// - `project_root`：项目根 canonicalize 后的绝对路径（由 open_project 保证）
    /// - `store_in_project_root`：是否存储到项目根目录（true=默认模式，false=配置中心化模式）
    /// - `config_dir`：全局配置目录路径（从 `AppConfig::config_dir()` 获取）
    ///
    /// 路径决策逻辑严格对齐 Rebased `DotIdeaProjectStoreDescriptor.dotIdea`：
    /// - 若 `store_in_project_root == true`：`dot_idea = project_root.join(".idea")`
    /// - 若 `store_in_project_root == false`：`dot_idea = config_dir.join(".idea").join(project_key(project_root))`
    pub fn new(project_root: &Path, store_in_project_root: bool, config_dir: &Path) -> Self {
        let dot_idea = if store_in_project_root {
            project_root.join(DIRECTORY_STORE_FOLDER)
        } else {
            let pk = crate::config::project_key(project_root);
            config_dir
                .join(DIRECTORY_STORE_FOLDER)
                .join(&pk)
        };
        Self { dot_idea }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn default_mode_dot_idea_is_project_root_idea() {
        let project_root = PathBuf::from("/home/user/projects/foo");
        let config_dir = PathBuf::from("/home/user/.heimdall");
        let desc = ProjectStoreDescriptor::new(&project_root, true, &config_dir);
        assert_eq!(desc.dot_idea, PathBuf::from("/home/user/projects/foo/.idea"));
    }

    #[test]
    fn centralized_mode_dot_idea_is_global_dir_subpath() {
        let project_root = PathBuf::from("/home/user/projects/foo");
        let config_dir = PathBuf::from("/home/user/.heimdall");
        let desc = ProjectStoreDescriptor::new(&project_root, false, &config_dir);
        assert_eq!(
            desc.dot_idea,
            PathBuf::from("/home/user/.heimdall/.idea/home/user/projects/foo")
        );
    }

    #[test]
    fn centralized_mode_windows_path() {
        let project_root = PathBuf::from(r"D:\dev\foo");
        let config_dir = PathBuf::from(r"C:\Users\user\.heimdall");
        let desc = ProjectStoreDescriptor::new(&project_root, false, &config_dir);
        assert_eq!(
            desc.dot_idea,
            PathBuf::from(r"C:\Users\user\.heimdall\.idea\D\dev\foo")
        );
    }

    #[test]
    fn new_does_not_execute_io() {
        // 纯计算：即使路径不存在也不报错
        let project_root = PathBuf::from("/nonexistent/path/project");
        let config_dir = PathBuf::from("/nonexistent/config");
        let desc = ProjectStoreDescriptor::new(&project_root, false, &config_dir);
        assert!(desc.dot_idea.starts_with("/nonexistent/config/.idea"));
    }

    #[test]
    fn default_mode_dot_idea_not_under_config_dir() {
        let project_root = PathBuf::from("/home/user/projects/foo");
        let config_dir = PathBuf::from("/home/user/.heimdall");
        let desc = ProjectStoreDescriptor::new(&project_root, true, &config_dir);
        assert!(!desc.dot_idea.starts_with(&config_dir), "默认模式 dot_idea 不应在 config_dir 下");
    }

    #[test]
    fn centralized_mode_dot_idea_under_config_dir() {
        let project_root = PathBuf::from("/home/user/projects/foo");
        let config_dir = PathBuf::from("/home/user/.heimdall");
        let desc = ProjectStoreDescriptor::new(&project_root, false, &config_dir);
        assert!(desc.dot_idea.starts_with(&config_dir), "中心化模式 dot_idea 应在 config_dir 下");
    }

    #[test]
    fn same_project_root_maps_to_same_dot_idea() {
        let project_root = PathBuf::from("/home/user/projects/foo");
        let config_dir = PathBuf::from("/home/user/.heimdall");
        let desc1 = ProjectStoreDescriptor::new(&project_root, false, &config_dir);
        let desc2 = ProjectStoreDescriptor::new(&project_root, false, &config_dir);
        assert_eq!(desc1.dot_idea, desc2.dot_idea, "同一项目根路径应映射到同一 dot_idea");
    }

    #[test]
    fn different_project_roots_map_to_different_dot_idea() {
        let config_dir = PathBuf::from("/home/user/.heimdall");
        let desc1 = ProjectStoreDescriptor::new(
            &PathBuf::from("/home/user/projects/foo"),
            false,
            &config_dir,
        );
        let desc2 = ProjectStoreDescriptor::new(
            &PathBuf::from("/home/user/projects/bar"),
            false,
            &config_dir,
        );
        assert_ne!(desc1.dot_idea, desc2.dot_idea, "不同项目根路径应映射到不同 dot_idea");
    }
}
