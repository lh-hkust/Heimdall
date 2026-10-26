//! Git 仓库发现（git-repo-model change §Requirement: Repository Discovery）
//!
//! 对齐 Rebased `GitRepositoryDiscoverer` + `GitRootsDetector`（git4idea/README.md §2.1.2）。
//! 扫描项目内容根，识别 `.git` 目录、bare 仓库、linked worktree、子模块。
//!
//! ## 设计约束
//!
//! - **纯数据模型 + 解析函数**（spec §Crate 间依赖）：返回 plain data `DiscoveredRepo`，
//!   不直接构造 `GitRepository`；`git-repo` 的 `GitRepositoryManager::register_project`
//!   调用本 crate 的 `discover()` 拿到 `Vec<DiscoveredRepo>`，再构造 `GitRepository`。
//! - **依赖 git-remote / git-worktree** 的纯数据模型（`SubmoduleRef`、`GitWorktree`），
//!   不依赖 `git-repo`（避免循环依赖）。
//! - **零外部 git 命令调用**：本 crate 仅做文件系统检查与 `.gitmodules` 解析，
//!   `git rev-parse --show-toplevel` 等子进程调用由 `GitExecutor`（backend crate）负责。
//!   backend 通过调用 `discover()` + `GitExecutor::rev_parse_show_toplevel()` 组合完成
//!   完整的仓库发现，本 crate 提供「文件系统层」的发现逻辑（D9）。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 仓库种类（对齐 spec 数据模型 `RepoKind`）。
///
/// 注意：`RepoKind` 定义在 `git-repo` crate，但本 crate（`git-discovery`）需要返回
/// `DiscoveredRepo { kind: RepoKind }`。为避免循环依赖（`git-discovery` 不依赖 `git-repo`），
/// 本 crate 定义独立的 `DiscoveredRepoKind` 枚举，`git-repo` 通过 `From` 转换为自身的 `RepoKind`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveredRepoKind {
    /// 标准 `.git` 目录仓库
    Standard,
    /// bare 仓库（无工作树，仅 `.git` 内容）
    Bare,
    /// linked worktree（`.git` 是文件而非目录，指向主仓 `.git/worktrees/<name>`）
    WorktreeLinked,
    /// 子模块（`.git` 是文件指向主仓 `.git/modules/<name>`）
    Submodule,
}

/// 发现的仓库条目（plain data，由 `discover()` 返回）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredRepo {
    /// canonical 后的仓库根路径
    pub root: PathBuf,
    /// `.git` 目录或文件的绝对路径（bare 仓库与 root 相同；linked worktree 指向主仓 `.git/worktrees/<name>`）
    pub gitdir: PathBuf,
    /// 仓库种类
    pub kind: DiscoveredRepoKind,
    /// 子模块在父仓中的相对路径（仅 `kind == Submodule` 时为 Some）
    pub submodule_path: Option<String>,
}

/// 子模块引用（plain data，从 `.gitmodules` 解析）。
///
/// 注意：`SubmoduleRef` 在 `git-repo` crate 中作为 `GitRepository.submodules` 字段类型；
/// 本 crate 定义独立的 `DiscoveredSubmodule` 用于发现阶段，`git-repo` 通过 `From` 转换。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredSubmodule {
    /// 子模块在父仓中的相对路径（如 `submodule-a`）
    pub path: String,
    /// 子模块远程 URL
    pub url: String,
    /// 跟踪分支（如 `main`），无则 None
    pub branch: Option<String>,
}

/// 扫描内容根，发现 Git 仓库（spec §Requirement: Repository Discovery）。
///
/// 算法：
/// 1. 对每个 content_root，检查 `.git` 是文件还是目录：
///    - 目录 → Standard 仓库
///    - 文件（内容 `gitdir: <path>`）→ WorktreeLinked 或 Submodule（取决于 gitdir 路径）
///    - 不存在 → 检查 root 自身是否为 bare 仓库（即 gitdir == root）
/// 2. 对 Standard 仓库，解析 `.gitmodules` 识别子模块
/// 3. 返回 `Vec<DiscoveredRepo>`（含主仓 + 子模块）
///
/// 注意：本函数不调用 `git rev-parse --show-toplevel`，仅做文件系统层发现。
/// 完整的仓库发现需要 backend 调用 `GitExecutor::rev_parse_show_toplevel()` 确认边界。
pub fn discover(content_roots: &[PathBuf]) -> Vec<DiscoveredRepo> {
    let mut repos = Vec::new();
    for root in content_roots {
        if let Some(repo) = discover_single_root(root) {
            repos.push(repo);
        }
        // 解析 `.gitmodules` 识别子模块
        if let Some(submodules) = parse_gitmodules(root) {
            for sub in submodules {
                let sub_root = root.join(&sub.path);
                let sub_gitdir = resolve_submodule_gitdir(root, &sub.path);
                if let Some(gitdir) = sub_gitdir {
                    repos.push(DiscoveredRepo {
                        root: sub_root,
                        gitdir,
                        kind: DiscoveredRepoKind::Submodule,
                        submodule_path: Some(sub.path.clone()),
                    });
                }
            }
        }
    }
    repos
}

/// 发现单个 content_root 的 Git 仓库（不含子模块）。
fn discover_single_root(root: &Path) -> Option<DiscoveredRepo> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        // 标准 `.git` 目录仓库
        Some(DiscoveredRepo {
            root: root.to_path_buf(),
            gitdir: dot_git,
            kind: DiscoveredRepoKind::Standard,
            submodule_path: None,
        })
    } else if dot_git.is_file() {
        // `.git` 文件 → linked worktree 或 submodule（内容 `gitdir: <path>`）
        let content = std::fs::read_to_string(&dot_git).ok()?;
        let gitdir = parse_gitdir_file(&content)?;
        // 判断是 worktree 还是 submodule：worktree 的 gitdir 路径含 `/worktrees/`，
        // submodule 的 gitdir 路径含 `/modules/`
        let kind = if gitdir.contains("/worktrees/") || gitdir.contains("\\worktrees\\") {
            DiscoveredRepoKind::WorktreeLinked
        } else if gitdir.contains("/modules/") || gitdir.contains("\\modules\\") {
            DiscoveredRepoKind::Submodule
        } else {
            DiscoveredRepoKind::Standard
        };
        let gitdir_path = PathBuf::from(gitdir);
        Some(DiscoveredRepo {
            root: root.to_path_buf(),
            gitdir: gitdir_path,
            kind,
            submodule_path: None,
        })
    } else if is_bare_repo(root) {
        // bare 仓库：root 本身就是 gitdir，无工作树
        Some(DiscoveredRepo {
            root: root.to_path_buf(),
            gitdir: root.to_path_buf(),
            kind: DiscoveredRepoKind::Bare,
            submodule_path: None,
        })
    } else {
        None
    }
}

/// 检查路径是否为 bare 仓库（无 `.git`，但含 HEAD / config / objects / refs）。
fn is_bare_repo(path: &Path) -> bool {
    path.join("HEAD").is_file()
        && path.join("config").is_file()
        && path.join("objects").is_dir()
        && path.join("refs").is_dir()
}

/// 解析 `.git` 文件内容（`gitdir: <path>` 格式）。
fn parse_gitdir_file(content: &str) -> Option<String> {
    let line = content.lines().next()?;
    line.strip_prefix("gitdir: ").map(|s| s.to_string())
}

/// 解析 `.gitmodules` 文件，返回子模块列表。
///
/// # 输入格式
///
/// ```ini
/// [submodule "submodule-a"]
///     path = submodule-a
///     url = https://github.com/user/submodule-a.git
///     branch = main
/// ```
pub fn parse_gitmodules(root: &Path) -> Option<Vec<DiscoveredSubmodule>> {
    let gitmodules_path = root.join(".gitmodules");
    let content = std::fs::read_to_string(&gitmodules_path).ok()?;
    Some(parse_gitmodules_content(&content))
}

/// 解析 `.gitmodules` 文件内容字符串。
pub fn parse_gitmodules_content(content: &str) -> Vec<DiscoveredSubmodule> {
    let mut submodules = Vec::new();
    let mut current_path: Option<String> = None;
    let mut current_url: Option<String> = None;
    let mut current_branch: Option<String> = None;

    let flush = |path: &Option<String>,
                 url: &Option<String>,
                 branch: &Option<String>,
                 submodules: &mut Vec<DiscoveredSubmodule>| {
        if let (Some(p), Some(u)) = (path, url) {
            submodules.push(DiscoveredSubmodule {
                path: p.clone(),
                url: u.clone(),
                branch: branch.clone(),
            });
        }
    };

    for line in content.lines() {
        let line = line.trim();
        if line.starts_with("[submodule ") {
            // 新 submodule 段开始，flush 上一个
            flush(
                &current_path,
                &current_url,
                &current_branch,
                &mut submodules,
            );
            current_path = None;
            current_url = None;
            current_branch = None;
        } else if let Some(v) = line.strip_prefix("path = ") {
            current_path = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("url = ") {
            current_url = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("branch = ") {
            current_branch = Some(v.trim().to_string());
        }
    }
    // flush 最后一个
    flush(
        &current_path,
        &current_url,
        &current_branch,
        &mut submodules,
    );
    submodules
}

/// 解析子模块的 gitdir 路径（主仓 `.git/modules/<name>`）。
fn resolve_submodule_gitdir(root: &Path, submodule_path: &str) -> Option<PathBuf> {
    // 子模块名通常等于 submodule_path（最后一段）
    let name = Path::new(submodule_path)
        .file_name()?
        .to_string_lossy()
        .to_string();
    let gitdir = root.join(".git").join("modules").join(&name);
    if gitdir.is_dir() {
        Some(gitdir)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn discovers_standard_repo() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        // 创建 .git/HEAD 让 is_bare_repo 不误判
        fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let repos = discover(&[root.to_path_buf()]);
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].kind, DiscoveredRepoKind::Standard);
        assert_eq!(repos[0].root, root.to_path_buf());
        assert_eq!(repos[0].gitdir, root.join(".git"));
    }

    #[test]
    fn discovers_bare_repo() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        // bare 仓库：root 本身含 HEAD / config / objects / refs，无 .git
        fs::write(root.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(root.join("config"), "[core]\n\tbare = true\n").unwrap();
        fs::create_dir_all(root.join("objects")).unwrap();
        fs::create_dir_all(root.join("refs")).unwrap();

        let repos = discover(&[root.to_path_buf()]);
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].kind, DiscoveredRepoKind::Bare);
        assert_eq!(repos[0].root, root.to_path_buf());
        assert_eq!(repos[0].gitdir, root.to_path_buf());
    }

    #[test]
    fn discovers_worktree_linked() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        // .git 文件指向主仓 .git/worktrees/<name>
        fs::write(
            root.join(".git"),
            "gitdir: /home/user/main/.git/worktrees/linked\n",
        )
        .unwrap();

        let repos = discover(&[root.to_path_buf()]);
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].kind, DiscoveredRepoKind::WorktreeLinked);
    }

    #[test]
    fn discovers_submodule_via_gitdir_file() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        // .git 文件指向主仓 .git/modules/<name>
        fs::write(
            root.join(".git"),
            "gitdir: /home/user/parent/.git/modules/submodule-a\n",
        )
        .unwrap();

        let repos = discover(&[root.to_path_buf()]);
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].kind, DiscoveredRepoKind::Submodule);
    }

    #[test]
    fn discovers_submodule_via_gitmodules() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        // .gitmodules 配置子模块
        fs::write(
            root.join(".gitmodules"),
            "[submodule \"submodule-a\"]\n    path = submodule-a\n    url = https://github.com/user/submodule-a.git\n    branch = main\n",
        )
        .unwrap();
        // 创建子模块目录与 .git/modules/<name>
        fs::create_dir_all(root.join("submodule-a")).unwrap();
        fs::create_dir_all(root.join(".git").join("modules").join("submodule-a")).unwrap();

        let repos = discover(&[root.to_path_buf()]);
        assert_eq!(repos.len(), 2); // 主仓 + 子模块
        let sub = repos
            .iter()
            .find(|r| r.kind == DiscoveredRepoKind::Submodule)
            .expect("submodule not found");
        assert_eq!(sub.submodule_path, Some("submodule-a".to_string()));
    }

    #[test]
    fn returns_empty_for_non_git_directory() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        // 无 .git 目录或文件，无 bare 仓库特征
        let repos = discover(&[root.to_path_buf()]);
        assert!(repos.is_empty());
    }

    #[test]
    fn discovers_multiple_content_roots() {
        let dir1 = tempdir().unwrap();
        let dir2 = tempdir().unwrap();
        fs::create_dir_all(dir1.path().join(".git")).unwrap();
        fs::write(dir1.path().join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::create_dir_all(dir2.path().join(".git")).unwrap();
        fs::write(dir2.path().join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let repos = discover(&[dir1.path().to_path_buf(), dir2.path().to_path_buf()]);
        assert_eq!(repos.len(), 2);
    }

    #[test]
    fn parse_gitmodules_content_parses_single_submodule() {
        let content = "[submodule \"submodule-a\"]\n    path = submodule-a\n    url = https://github.com/user/submodule-a.git\n    branch = main\n";
        let submodules = parse_gitmodules_content(content);
        assert_eq!(submodules.len(), 1);
        assert_eq!(submodules[0].path, "submodule-a");
        assert_eq!(
            submodules[0].url,
            "https://github.com/user/submodule-a.git"
        );
        assert_eq!(submodules[0].branch, Some("main".to_string()));
    }

    #[test]
    fn parse_gitmodules_content_parses_multiple_submodules() {
        let content = "[submodule \"a\"]\n    path = a\n    url = https://example.com/a.git\n[submodule \"b\"]\n    path = b\n    url = https://example.com/b.git\n";
        let submodules = parse_gitmodules_content(content);
        assert_eq!(submodules.len(), 2);
    }

    #[test]
    fn parse_gitmodules_content_handles_no_branch() {
        let content = "[submodule \"a\"]\n    path = a\n    url = https://example.com/a.git\n";
        let submodules = parse_gitmodules_content(content);
        assert_eq!(submodules.len(), 1);
        assert_eq!(submodules[0].branch, None);
    }

    #[test]
    fn parse_gitdir_file_parses_gitdir_line() {
        let gitdir = parse_gitdir_file("gitdir: /home/user/main/.git/worktrees/linked\n");
        assert_eq!(
            gitdir,
            Some("/home/user/main/.git/worktrees/linked".to_string())
        );
    }

    #[test]
    fn parse_gitdir_file_returns_none_for_invalid_format() {
        assert!(parse_gitdir_file("invalid content").is_none());
        assert!(parse_gitdir_file("").is_none());
    }
}
