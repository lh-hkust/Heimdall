# Git 变更跟踪（Git Change Tracking）完整目标规格

## 概述

Git 变更跟踪是 Heimdall 阶段 2 VCS 平台抽象层的核心数据源（T0: 3.3.2），对齐 Rebased 项目 git4idea 插件的变更检测规格（`analysis/git4idea/commit-workflow.md` §2 变更检测与展示、§2.6 变更集管理、§2.16 变更处理、§2.28 索引与 Staging；`analysis/platform-vcs/README.md` VCS 平台 ChangeProvider 抽象）。它定义 `git status --porcelain` 解析器、`GitFileStatus` 数据模型、XY → `ChangeType` 分类、`ConflictType` 冲突识别、`ChangeListManager` 变更集合管理、Editor Gutter 行级状态标注、Staging Area 双路状态跟踪、刷新触发机制，替换 MVP 版分散在 `backend/src/git.rs::parse_status` / `backend/src/process/output.rs::GitStatusParser` / `backend/src/project/tree.rs::parse_porcelain_status` 三处的重复 porcelain 解析逻辑，统一为 `crates/git-changes/` 单一权威实现，为后续 3.4.3 提交工作流、3.4.9 文件历史与 Annotate 提供变更数据源。

Heimdall 仅支持 Git，故裁剪 IntelliJ 的多 VCS 抽象（`AbstractVcs` / `VcsRootChecker` 多态）、`VirtualFileManager` 平台适配、扩展点/服务容器复杂度，保留 `GitFileStatus` 数据模型 + XY 分类 + `ChangeListManager` 变更集合 + `LineStatusTracker` 行级状态跟踪能力，以 Rust workspace 单 crate 子模块模式组织。

## 架构

### Workspace 布局

```text
<repo-root>/
├── Cargo.toml                    # 既有：workspace 根（members 已含 backend + crates/git-repo 等）
│                                 # 修改：members 追加 "crates/git-changes"
├── backend/
│   ├── Cargo.toml                # 修改：新增 git-changes = { path = "../crates/git-changes" } 依赖
│   └── src/
│       ├── main.rs               # 不变（git-changes 通过 state.git_repo_manager 间接使用）
│       ├── state.rs               # 修改：AppState 新增 change_list_manager 字段
│       ├── api.rs                 # 修改：repo_status / get_tree_status_map 改为调用 crates/git-changes
│       ├── git.rs                 # 修改：删除 parse_status / run_porcelain_status，改为调用 crates/git-changes
│       ├── model.rs               # 修改：ChangeEntry.status: String → ChangeType（枚举，序列化为单字符）
│       ├── process/output.rs      # 修改：删除 GitStatusParser（dead code），OutputParser trait 保留
│       ├── project/tree.rs        # 修改：删除 parse_porcelain_status / xy_to_status，改为调用 crates/git-changes
│       └── locks.rs               # 不变（RepoGuard.cache 复用，crates/git-changes 不直接访问）
└── crates/                       # 既有 + 新增
    ├── git-repo/                 # 既有（3.3.1）
    ├── git-discovery/            # 既有（3.3.1）
    ├── git-remote/               # 既有（3.3.1）
    ├── git-worktree/             # 既有（3.3.1）
    └── git-changes/               # 新增（3.3.2，本 change）
        ├── Cargo.toml
        └── src/
            ├── lib.rs             # 公开 re-export
            ├── status.rs          # porcelain v1 -z 解析 + GitFileStatus + 版本兼容检测
            ├── change.rs          # Change + ChangeType + ConflictType + XY→ChangeType 分类 + 冲突识别
            ├── stage_tracker.rs   # GitStageTracker + RootState + 双路投影
            ├── line_status.rs     # LineStatusTracker 行级状态计算
            └── manager.rs         # ChangeListManager + LocalChangeList + ChangeProvider
```

### Crate 间依赖

```text
git-worktree ──┐
git-remote ────┼──> git-repo ──> git-changes ──> backend (heimdall-backend)
git-discovery ─┘        │              │
                        │              │
                        └─> (trait)    └─> (调用 backend GitExecutor via GitCommandRunner trait)
```

为避免循环依赖：
- `git-changes` 依赖 `git-repo`（复用 `GitRepository` / `GitCommandRunner` trait）。
- `git-changes` 不直接依赖 `backend`（会循环依赖：`backend` 依赖 `git-changes`）；`git-changes` 通过 `GitCommandRunner` trait 抽象调用 `GitExecutor`（`backend` 实现 `impl GitCommandRunner for GitExecutor`，已在 3.3.1 git-repo-model 中实现）。
- `git-changes` 通过 `GitCommandRunner::run_raw` 执行 `git status --porcelain=v1 -z -M --untracked-files=all`，返回 `Vec<u8>`，由 `status.rs::parse_status` 解析。

### 数据模型关系

```text
ChangeListManager (AppState 持有 Arc<ChangeListManager>)
  └── LocalChangeList (默认 changelist，单一实例)
        └── Change: Vec<Change>
              ├── file: FilePath                  # 仓库相对路径
              ├── before_revision: Option<String> # HEAD 版本（ADDED 时为 None）
              ├── after_revision: Option<String>  # 工作区版本（DELETED 时为 None）
              ├── change_type: ChangeType         # ADDED/MODIFIED/DELETED/RENAMED/COPIED/TYPE_CHANGED/MERGED_WITH_CONFLICTS
              └── conflict_type: Option<ConflictType> # 仅 MERGED_WITH_CONFLICTS 时填充

ChangeType (enum)
  ├── Added
  ├── Modified
  ├── Deleted
  ├── Renamed
  ├── Copied
  ├── TypeChanged
  └── MergedWithConflicts

ConflictType (enum)
  ├── Default
  ├── AddedAdded        # AA
  ├── DeletedModified   # DU/UD
  └── ModifiedDeleted   # UD/DU

GitFileStatus (单文件状态)
  ├── index: char          # X 位置（index/staged 状态）
  ├── work_tree: char      # Y 位置（worktree/unstaged 状态）
  ├── path: String         # 仓库相对路径（统一 / 分隔符）
  └── orig_path: Option<String> # rename/copy 时的源路径

GitStageTracker (项目级，AppState 持有)
  └── root_states: HashMap<RepoId, RootState>
        └── RootState
              ├── root: PathBuf
              ├── initialized: bool
              └── statuses: HashMap<String, GitFileStatus> # path → status

LineStatusTracker (每编辑器实例)
  ├── file_path: String
  ├── head_content: Vec<String>      # HEAD 版本行数组
  ├── local_content: Vec<String>     # 当前编辑器内容行数组
  └── line_ranges: Vec<LineRange>    # 行级状态范围（Added/Modified/Deleted + line numbers）
```

### 依赖关系

- **3.3.1 Git 仓库模型**：`ChangeListManager` 通过 `GitRepositoryManager` 获取 `GitRepository` 实体；`ChangeProvider` 调用 `GitCommandRunner` trait（由 `GitExecutor` 实现）执行 `git status`。
- **3.1.3 虚拟文件系统**：`ChangeListManager` 订阅 VFS notify 事件（`GitRepositoryManager` 已注册 `.git/` watcher），文件变化触发 dirty scope。
- **3.1.4 进程执行框架**：`ChangeProvider` 调用 `GitExecutor::run_raw` 执行 `git status --porcelain=v1 -z -M --untracked-files=all`。
- **3.1.5 凭证存储**：`git status` 不需要凭证（纯本地操作）。

### 生命周期

- **startup**：`AppState::new_with_config` 构造空的 `ChangeListManager::new()`。
- **项目打开**：`POST /api/projects` 调用 `change_list_manager.register_project(&project_info)` → 初始化 `GitStageTracker` 的 `RootState`（首次 `git status` 填充 `statuses`）。
- **变更检测**：`ChangeProvider::get_changes()` 调用 `git status --porcelain=v1 -z` → `parse_status` 解析为 `Vec<GitFileStatus>` → `classify_changes` 转为 `Vec<Change>` → 更新 `LocalChangeList.changes`。
- **刷新触发**：VFS notify 事件 + 关键 git 命令后 `mark_dirty` + 用户手动 Refresh（`GET /repos/:id/status?force=true`）三路触发 `ChangeProvider::get_changes()`；60s 定时兜底。
- **项目关闭**：`DELETE /api/projects/:id` 调用 `change_list_manager.unregister_project(&project_id)` → 移除 `RootState`。
- **shutdown**：`shutdown` 钩子清理所有 `ChangeListManager` 状态。

## Requirement: Porcelain Parser

`crates/git-changes/src/status.rs` 实现 `git status --porcelain=v1 -z` 输出的单一权威解析器，替换 MVP 三处重复实现。

### 命令构造

固定命令：`["status", "--porcelain=v1", "-z", "-M", "--untracked-files=all"]`（复用既有 `GitExecutor::run_raw`，超时 `SIMPLE_OP_TIMEOUT`=15s）。`-M` 启用 rename 检测（与既有 MVP 一致，不使用 `--no-renames`，避免 IDE 端重复实现 rename 检测）。`-z` NUL 分隔避免路径转义问题。`--untracked-files=all` 显示所有未跟踪文件（含子目录内）。

### porcelain v1 -z 行格式

- 普通条目：`XY<space>path\0`（XY 状态码 + 空格 + 路径 + NUL）
- rename/copy 条目：`XY<space>new\0old\0`（两个 NUL 分隔的路径，第一个是 new path，第二个是 old path）
- 路径含特殊字符时由 `core.quotePath` 决定是否引号转义；`-z` 模式下 git 不转义路径，直接 NUL 分隔。

### XY 字符集与含义

| 字符 | 含义 |
|---|---|
| ` `（空格） | 无变更 |
| `M` | 已修改 |
| `A` | 已添加 |
| `D` | 已删除 |
| `C` | 复制 |
| `R` | 重命名 |
| `T` | 类型变更 |
| `U` | 未合并（unmerged） |
| `!` | 被忽略（ignored，需 `--ignored=matching` 才显示） |
| `?` | 未跟踪（untracked） |

**X 表示 index/staged 状态，Y 表示 worktree/unstaged 状态**。

### Scenario: A2.1 porcelain v1 -z 普通条目解析

Given `git status --porcelain=v1 -z -M --untracked-files=all` 输出字节流 `M  src/main.rs\0A  src/new.rs\0 D src/deleted.rs\0` When `parse_status(&output)` 调用 Then 返回 `Vec<GitFileStatus>` 含 3 条：`{index:'M', work_tree:' ', path:"src/main.rs"}`、`{index:'A', work_tree:' ', path:"src/new.rs"}`、`{index:' ', work_tree:'D', path:"src/deleted.rs"}`

### Scenario: A2.2 porcelain v1 -z rename 条目解析

Given 输出 `R  src/new.rs\0src/old.rs\0` When `parse_status(&output)` 调用 Then 返回 1 条 `{index:'R', work_tree:' ', path:"src/new.rs", orig_path:Some("src/old.rs")}`，且跳过第二个 NUL 后的 `src/old.rs` 不作为独立条目

### Scenario: A2.3 porcelain v1 -z copy 条目解析

Given 输出 `C  src/copy.rs\0src/original.rs\0` When `parse_status(&output)` 调用 Then 返回 1 条 `{index:'C', work_tree:' ', path:"src/copy.rs", orig_path:Some("src/original.rs")}`

### Scenario: A2.4 porcelain v1 -z 未跟踪条目解析

Given 输出 `?? src/untracked.rs\0` When `parse_status(&output)` 调用 Then 返回 1 条 `{index:'?', work_tree:'?', path:"src/untracked.rs"}`

### Scenario: A2.5 porcelain v1 -z 冲突条目解析

Given 输出 `UU src/conflict.rs\0DD src/both_deleted.rs\0AA src/both_added.rs\0` When `parse_status(&output)` 调用 Then 返回 3 条：`{index:'U', work_tree:'U', path:"src/conflict.rs"}`、`{index:'D', work_tree:'D', path:"src/both_deleted.rs"}`、`{index:'A', work_tree:'A', path:"src/both_added.rs"}`

### Scenario: A2.6 porcelain v1 -z MM 双组条目解析

Given 输出 `MM src/both.rs\0` When `parse_status(&output)` 调用 Then 返回 1 条 `{index:'M', work_tree:'M', path:"src/both.rs"}`；后续 `classify_changes` 将其同时归入 staged 与 unstaged 两组

### Scenario: A2.7 porcelain v1 -z 空输出解析

Given 输出空字节流 `""` When `parse_status(&output)` 调用 Then 返回空 `Vec<GitFileStatus>`

### Scenario: A2.8 porcelain v1 -z 路径含空格

Given 输出 `M  src/my file.rs\0` When `parse_status(&output)` 调用 Then 返回 1 条 `{index:'M', work_tree:' ', path:"src/my file.rs"}`（`-z` 模式不引号转义，空格保留在路径中）

### Scenario: A2.9 porcelain v1 -z 路径含 Unicode

Given 输出 `M  src/中文文件.rs\0`（UTF-8 编码）When `parse_status(&output)` 调用 Then 返回 1 条 `{index:'M', work_tree:' ', path:"src/中文文件.rs"}`（`String::from_utf8_lossy` 或 `String::from_utf8` 处理 UTF-8）

### Scenario: A2.10 porcelain v1 -z Windows 路径分隔符

Given 输出 `M  src\\main.rs\0`（Windows 反斜杠）When `parse_status(&output)` 调用 Then 返回 1 条 `{index:'M', work_tree:' ', path:"src/main.rs"}`（统一转换为 `/` 分隔符）

## Requirement: Change Classification

`crates/git-changes/src/change.rs` 实现 XY → `ChangeType` 分类与冲突识别，替换 MVP `git.rs::parse_status` 的 if-else 链与 `tree.rs::xy_to_status` 的字符串映射。

### XY 组合 → ChangeType 映射

| X | Y | ChangeType | before_path | after_path |
|---|---|---|---|---|
| `C`/`A` | ` ` | Added | None | path |
| `U` | `U` | MergedWithConflicts | path | path |
| `M` | ` `/`M` | Modified | path | path |
| `D` | ` ` | Deleted | path | None |
| `R` | ` ` | Renamed | orig_path | path |
| `C` | ` ` | Copied | orig_path | path |
| `T` | ` ` | TypeChanged | path | path |
| ` ` | `M` | Modified | path | path |
| ` ` | `D` | Deleted | path | None |
| ` ` | `A` | Added | None | path |
| `?` | `?` | Added（未跟踪） | None | path |
| `!` | `!` | （忽略，不进 ChangeList） | — | — |

### 冲突组合识别

`is_conflicted(index, work_tree)` 返回 `Option<ConflictType>`：

| (X, Y) | ConflictType |
|---|---|
| (`U`, `*`) | AddedAdded（index 侧 unmerged） |
| (`*`, `U`) | AddedAdded（worktree 侧 unmerged） |
| (`D`, `D`) | Default（both deleted） |
| (`A`, `A`) | AddedAdded（both added） |
| (`C`, `C`) | Default（both copied） |
| (`T`, `T`) | Default（both type-changed） |
| 其他 | None |

### Scenario: A3.1 XY 组合分类 Added

Given `GitFileStatus { index:'A', work_tree:' ', path:"src/new.rs", orig_path:None }` When `classify(&status)` 调用 Then 返回 `Change { file:"src/new.rs", change_type:Added, before_revision:None, after_revision:Some("src/new.rs"), conflict_type:None }`

### Scenario: A3.2 XY 组合分类 Modified

Given `GitFileStatus { index:'M', work_tree:' ', path:"src/main.rs", orig_path:None }` When `classify(&status)` 调用 Then 返回 `Change { file:"src/main.rs", change_type:Modified, before_revision:Some("src/main.rs"), after_revision:Some("src/main.rs"), conflict_type:None }`

### Scenario: A3.3 XY 组合分类 Deleted

Given `GitFileStatus { index:' ', work_tree:'D', path:"src/deleted.rs", orig_path:None }` When `classify(&status)` 调用 Then 返回 `Change { file:"src/deleted.rs", change_type:Deleted, before_revision:Some("src/deleted.rs"), after_revision:None, conflict_type:None }`

### Scenario: A3.4 XY 组合分类 Renamed

Given `GitFileStatus { index:'R', work_tree:' ', path:"src/new.rs", orig_path:Some("src/old.rs") }` When `classify(&status)` 调用 Then 返回 `Change { file:"src/new.rs", change_type:Renamed, before_revision:Some("src/old.rs"), after_revision:Some("src/new.rs"), conflict_type:None }`

### Scenario: A3.5 XY 组合分类 Copied

Given `GitFileStatus { index:'C', work_tree:' ', path:"src/copy.rs", orig_path:Some("src/original.rs") }` When `classify(&status)` 调用 Then 返回 `Change { file:"src/copy.rs", change_type:Copied, before_revision:Some("src/original.rs"), after_revision:Some("src/copy.rs"), conflict_type:None }`

### Scenario: A3.6 XY 组合分类 TypeChanged

Given `GitFileStatus { index:'T', work_tree:' ', path:"src/file", orig_path:None }` When `classify(&status)` 调用 Then 返回 `Change { file:"src/file", change_type:TypeChanged, before_revision:Some("src/file"), after_revision:Some("src/file"), conflict_type:None }`

### Scenario: A3.7 XY 组合分类 MergedWithConflicts

Given `GitFileStatus { index:'U', work_tree:'U', path:"src/conflict.rs", orig_path:None }` When `classify(&status)` 调用 Then 返回 `Change { file:"src/conflict.rs", change_type:MergedWithConflicts, before_revision:Some("src/conflict.rs"), after_revision:Some("src/conflict.rs"), conflict_type:Some(AddedAdded) }`

### Scenario: A3.8 XY 组合分类 未跟踪

Given `GitFileStatus { index:'?', work_tree:'?', path:"src/untracked.rs", orig_path:None }` When `classify(&status)` 调用 Then 返回 `Change { file:"src/untracked.rs", change_type:Added, before_revision:None, after_revision:Some("src/untracked.rs"), conflict_type:None }`

### Scenario: A3.9 冲突组合 DD

Given `is_conflicted('D', 'D')` 调用 Then 返回 `Some(ConflictType::Default)`

### Scenario: A3.10 冲突组合 AA

Given `is_conflicted('A', 'A')` 调用 Then 返回 `Some(ConflictType::AddedAdded)`

### Scenario: A3.11 冲突组合 U*

Given `is_conflicted('U', 'M')` 调用 Then 返回 `Some(ConflictType::AddedAdded)`

### Scenario: A3.12 冲突组合 *U

Given `is_conflicted('M', 'U')` 调用 Then 返回 `Some(ConflictType::AddedAdded)`

### Scenario: A3.13 冲突组合非冲突

Given `is_conflicted('M', ' ')` 调用 Then 返回 `None`

### Scenario: A3.14 MM 双组分类

Given `GitFileStatus { index:'M', work_tree:'M', path:"src/both.rs", orig_path:None }` When `classify_both(&status)` 调用 Then 返回 2 条 `Change`：一条 `change_type:Modified, staged:true`，一条 `change_type:Modified, staged:false`

## Requirement: Stage Tracker

`crates/git-changes/src/stage_tracker.rs` 实现 `GitStageTracker` 项目级状态跟踪器，维护每仓库的 `HashMap<path, GitFileStatus>`，提供三方状态投影（HEAD↔Staged↔Local）。`crates/git-changes/src/line_status.rs` 实现 `GitStageLineStatusTracker` 双 DocumentTracker + BlockMerger，用于 Editor Gutter 三方行级标注。

### Scenario: A5.1 GitStageTracker 初始化

Given 项目打开且 `GitStageTracker::new()` 构造 When `register_project(&project_id, &root)` 调用 Then `root_states` 含该 repo_id 的 `RootState { root, initialized:false, statuses:HashMap::new() }`

### Scenario: A5.2 GitStageTracker 首次刷新

Given `RootState.initialized == false` When `refresh(&repo_id, &git_statuses)` 调用（`git_statuses` 为 `parse_status` 输出）Then `statuses` 填充为 `HashMap<path, GitFileStatus>`，`initialized = true`

### Scenario: A5.3 GitStageTracker 增量刷新

Given `RootState.initialized == true` 且 `statuses` 含 `{"src/old.rs": ...}` When `refresh(&repo_id, &new_statuses)` 调用（`new_statuses` 不含 `src/old.rs`，含 `{"src/new.rs": ...}`）Then `statuses` 完全替换为 `{"src/new.rs": ...}`（非合并，整体替换）

### Scenario: A5.4 GitStageTracker 双路投影 staged

Given `statuses` 含 `{"src/main.rs": GitFileStatus{index:'M', work_tree:' ', ...}}` When `staged_statuses(&repo_id)` 调用 Then 返回 `{"src/main.rs": GitFileStatus{index:'M', work_tree:' ', ...}}`（index 非 ` `/`?`/`!` 的条目）

### Scenario: A5.5 GitStageTracker 双路投影 unstaged

Given `statuses` 含 `{"src/main.rs": GitFileStatus{index:' ', work_tree:'M', ...}}` When `unstaged_statuses(&repo_id)` 调用 Then 返回 `{"src/main.rs": GitFileStatus{index:' ', work_tree:'M', ...}}`（work_tree 非 ` `/`?`/`!` 的条目）

### Scenario: A5.6 GitStageTracker MM 双路投影

Given `statuses` 含 `{"src/both.rs": GitFileStatus{index:'M', work_tree:'M', ...}}` When `staged_statuses(&repo_id)` 与 `unstaged_statuses(&repo_id)` 调用 Then 两者均含 `src/both.rs`（MM 同时出现在 staged 与 unstaged 投影中）

### Scenario: A5.7 GitStageTracker 项目关闭清理

Given `root_states` 含 `repo_id` When `unregister_project(&repo_id)` 调用 Then `root_states` 移除该 `repo_id` 的 `RootState`

### Scenario: A5.8 GitStageTracker 三方状态查询 HEAD

Given `statuses` 含 `{"src/main.rs": GitFileStatus{index:'M', work_tree:' ', ...}}`（index 有变更，HEAD 与 Staged 有差异）When `has_head(&repo_id, "src/main.rs")` 调用 Then 返回 `true`（tracked 且 index 非 'A' 且非 (index=' ' 且 work_tree='A')）

### Scenario: A5.9 GitStageTracker 三方状态查询 STAGED

Given `statuses` 含 `{"src/main.rs": GitFileStatus{index:'M', work_tree:' ', ...}}` When `has_staged(&repo_id, "src/main.rs")` 调用 Then 返回 `true`（tracked 且 index 非 'D'）

### Scenario: A5.10 GitStageTracker 三方状态查询 LOCAL

Given `statuses` 含 `{"src/main.rs": GitFileStatus{index:' ', work_tree:'M', ...}}` When `has_local(&repo_id, "src/main.rs")` 调用 Then 返回 `true`（work_tree 非 'D'）

### Scenario: A5.11 GitStageLineStatusTracker 双 DocumentTracker 构造

Given `src/main.rs` 有 HEAD 版本 + Staged 版本 + Local 版本（工作区）When `GitStageLineStatusTracker::new(&file_path, &head_content, &staged_content, &local_content)` 调用 Then 构造两个 DocumentTracker：`staged_tracker`（HEAD↔Staged diff）+ `unstaged_tracker`（Staged↔Local diff），BlockMerger 合并两路 blocks 为 `Vec<StagedRange>`

### Scenario: A5.12 GitStageLineStatusTracker StagedRange 携带 hasStaged/hasUnstaged

Given `src/main.rs` 第 5 行既有 staged 修改（HEAD↔Staged 差异）又有 unstaged 修改（Staged↔Local 差异）When `GitStageLineStatusTracker::line_ranges()` 调用 Then 返回 `StagedRange { start_line:5, end_line:5, has_staged:true, has_unstaged:true, head_lines:..., staged_lines:..., local_lines:... }`

### Scenario: A5.13 GitStageLineStatusTracker 仅 staged 行

Given `src/main.rs` 第 3 行仅 staged 新增（HEAD↔Staged 有差异，Staged↔Local 无差异）When `line_ranges()` 调用 Then 返回 `StagedRange { start_line:3, has_staged:true, has_unstaged:false }`

### Scenario: A5.14 GitStageLineStatusTracker 仅 unstaged 行

Given `src/main.rs` 第 7 行仅 unstaged 修改（HEAD↔Staged 无差异，Staged↔Local 有差异）When `line_ranges()` 调用 Then 返回 `StagedRange { start_line:7, has_staged:false, has_unstaged:true }`

## Requirement: Editor Gutter

`crates/git-changes/src/line_status.rs` 实现 `LineStatusTracker` 与 `GitStageLineStatusTracker` 行级状态计算；`frontend/src/components/editor/EditorPane.vue` 集成 CodeMirror 6 Gutter 扩展显示行级变更标注（三方投影：staged = HEAD↔Staged，unstaged = Staged↔Local）。

### Gutter 渲染规则（三方投影）

- **unstaged 新增行**（Staged↔Local 差异，Staged 无此行）：绿色实心矩形（`#22c55e`，CSS class `cm-git-added`）
- **unstaged 修改行**（Staged↔Local 差异，行内容不同）：黄色实心矩形（`#eab308`，CSS class `cm-git-modified`）
- **unstaged 删除行**（Staged↔Local 差异，Local 无此行）：灰色三角形（`#6b7280`，CSS class `cm-git-deleted-triangle`，行高 0 时绘制）
- **staged 新增行**（HEAD↔Staged 差异，HEAD 无此行）：绿色边框矩形（`cm-git-staged-added`，仅边框）
- **staged 修改行**（HEAD↔Staged 差异，行内容不同）：黄色边框矩形（`cm-git-staged-modified`）
- **staged 删除行**（HEAD↔Staged 差异，Staged 无此行）：灰色边框三角形（`cm-git-staged-deleted-triangle`）
- **同行既有 staged 又有 unstaged**：半圆角矩形（左半 staged 边框 + 右半 unstaged 实心，`cm-git-both` class），由 `GitStageLineStatusTracker` 的 `StagedRange { has_staged:true, has_unstaged:true }` 触发
- **行高为 0**（删除行）：绘制三角形

### LineStatusTracker 行级状态计算

`LineStatusTracker::new(file_path, head_content, local_content)` 构造时计算行级 diff（复用 `similar` crate 行级 diff，已在 `backend/src/diff/` 使用），生成 `Vec<LineRange>`，每个 `LineRange` 含 `start_line`、`end_line`、`status`（Added/Modified/Deleted）、`staged`（bool）。

### GitStageLineStatusTracker 三方状态计算

`GitStageLineStatusTracker::new(file_path, head_content, staged_content, local_content)` 构造时创建两个 DocumentTracker：`staged_tracker`（HEAD↔Staged diff）+ `unstaged_tracker`（Staged↔Local diff），BlockMerger 合并两路 blocks 为 `Vec<StagedRange>`，每个 `StagedRange` 含 `start_line`、`end_line`、`has_staged`（bool）、`has_unstaged`（bool）、`head_lines`、`staged_lines`、`local_lines`。

### Scenario: A4.1 Editor Gutter 显示新增行

Given 用户打开 `src/main.rs`（HEAD 无此文件，Staged 无此文件，工作区新增 10 行）When 编辑器加载文件 Then Gutter 在第 1-10 行左侧显示绿色实心矩形（`cm-git-added` class，unstaged 新增）

### Scenario: A4.2 Editor Gutter 显示修改行

Given 用户打开 `src/main.rs`（HEAD 与 Staged 第 5 行相同，Staged 与 Local 第 5 行不同）When 编辑器加载文件 Then Gutter 在第 5 行左侧显示黄色实心矩形（`cm-git-modified` class，unstaged 修改）

### Scenario: A4.3 Editor Gutter 显示删除行

Given 用户打开 `src/main.rs`（HEAD 与 Staged 第 8 行相同，Staged 有第 8 行但 Local 已删除）When 编辑器加载文件 Then Gutter 在第 7-8 行之间显示灰色三角形（`cm-git-deleted-triangle` class，unstaged 删除）

### Scenario: A4.4 Editor Gutter 区分 staged 与 unstaged（三方投影）

Given `src/main.rs` 第 3 行 HEAD 无此行但 Staged 有（staged 新增），第 5 行 Staged 与 HEAD 相同但 Local 不同（unstaged 修改）When 编辑器加载文件 Then Gutter 第 3 行显示绿色边框矩形（`cm-git-staged-added`，staged 新增），第 5 行显示黄色实心矩形（`cm-git-modified`，unstaged 修改）

### Scenario: A4.5 Editor Gutter 同行 staged + unstaged（半圆角矩形）

Given `src/main.rs` 第 7 行 HEAD 与 Staged 不同（staged 修改）且 Staged 与 Local 不同（unstaged 修改）When 编辑器加载文件 Then Gutter 第 7 行显示半圆角矩形（`cm-git-both` class，左半 staged 边框 + 右半 unstaged 实心），由 `StagedRange { has_staged:true, has_unstaged:true }` 触发

### Scenario: A4.6 Editor Gutter 刷新触发

Given 编辑器已打开 `src/main.rs` 且 Gutter 显示当前状态 When 用户在工作区外部修改 `src/main.rs`（如外部编辑器）并触发 VFS notify Then 编辑器 Gutter 在 < 200ms 内更新行级状态

### Scenario: A4.7 Editor Gutter staged 删除行

Given `src/main.rs` 第 10 行 HEAD 有此行但 Staged 已删除（staged 删除），Local 也无此行 When 编辑器加载文件 Then Gutter 在第 9-10 行之间显示灰色边框三角形（`cm-git-staged-deleted-triangle` class，staged 删除）

## Requirement: ChangeListManager

`crates/git-changes/src/manager.rs` 实现 `ChangeListManager` 变更集合管理器，持有默认 `LocalChangeList`，调度 `ChangeProvider::get_changes()`，提供 `get_status(file)` 查询。

### Scenario: A6.1 ChangeListManager 初始化

Given `AppState::new_with_config` 构造 When `ChangeListManager::new()` 调用 Then 返回空 `ChangeListManager { local_change_lists: HashMap::new() }`

### Scenario: A6.2 ChangeListManager 注册项目

Given `ChangeListManager` 空 When `register_project(&project_id)` 调用 Then `local_change_lists` 含该 `project_id` 的默认 `LocalChangeList { id:"default", name:"Changes", changes:vec![] }`

### Scenario: A6.3 ChangeListManager get_changes 调度

Given 项目已注册且 `LocalChangeList.changes` 为空 When `get_changes(&project_id)` 调用（触发 `ChangeProvider::get_changes()`）Then `LocalChangeList.changes` 填充为 `Vec<Change>`，返回该列表

### Scenario: A6.4 ChangeListManager get_status 查询

Given `LocalChangeList.changes` 含 `Change { file:"src/main.rs", change_type:Modified, ... }` When `get_status(&project_id, "src/main.rs")` 调用 Then 返回 `Some(ChangeType::Modified)`

### Scenario: A6.5 ChangeListManager get_status 未跟踪文件

Given `LocalChangeList.changes` 不含 `src/new.rs` When `get_status(&project_id, "src/new.rs")` 调用 Then 返回 `None`（未跟踪文件不在 ChangeList 中）

### Scenario: A6.6 ChangeListManager 手动 Refresh

Given `LocalChangeList.changes` 过期（外部修改文件未触发 VFS notify）When `GET /repos/:id/status?force=true` 调用 Then `ChangeListManager` 调度 `ChangeProvider::get_changes()` 重新刷新，`LocalChangeList.changes` 更新

### Scenario: A6.7 ChangeListManager 项目关闭清理

Given `local_change_lists` 含 `project_id` When `unregister_project(&project_id)` 调用 Then `local_change_lists` 移除该 `project_id` 的 `LocalChangeList`

## Requirement: Refresh Trigger

`ChangeListManager` 支持三路刷新触发机制（VFS notify + 命令完成 + 手动 Refresh）+ 60s 定时兜底。

### Scenario: A7.1 VFS notify 触发刷新

Given 项目已打开且 `ChangeListManager` 已注册 When VFS notify 检测到 `src/main.rs` 修改（debounce 100-250ms 后）Then `ChangeListManager` 调度 `ChangeProvider::get_changes()` 刷新 `LocalChangeList`

### Scenario: A7.2 关键 git 命令后主动刷新

Given 用户执行 `POST /repos/:id/stage`（暂存文件）When handler 完成后 Then handler 末尾调用 `mark_dirty(&repo_id)` + `ChangeListManager` 在下次 `get_changes` 时重新刷新（< 1s 延迟）

### Scenario: A7.3 手动 Refresh 触发刷新

Given 用户点击前端"刷新"按钮 When `GET /repos/:id/status?force=true` 调用 Then `ChangeListManager` 立即调度 `ChangeProvider::get_changes()`，绕过缓存 TTL

### Scenario: A7.4 60s 定时兜底刷新

Given 项目已打开且 60s 内无 VFS notify 事件 When 定时器触发 Then `ChangeListManager` 调度 `ChangeProvider::get_changes()` 兜底刷新

### Scenario: A7.5 500ms 节流合并

Given 500ms 内 3 次 VFS notify 事件（文件 A/B/C 修改）When 节流器合并 Then 仅触发 1 次 `ChangeProvider::get_changes()`，`LocalChangeList` 含 A/B/C 三个变更

## Requirement: ChangeProvider

`crates/git-changes/src/manager.rs` 实现 `ChangeProvider`，对接 `GitRepository` 与 VCS 框架，调度 `git status` 解析与变更分类。

### Scenario: A1.1 ChangeProvider get_changes 流程

Given 项目已注册且 `GitRepository` 可用 When `ChangeProvider::get_changes(&project_id)` 调用 Then 执行 9 步流程：1. 标记 `is_refresh_in_progress=true`；2. 通过 `GitRepositoryManager` 获取该项目的 `GitRepository`；3. 调用 `GitCommandRunner::run_raw(["status","--porcelain=v1","-z","-M","--untracked-files=all"])`；4. `parse_status(&output)` 解析为 `Vec<GitFileStatus>`；5. `GitStageTracker::refresh(&repo_id, &git_statuses)` 更新 `RootState.statuses`；6. `classify_changes(&git_statuses)` 转为 `Vec<Change>`；7. 更新 `LocalChangeList.changes`；8. 标记 `is_refresh_in_progress=false`；9. 返回 `Vec<Change>`

### Scenario: A1.2 修改文件后 Changes 视图自动显示

Given 用户已启动 Heimdall 且浏览器已打开仓库视图且仓库已打开 When 用户在工作区外部修改 `src/main.rs`（如外部编辑器）Then VFS notify 在 < 1s 内触发 `ChangeProvider::get_changes()`，前端 Changes 视图自动显示 `src/main.rs` 为 Modified

### Scenario: A1.3 新增文件显示为未跟踪

Given 用户在工作区新增 `src/new.rs` When `ChangeProvider::get_changes()` 刷新 Then `LocalChangeList.changes` 含 `Change { file:"src/new.rs", change_type:Added, before_revision:None, ... }`，前端 Changes 视图在"未跟踪"分组显示

### Scenario: A1.4 解决冲突后移至普通变更

Given 仓库有冲突文件 `src/conflict.rs`（`UU` 状态）且用户通过 `POST /repos/:id/conflict/resolve` 解决冲突 When handler 完成后 `mark_dirty` 触发刷新 Then 下次 `ChangeProvider::get_changes()` 返回的 `LocalChangeList.changes` 中 `src/conflict.rs` 从 `MergedWithConflicts` 变为 `Modified`（staged 状态）

## Requirement: Workspace Integration

`crates/git-changes` 接入既有 Cargo workspace，`backend` 通过 `git-changes` 依赖调用统一解析器。

### Scenario: A8.1 git-changes crate 接入 workspace

Given 根 `Cargo.toml` 的 `[workspace] members` 含 `["backend", "crates/git-repo", "crates/git-discovery", "crates/git-remote", "crates/git-worktree"]` When 本 change 实现 Then `members` 追加 `"crates/git-changes"`，`backend/Cargo.toml` `[dependencies]` 追加 `git-changes = { path = "../crates/git-changes" }`

### Scenario: A8.2 backend 调用 crates/git-changes 替换 MVP 三处解析

Given `backend/src/git.rs::parse_status` / `backend/src/process/output.rs::GitStatusParser` / `backend/src/project/tree.rs::parse_porcelain_status` 三处重复实现 When 本 change 实现 Then 三处删除/改为调用 `git_changes::parse_status` / `git_changes::classify_changes` / `git_changes::GitStageTracker`，单一权威实现

### Scenario: A8.3 ChangeEntry.status 枚举化

Given `backend/src/model.rs::ChangeEntry.status: String` When 本 change 实现 Then 改为 `status: ChangeType`（枚举），`#[serde(rename_all = "UPPERCASE")]` 或自定义序列化为单字符（"M"/"A"/"D"/"R"/"U"/"C"/"T"）保持 JSON 向后兼容；前端无需改动

## Requirement: Submodule Recursive Tracking

`crates/git-changes/src/manager.rs` 实现递归子模块变更跟踪，为每个子模块单独调度 `git status --porcelain`，子模块内部变更细节完整显示。大仓库性能风险通过 500ms 节流 + singleflight 缓存（D3）+ 子模块并发上限（4）缓解。

### Scenario: A8.4 子模块内部变更递归跟踪

Given 父仓 `parent_repo` 含子模块 `vendor/lib` 且子模块工作区有未跟踪文件 `vendor/lib/src/new.rs` When `ChangeProvider::get_changes(&parent_repo_id)` 调用 Then `LocalChangeList.changes` 含 `Change { file:"vendor/lib/src/new.rs", change_type:Added, ... }`（子模块内部变更完整显示，非仅 `vendor/lib` 路径条目）

### Scenario: A8.5 子模块并发调度上限

Given 父仓含 6 个子模块 When `ChangeProvider::get_changes(&parent_repo_id)` 调用 Then 子模块 `git status` 并发上限为 4（信号量限制），剩余 2 个子模块排队等待，避免大仓库性能风险

### Scenario: A8.6 子模块无变更不调度

Given 父仓含子模块 `vendor/lib` 且父仓 `git status --porcelain` 输出中 `vendor/lib` 路径无变更条目（无 ` M vendor/lib`）When `ChangeProvider::get_changes(&parent_repo_id)` 调用 Then 不为子模块 `vendor/lib` 单独调度 `git status`（仅父仓视角识别子模块有变更时才递归）

### Scenario: A8.7 子模块 git status 失败降级

Given 父仓含子模块 `vendor/lib` 且子模块 `git status` 执行失败（如子模块未初始化）When `ChangeProvider::get_changes(&parent_repo_id)` 调用 Then 子模块 `git status` 失败时记录 warning 日志，降级为仅父仓视角（`vendor/lib` 路径条目），不影响父仓其他变更检测

## Requirement: Cross-Platform

### Scenario: A9.1 路径编码 UTF-8

Given `git status` 输出含 UTF-8 编码的中文路径 `src/中文文件.rs` When `parse_status` 调用 Then `GitFileStatus.path` 为 `src/中文文件.rs`（`String::from_utf8_lossy` 处理）

### Scenario: A9.2 Windows 路径分隔符转换

Given `git status` 在 Windows 输出含反斜杠 `src\\main.rs` When `parse_status` 调用 Then `GitFileStatus.path` 为 `src/main.rs`（统一转换为 `/`）

### Scenario: A9.3 CRLF 不影响 Gutter

Given 工作区文件使用 CRLF 行尾，HEAD 版本使用 LF When `LineStatusTracker` 计算行级 diff Then 行级状态计算基于行内容（剥离行尾 `\r\n` 与 `\n` 后比较），CRLF 差异不产生额外 Modified 行

## Requirement: Performance

### Scenario: A10.1 单仓库变更检测 < 500ms

Given 单仓库 1000 文件 When `ChangeProvider::get_changes()` 调用 Then 端到端延迟 < 500ms（含 `git status` 子进程 + `parse_status` + `classify_changes`）

### Scenario: A10.2 大仓库变更检测 < 2s

Given 大仓库 10000+ 文件 When `ChangeProvider::get_changes()` 调用 Then 端到端延迟 < 2s

### Scenario: A10.3 Editor Gutter 更新延迟 < 200ms

Given 编辑器已打开文件且 `LineStatusTracker` 已计算 When 文件内容变化触发 Gutter 更新 Then Gutter 渲染延迟 < 200ms

### Scenario: A10.4 变更检测不阻塞 UI 主线程

Given `ChangeProvider::get_changes()` 在后端 tokio runtime 执行 When 前端发起 `GET /repos/:id/status` 请求 Then 前端 UI 主线程不阻塞（异步 await），用户可继续操作其他 UI 元素

## Decisions

- **D1 代码组织**：单 crate `crates/git-changes/`，子模块 `status.rs` / `change.rs` / `stage_tracker.rs` / `line_status.rs` / `manager.rs`。理由：4 crate 边界紧密耦合，单 crate 子模块拆分避免循环依赖与 `pub` 暴露成本；与 `git-repo`（单 crate 含 `lib.rs` + `state.rs`）保持一致。
- **D2 变更刷新调度策略**：混合策略——VFS notify + 命令后主动刷新 + 手动 Refresh 三路触发，60s 定时兜底。理由：覆盖 VFS 事件丢失场景。
- **D3 `git status` 频率与缓存**：500ms 节流合并 + 复用既有 `state.locks.guard().cache` singleflight + TTL 2s + dirty 立即失效。理由：复用既有缓存基础设施。
- **D4 Staging Area 默认三方投影**：默认启用三方状态（HEAD↔Staged↔Local），GitStageLineStatusTracker 双 DocumentTracker + BlockMerger，Gutter 同时显示 staged（边框）+ unstaged（实心）两路行级标注，同行半圆角矩形。理由：前置条件全部具备（3.3.1 GitRepository + 3.3.3 Diff 框架 similar crate + 3.1.4 进程执行均已实现），完全对齐 Rebased 规格；用户明确不裁剪。
- **D5 LineStatusTracker 行级**：行级粒度，对齐 Rebased 默认。理由：字符级性能开销大，行级满足用户感知。
- **D6 仅默认 changelist**：不实现用户自定义 changelist。理由：Heimdall 无 `workspace.xml` 持久化层，自定义 changelist 用户价值低；提案 §6.1 核心功能验收未要求。
- **D7 CodeMirror 6 原生 Gutter**：`GutterMarker` + `Decoration.line` + CSS class，非 Canvas/SVG。理由：CodeMirror 6 原生扩展点性能优于 Canvas/SVG，与既有 `foldGutter()` 共存。
- **D8 子模块递归跟踪**：递归跟踪子模块内部变更，为每个子模块单独调度 `git status --porcelain`。理由：用户明确不裁剪；大仓库性能风险通过 500ms 节流 + singleflight 缓存（D3）+ 子模块并发上限（4）缓解。

## Risks

- **`git status` 性能**：大仓库的 `git status` 可能很慢，需节流与异步。缓解：500ms 节流合并 + singleflight 缓存 + TTL 2s + dirty 立即失效（D3）。
- **Editor Gutter 实时性**：文件编辑时 Gutter 需实时更新，但 `git status` 不可频繁执行。缓解：`LineStatusTracker` / `GitStageLineStatusTracker` 内存中行级跟踪，文件保存时增量更新，不每次调 `git status`（D5 + D4）。
- **Staging Area 三方状态复杂**：HEAD↔Staged↔Local 三方差异计算与渲染复杂度高（双 DocumentTracker + BlockMerger + StagedRange hasStaged/hasUnstaged 双标志）。缓解：复用 3.3.3 Diff 框架 `similar` crate 行级 diff；`GitStageLineStatusTracker` 仅在编辑器打开文件时构造，惰性计算；HEAD/Staged 版本通过 `git show HEAD:<path>` / `git show :<path>` 缓存读取（复用 3.3.3 ContentRevisionCache LRU）。
- **子模块递归跟踪性能**：递归为每个子模块调度 `git status`，大仓库含多个子模块时性能风险。缓解：500ms 节流合并 + singleflight 缓存（D3）+ 子模块并发上限 4（信号量）+ 仅父仓视角识别子模块有变更时才递归（A8.6）+ 子模块 git status 失败降级为父仓视角（A8.7）。

## References

| 功能 | Rebased 原仓库路径 | 备注 |
|------|-------------------|------|
| ChangeProvider | `plugins/git4idea/backend/src/status/GitChangeProvider.java` | 提案 §6 写 `changes/`，实际在 `status/` 包 |
| 变更收集 | `plugins/git4idea/backend/src/status/GitChangesCollector.java` | 提案 §6 写 `changes/`，实际在 `status/` 包 |
| 变更工具 | `plugins/git4idea/backend/src/changes/GitChangeUtils.java` | |
| 状态解析 | `plugins/git4idea/backend/src/index/GitIndexStatusUtil.kt` | |
| 文件状态 | `plugins/git4idea/backend/src/index/GitFileStatus.kt` | |
| Stage Tracker | `plugins/git4idea/backend/src/index/GitStageTracker.kt` | |
| Stage LineStatus | `plugins/git4idea/backend/src/index/GitStageLineStatusTracker.kt` | 三方投影，本 change 仅双路 |
| Stage Diff | `plugins/git4idea/backend/src/index/GitStageDiffUtil.kt` | |
| Changes 视图刷新 | `plugins/git4idea/backend/src/changes/GitChangesViewRefresher.java` | |
| Staging Area | `plugins/git4idea/backend/src/checkin/GitStagingAreaStateManager.kt`、`GitStagingAreaHolder.kt` | |
| ChangeListManager | `platform/vcs-impl/src/com/intellij/openapi/vcs/changes/ChangeListManagerImpl.kt` | |
| LineStatusTracker | `platform/vcs-impl/src/com/intellij/openapi/vcs/ex/LineStatusTracker.kt` | |
| VCS 注册 | `plugins/git4idea/backend/resources/intellij.vcs.git.backend.xml` | changeProvider 注册 |

## Acceptance ID 映射说明

本 spec 含 **75 个** `### Scenario:` 子场景（ID 格式 `A<主ID>.<子ID>`，如 `A2.1`-`A2.10`、`A3.1`-`A3.14`、`A5.1`-`A5.14`、`A4.1`-`A4.7`、`A6.1`-`A6.7`、`A7.1`-`A7.5`、`A1.1`-`A1.4`、`A8.1`-`A8.7`、`A9.1`-`A9.3`、`A10.1`-`A10.4`）。

Comet Runtime 将每个子场景聚合为独立 acceptance ID（`A1`-`A86`，共 **86 个**）。聚合规则：按 spec 中 `### Scenario:` 出现顺序 + `brief.md` 顶层验收示例，统一顺序编号。

### 聚合映射表

| Spec 子场景 ID 范围 | 数量 | Acceptance ID 范围 | 对应 Requirement |
|---|---|---|---|
| A2.1-A2.10 | 10 | A12-A21 | Porcelain Parser |
| A3.1-A3.14 | 14 | A22-A35 | Change Classification |
| A5.1-A5.14 | 14 | A36-A49 | Stage Tracker |
| A4.1-A4.7 | 7 | A50-A56 | Editor Gutter |
| A6.1-A6.7 | 7 | A57-A63 | ChangeListManager |
| A7.1-A7.5 | 5 | A64-A68 | Refresh Trigger |
| A1.1-A1.4 | 4 | A69-A72 | ChangeProvider |
| A8.1-A8.7 | 7 | A73-A79 | Workspace Integration + Submodule Recursive |
| A9.1-A9.3 | 3 | A80-A82 | Cross-Platform |
| A10.1-A10.4 | 4 | A83-A86 | Performance |
| **合计** | **75** | **A12-A86**（75 项）+ A1-A11（11 项 brief 顶层验收示例）= **86** | — |

### Brief 顶层验收示例（A1-A11）

`brief.md` 的「验收示例」段含 11 项顶层验收 ID（A1-A11），对应 spec 中各 Requirement 的主验收项，与子场景 ID 是 1:N 聚合关系。Runtime 将 brief 顶层 11 项 + spec 子场景 75 项聚合为 86 个 acceptance ID。
