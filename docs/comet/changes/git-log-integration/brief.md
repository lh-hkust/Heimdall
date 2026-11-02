# 目标

参考 Rebased（DetachHead/rebased）项目 git4idea 插件 `backend/src/log/` 模块，为 Heimdall VCS 平台抽象层补齐 Git Log 集成的完整生产实现：把 `git log` / `git for-each-ref` / `git verify-commit` / `git show` 命令输出转换为 VcsLog 框架（3.3.4）所需的 `Commit` / `Ref` / `Graph` / `Diff` / `Signature` 数据模型，作为 Log UI 渲染的数据源。本 change **扩展** `git4idea-cmd-framework`（3.4.1）已交付的 `GitLogProvider`（`read_recent_commits` 已实现真实流式读取，其余 7 方法空实现 + `timestamp=0` 占位），并新增 `GitLogParser` / `GitRefManager` / `GitLogIndexer` / `GitLogDiffHandler` / `GitCommitSignatureLoader` 五个组件。

来源文档：`<本地知识库>/proposals/phase-3-git-core/02-git-log-integration.md`，读取状态 `complete`。

# 范围

## 来源覆盖

| 来源单元（章节） | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由/替代关系 |
|----|----|----|----|----|----|----|
| §1 目标与范围 / §1.1 目标 | complete | 实现 GitLogProvider + GitLogParser + GitRefManager + GitLogIndexer + GitLogDiffHandler + GitCommitSignatureLoader | spec §概述 / §Requirement: GitLogProvider | A1 | covered | 当前有效可执行单元 |
| §1.2 功能范围（6 组件） | complete | 6 组件 | spec §Requirement: 各组件 | A1-A6 | covered | 当前有效可执行单元 |
| §1.3 不在范围内 | complete | 排除项 | spec §Non-goals | — | non-goal | 明确排除 |
| §2 上游依赖 | complete | 依赖 3.3.4/3.4.1/3.3.1 | spec §Architecture §Dependencies | — | background | 背景信息 |
| §2.2 接口契约约定 | complete | 上游 LogProvider+GitHandler + 下游 GitLogProvider 接口 | spec §Architecture §Interface Contracts | A1 | covered | 当前有效可执行单元（下游 `get_commit_signature` 移除，超范围） |
| §3.1 GitLogProvider 数据加载 | complete | 三层加载（第一块/最近提交/全量 hash） | spec §Requirement: GitLogProvider §Data Loading | A1 | covered | 当前有效可执行单元 |
| §3.2 `git log` 命令构造 | complete | 固定格式串 + %P + %D | spec §Requirement: Command Construction | A2 | covered | 当前有效可执行单元 |
| §3.3 GitLogParser 输出解析 | complete | 状态机逐行 + 流式 | spec §Requirement: GitLogParser | A2 | covered | 当前有效可执行单元 |
| §3.4 GitRefManager | complete | 分支/Tag/特殊引用 + for-each-ref + ref 查询 | spec §Requirement: GitRefManager | A3 | covered | 当前有效可执行单元 |
| §3.5 GitLogIndexer | complete | 索引内容/存储/增量更新 + 后台线程 + 损坏重建 | spec §Requirement: GitLogIndexer | A4 | covered | 当前有效可执行单元（持久化降级为内存缓存，D4 决策） |
| §3.6 GitLogDiffHandler | complete | commit Diff + 单文件 Diff（两 commit 间 Diff 留给 3.4.9） | spec §Requirement: GitLogDiffHandler | A5 | covered | 当前有效可执行单元（两 commit 间 Diff 标注 non-goal） |
| §3.7 GitCommitSignatureLoader | complete | 异步加载 + GPG（SSH/X.509 标注 non-goal） | spec §Requirement: GitCommitSignatureLoader | A6 | covered | 当前有效可执行单元（SSH/X.509 标注 non-goal） |
| §4 实现要点（决策问题清单） | complete | 6 类决策点 | spec §Decisions | — | covered | 用户决策已确认（D1-D8） |
| §5 验收标准 | complete | 功能 6 + 性能 4 + 兼容性 3 | spec §Requirement: 各 Scenario | A1-A13 | covered | 当前有效可执行单元 |
| §6 关键参考代码路径 | complete | 原仓库 6 Java 类 + L1/L2 报告路径 | spec §Architecture §Reference Paths | — | background | 背景信息 |
| §7 风险与缓解 | complete | 6 项风险 + 大仓库/Ref 监听深入分析 | spec §Risks | — | background | 背景信息 |
| §8 会话指引 | complete | 会话输入/产出/决策点/协作/后续 | spec §Architecture | — | background | 背景信息 |

# 非目标

- VcsLog 框架本身（3.3.4 已交付，本 change 消费其 `VcsLogProvider` trait + `graph/` 模块）
- Git 命令框架（3.4.1 已交付，本 change 改造 `log_stream` 格式 + 扩展 `LogCommitEntry` 字段）
- Log UI 渲染（3.3.4 + UI 框架已交付）——但**前端 VcsLogDetailPanel.vue 接线 `/signature` + `/diff` 端点属本 change 范围**（避免端点 dead code，参考项目记忆 experience_vfs-module-implemented-but-not-wired-to-routes）
- 文件历史与 Annotate（3.4.9 提供，依赖本 change 的 Log 数据接口）
- Graph 构建算法（VcsLog 框架 3.3.4 `graph/` 模块已交付，本 change 仅提供 `parents` 字段供 Graph 消费）
- **GitLogIndexer 持久化索引**（D4 决策：仅内存缓存，复用 vcslog TopCommitsCache；持久化推迟到 3.3.4-b SQLite 子 change，避免 JSON→SQLite 迁移成本）
- **SSH/X.509 签名类型**（D5 决策：仅 GPG；SSH/X.509 < 1% 场景，留给后续优化）
- **两 commit 间 Diff**（D7 决策：留给 3.4.9 文件历史）
- **下游接口 `get_commit_signature`**（超提案 §2.2 范围，签名通过 `/signature` 端点暴露即可）
- **重新集成 `notify` crate**（VFS 框架 nio-fs 已归档且 notify 已集成，本 change 直接订阅 VFS sink，D3 决策）

# 验收示例

### Scenario: 打开 Git 仓库，Log UI 显示最近的 commit 列表
Given 用户已启动 Heimdall 且已打开一个 Git 仓库
When 用户在工具窗口点击 "VcsLog" Tab
Then VcsLog 面板显示最近 1000 条 commit 列表（默认第一块大小）且每条 commit 显示 hash/author/subject/时间且列表首屏加载时间 < 1s

### Scenario: Log 中显示分支、Tag、远端 ref
Given 仓库有本地分支 main/dev、远端分支 origin/main、Tag v1.0
When 用户打开 VcsLog Tab
Then commit 列表中对应 commit 行显示分支名 main/dev、远端 ref origin/main、Tag v1.0 标签

### Scenario: 点击某个 commit，显示该 commit 的 Diff
Given VcsLog 列表已加载且用户点击某条 commit
When 用户在详情面板查看 Diff
Then 详情面板显示该 commit 的完整 Diff（含变更文件列表与每个文件的 diff 内容）且 Diff 加载时间 < 500ms

### Scenario: 过滤 Log（按 author、message），结果正确
Given VcsLog 列表已加载
When 用户在过滤栏输入 author="alice" 且 text pattern="fix"
Then 列表只显示 author 为 alice 且 message 匹配 "fix" 的 commit

### Scenario: GPG 签名的 commit 显示签名状态
Given 仓库存在 GPG 签名的 commit
When 用户打开 VcsLog Tab
Then 签名 commit 行显示签名状态（Verified/Unverified/Unknown/None）且签名加载不阻塞 Log 渲染（先渲染后补签名）且未配置 GPG 时静默跳过（显示 None）

### Scenario: 后台索引完成后，全量 hash 查询可用
Given 仓库 commit 数 > 1000
When 用户打开 VcsLog Tab 且后台索引完成
Then 全量 hash 查询返回全部 commit hash 且索引不阻塞 UI 且索引损坏时自动重建

### Scenario: 第一块加载（1000 条 commit）< 1s
Given 仓库有 >= 1000 条 commit
When 用户首次打开 VcsLog Tab
Then 第一块加载完成时间 < 1s（单测 `std::time::Instant` 计时断言，10 万 commit 大仓库标注"需人工验收"）

### Scenario: 大仓库（10 万 commit）首屏 < 5s
Given 仓库有 10 万 commit
When 用户首次打开 VcsLog Tab
Then 首屏渲染完成时间 < 5s（标注"需人工验收"，E2E 不测时间避免 flaky，对齐 vcslog-framework D27）

### Scenario: 后台索引不阻塞 UI
Given 仓库正在后台索引
When 用户在 UI 执行其他操作（切换 Tab/编辑文件）
Then UI 响应正常，不卡顿

### Scenario: 点击 commit 显示 Diff < 500ms
Given VcsLog 列表已加载
When 用户点击某条 commit 查看 Diff
Then Diff 显示时间 < 500ms（单测 Instant 计时断言）

### Scenario: 支持 git 2.20+ 的所有稳定版本
Given git 版本为 2.20+
When GitLogProvider 执行 `git log`
Then 命令成功执行（格式参数兼容 git 2.20+）

### Scenario: 大仓库（如 Linux kernel）Log 可加载
Given 仓库有 10 万+ commit
When 用户打开 VcsLog Tab
Then Log 可加载（流式 + 后台索引）且首屏 < 5s

### Scenario: 签名验证支持 GPG
Given commit 用 GPG 签名
When GitCommitSignatureLoader 验证签名
Then GPG 类型支持（SSH/X.509 标注 non-goal，留给后续优化）

# 约束与不变量

## 通用约束
- 所有方法为 `async fn`（tokio current_thread 兼容，对齐 vcslog-framework 约束）
- 禁止 `std::fs::read` —— 用 `tokio::fs::read`（对齐 `vfs/mod.rs` 设计约束）
- 禁止 `std::thread::sleep` —— 用 `tokio::time::sleep`
- 重 IO 操作（git 进程 spawn）必须 `tokio::task::spawn_blocking` 包裹
- `git log` 流式读取必须用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`（避免大仓库阻塞 reactor，对齐 vcslog-framework D15 P0 风险）

## P0 并发约束（来自边界审视，必须显式写入避免回退）
- **持锁 await 子进程禁止**：`read_recent_commits` 须在调 `log_stream` 前 `drop(repo_guard)`，禁止持锁 await 子进程（参考项目记忆 experience_holding-lock-await-subprocess-blocks-get-60s 的 21 handler 阻塞所有读端点教训）
- **所有 spawn 路径设 `windowsHide: true` / `CREATE_NO_WINDOW`**：覆盖 `log_stream` / `for-each-ref` / `verify-commit` / `show` 全部 spawn 路径（参考项目记忆 experience_coding-pattern_windows-spawn-missing-create-no-window-flag，一处遗漏导致每次 GET 弹 CMD 窗口）；pre-commit hook 强制检查
- **`log_stream` 设超时（30s）+ `CancellationToken`**：大仓库超时取消子进程并返回 error，避免长期占用 reactor
- **`git verify-commit` 设超时（5s）**：避免卡在 GPG agent 密码提示阻塞 UI
- **签名 LRU 缓存用 `Arc<RwLock>`**：避免 thundering herd（参考项目记忆 experience_global-singleton-no-per-repo-keying-cross-talk）

## P0 解析约束
- **commit message 不含 NUL/RS 假设须显式声明 + 单测验证**：git 内部 commit object 不允许 NUL，`%B` 不会输出 NUL/RS；解析器须单测验证此假设，若假设错误则降级为按行解析
- **`run_utf8` 须读 `out.success` 而非假设 exit 0**：参考项目记忆 experience_git-run-utf8-ignores-exit-code-false-exists
- **stderr 与 stdout 分离**：只解析 stdout，stderr warning 不影响解析
- **二进制 commit message 用 `String::from_utf8_lossy`**：不 panic
- **超长 commit message body 上限 64KB**：超限截断并 warning

## P0 git 命令约束
- **空仓库（无 commit）返回空 Vec（非 error）**：`git log` 在无 commit 仓库返回非零退出码 + stderr "does not have any commits yet"，`log_stream` 须识别此场景返回空流而非 error
- **shallow clone grafted parent 标记"不可达"**：Graph 框架须容忍

## 数据类型约束
- timestamp 必须为 epoch 秒（修复 MVP 用 0 占位，改用 `%ct` 格式）
- `GitLogProvider` 持 `Arc<GitRepositoryManager>` + `Arc<GitExecutor>`（对齐 MVP 既有结构）
- 不破坏既有 `VcsLogProvider` trait 签名（非破坏性扩展，对齐 D10）
- `GitRepository.current_branch` 类型为 `Option<GitBranch>`，`.name` 为 `String`（修正 spec 措辞）
- `LogCommitEntry` 须扩展字段：`author_email` / `committer` / `committer_email` / `commit_time`（epoch）/ `body` / `decoration`（跨 crate 改 git-cmd）
- `supports_indexing()` 覆盖为 `true`（有 GitLogIndexer），`read_all_hashes` 必须同时实现
- `MockVcsLogProvider` 保留供 `#[cfg(test)]` 单测使用，生产 AppState 注入点替换为 `GitLogProvider`

## Ref 管理约束
- **`for-each-ref --format=%(refname)` 输出 full refname**（`refs/heads/feature/foo`），解析器按前缀分类；禁止用 `contains('/')` 判断（参考项目记忆 experience_parse-branches-contains-slash-misclassifies-local-branches）
- **annotated tag 用 `%^{commit}` dereference**：`commit_hash` 字段为 dereferenced commit hash（非 tag object hash）
- **HEAD 通过 `git symbolic-ref HEAD` 加载**，ORIG_HEAD/FETCH_HEAD 通过文件读取

## Diff 约束
- **root commit 用 `git show <root>`**（禁止 `<root>^..<root>`，无 parent）
- **merge commit 用 `git show -m <merge>`**（显示每个 parent 的合并 diff）
- **二进制文件 diff 标记"二进制文件"不显示内容**
- **Diff 文件数上限 1000**，超限截断
- **`git show` 加 `--find-renames` 启用 rename 检测**

## 过滤约束
- **filter 下推用 `git log --grep=... --author=...`**（git 原生过滤，非内存过滤）；设超时
- **非法正则返回 error**（含 pattern 错误信息）
- **过滤结果为空返回空 Vec**（非 error）

# 决策

## D1: 代码组织——backend 内模块（非新 crate）+ 跨 crate 改 git-cmd
6 组件均在 backend 内（`backend/src/git_log_*.rs`），不新建 crate。但 `log_stream` 格式改造 + `LogCommitEntry` 字段扩展属跨 crate 改 `git-cmd`（`crates/git-cmd/src/lib.rs` + `backend/src/git_cmd_adapter.rs`）。理由：6 组件高度耦合共享 `GitExecutor` + `GitRepositoryManager` + `VcsLogProvider` trait（定义在 backend），新建 crate 会引入循环依赖；`log_stream` 改造不可避免（既有 5 字段 TAB 格式无法产出 11 字段 NUL 格式数据）。

## D2: 输出格式——文本格式 + NUL 分隔（改造 log_stream）
改造 `log_stream` 格式串为 `--pretty=format:%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x1e`（NUL 分隔字段，RS 分隔 commit），固化 `--no-color`（不使用 `--no-pager`——它是 git 全局选项须在 `log` 前，子进程无 TTY 时默认不分页）。扩展 `LogCommitEntry` 加 `author_email` / `committer` / `committer_email` / `commit_time`（epoch）/ `body` / `decoration` 字段。`%ct` 修复 MVP timestamp=0 占位。**核心假设**：git 内部 commit object 不允许 NUL/RS，`%B` 不会输出 NUL/RS——须单测验证。**`read_metadata` / `read_full_details` 必须实现**（调 `git log --no-walk --format=...` 按 hash 列表查询），否则 timestamp 修复对 UI 不可见（UI 渲染 `author_time/commit_time` 来自 `read_metadata`），且 filter 链断（`vcslog_top_commits_cache` 不填 → filter 降级到 VCS 阶段也空）。

## D3: Ref 监听——订阅 VFS sink（VFS 框架已归档，非 stale claim）
VFS 框架（nio-fs）已归档（2026-10-22）且 `notify = "6"` 已在 Cargo.toml + `backend/src/vfs/mod.rs` 已用 PollWatcher。本 change `subscribe_to_root_refresh_events` 应注册 VFS sink（监听 `.git/refs` 变化触发 ref 重新加载），命令完成 hook 作为补充而非主路径。修正原 spec D3 的"notify 留给 VFS 框架"stale claim。

## D4: 索引存储——仅内存缓存（持久化推迟到 3.3.4-b SQLite）
GitLogIndexer 仅实现"全量 hash 流式加载 + 内存缓存"（复用 vcslog TopCommitsCache），不实现持久化索引。理由：vcslog-framework 已规划 SQLite 持久索引作为 3.3.4-b 后置子 change，本 change 用 JSON 文件会与 SQLite 路径冲突产生迁移成本；Heimdall 目标用户非 Linux kernel 级仓库，流式加载 + 内存缓存已覆盖 95% 场景。A4/A9 验收调整为"全量 hash 流式查询可用（非持久化）"。

## D5: 签名加载——异步 + 缓存 + 仅 GPG
签名异步加载（先渲染后补签名），结果缓存（LRU 容量 1000，按 commit hash，`Arc<RwLock>` 避免 thundering herd）。**仅支持 GPG**（`git verify-commit`），SSH/X.509 标注 non-goal（< 1% 场景，留给后续优化）。未配置 GPG 或 GPG 未安装（ENOENT）静默跳过（`None`），加载失败或超时返回 `Unknown`（非报错）。GPG 退出码映射：0=Verified, 1=Unverified, 其他=Unknown。

## D6: Graph 构建——VcsLog 框架负责（已核实 graph/ 模块交付）
Graph 由 VcsLog 框架（3.3.4 `graph/` 模块，已核实 `backend/src/vcslog/graph/mod.rs` 导出 PermanentGraph/VisibleGraph/GraphLayoutBuilder）负责，本 change 仅提供 `TimedVcsCommit.parents` 供 Graph 消费。Graph 算法版本与深度限制属 VcsLog 框架范畴（non-goal）。

## D7: Diff 范围——commit 完整 Diff + 单文件 Diff（两 commit 间 Diff 留给 3.4.9）
GitLogDiffHandler 仅实现"commit 的完整 Diff"（`git show <hash>`）+ "单文件在某 commit 的 Diff"（`git show <hash> -- <file>`）。"两 commit 间 Diff"留给 3.4.9 文件历史。root commit 用 `git show <root>`（禁止 `<root>^..<root>`）；merge commit 用 `git show -m <merge>`；二进制文件标记"二进制文件"不显示内容；Diff 文件数上限 1000，超限截断。

## D8: Diff 类型——复用 Vec<DiffResponse> + DiffManager（避免类型爆炸与两套 Diff 路径）
GitLogDiffHandler 复用 diff-framework（3.3.3）的 `DiffManager::diff_commit` 生成 `Vec<DiffResponse>`，新端点 `/vcslog/:project_id/commit/:hash/diff` 作为既有 `/repos/:id/diff/commit/:sha` 的 alias（handler 内调 `state.diff_manager.diff_commit`）。不新建 `DiffData` 类型，避免类型爆炸与两套 Diff 路径（违反同类模式扩散排查规范）。

# 待解决问题

无（所有决策已确认，无 `[blocking]` 项）。

# 验证预期

- 后端 `cargo build --release` 成功
- 后端 `cargo test` 单测全绿（覆盖 6 组件核心逻辑 + 解析器状态机 + 索引 + 签名 + diff + 边界场景）
- 前端 `npm run build`（VITE_E2E=1）成功
- 前端 VcsLogDetailPanel.vue 接线 `/signature` + `/diff` 端点（避免端点 dead code）
- E2E 套件 `frontend/tests/vcslog-framework-test.mjs`（既有）+ 新增 `git-log-integration-test.mjs` 全绿
- 性能验收降级为单测 `std::time::Instant` 计时断言（1000 commit < 1s）+ 人工验收（10 万 commit < 5s），E2E 不测时间避免 flaky（对齐 vcslog-framework D27）
- 签名 E2E 用单测 Mock GitExecutor 返回固定签名输出验证状态映射，真实 GPG fixture 标注"需人工验收"
- 鉴别力受控实验：剥离 `GitLogProvider::read_recent_commits` 核心逻辑后，相关断言变红
- 3 连跑稳定（逐次打印末行汇总）
