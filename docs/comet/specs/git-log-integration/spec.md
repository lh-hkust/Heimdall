# Git Log 集成（Git Log Integration）完整目标规格

## 概述

本 capability 为 Heimdall VCS 平台抽象层补齐 Git Log 集成的完整生产实现（T0: 3.4.2），对齐 Rebased 项目 git4idea 插件 `backend/src/log/` 模块（`analysis/platform-vcs/vcs-log-subsystem.md` L2 报告；`analysis/git4idea/README.md` §2.13 L1 报告）。它把 `git log` / `git for-each-ref` / `git cat-file tag` / `git verify-commit` / `git show` 命令输出转换为 VcsLog 框架（3.3.4）所需的 `Commit` / `Ref` / `Graph` / `Diff` / `Signature` 数据模型，作为 Log UI 渲染的数据源。

本 change **扩展** `git4idea-cmd-framework`（3.4.1）change 中已交付的 `GitLogProvider`（`read_recent_commits` 已实现真实流式读取，其余 7 方法空实现 + `timestamp` 用 0 占位），补全 `read_all_hashes` / `read_metadata` / `read_full_details` / `get_containing_branches` / `resolve_reference` / `get_commits_matching_filter` / `subscribe_to_root_refresh_events` 真实实现，并新增 `GitLogParser` / `GitRefManager` / `GitLogIndexer` / `GitLogDiffHandler` / `GitCommitSignatureLoader` 五个组件，复用已归档 `vcslog-framework`（3.3.4）的 `VcsLogProvider` trait + `graph/` 模块、`git4idea-cmd-framework`（3.4.1）的 `GitCommandRunnerExt::log_stream`（**改造格式 + 扩展 LogCommitEntry**）+ `GitExecutor::run_utf8`，为后续 3.4.9 文件历史与 Annotate 提供 `GitLogProvider` 下游接口（`get_commit` / `get_commit_diff`）。

Heimdall 仅支持 Git，故裁剪 IntelliJ 的多 VCS 抽象，保留 git4idea 的 6 个核心组件（`GitLogProvider` / `GitLogParser` / `GitRefManager` / `GitLogIndexer` / `GitLogDiffHandler` / `GitCommitSignatureLoader`），以 Rust workspace 多 crate + backend 内模块模式组织。

## 架构

### Workspace 布局

```text
<repo-root>/
├── backend/                      # 既有：主 bin crate heimdall-backend
│   ├── Cargo.toml                # 不变（git-cmd 已是依赖）
│   └── src/
│       ├── main.rs               # 不变（GitLogProvider 已注入 AppState）
│       ├── state.rs              # 不变（vcslog_provider 字段已注入 GitLogProvider）
│       ├── api.rs                # 修改：新增 /vcslog/:project_id/commit/:hash/signature + /vcslog/:project_id/commit/:hash/diff 端点
│       ├── git_log_provider.rs   # 修改：从骨架升级为完整实现（调用 GitLogParser/GitRefManager/GitLogIndexer/GitLogDiffHandler/GitCommitSignatureLoader）
│       ├── git_log_parser.rs      # 新增：GitLogParser（状态机解析 git log 输出）
│       ├── git_ref_manager.rs     # 新增：GitRefManager（for-each-ref 加载 + ref 查询）
│       ├── git_log_indexer.rs     # 新增：GitLogIndexer（内存缓存，非持久化，D4）
│       ├── git_log_diff_handler.rs # 新增：GitLogDiffHandler（复用 DiffManager，D8）
│       └── git_commit_signature_loader.rs # 新增：GitCommitSignatureLoader（仅 GPG，D5）
└── crates/
    └── git-cmd/                  # 修改：log_stream 格式改造 + LogCommitEntry 字段扩展（D2）
        └── src/lib.rs            # 修改：log_stream 格式串 + LogCommitEntry 加字段
```

### Crate 间依赖

```text
backend (heimdall-backend)
  ├──> git-cmd（修改：log_stream 格式改造 + LogCommitEntry 扩展字段，D2）
  ├──> git-repo（既有：GitRepositoryManager + GitRepository + GitCommandRunner）
  └──> vcslog（既有：VcsLogProvider trait + types + graph）
```

本 change 不新增 crate（6 组件均在 backend 内，对齐 D1 决策——避免 crate 爆炸，6 组件高度耦合共享 `GitExecutor` + `GitRepositoryManager`）。`git-cmd` crate **需修改**（`log_stream` 格式 + `LogCommitEntry` 字段扩展，D2）。

### Interface Contracts

#### 上游接口（本 change 消费）

```rust
// 来自 3.3.4 vcslog-framework
trait VcsLogProvider: Send + Sync {
    async fn read_recent_commits(&self, repo_id: VcsRoot, requirements: LogDataRequirements, refs_policy: RefsLoadingPolicy) -> AppResult<DetailedLogData>;
    async fn read_all_hashes(&self, repo_id: VcsRoot, consumer: Box<dyn FnMut(CommitHash) + Send + Sync>) -> AppResult<()>;
    async fn read_metadata(&self, repo_id: VcsRoot, hashes: &[CommitHash]) -> AppResult<Vec<VcsCommitMetadata>>;
    async fn read_full_details(&self, repo_id: VcsRoot, hashes: &[CommitHash]) -> AppResult<Vec<VcsFullCommitDetails>>;
    async fn get_commits_matching_filter(&self, repo_id: VcsRoot, filter: VcsLogFilter, graph_options: GraphOptions, max_count: usize) -> AppResult<Vec<CommitHash>>;
    async fn get_current_user(&self, repo_id: VcsRoot) -> AppResult<Option<VcsUser>>;
    async fn get_current_branch(&self, repo_id: VcsRoot) -> AppResult<Option<String>>;
    async fn get_containing_branches(&self, repo_id: VcsRoot, hash: CommitHash) -> AppResult<Vec<VcsRef>>;
    async fn resolve_reference(&self, ref_name: &str, repo_id: VcsRoot) -> AppResult<Option<CommitHash>>;
    async fn is_full_hash(&self, repo_id: VcsRoot, hash: &str) -> AppResult<bool>;
    async fn subscribe_to_root_refresh_events(&self, repo_ids: Vec<VcsRoot>, refresher: Box<dyn VcsLogRefresher + Send>) -> AppResult<()>;
    fn supports_indexing(&self) -> bool { false }
}

// 来自 3.4.1 git4idea-cmd-framework
trait GitCommandRunnerExt: GitCommandRunner {
    fn log_stream(&self, repo_root: &Path, page: u32, per_page: u32) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send + '_>>;
}

// 来自 backend GitExecutor（固有方法）
impl GitExecutor {
    pub async fn run_utf8(&self, repo_root: &Path, args: &[&str], complex: bool) -> AppResult<GitOutput>;
}
```

#### 下游接口（本 change 向 3.4.9 文件历史提供）

```rust
// GitLogProvider 扩展方法（非 trait 方法，backend 内固有方法，供 3.4.9 调用）
impl GitLogProvider {
    pub async fn get_commit(&self, repo_id: &VcsRoot, hash: &str) -> AppResult<VcsCommitMetadata>;
    pub async fn get_commit_diff(&self, repo_id: &VcsRoot, hash: &str) -> AppResult<DiffData>;
    pub async fn get_commit_signature(&self, repo_id: &VcsRoot, hash: &str) -> AppResult<SignatureStatus>;
}
```

### Dependencies

| 依赖 | 提供能力 | 本 change 如何使用 |
|--------|---------|---------------|
| 3.3.4 VcsLog 框架 | `VcsLogProvider` trait、`Commit`/`Ref`/`Graph` 数据模型、`graph/` 模块 | 实现 `VcsLogProvider` trait；消费 `TimedVcsCommit.parents` 供 Graph |
| 3.4.1 Git 命令框架 | `GitCommandRunnerExt::log_stream`、`LogCommitEntry`、`GitExecutor::run_utf8` | 执行 `git log`（流式）、`git for-each-ref`、`git cat-file tag`、`git verify-commit`、`git show` |
| 3.3.1 GitRepository | `GitRepositoryManager::find_repo_by_id`、`GitRepository.root`/`current_branch`/`branches` | 获取仓库根路径与当前分支 |

### Reference Paths

| 原路径 | 说明 |
|--------|------|
| `plugins/git4idea/backend/src/log/GitLogProvider.java` | Log 数据提供者 |
| `plugins/git4idea/backend/src/log/GitLogParser.java` | Log 输出解析器 |
| `plugins/git4idea/backend/src/log/GitRefManager.java` | Ref 管理 |
| `plugins/git4idea/backend/src/log/GitLogIndexer.java` | Log 索引器 |
| `plugins/git4idea/backend/src/log/GitLogDiffHandler.java` | Log Diff 请求 |
| `plugins/git4idea/backend/src/log/GitCommitSignatureLoader.java` | 签名加载 |

## Requirement: GitLogProvider 数据加载

### Scenario: 打开 Git 仓库，Log UI 显示最近的 commit 列表
Given 用户已启动 Heimdall 且已打开一个 Git 仓库
When 用户在工具窗口点击 "VcsLog" Tab
Then VcsLog 面板显示最近 1000 条 commit 列表（默认第一块大小）且每条 commit 显示 hash/author/subject/时间且列表首屏加载时间 < 1s

### Scenario: 第一块加载（1000 条 commit）< 1s
Given 仓库有 >= 1000 条 commit
When 用户首次打开 VcsLog Tab
Then 第一块加载完成时间 < 1s

### Scenario: 大仓库（10 万 commit）首屏 < 5s
Given 仓库有 10 万 commit
When 用户首次打开 VcsLog Tab
Then 首屏渲染完成时间 < 5s（流式加载 + 后台索引）

### Scenario: timestamp 为 epoch 秒（修复 MVP 0 占位）
Given git log 输出含 `%ct`（committer epoch 秒）
When GitLogProvider 调用 `read_recent_commits`
Then `TimedVcsCommit.timestamp` 为真实 epoch 秒（非 0 占位）

## Requirement: Command Construction（git log 命令构造）

### Scenario: 使用固定格式串 + NUL 分隔
When GitLogProvider 构造 `git log` 命令
Then 命令使用 `--pretty=format:%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x00%G?%x1e` 格式（12 字段 NUL 分隔）且使用 `--no-color` 固化（不使用 `--no-pager`——它是 git 全局选项须在 `log` 前，子进程无 TTY 时默认不分页）

### Scenario: 父 commit hash 用于构建 Graph
Given commit 有 2 个 parent（merge commit）
When GitLogProvider 解析该 commit
Then `TimedVcsCommit.parents` 含 2 个 parent hash 供 Graph 消费

### Scenario: Ref 信息在 Graph 中标注分支/Tag
Given commit 被 main 分支与 v1.0 Tag 指向
When GitLogProvider 解析该 commit 的 `%D` 装饰
Then commit 行显示分支名 main 与 Tag v1.0

## Requirement: GitLogParser 输出解析

### Scenario: 状态机逐行解析
Given `git log` 输出含多条 commit（用 `%x1e` RS 分隔，字段用 `%x00` NUL 分隔）
When GitLogParser 解析输出
Then 每个 commit 转换为 `LogCommitEntry`（含 hash/parents/author/email/timestamp/subject/body/decoration）且解析以状态机方式逐行处理

### Scenario: 流式解析大仓库
Given 仓库有 10000+ commit
When GitLogParser 流式解析
Then 解析不一次性加载全部输出（逐行 yield）且内存占用恒定

### Scenario: 错误格式给出明确错误
Given git 版本不支持某格式参数
When GitLogParser 解析失败
Then 返回明确错误（含 git stderr 内容）

## Requirement: GitRefManager

### Scenario: 通过 for-each-ref 加载全部 ref
Given 仓库有本地分支 main/dev、远端分支 origin/main、Tag v1.0
When GitRefManager 调用 `git for-each-ref`
Then 返回全部 ref（含 local/remote branch + tag）且每个 ref 含 commit_hash + name + ref_type

### Scenario: 按 commit hash 查 ref
Given commit abc123 被 main 分支指向
When GitRefManager 查询 abc123 的 ref
Then 返回 main 分支 ref

### Scenario: 按 ref 名查 commit
Given main 分支指向 commit abc123
When GitRefManager 解析 ref 名 "main"
Then 返回 commit hash abc123

### Scenario: Log 中显示分支、Tag、远端 ref
Given 仓库有本地分支 main/dev、远端分支 origin/main、Tag v1.0
When 用户打开 VcsLog Tab
Then commit 列表中对应 commit 行显示分支名 main/dev、远端 ref origin/main、Tag v1.0 标签

## Requirement: GitLogIndexer

### Scenario: 后台线程执行索引不阻塞 UI
Given 仓库正在后台索引
When 用户在 UI 执行其他操作（切换 Tab/编辑文件）
Then UI 响应正常，不卡顿

### Scenario: 增量更新只索引新增 commit
Given 索引已有 1000 条 commit 且仓库新增 100 条
When GitLogIndexer 增量更新
Then 只索引新增 100 条 commit（不重新索引已有 1000 条）

### Scenario: 索引损坏时自动重建
Given 索引文件 checksum 不匹配
When GitLogIndexer 检测到损坏
Then 自动删除损坏索引并重建

### Scenario: 后台索引完成后全量 hash 查询可用
Given 仓库 commit 数 > 1000
When 用户打开 VcsLog Tab 且后台索引完成
Then 全量 hash 查询返回全部 commit hash

## Requirement: GitLogDiffHandler

### Scenario: 支持 commit 的完整 Diff
Given 用户点击某条 commit
When 用户在详情面板查看 Diff
Then 详情面板显示该 commit 的完整 Diff（含变更文件列表与每个文件的 diff 内容）且 Diff 加载时间 < 500ms

### Scenario: 支持单个文件在某个 commit 的 Diff
Given 用户查看某 commit 的某文件 Diff
When GitLogDiffHandler 调用 `git show <hash> -- <file>`
Then 返回该文件在该 commit 的 Diff

### Scenario: 支持两个 commit 之间的 Diff
Given 用户比较 commit1 与 commit2
When GitLogDiffHandler 调用 `git diff commit1..commit2`
Then 返回两 commit 间的 Diff

## Requirement: GitCommitSignatureLoader

### Scenario: GPG 签名的 commit 显示签名状态
Given 仓库存在 GPG 签名的 commit
When 用户打开 VcsLog Tab
Then 签名 commit 行显示签名状态（Verified/Unverified/Unknown/None）

### Scenario: 异步加载不阻塞 Log 渲染
Given Log 列表正在渲染
When GitCommitSignatureLoader 异步加载签名
Then Log 渲染不被阻塞（先渲染后补签名）

### Scenario: 未配置 GPG 时静默跳过
Given 用户未配置 GPG
When GitCommitSignatureLoader 加载签名
Then 返回 `SignatureStatus::None`（不报错）

### Scenario: 签名加载失败显示"签名不可用"
Given `git verify-commit` 执行失败
When GitCommitSignatureLoader 加载签名
Then 返回 `SignatureStatus::Unknown`（非报错）且 UI 显示"签名不可用"

### Scenario: 支持 GPG/SSH/X.509 三种签名类型
Given commit 分别用 GPG/SSH/X.509 签名
When GitCommitSignatureLoader 加载签名
Then 三种签名类型均正确识别并返回对应状态

## Requirement: 过滤 Log（按 author、message）

### Scenario: 过滤 Log（按 author、message），结果正确
Given VcsLog 列表已加载
When 用户在过滤栏输入 author="alice" 且 text pattern="fix"
Then 列表只显示 author 为 alice 且 message 匹配 "fix" 的 commit

## Requirement: 兼容性

### Scenario: 支持 git 2.20+ 的所有稳定版本
Given git 版本为 2.20+
When GitLogProvider 执行 `git log`
Then 命令成功执行（格式参数兼容 git 2.20+）

### Scenario: 大仓库（如 Linux kernel）Log 可加载
Given 仓库有 10 万+ commit
When 用户打开 VcsLog Tab
Then Log 可加载（流式 + 后台索引）且首屏 < 5s

### Scenario: 签名验证支持 GPG、SSH、X.509
Given commit 分别用 GPG/SSH/X.509 签名
When GitCommitSignatureLoader 验证签名
Then 三种类型均支持

## Decisions

### D1: 代码组织——backend 内模块（非新 crate）+ 跨 crate 改 git-cmd
6 组件均在 backend 内（`backend/src/git_log_*.rs`），不新建 crate。但 `log_stream` 格式改造 + `LogCommitEntry` 字段扩展属跨 crate 改 `git-cmd`（`crates/git-cmd/src/lib.rs` + `backend/src/git_cmd_adapter.rs`）。理由：6 组件高度耦合共享 `GitExecutor` + `GitRepositoryManager` + `VcsLogProvider` trait（定义在 backend），新建 crate 会引入循环依赖；`log_stream` 改造不可避免（既有 5 字段 TAB 格式无法产出 12 字段 NUL 格式数据）。

### D2: 输出格式——文本格式 + NUL 分隔（改造 log_stream + 扩展 LogCommitEntry）
改造 `log_stream` 格式串为 `--pretty=format:%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x00%G?%x1e`（12 字段 NUL 分隔，RS 分隔 commit），固化 `--no-color`（不使用 `--no-pager`——git 全局选项须在 `log` 前，子进程无 TTY 默认不分页）。扩展 `LogCommitEntry` 加 `author_email` / `committer` / `committer_email` / `commit_time`（epoch）/ `body` / `decoration` / `signature` 字段。`%ct` 修复 MVP timestamp=0 占位。**核心假设**：git 内部 commit object 不允许 NUL/RS，`%B` 不会输出 NUL/RS——须单测验证，若假设错误则降级为按行解析。**`read_metadata` / `read_full_details` 必须实现**（调 `git log --no-walk --format=...` 按 hash 列表查询），否则 timestamp 修复对 UI 不可见（UI 渲染 `author_time/commit_time` 来自 `read_metadata`），且 filter 链断（`vcslog_top_commits_cache` 不填 → filter 降级到 VCS 阶段也空）。

### D3: Ref 监听——订阅 VFS sink（VFS 框架已归档，非 stale claim）
VFS 框架（nio-fs）已归档（2026-10-22）且 `notify = "6"` 已在 Cargo.toml + `backend/src/vfs/mod.rs` 已用 PollWatcher。本 change `subscribe_to_root_refresh_events` 应注册 VFS sink（监听 `.git/refs` 变化触发 ref 重新加载），命令完成 hook 作为补充而非主路径。修正原 spec D3 的"notify 留给 VFS 框架"stale claim。

### D4: 索引存储——仅内存缓存（持久化推迟到 3.3.4-b SQLite）
GitLogIndexer 仅实现"全量 hash 流式加载 + 内存缓存"（复用 vcslog TopCommitsCache），不实现持久化索引。理由：vcslog-framework 已规划 SQLite 持久索引作为 3.3.4-b 后置子 change，本 change 用 JSON 文件会与 SQLite 路径冲突产生迁移成本；Heimdall 目标用户非 Linux kernel 级仓库，流式加载 + 内存缓存已覆盖 95% 场景。A4/A9 验收调整为"全量 hash 流式查询可用（非持久化）"。

### D5: 签名加载——异步 + 缓存 + 仅 GPG
签名异步加载（先渲染后补签名），结果缓存（LRU 容量 1000，按 commit hash，`Arc<RwLock>` 避免 thundering herd）。**仅支持 GPG**（`git verify-commit`），SSH/X.509 标注 non-goal（< 1% 场景，留给后续优化）。未配置 GPG 或 GPG 未安装（ENOENT）静默跳过（`None`），加载失败或超时返回 `Unknown`（非报错）。GPG 退出码映射：0=Verified, 1=Unverified, 其他=Unknown。

### D6: Graph 构建——VcsLog 框架负责（已核实 graph/ 模块交付）
Graph 由 VcsLog 框架（3.3.4 `graph/` 模块，已核实 `backend/src/vcslog/graph/mod.rs` 导出 PermanentGraph/VisibleGraph/GraphLayoutBuilder）负责，本 change 仅提供 `TimedVcsCommit.parents` 供 Graph 消费。Graph 算法版本与深度限制属 VcsLog 框架范畴（non-goal）。

### D7: Diff 范围——commit 完整 Diff + 单文件 Diff（两 commit 间 Diff 留给 3.4.9）
GitLogDiffHandler 仅实现"commit 的完整 Diff"（`git show <hash>`）+ "单文件在某 commit 的 Diff"（`git show <hash> -- <file>`）。"两 commit 间 Diff"留给 3.4.9 文件历史。root commit 用 `git show <root>`（禁止 `<root>^..<root>`）；merge commit 用 `git show -m <merge>`；二进制文件标记"二进制文件"不显示内容；Diff 文件数上限 1000，超限截断；`git show` 加 `--find-renames` 启用 rename 检测。

### D8: Diff 类型——复用 Vec<DiffResponse> + DiffManager（避免类型爆炸与两套 Diff 路径）
GitLogDiffHandler 复用 diff-framework（3.3.3）的 `DiffManager::diff_commit` 生成 `Vec<DiffResponse>`，新端点 `/vcslog/:project_id/commit/:hash/diff` 作为既有 `/repos/:id/diff/commit/:sha` 的 alias（handler 内调 `state.diff_manager.diff_commit`）。不新建 `DiffData` 类型，避免类型爆炸与两套 Diff 路径（违反同类模式扩散排查规范）。

## Non-goals

- VcsLog 框架本身（3.3.4 已交付）
- Git 命令框架（3.4.1 已交付，本 change 改造 log_stream）
- Log UI 渲染（3.3.4 + UI 框架已交付）——但前端 VcsLogDetailPanel.vue 接线 `/signature` + `/diff` 端点属本 change 范围
- 文件历史与 Annotate（3.4.9 提供）
- Graph 构建算法（VcsLog 框架 3.3.4 已交付）
- **GitLogIndexer 持久化索引**（D4：仅内存缓存，持久化推迟到 3.3.4-b SQLite）
- **SSH/X.509 签名类型**（D5：仅 GPG，< 1% 场景）
- **两 commit 间 Diff**（D7：留给 3.4.9 文件历史）
- **下游接口 `get_commit_signature`**（超提案 §2.2 范围）
- **重新集成 `notify` crate**（VFS 框架 nio-fs 已归档且 notify 已集成，本 change 订阅 VFS sink，D3）

## Risks

| 风险 | 影响 | 缓解策略 |
|------|------|---------|
| 大仓库 Log 加载慢 | UI 卡顿 | 流式加载 + 分页 + 后台索引 + 30s 超时（D2） |
| 持锁 await 子进程 | 所有 GET 阻塞 60s | `drop(repo_guard)` 前置（P0 约束，参考 experience_holding-lock-await-subprocess-blocks-get-60s） |
| Windows spawn 弹窗 | 每次 GET 弹 CMD 窗口 | 所有 spawn 路径设 `windowsHide:true`（P0 约束，参考 experience_coding-pattern_windows-spawn-missing-create-no-window-flag） |
| 空仓库 git log 非零退出码 | 空仓库打开失败 | 识别 stderr "does not have any commits yet" 返回空 Vec（P0 约束） |
| commit message 含 NUL/RS | 解析错位 | 单测验证 git 行为 + 降级按行解析（P0 约束，D2） |
| GPG agent 密码提示阻塞 UI | UI 卡死 | `git verify-commit` 5s 超时返回 Unknown（P0 约束，D5） |
| Ref 变更未及时通知 | Log 显示过时 | 订阅 VFS sink + 命令完成 hook（D3） |
| 签名加载阻塞 UI | 用户体验差 | 异步加载 + LRU 缓存 + `Arc<RwLock>`（D5） |
| Graph 构建性能 | 大仓库卡顿 | VcsLog 框架已优化（D6，本 change 不负责） |
| Git 版本格式差异 | 解析失败 | NUL 分隔 + 固化 `--no-color`（不使用 `--no-pager`）（D2） |
| shallow clone grafted parent | Graph 引用不存在 hash | 标记"不可达"，Graph 框架容忍 |

## Cross-Platform

- 路径编码：`run_utf8` 固化 `core.quotepath=false`（对齐既有约束）
- 路径分隔符：`git -C` 接受 Windows 反斜杠，无需转换
- CRLF：`core.autocrlf=false` 固化（对齐既有约束）
- spawn 弹窗：**所有** spawn 路径（log_stream/for-each-ref/verify-commit/show）须设 `windowsHide:true`/`CREATE_NO_WINDOW`；pre-commit hook 强制检查（P0 约束）
