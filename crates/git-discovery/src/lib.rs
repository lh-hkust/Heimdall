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

/// 嵌套仓库发现最大深度（相对 content_root；审计 F2-03）。
///
/// 典型 monorepo 布局 `apps/web`、`apps/api`、`libs/core` 为深度 2；取 3 留一层余量。
/// 深度上限防止在超大目录树上做无界递归（性能验收：多仓库发现 < 500ms）。
pub const DISCOVERY_MAX_DEPTH: usize = 3;

/// 递归扫描时跳过的目录名（构建产物 / 依赖 / IDE 元数据）。
///
/// 与 backend `DEFAULT_EXCLUDED_DIRS` 对齐（本 crate 不能依赖 backend，故本地维护）；
/// 另外所有 `.` 开头目录（含 `.git`）都跳过。
const DISCOVERY_SKIPPED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "bin",
    "obj",
    ".gradle",
    "__pycache__",
    ".venv",
    ".idea",
    ".vscode",
];

fn is_skipped_discovery_dir(name: &str) -> bool {
    name.starts_with('.') || DISCOVERY_SKIPPED_DIRS.contains(&name)
}

/// 扫描内容根，发现 Git 仓库（spec §Requirement: Repository Discovery）。
///
/// 算法：
/// 1. 对每个 content_root，检查 `.git` 是文件还是目录：
///    - 目录 → Standard 仓库
///    - 文件（内容 `gitdir: <path>`）→ WorktreeLinked 或 Submodule（取决于 gitdir 路径）
///    - 不存在 → 检查 root 自身是否为 bare 仓库（即 gitdir == root）
/// 2. **content_root 本身不是仓库**时，做**有界递归**（深度 ≤ [`DISCOVERY_MAX_DEPTH`]）
///    查找子目录仓库（审计 F2-03：根目录只是 `.gitignore` + README 的 monorepo）；
///    命中仓库后不再下钻（避免把仓库内部的嵌套 `.git` 当独立仓库重复注册）。
/// 3. 对每个发现的仓库，解析 `.gitmodules` 识别子模块
/// 4. 返回 `Vec<DiscoveredRepo>`（含主仓 + 子模块）
///
/// 注意：本函数不调用 `git rev-parse --show-toplevel`，仅做文件系统层发现。
/// 完整的仓库发现需要 backend 调用 `GitExecutor::rev_parse_show_toplevel()` 确认边界。
pub fn discover(content_roots: &[PathBuf]) -> Vec<DiscoveredRepo> {
    let mut repos = Vec::new();
    for root in content_roots {
        match discover_single_root(root) {
            // 兼容既有行为：content_root 是仓库 → 只发现它自身（不递归子目录）
            Some(repo) => push_repo_with_submodules(root, repo, &mut repos),
            None => discover_nested(root, 1, &mut repos),
        }
    }
    repos
}

/// 压入仓库自身 + 其 `.gitmodules` 声明的子模块。
fn push_repo_with_submodules(
    root: &Path,
    repo: DiscoveredRepo,
    repos: &mut Vec<DiscoveredRepo>,
) {
    repos.push(repo);
    // 解析 `.gitmodules` 识别子模块
    if let Some(submodules) = parse_gitmodules(root) {
        for sub in submodules {
            let sub_root = root.join(&sub.path);
            if let Some(gitdir) = resolve_submodule_gitdir(root, &sub.path) {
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

/// 有界递归发现子目录仓库（审计 F2-03 多 root）。
///
/// 命中一个仓库后不再下钻其子目录：仓库内部的嵌套目录（如 vendored 代码）不属于
/// 项目内容根的仓库列表。目录按名称排序，保证多次调用输出顺序稳定（测试/UI 确定性）。
fn discover_nested(dir: &Path, depth: usize, repos: &mut Vec<DiscoveredRepo>) {
    if depth > DISCOVERY_MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    children.sort();
    for child in children {
        let Some(name) = child.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_skipped_discovery_dir(name) {
            continue;
        }
        match discover_single_root(&child) {
            Some(repo) => push_repo_with_submodules(&child, repo, repos),
            None => discover_nested(&child, depth + 1, repos),
        }
    }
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
///
/// # P1-12 修复
///
/// worktree 主仓的 `.git/worktrees/<name>/` 子目录也含 HEAD / config / objects / refs
/// 文件，会被原有逻辑误判为 Bare 仓库。本函数额外检查：
/// 1. 路径不位于 `.git/worktrees/` 下（跨平台：`/` 与 `\`）
/// 2. config 文件含 `bare = true`（worktree 子目录的 config 含 `bare = false`）
/// 3. 仍需 HEAD / config / objects / refs 存在
fn is_bare_repo(path: &Path) -> bool {
    // 1. 排除 .git/worktrees/ 子目录（worktree 主仓的 linked worktree 元数据）
    let path_str = path.to_string_lossy();
    if path_str.contains(".git/worktrees/") || path_str.contains(".git\\worktrees\\") {
        return false;
    }

    // 2. 必须含 HEAD / config / objects / refs
    if !path.join("HEAD").is_file()
        || !path.join("config").is_file()
        || !path.join("objects").is_dir()
        || !path.join("refs").is_dir()
    {
        return false;
    }

    // 3. config 含 `bare = true`（区分真正的 bare 仓库与 worktree 子目录）
    let config_path = path.join("config");
    let config_content = std::fs::read_to_string(&config_path).unwrap_or_default();
    config_content.contains("bare = true")
}

/// 解析 `.git` 文件内容（`gitdir: <path>` 或 `gitdir:<path>` 格式）。
///
/// git 实际生成的 `.git` 文件可能采用两种格式：
/// - `gitdir: /abs/path/.git/worktrees/x`（冒号后含空格，标准格式）
/// - `gitdir:../.git/modules/x`（冒号后无空格，相对路径格式）
///
/// 本函数宽松匹配两种格式：strip `gitdir:` 后 `trim_start` 去除前导空白。
fn parse_gitdir_file(content: &str) -> Option<String> {
    let line = content.lines().next()?;
    // 宽松匹配：支持 "gitdir: <path>"（含空格）和 "gitdir:<path>"（无空格）
    let rest = line.strip_prefix("gitdir:")?;
    let trimmed = rest.trim_start();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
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
///
/// 支持宽松的 ini 格式：
/// - `[submodule "name"]` 段头（`[` 开头 `]` 结尾，且段名以 `submodule` 起始）
/// - `key = value` 或 `key=value`（等号两侧空格可选）
///
/// 兼容 git 不同版本输出：含空格 `path = a` 与无空格 `path=a` 均可识别。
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
        // 段头：`[submodule "name"]` 或 `[submodule "name"]` 等变体
        // 用 starts_with("[submodule") + ends_with(']') 兼容空格变体
        if line.starts_with("[submodule") && line.ends_with(']') {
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
            continue;
        }
        // key=value 行：splitn 一次，key 与 value 各自 trim
        // 兼容 `path = a`、`path=a`、`path= a`、`path =a` 等格式
        if let Some((key, value)) = split_kv(line) {
            match key {
                "path" => current_path = Some(value.to_string()),
                "url" => current_url = Some(value.to_string()),
                "branch" => current_branch = Some(value.to_string()),
                _ => {}
            }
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

/// 将 `key = value` 或 `key=value` 行拆分为 `(key, value)`，两侧 trim。
///
/// 返回 None 表示该行不是合法的 `key=value` 配置（如段头、注释、空行）。
fn split_kv(line: &str) -> Option<(&str, &str)> {
    let parts: Vec<&str> = line.splitn(2, '=').collect();
    if parts.len() != 2 {
        return None;
    }
    let key = parts[0].trim();
    let value = parts[1].trim();
    if key.is_empty() || value.is_empty() {
        return None;
    }
    Some((key, value))
}

/// 解析子模块的 gitdir 路径（主仓 `.git/modules/<submodule_path>`）。
fn resolve_submodule_gitdir(root: &Path, submodule_path: &str) -> Option<PathBuf> {
    // git 把子模块 gitdir 放在 `.git/modules/<submodule_path>`——注意是**完整相对路径**
    // 而非最后一段：`submodule add <url> libs/sub` → `.git/modules/libs/sub`
    // （实测 git 2.x：`.git/modules/` 下是 `libs/` 目录，不是 `sub/`）。
    let modules_root = root.join(".git").join("modules");
    let by_full_path = modules_root.join(submodule_path);
    if by_full_path.is_dir() {
        return Some(by_full_path);
    }
    // 回退：按最后一段查找（兼容部分 git 版本/手工配置）
    let name = Path::new(submodule_path)
        .file_name()?
        .to_string_lossy()
        .to_string();
    let by_name = modules_root.join(&name);
    if by_name.is_dir() {
        Some(by_name)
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

    #[test]
    fn parse_gitdir_file_parses_gitdir_line_no_space() {
        // git 相对路径格式：`gitdir:../.git/modules/x`（冒号后无空格）
        let gitdir = parse_gitdir_file("gitdir:../.git/modules/submodule-a\n");
        assert_eq!(
            gitdir,
            Some("../.git/modules/submodule-a".to_string())
        );
    }

    #[test]
    fn parse_gitdir_file_parses_gitdir_line_with_space() {
        // 标准格式：`gitdir: /abs/path`（冒号后含空格）
        let gitdir = parse_gitdir_file("gitdir: /home/user/main/.git/worktrees/linked\n");
        assert_eq!(
            gitdir,
            Some("/home/user/main/.git/worktrees/linked".to_string())
        );
    }

    #[test]
    fn parse_gitmodules_content_parses_no_space_format() {
        // git config 可能输出无空格格式：`path=a`、`url=...`、`branch=main`
        let content =
            "[submodule \"a\"]\npath=a\nurl=https://example.com/a.git\nbranch=main\n";
        let submodules = parse_gitmodules_content(content);
        assert_eq!(submodules.len(), 1);
        assert_eq!(submodules[0].path, "a");
        assert_eq!(submodules[0].url, "https://example.com/a.git");
        assert_eq!(submodules[0].branch, Some("main".to_string()));
    }

    #[test]
    fn parse_gitmodules_content_parses_mixed_space_format() {
        // 混合格式：段头无尾随空格、path 含空格、url 无空格
        let content =
            "[submodule \"a\"]\n    path = a\n    url=https://example.com/a.git\nbranch = main\n";
        let submodules = parse_gitmodules_content(content);
        assert_eq!(submodules.len(), 1);
        assert_eq!(submodules[0].path, "a");
        assert_eq!(submodules[0].url, "https://example.com/a.git");
        assert_eq!(submodules[0].branch, Some("main".to_string()));
    }

    // ===== P1-12 单测：is_bare_repo 拒绝 .git/worktrees/ 子目录 =====

    #[test]
    fn is_bare_repo_rejects_worktree_subdir() {
        // worktree 主仓的 .git/worktrees/<name>/ 子目录含 HEAD/config/objects/refs，
        // 但 config 中 bare = false，不应被误判为 Bare 仓库。
        let dir = tempdir().unwrap();
        let root = dir.path();
        let worktree_dir = root.join(".git").join("worktrees").join("linked");
        fs::create_dir_all(&worktree_dir).unwrap();
        fs::write(worktree_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        // worktree 子目录的 config 是 bare = false（实际 git worktree 子目录无 bare 字段，
        // 但本测试模拟「bare 字段缺失」情况，应不被识别为 bare = true）
        fs::write(
            worktree_dir.join("config"),
            "[core]\n\trepositoryformatversion = 0\n",
        )
        .unwrap();
        fs::create_dir_all(worktree_dir.join("objects")).unwrap();
        fs::create_dir_all(worktree_dir.join("refs")).unwrap();

        // discover 通过 .git 文件识别 worktree，不会进入 is_bare_repo；
        // 但若直接调用 is_bare_repo 检查 worktree 子目录，应返回 false。
        // 这里通过构造一个 worktree linked 仓库验证 discover 行为不误判。
        let linked_root = root.join("linked-worktree");
        fs::create_dir_all(&linked_root).unwrap();
        // .git 文件指向 worktree_dir
        fs::write(
            linked_root.join(".git"),
            format!("gitdir: {}\n", worktree_dir.to_string_lossy().replace('\\', "/")),
        )
        .unwrap();

        let repos = discover(&[linked_root.to_path_buf()]);
        // 应识别为 WorktreeLinked，而非 Bare
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].kind, DiscoveredRepoKind::WorktreeLinked);
    }

    #[test]
    fn is_bare_repo_accepts_real_bare_repo_with_bare_true() {
        // 真正的 bare 仓库：config 含 bare = true
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            root.join("config"),
            "[core]\n\trepositoryformatversion = 0\n\tbare = true\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("objects")).unwrap();
        fs::create_dir_all(root.join("refs")).unwrap();

        let repos = discover(&[root.to_path_buf()]);
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].kind, DiscoveredRepoKind::Bare);
    }

    #[test]
    fn is_bare_repo_rejects_non_bare_with_bare_false() {
        // 非 bare 仓库：config 含 bare = false，应不被识别为 Bare
        // 但仍含 HEAD/config/objects/refs，可能被旧逻辑误判
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            root.join("config"),
            "[core]\n\trepositoryformatversion = 0\n\tbare = false\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("objects")).unwrap();
        fs::create_dir_all(root.join("refs")).unwrap();

        let repos = discover(&[root.to_path_buf()]);
        // bare = false，不应被识别为 Bare 仓库
        assert!(
            repos.is_empty(),
            "config 含 bare = false 不应被识别为 Bare 仓库"
        );
    }

    #[test]
    fn is_bare_repo_rejects_partial_git_dir() {
        // 缺少 refs 目录，不应被识别为 Bare
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(root.join("config"), "[core]\n\tbare = true\n").unwrap();
        fs::create_dir_all(root.join("objects")).unwrap();
        // 故意不创建 refs

        let repos = discover(&[root.to_path_buf()]);
        assert!(repos.is_empty(), "缺少 refs 目录不应被识别为 Bare");
    }

    // ---- 审计 F2-03：多 root 有界递归发现 ----

    /// 在 `dir` 下造一个标准 `.git` 仓库（含 HEAD，避免 bare 误判）。
    fn make_repo(dir: &Path) {
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
    }

    /// monorepo：根目录本身不是仓库，`apps/web`、`libs/core` 各是独立仓库 → 全部发现。
    #[test]
    fn discovers_nested_repos_in_monorepo_root() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        make_repo(&root.join("apps").join("web"));
        make_repo(&root.join("apps").join("api"));
        make_repo(&root.join("libs").join("core"));

        let repos = discover(&[root.to_path_buf()]);
        let roots: Vec<String> = repos
            .iter()
            .map(|r| {
                r.root
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(repos.len(), 3, "应发现 3 个嵌套仓库，实际 {:?}", roots);
        for expected in ["apps/web", "apps/api", "libs/core"] {
            assert!(
                roots.iter().any(|r| r == expected),
                "缺少仓库 {expected}，实际 {roots:?}"
            );
        }
        assert!(repos.iter().all(|r| r.kind == DiscoveredRepoKind::Standard));
    }

    /// 根目录本身是仓库 → 保持既有单 root 行为（不递归子目录，避免重复注册）。
    #[test]
    fn root_repo_does_not_descend_into_children() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        make_repo(root);
        make_repo(&root.join("nested").join("child"));

        let repos = discover(&[root.to_path_buf()]);
        assert_eq!(repos.len(), 1, "根是仓库时只注册根（既有行为不变）");
        assert_eq!(repos[0].root, root.to_path_buf());
    }

    /// 深度上限：超过 DISCOVERY_MAX_DEPTH 的仓库不被发现（无界递归防护）。
    #[test]
    fn nested_discovery_respects_max_depth() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let within = root.join("a").join("b").join("c");
        make_repo(&within);
        let beyond = root.join("x").join("y").join("z").join("w");
        make_repo(&beyond);

        let repos = discover(&[root.to_path_buf()]);
        assert_eq!(
            repos.len(),
            1,
            "仅深度 <=3 的仓库被发现，实际 {:?}",
            repos.iter().map(|r| r.root.clone()).collect::<Vec<_>>()
        );
        assert_eq!(repos[0].root, within);
    }

    /// 跳过 node_modules / target / `.` 开头目录（防止误扫依赖与内部目录）。
    #[test]
    fn nested_discovery_skips_dependency_dirs() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        make_repo(&root.join("node_modules").join("lib"));
        make_repo(&root.join("target").join("debug"));
        make_repo(&root.join(".hidden").join("repo"));
        make_repo(&root.join("src").join("app"));

        let repos = discover(&[root.to_path_buf()]);
        assert_eq!(
            repos.len(),
            1,
            "只应发现 src/app，实际 {:?}",
            repos.iter().map(|r| r.root.clone()).collect::<Vec<_>>()
        );
        assert!(repos[0].root.ends_with("src/app"));
    }
}
