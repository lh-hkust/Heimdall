//! 示例项目管理 — 为 Git 教程动态创建和还原示例项目状态。
//!
//! 对齐 Rebased `GitProjectUtil.createRemoteProject` / `restoreGitLessonsFiles`。
//! 架构决策：动态生成示例项目（git init + 提交预设文件），而非使用预设模板分支。
//!
//! 示例项目内容（简化版 puss_in_boots）：
//! - README.md：项目说明
//! - main.txt：包含颜色值的文本文件（用于课程中修改）
//! - config.yml：配置文件（用于 commit/rebase 课程操作）

use std::path::Path;

use crate::error::AppResult;
use crate::process::git_executor::SIMPLE_OP_TIMEOUT;
use crate::process::GitExecutor;

/// 示例项目文件内容。
const SAMPLE_README: &str =
    "# Puss in Boots\n\n这是一个 Git 教程示例项目。\n用于学习 Git 的基本操作。\n";

const SAMPLE_MAIN: &str =
    "Puss in Boots\n==============\n\nEye color: green\nBoot color: black\nHat color: red\n";

const SAMPLE_CONFIG: &str =
    "# Puss in Boots 配置\nname: \"Puss\"\neyes: green\nboots: black\nhat: red\n";

/// 示例项目文件列表。
pub fn sample_files() -> Vec<(&'static str, &'static str)> {
    vec![
        ("README.md", SAMPLE_README),
        ("main.txt", SAMPLE_MAIN),
        ("config.yml", SAMPLE_CONFIG),
    ]
}

/// 在指定路径创建示例 Git 仓库（git init + 提交预设文件）。
///
/// 如果路径已存在 git 仓库，则重置文件内容并重新提交。
pub async fn create_sample_repo(git_executor: &GitExecutor, repo_root: &Path) -> AppResult<()> {
    // 确保目录存在
    tokio::fs::create_dir_all(repo_root)
        .await
        .map_err(|e| crate::error::AppError::internal(format!("创建目录失败: {e}")))?;

    // 写入示例文件
    for (filename, content) in sample_files() {
        let file_path = repo_root.join(filename);
        tokio::fs::write(&file_path, content)
            .await
            .map_err(|e| crate::error::AppError::internal(format!("写入文件失败: {e}")))?;
    }

    // git init（如果还不是仓库）
    let git_dir = repo_root.join(".git");
    if !git_dir.exists() {
        git_executor
            .run_raw(repo_root, &["init"], None, SIMPLE_OP_TIMEOUT)
            .await?;
    }

    // git add -A
    git_executor
        .run_raw(repo_root, &["add", "-A"], None, SIMPLE_OP_TIMEOUT)
        .await?;

    // git commit（如果有变更）
    let _ = git_executor
        .run_raw(
            repo_root,
            &[
                "commit",
                "-m",
                "初始化示例项目（Git Features Trainer）",
                "--allow-empty",
            ],
            None,
            SIMPLE_OP_TIMEOUT,
        )
        .await;

    Ok(())
}

/// 检查 Git 可执行文件是否可用。
pub async fn check_git_available(git_executor: &GitExecutor) -> bool {
    git_executor
        .run_raw(
            std::path::Path::new("."),
            &["--version"],
            None,
            SIMPLE_OP_TIMEOUT,
        )
        .await
        .is_ok()
}
