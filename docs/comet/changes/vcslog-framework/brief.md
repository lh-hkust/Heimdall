# Outcome

为 Heimdall 实现 VcsLog 框架核心基座（3.3.4-a），提供与具体 VCS 解耦的 Log 数据模型、VcsLogProvider 抽象、PermanentGraph/VisibleGraph 图表渲染、过滤三层降级、内存缓存与编辑器窗口模式 UI 集成契约，保留 Rebased "Log 默认在编辑器窗口" 的核心定制，为 3.4.2 Git Log 集成提供 Provider 实现契约。本次为阶段 2 VCS 平台抽象的 3.3.4-a（核心基座），依赖 3.2.1 UI 框架（已交付）、3.1.3 VFS（已交付）、3.1.4 进程执行框架（已交付）；不实现 GitLogProvider 具体实现、`git log` 命令构造与解析、Git Refs 管理、GPG 签名加载、Git Log Diff Handler（属 3.4.2 Git Log 集成）。SQLite 持久化索引、多 root 合并、多 Log Tab 持久化作为 3.3.4-b/c-d 后置子 change，本提案仅交付核心基座 + 接口契约 + UI 集成。

# Scope

# Scope

## Source coverage

来源文档：`<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\04-vcs-log-framework.md`

| 来源单元 | 定位 | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由 |
|---------|------|---------|---------|-----------|---------|---------|------|
| §1 目标与范围 | 提案第 1 节 | complete | 可执行 | spec.md §1 | A1-A9 | covered | VcsLog 框架目标与范围 |
| §2 上游依赖 | 提案第 2 节 | complete | 可执行 | spec.md §2 | — | background | 依赖 UI 框架(3.2.1)、VFS(3.1.3)、进程执行(3.1.4) |
| §3.1 Log 数据模型 | 提案第 3.1 节 | complete | 可执行 | spec.md §3.1 | A1 | covered | Commit/Ref/User/CommitId 层次结构 |
| §3.2 Log 数据提供者抽象 | 提案第 3.2 节 | complete | 可执行 | spec.md §3.2 | A2 | covered | VcsLogProvider trait + RefsLoadingPolicy |
| §3.3 Log 图表渲染 | 提案第 3.3 节 | complete | 可执行 | spec.md §3.3 | A3 | covered | PermanentGraph + VisibleGraph + 图表绘制 |
| §3.4 Log 过滤与搜索 | 提案第 3.4 节 | complete | 可执行 | spec.md §3.4 | A4 | covered | 8 类过滤 + 三层降级 Memory→Index→VCS |
| §3.5 Log 持久化索引 | 提案第 3.5 节 | complete | 可执行 | spec.md §3.5 | A5 | covered | SQLite 后端 + message trigram + 大仓库跳过 |
| §3.6 编辑器窗口 vs 工具窗口 | 提案第 3.6 节 | complete | 可执行 | spec.md §3.6 | A6 | covered | Rebased 定制，默认编辑器窗口 |
| §3.7 Log 详情面板 | 提案第 3.7 节 | complete | 可执行 | spec.md §3.7 | A7 | covered | commit message/refs/修改文件/Diff 预览 |
| §3.8 用户感知行为 | 提案第 3.8 节 | complete | 可执行 | spec.md §3.8 | A1-A9 | covered | 用户视角端到端行为 |
| §4 实现要点 | 提案第 4 节 | complete | 背景 | — | — | background | 决策问题已由用户确认（见 Decisions） |
| §5 验收标准 | 提案第 5 节 | complete | 可执行 | spec.md §5 | A1-A9 | covered | 全部验收项映射 |
| §6 关键参考代码路径 | 提案第 6 节 | complete | 背景 | — | — | background | Rebased 参考代码定位 |
| §7 风险与缓解 | 提案第 7 节 | complete | 背景 | — | — | background | 风险已纳入实现策略 |
| §8 会话指引 | 提案第 8 节 | complete | 背景 | — | — | background | 开发顺序参考 |

## 功能范围（核心基座 3.3.4-a）

- Log 数据模型（对应 `platform/vcs-log/api`）：TimedVcsCommit、VcsShortCommitDetails、VcsCommitMetadata、VcsFullCommitDetails、VcsRef、VcsRefType、VcsUser、CommitId（hash + repo_id，repo_id 兼容 3.3.1 GitRepository.id）。
- Log 数据提供者抽象（对应 `platform/vcs-log/api`）：VcsLogProvider trait（async 方法，接收 `repo_id: String` 兼容 3.3.1 GitRepository.id，避免 3.3.1 交付后接口契约变更）、RefsLoadingPolicy（FromLoadedCommits / LoadAllRefs）。
- Log 图表渲染（对应 `platform/vcs-log/graph` + `graph-api`）：PermanentGraph（节点+边+布局，**按 project_key 跨 Tab 共享**）、VisibleGraph（过滤后视图，每 Tab 独立）、GraphLayoutBuilder（**简化版**分支线计算：非 merge commit 继承 first parent 列，merge commit 分配新列；完整 Rebased 算法后置）、GraphCommitCellRenderer（节点圆点）、VcsLogLabelPainter（Ref 标签）。
- Log 过滤与搜索（对应 `platform/vcs-log/impl/visible`）：8 类过滤（Branch/Author/Date/Text/Structure/Parent/Range/Hash）+ 三层降级（Memory → VCS，**Index 阶段后置到 3.3.4-b**）。多类过滤 AND 组合，同类多值 OR 组合。
- Log 详情面板（对应 `platform/vcs-log/impl/ui/details`）：commit message、refs、containing branches、修改文件列表（VcsChange 独立类型，与 3.3.2 工作区 Change 区分）、Diff 预览（3.3.3 未交付前显示占位提示 "Diff 框架未就绪"，3.3.3 交付后按 props 契约接入 FrameDiffPreview）、GPG 签名状态预留位（3.4.2 实现前显示 Unknown）。
- Log 编辑器窗口模式（Rebased 定制）：editor store `tabType: 'file' | 'vcs-log'` 判别（**不引入 VcsLogVirtualFileSystem/VcsLogFile/VcsLogEditor 三层抽象**），VcsLog Tab 用 `tabType === 'vcs-log'` + `logId` + `logProjectId` + `logFilter` 字段。
- Log 工具窗口模式（可选）：底部 Changes 工具窗口的 Log Tab。
- 多 Log Tab（前端）：vcsLog store `Map<logId, VcsLogState>`，每个 Tab 独立 VisibleGraph + filter，PermanentGraph 跨 Tab 共享。后端**无状态**（REST API），前端持有 logId + PermanentGraph 引用。
- Log 内存缓存：TopCommitsCache（环形缓冲 N=1000）、MiniDetailsGetter（lru crate LRU 5000）、CommitDetailsGetter（lru crate LRU 100），**与 IndexingService 共享 200MB 全局索引内存上限**（GLOBAL_INDEX_MEMORY_LIMIT_BYTES）。
- Log 设置：`vcslog_show_in_editor`（默认 true，Rebased 行为）。`vcslog_indexing_enabled` 和 `vcslog_big_repo_threshold` 后置到 3.3.4-b（SQLite 索引子 change）。
- Log refresh 调度器：VFS watcher 检测 .git/refs 变化触发 refresh，debounce 防抖，旧 refresh 任务取消（CancellationToken）+ 版本号比对丢弃旧结果。
- PermanentGraph 内存上限保护：`PERMANENT_GRAPH_MAX_NODES=10000`（~1MB 上限），超限降级为最近 N 条子图 + 日志警告 + UI 提示。
- VcsLogProvider 接口契约文档：独立文件 `docs/comet/changes/vcslog-framework/vcslog-provider-contract.md`，归档时同步到 `docs/comet/specs/heimdall/vcslog-provider-contract.md`。

## 后置子 change（3.3.4-b/c-d，本提案不实现）

- **3.3.4-b SQLite 持久化索引**：rusqlite bundled（或 sled 纯 Rust 替代）、message trigram、VcsLogBigRepositoriesList 跳过、索引版本化、VcsLogCachesInvalidator 清空、`vcslog_indexing_enabled` + `vcslog_big_repo_threshold` 设置项。本提案 Index 阶段降级为 VCS 直接过滤，Index 阶段空实现（trait 方法保留，3.3.4-b 实现）。
- **3.3.4-c 多 Log Tab 持久化 + Tab 标题持久化**：VcsLogEditorTabNameCache，跨重启恢复 Tab。
- **3.3.4-d 多 root 合并**：VcsLogMultiRepoJoiner 按 commit time 合并 + 按 root 着色。依赖 3.3.1 Git 仓库模型的多仓库映射。本提案仅支持单 root。

# Non-goals

- GitLogProvider 具体实现（由 3.4.2 Git Log 集成提案负责）。
- `git log` 命令构造与解析（由 3.4.2 负责）。
- Git Refs 管理（由 3.4.2 负责）。
- GPG 签名加载（由 3.4.2 负责，本提案仅预留 UI 状态位）。
- Git Log Diff Handler（由 3.4.2 负责，本提案复用 3.3.3 Diff 框架）。
- 3.3.3 Diff 框架本身（由 3.3.3 Diff 框架提案负责，本提案复用；3.3.3 未交付前 Diff 预览显示占位提示）。
- 3.3.1 Git 仓库模型（由 3.3.1 提案负责，本提案通过 VcsLogProvider `repo_id` 抽象解耦；3.3.1 交付后 VcsLogProvider 接收 `repo_id: String` 即 GitRepository.id，无需接口契约变更）。
- 3.3.2 变更跟踪的 Change 类型（由 3.3.2 负责；本提案 VcsChange 是 commit 历史快照（不可变），与 3.3.2 工作区 Change（可变）独立类型）。
- 完整 14 种 GPG 签名状态码（G/B/U/X/Y/R/E/N）的验证逻辑——本提案仅预留 UI 四态（Verified/Unverified/Unknown/None），完整状态码由 3.4.2 实现。
- **SQLite 持久化索引 + message trigram + BigRepositoriesList + CachesInvalidator（属 3.3.4-b 后置子 change）**。本提案 Index 阶段降级为 VCS 直接过滤，Index 阶段空实现。
- **多 root 合并 VcsLogMultiRepoJoiner（属 3.3.4-d 后置子 change）**。本提案仅支持单 root。
- **多 Log Tab 的 Tab 标题持久化 VcsLogEditorTabNameCache（属 3.3.4-c 后置子 change）**。本提案仅实现内存中 Tab 管理。
- **VcsLogVirtualFileSystem/VcsLogFile/VcsLogEditor 三层抽象**（JVM VirtualFileSystem 在 Web 端无对应物，过度设计；本提案用 editor store `tabType` 判别替代）。
- **完整 Rebased GraphLayoutBuilder 算法**（约 500-1000 行 Kotlin，参考代码本地不可用；本提案实现简化版布局，完整算法后置）。
- 持久索引的 PHM 旧实现——仅实现 SQLite 后端（3.3.4-b），PHM 不迁移。
- 跨平台 GPG 验证（参考 IJent Rust 实现）——由 3.4.2 负责。
- **VcsLogProvider get_signature_status 方法**（3.4.2 时再添加，trait 可扩展非破坏性变更；本提案不提前定义）。

# Acceptance examples

## A1: Log 数据模型不变量

- TimedVcsCommit 的 `eq`/`hash` 仅依据 hash（与 root、timestamp、parents 无关）。
- 同一 root 内 hash 唯一；不同 root 内同 hash 视为不同 CommitId（CommitId = hash + root）。
- VcsShortCommitDetails 继承 TimedVcsCommit，新增 root/subject/author/committer/authorTime/commitTime。
- VcsCommitMetadata 继承 VcsShortCommitDetails，新增 fullMessage。
- VcsFullCommitDetails 继承 VcsCommitMetadata，新增 changes 集合。
- VcsRef 含 commitHash/name/type/root；VcsRefType.isBranch() 区分 branch/tag/remote。
- VcsUser 含 name/email；VcsUserRegistry 跨 root 收集与去重。

## A2: VcsLogProvider 抽象与 RefsLoadingPolicy

- VcsLogProvider trait 定义 async 方法：read_recent_commits、read_all_hashes、read_metadata、read_full_details、get_commits_matching_filter、get_current_user、get_current_branch、get_containing_branches、resolve_reference、is_full_hash、subscribe_to_root_refresh_events。
- RefsLoadingPolicy::FromLoadedCommits 仅加载与已加载 commits 相关的 refs（快速首屏）。
- RefsLoadingPolicy::LoadAllRefs 加载全部 refs，带 previously_loaded_refs 用于增量。
- VcsLogProvider 属性查询：LIGHTWEIGHT_BRANCHES、SUPPORTS_INDEXING、SUPPORTS_LOG_DIRECTORY_HISTORY、HAS_COMMITTER。
- trait 对象须可被 Mock（3.4.2 GitLogProvider 实现前，本提案用 Mock VcsLogProvider 验证 UI 框架）。

## A3: PermanentGraph 与 VisibleGraph 图表渲染

- PermanentGraph 含节点（0..N-1）+ 有向边（子→父）+ 布局（每行列位置）+ 分支头集合。
- PermanentCommitsInfoImpl 维护外部 CommitId 与内部 nodeId 双向映射。
- GraphLayoutBuilder 计算分支线在每一行的列位置（复刻 Rebased 算法）。
- VisibleGraph 由 PermanentGraph + 过滤后的 matching_commits 生成，含 EdgePrintElement 与 NodePrintElement。
- GraphCommitCellRenderer 绘制 commit 节点圆点，颜色由 GraphColorGetter 提供。
- VcsLogLabelPainter 绘制 Ref 标签（Branch/Tag/RemoteBranch），紧凑模式合并同 type ref。
- 当前 HEAD 标识显示特殊图标，排在 labels 首位。
- 图表交互：点击节点刷新详情面板、右键节点弹出 ContextMenu、Hover 显示 tooltip、键盘 `Alt+G` 新开 Log Tab。

## A4: 过滤与三层降级

- 支持 8 类过滤：Branch（多选本地/远端）、Author（从 VcsUserRegistry 列出）、Date（after/before 范围）、Text（`--grep` 模式，支持正则与大小写）、Structure（按文件/目录，转 `-- <path>`）、Parent（merge/普通 commit，`--min-parents`/`--max-parents`）、Range（`ref1..ref2` 表达式）、Hash（commit hash 前缀，支持 SHA-1/SHA-256）。
- 三层降级：Memory 阶段用 TopCommitsCache + commit_detailsGetter 内存过滤；Index 阶段用 SQLite 持久索引；VCS 阶段调 provider.get_commits_matching_filter 下推到 VCS 命令。
- FilterKind 性能分层：Memory → Index → Vcs → Mixed。
- 过滤响应：内存命中 < 500ms、索引命中 < 2s、VCS 命中取决于 VCS。

## A5: SQLite 持久化索引

- 索引位置：`<config_dir>/vcs-log/<project_name_hash>.<providers_hash>/vcs-log-v<DB_VERSION>-<INDEX_VERSION>.db`。
- 索引内容：commit hash、parent 关系、user（name/email）、修改文件 path 与变更类型、rename、message trigram。
- VcsLogPersistentIndex.VERSION（当前 1）与 SQLite 文件名绑定，版本升级自动失效旧索引。
- VcsLogBigRepositoriesList：commit 数超过阈值（默认 100000）的仓库跳过索引，只走 VCS 过滤。
- VcsLogCachesInvalidator：提供"清除所有缓存"端点，清空 SQLite + 内存缓存。
- message trigram：采用与 file-indexing 一致的 trigram 算法（复用现有 TrigramIndex 或新建 VcsLogMessagesTrigramIndex）。
- 索引构建不阻塞 UI（spawn_blocking + tokio::fs）。
- 索引版本升级自动失效旧索引（删除旧 db 文件 + 创建新 db）。

## A6: 编辑器窗口模式（Rebased 定制）

- 默认 `show_in_editor=true`（Rebased 行为），Log 显示在编辑器窗口 Tab。
- VcsLogVirtualFileSystem protocol = `vcs-log`，VcsLogFile 继承虚拟文件（路径 `vcs-log://<logId>`）。
- VcsLogEditor 把 VcsLogPanel 装入编辑器区域，与其他代码 Tab 共存。
- 多 Log Tab：每个 Tab 独立 logId（UUID），独立 MainVcsLogUi。
- 入口动作：`Alt+G` 新开 Log Tab（OpenAnotherLogTabAction）。
- 设置切换：Settings > Version Control > Log，选项 "Show the log in the editor window"，默认开启。
- 切换设置后，旧 UI 被 dispose，新 UI 创建（不重启应用）。

## A7: Log 详情面板

- Hash 与作者面板：显示 commit hash、author、committer、authorTime、commitTime。
- Commit message 面板：显示 subject + fullMessage，支持 navigate 回调。
- Refs 面板：显示指向该 commit 的 Branch/Tag/RemoteBranch（受 max.branches.shown / max.tags.shown 限制）。
- Containing Branches 面板：显示包含该 commit 的分支列表。
- 修改文件列表：基于 VcsFullCommitDetails.getChanges()，显示 path + 变更类型（M/A/D/R）。
- Diff 预览：复用 3.3.3 Diff 框架的 FrameDiffPreview，显示与父 commit 的 Diff。
- GPG 签名状态：预留 UI 三态（Verified/Unverified/Unknown），完整状态码由 3.4.2 实现。

## A8: 多 Log Tab 与多 root 合并

- 多 Log Tab：每个 Tab 独立 logId + 独立过滤 + 独立 MainVcsLogUi，互不干扰。
- `Alt+G` 新开 Log Tab，关闭 Tab 后清理对应 logId 的缓存与索引。
- 多 root 合并：VcsLogMultiRepoJoiner 按 commit time 合并多仓库的 PermanentGraph。
- 合并后的图表显示统一时间线，分支线按 root 着色区分。

## A9: Log 内存缓存与性能

- TopCommitsCache：缓存最近 N 条 commit 的 metadata（默认 N=1000）。
- MiniDetailsGetter：VcsShortCommitDetails 内存缓存（LRU，默认 5000 条）。
- CommitDetailsGetter：VcsFullCommitDetails 缓存（LRU，默认 100 条）。
- 单仓库 Log 首次加载 < 2 秒（1000 commit）。
- 大仓库（100 万+ commit）Log 加载 < 5 秒（分页 + 持久索引命中）。
- 内存占用 < 200 MB（含 Log 缓存）。
- 滚动到底自动加载更多 commit（VisiblePackRefresher）。

# Constraints and invariants

- 保持 `tokio current_thread` flavor——不引入多线程 runtime。所有 IO 用 `tokio::fs` 或 `spawn_blocking`，禁止 `std::fs::read`（会冻结 reactor）。
- 前端内嵌为单个可执行文件（rust-embed），新增前端依赖须纳入 Vite 构建产物。
- 写端点（清空缓存、切换设置）须遵循 CSRF 保护（`X-Heimdall-CSRF` header）+ `check_csrf_and_host` 双校验；GET 读端点用 `check_host`。
- 文件路径须经过 `sanitize_path` + `ensure_within` 校验（复用现有安全机制）。
- SQLite 跨平台编译：使用 `rusqlite` crate（`bundled` feature，避免系统 SQLite 依赖）。
- 大仓库保护：commit 数超过 `big_repo_threshold` 的仓库跳过索引，只走 VCS 过滤。
- 不破坏现有 `/api/repos/:id/log`、`/api/repos/:id/graph` 端点行为（保留 MVP 兼容）。
- 不破坏现有 RepoView 的 diff/conflict/graph/blame 视图切换。
- UI 还原 IntelliJ 经典 UI 风格，不套用 Element Plus 默认主题（与 ui-framework/file-indexing 已落地方向一致）。
- VcsLogProvider trait 须可被 3.4.2 GitLogProvider 实现，trait 设计须稳定。
- PermanentGraph 构建时校验 parent hash 必须在已加载集合中（parent 引用完整性）。
- VcsLogSorter.sortByDateTopoOrder 在拓扑序下兼顾日期序。
- Refs 完整性：refresh 时增量对齐，避免遗漏新 tag 指向未加载 commit。
- Hash 唯一性：同一 root 内 hash 唯一；TimedVcsCommit 系列的 `eq`/`hash` 仅看 hash。

# Decisions

## D1: 模块拆分——backend/src/vcslog/ 单模块，7 个子模块

**决定**：在 `backend/src/vcslog/` 下拆分 7 个子模块（api/graph/data/index/ui/editor/tabs），而非 7 个独立 crate。

**理由**：Heimdall 后端是单 crate `heimdall-backend`，与 Rebased 多 crate 结构不同。子模块拆分保留逻辑分离，避免多 crate 的编译复杂度。子模块：
- `vcslog/api/`：Log 数据模型、VcsLogProvider trait、CommitId、VcsRef、VcsUser。
- `vcslog/graph/`：PermanentGraph、VisibleGraph、GraphLayout、分支线计算。
- `vcslog/data/`：VcsLogData、VcsLogRefresher、VcsLogFilterer、VcsLogSorter、MultiRepoJoiner。
- `vcslog/index/`：VcsLogPersistentIndex、SQLite 后端、message trigram、BigRepositoriesList。
- `vcslog/ui/`：定义 UI 框架契约（前端实现图表/详情/过滤 UI）。
- `vcslog/editor/`：VcsLogVirtualFileSystem、VcsLogFile（编辑器窗口模式后端契约）。
- `vcslog/tabs/`：VcsLogTabsManager、IdeVcsLogManager 契约。

## D2: VcsLogProvider trait——async 方法 + tokio current_thread 兼容

**决定**：VcsLogProvider trait 使用 `async` 方法（通过 `async-trait` crate），所有方法返回 `Future<Output = AppResult<T>>`。

**理由**：tokio current_thread 下 IO 必须异步，否则冻结 reactor。3.4.2 GitLogProvider 实现时调用 `git log` 子进程（已通过 GitExecutor async 实现），trait 须为 async 以衔接。trait 对象须可 Mock（Box<dyn VcsLogProvider>）。

## D3: 持久索引后端——rusqlite bundled

**决定**：使用 `rusqlite` crate（`bundled` feature，自带 SQLite C 库编译），而非 `sqlx`。

**理由**：rusqlite bundled 避免系统 SQLite 依赖，跨平台编译一致（Windows/Linux/macOS）。sqlx 引入 async runtime 复杂度且需要 SQL 宏编译时检查。SQLite 单文件 db + WAL 模式满足 Log 索引的性能需求。索引版本号嵌入文件名（`vcs-log-v1-1.db`），版本升级自动失效。

## D4: 图表渲染——SVG + 虚拟滚动

**决定**：前端使用 SVG 渲染分支线 + 节点圆点 + Ref 标签，配合虚拟滚动（仅渲染可视区域）。

**理由**：现有 LogGraph.vue 已用 SVG，方向正确但需重构为 IntelliJ 经典 UI 风格。SVG 适合中等仓库（< 10000 commit），Canvas 适合超大仓库但开发复杂度高。本次先实现 SVG + 虚拟滚动，超大仓库（> 100000 commit）通过 VcsLogBigRepositoriesList 跳过索引 + 分页加载缓解。Canvas 方案后置可选。

## D5: 编辑器窗口模式——editor store Tab 类型判别（不引入 VcsLogVirtualFileSystem）+ path=`vcs-log://<logId>`

**决定**：在现有 `editor` store 的 `openTabs` 数组中新增 `tabType: 'file' | 'vcs-log'` 字段，VcsLog Tab 用 `tabType === 'vcs-log'` 标识，`logId`（UUID）+ `logProjectId` + `logFilter` 作为 vcs-log 专属字段。**`tab.path` 设为 `vcs-log://<logId>`**（非 null——path=null 会破坏 editor.js 8 处 `t.path === path` 索引逻辑，包括 activeTabObj computed/openFile 查重/closeTab/closeOthers/closeActive/saveTab 等；`vcs-log://<logId>` 不会与文件路径冲突，因文件路径无 `://` 协议前缀）。`EditorPane.vue` 模板层早分支：`<VcsLogPanel v-if="tab?.tabType === 'vcs-log'" :log-id="tab.logId" :log-project-id="tab.logProjectId" :log-filter="tab.logFilter" @close @activate @filter-change @refresh />`，**早于 detectFileType 调用**（避免对 `vcs-log://` 路径调用文件类型检测）。不引入 `VcsLogVirtualFileSystem`/`VcsLogFile`/`VcsLogEditor` 三层抽象（JVM VirtualFileSystem 在 Web 端无对应物，过度设计）。

**VcsLogPanel.vue props/emits 契约**：
- props: `{ logId: String, logProjectId: String, logFilter: Object|null }`（不传整个 tab 对象，避免与 editor store 的 file Tab 字段强耦合）
- emits: `['close', 'activate', 'filter-change', 'refresh']`（close(logId) → editor.closeTab + vcsLog.closeLogTab 双向同步；activate(logId) → editor.activateTab；filter-change(logId, filter) → vcsLog.setFilter；refresh(logId) → vcsLog.refreshLogTab）

**关闭 Tab 双向同步顺序**：先 `vcsLog.closeLogTab(logId)`（清理 logTabs Map + PermanentGraph 引用计数），后 `editor.closeTab(tab.path)`（从 openTabs 移除）。用 try/catch 包裹，一方失败另一方仍执行。createLogTab 失败回滚：先创建 vcsLog.logTabs 条目，再 push editor.openTabs；editor push 失败时 `vcsLog.logTabs.delete(logId)` 回滚。

**前置依赖**：editor store openTabs 渲染路径接线——当前 EditorArea.vue/EditorPane.vue 已实现但未接线到 RepoView（dead code）。vcslog-framework 须先补"editor store → RepoView mainView='editor' → EditorArea 渲染"接线（在 RepoView.vue 新增 mainView='editor' 状态 + watch editorStore.activeTab 自动切换），否则 D5 的 EditorPane 渲染路径不成立。

**理由**：现有 `editor` store 已支持 openTabs/activeTab 机制，扩展 `tabType` 字段后 VcsLog Tab 与代码 Tab 共存。`tab.path = vcs-log://<logId>` 保持与现有 `t.path === path` 索引逻辑兼容（8 处）。`Alt+G` 在 App.vue 应用级 keydown 注册（对齐 Ctrl+Alt+S 模式，非 RepoView 注册——避免卸载时未注销 + 多 RepoView 实例冲突），通过当前激活的 project 路由 Alt+G 到对应 RepoView。无项目（Welcome Tab）时 Alt+G 禁用（无 project_key 无法开 Log Tab）。

## D6: 多 Log Tab——前端 vcsLog store Map<logId, State> + PermanentGraph 跨 Tab 共享（按 project_key）+ 后端无状态

**决定**：每个 Log Tab 分配 UUID logId，新增 `frontend/src/stores/vcsLog.js` Pinia setup store 维护 `logTabs: Map<logId, VcsLogState>`（用 Map 而非数组，避免索引漂移）。`editor` store 的 `openTabs` 数组与 `vcsLog` store 的 `logTabs` Map 通过 `tab.logId` 关联。**PermanentGraph 按 project_key 跨 Tab 共享**：前端 vcsLog store 维护 `permanentGraphs: Map<project_key, PermanentGraph>`（JS 对象引用，非 Rust Arc——Arc 是 backend 概念，frontend 用普通对象引用），同一仓库多 Tab 共享同一份 PermanentGraph，每 Tab 仅持有独立 VisibleGraph + filter。**PermanentGraph 须用 `markRaw()` 标记**（跳过 Vue 深度响应式追踪，避免 1000+ commit 节点拖慢 vdom diff），用 `shallowRef` 包裹触发更新（不可变更新模式，创建新实例替换）。**VisibleGraph 用 `reactive({})` 深度追踪**（小数据量）。**后端无状态**（REST API），前端持有 logId + PermanentGraph 引用，后端不维护 logId → VcsLogData 映射（避免破坏 REST 无状态架构）。关闭 Tab 时检查 project_key 是否还有其他 Tab 引用，无引用才释放 PermanentGraph。

**Map 响应式策略**：`ref(new Map())` + `triggerRef(logTabs)` 强制触发（Vue 3.3+ API，Map.set 后手动触发依赖更新，避免 Vue 3.0-3.3 Map 响应式追踪不稳定问题）。或 fallback 用 `ref({})` 对象 + Object.keys 迭代（与现有 settings.js 一致）。

**理由**：logId 隔离避免多 Tab 状态污染。Map<logId, State> 比数组更稳定（无索引漂移）。PermanentGraph 跨 Tab 共享避免 5 Tab 同仓库 5 倍内存膨胀（节省 75%）。markRaw + shallowRef 避免 1000+ commit 节点的深度响应式追踪开销（参考项目记忆 experience_heimdall-low-memory-positioning-vs-index-cache-design-tension）。后端无状态保持 REST 架构一致性。关闭 Tab 时 `editor.closeTab` 与 `vcsLog.closeLogTab` 用 try/catch 双向同步（先 vcsLog 后 editor），一方失败另一方仍执行，避免幽灵 logTab。

## D7: 多 root 合并——按 commit time 合并 + 按 root 着色

**决定**：VcsLogMultiRepoJoiner 按 commit time 合并多仓库的 PermanentGraph，分支线按 root 着色区分。

**理由**：按 commit time 合并是 Rebased 默认行为，提供统一时间线。按 root 着色帮助用户区分不同仓库的分支。合并算法：各 root 的 PermanentGraph 节点按 timestamp 排序合并，边保持原 root 内的 parent 关系。

## D8: 过滤三层降级——Memory → VCS（Index 阶段后置到 3.3.4-b）

**决定**：本提案实现 Memory → VCS 两层降级：Memory（TopCommitsCache + MiniDetailsGetter 内存过滤）→ VCS（provider.get_commits_matching_filter 下推到 VCS 命令）。**Index 阶段（SQLite + trigram）后置到 3.3.4-b 子 change**，本提案 Index 阶段空实现（trait 方法保留，3.3.4-b 实现）。

**降级触发条件**（明确化）：
- Memory 阶段触发：TopCommitsCache 非空 + filter 仅含 Memory 可处理的类型（Branch/Author/Date/Hash）。
- Memory miss → VCS：TopCommitsCache 查询无结果 OR filter 含 Text/Structure/Parent/Range（Memory 无法处理）OR commit 数 > TopCommitsCache 容量（1000）。
- VCS 阶段：调 provider.get_commits_matching_filter 下推到 VCS 命令（3.4.2 实现）。
- FilterKind 性能分层：Memory → Vcs（Index 后置）。

**理由**：三层降级是 Rebased 核心性能优化，但 SQLite 引入二进制 +1.5-2MB（+20-27%）与 opt-level="z" 体积优先策略有张力，且增加编译时间 ~30s。本提案先交付 Memory + VCS 两层（满足 80% 场景），Index 阶段后置到 3.3.4-b 评估 sled（纯 Rust，+500KB-1MB）vs rusqlite bundled 取舍。多类过滤 AND 组合，同类多值 OR 组合。

## D9: message trigram——独立 VcsLogMessagesTrigramIndex 模块，复用算法不复用类型

**决定**：新建 `vcslog/index/` 子模块下的 `VcsLogMessagesTrigramIndex`，复用 file-indexing 的 trigram 算法（分词、trigram 提取、LRU 缓存），但**不共享 `Trigram` 类型**——commit message trigram 是只读追加型（commit 不可变），文件内容 trigram 是读写型（文件可改），生命周期与失效策略不同。

**理由**：file-indexing 的 TrigramIndex 设计针对文件内容（可变），commit message 不可变，复用类型会导致失效策略冲突。独立模块避免双索引系统混淆，复用算法避免重复开发。VcsLogMessagesTrigramIndex 适配 commit message 的短文本特性（subject + full_message）。

## D10: GPG 签名状态——UI 预留四态，3.4.2 实现 get_signature_status 方法（本提案不提前定义 trait 方法）

**决定**：本提案在详情面板预留 UI 四态（Verified/Unverified/Unknown/None），3.4.2 实现前默认显示 Unknown（"签名状态未知"，避免用户误以为未签名）。**本提案不提前定义 VcsLogProvider trait 的 `get_signature_status` 方法**——3.4.2 时再添加（trait 可扩展，非破坏性变更）。提前定义的接口契约可能不稳定（3.4.2 实现时若发现 `git log %G?` 命令需额外参数，签名变更）。

**理由**：GPG 签名状态码需从 `git log %G?` 获取，属"git log 命令构造与解析"（已排除）。本提案仅消费返回值渲染 UI 四态（Verified 绿色对勾/Unverified 红色叉/Unknown 灰色问号/None 无标识），3.4.2 实现 GPG 验证逻辑后填充完整状态码映射。

## D11: UI 还原 IntelliJ 经典风格——新组件自定义（用 `--ide-*` CSS 变量，禁用 `--el-*`）+ 选择器 `vcslog-` 前缀

**决定**：新增 `frontend/src/components/vcs-log/` 目录下的全部组件（VcsLogPanel/VcsLogGraphTable/VcsLogFilterBar/VcsLogDetailPanel/VcsLogRefLabel/VcsLogContextMenu/VcsLogTooltip）全部自定义（不用 `el-*`），对齐 IntelliJ 经典风格。**CSS 变量用 `var(--ide-*)`（ui-framework variables.css 已定义的 IntelliJ 经典 UI 变量，如 `--ide-bg`/`--ide-border`/`--ide-accent`/`--ide-git-modified`），禁用 `var(--el-*)`（Element Plus 变量，与 ui-framework A17"不套用 Element Plus 默认主题"冲突）**。新增 VcsLog 专用 CSS 变量：`--ide-vcslog-row-height: 28px`、`--ide-vcslog-node-radius: 4px`、`--ide-vcslog-edge-width: 1.5px`、`--ide-vcs-branch-bg`/`--ide-vcs-tag-bg`/`--ide-vcs-remote-bg`（Ref 标签配色）。**选择器命名规范**：所有新组件用 `vcslog-` 前缀（`.vcslog-graph-body`/`.vcslog-graph-row`/`.vcslog-detail-panel`/`.vcslog-ctx-menu`/`.vcslog-filter-bar`/`.vcslog-ref-label`），避免与旧 LogGraph.vue 的 `.graph-body`/`.graph-row` 选择器冲突。现有 `LogGraph.vue` 保留不动（phase-1 简化版），vcslog-framework 交付时**立即切换 `RepoView.vue mainView === 'graph'` 渲染新 `VcsLogGraphTable.vue`**（避免 dead code，参考项目记忆 experience_vfs-module-implemented-but-not-wired-to-routes），旧 LogGraph.vue 标记 deprecated 保留 1 release 周期后删除。**E2E 选择器同步迁移**：`audit-fix-test.mjs` A3/A6 + `phase2-ui-test.mjs` U2 的 `.graph-body`/`.graph-row`/`.log-graph` 选择器立即迁移到 `.vcslog-graph-body`/`.vcslog-graph-row`/`.vcslog-graph`。

**理由**：项目记忆要求"UI 还原 IntelliJ 经典 UI 风格，不套用 Element Plus 默认主题"。现有 LogGraph.vue 26 处 Element Plus 用法需替换。与 ui-framework/file-indexing 已落地的轻量化方向一致。CSS 变量用 `--ide-*` 确保与 ui-framework A17 IntelliJ 经典 UI 还原一致（亮色 `#f5f5f5`/`#d1d5d9`/`#4a87d6` + 暗色 `#2b2b2b`/`#3c3f41`/`#2d4f8a` 已在 variables.css 定义）。选择器 `vcslog-` 前缀避免新旧组件冲突。立即切换 mainView 避免 dead code（参考项目记忆 experience_vfs-module-implemented-but-not-wired-to-routes 教训）。

## D12: 设置项——1 个新增（核心基座）+ 2 个后置到 3.3.4-b + 后端 API 接入 + keywords + 命名归一化

**决定**：本提案仅新增 1 个 VcsLog 设置项，复用现有 `GET/PUT /api/settings/general` 端点（与 file-indexing 一致，**后端 API 而非 localStorage**）：
- `vcslog_show_in_editor`（默认 true，Rebased 行为）——本提案实现。**前后端字段命名归一化**：后端 snake_case `vcslog_show_in_editor`，前端 camelCase `showLogInEditor`（与现有 settings.js store 字段一致），前后端通过 settings API 映射。

`vcslog_indexing_enabled` 和 `vcslog_big_repo_threshold` 后置到 3.3.4-b（SQLite 索引子 change），本提案不实现。

**settings.js store 改造**：现有 settings.js 用 localStorage，须新增 `loadFromBackend() / saveToBackend()` 方法处理 `vcslog_show_in_editor`（与 file-indexing 一致用后端 API），其他设置项暂保留 localStorage（后续统一迁移）。**settingsTree keywords 字段扩展**：VersionControlSettings 页新增 `keywords: ['vcs log', 'editor window', 'log tab']` 字段，SettingsDialog.vue 的 `matchesSearch()` 扩展匹配 keywords（当前仅匹配 title，与 ui-framework A11"按 title 与 keywords 过滤"要求不一致）。**Rebased setting 灰徽**：复用 ui-framework A11 已交付的 `rebased: true` 标记（VersionControlSettings 已标记）。

**理由**：复用现有 settings 端点避免新增 API。本提案仅交付核心基座，SQLite 索引相关设置项随 3.3.4-b 交付。后端 API 接入与 file-indexing 一致（避免双轨制）。keywords 扩展满足 A11 搜索要求。

## D13: 与现有 log-graph 的关系——替代（删除现有 LogGraph.vue + graph API，用 VcsLogGraphTable 替代）

**决定**：vcslog-framework 完成后，删除现有 `frontend/src/components/LogGraph.vue` + `backend/src/git.rs::graph()` 函数 + `/api/repos/:id/graph` 路由，用 `VcsLogGraphTable.vue` + `VcsLogProvider.read_recent_commits` + `/api/vcslog/:project_id/commits` 替代。过渡期保留旧 LogGraph.vue 1 个 release 周期（标记 deprecated），新组件稳定后删除。

**理由**：现有 log-graph 是 phase-1 简化版（无 PermanentGraph/VisibleGraph 分层、无三层降级、无 SQLite 索引），与 vcslog-framework 完整框架重叠。保留两套 Log 数据路径会形成 dead code（参考项目记忆 `experience_vfs-module-implemented-but-not-wired-to-routes.md` 教训）。替代策略避免 dead code，过渡期保留兼容性。

## D14: 内存缓存 LRU——lru crate（非 moka/caffeine）

**决定**：内存缓存 LRU 策略使用 `lru` crate（轻量级，无 unsafe，current_thread tokio 友好），不使用 `moka`（async 复杂度过高）或 `caffeine`（JVM 库，Rust 不可用）。

**理由**：proposal §3.5.3 提到 caffeine 是 JVM 缓存库，Heimdall 是 Rust 后端无法使用。`lru` crate 是 Rust 原生 LRU 实现，轻量级（无 unsafe），与 current_thread tokio 兼容（同步 API + Mutex 包装）。`moka` 是 async 缓存但 current_thread 下复杂度过高。TopCommitsCache 用环形缓冲（Vec + 容量限制），MiniDetailsGetter/CommitDetailsGetter 用 `lru::LruCache`。

## D15: 现有 git.rs graph() 重构——流式读取 + 重构为 VcsLogProvider 兼容

**决定**：现有 `backend/src/git.rs::graph()` 函数（一次性读取全部 stdout）必须重构为流式读取（`tokio::process::Command` + `AsyncBufReadExt::lines()` + 每行 `yield_now`），避免大仓库（100 万+ commit）阻塞 reactor。重构后 `graph()` 作为 `GitLogProvider`（3.4.2 实现 VcsLogProvider trait）的具体方法，保留旧路由 `/api/repos/:id/graph` 作为薄包装（过渡期兼容），vcslog-framework 完成后由 `/api/vcslog/:project_id/commits` 替代（见 D13）。

**理由**：现有 `graph()` 用 `run_utf8` 一次性读取全部 stdout，大仓库会阻塞 current_thread reactor（P0 风险）。流式读取 + 每行 `yield_now` 是 file-indexing 已验证的模式（`indexing/mod.rs:418`）。重构为 VcsLogProvider 兼容避免两套 Log 数据路径（违反"同类模式扩散排查"规范）。

## D16: 内存上限——与 IndexingService 共享 200MB 全局索引内存上限 + PermanentGraph 滑动窗口

**决定**：
- 定义 `GLOBAL_INDEX_MEMORY_LIMIT_BYTES=200MB` 常量，IndexingService 与 vcslog 共享此上限（非各自 200MB）。vcslog LRU 优先淘汰（CommitDetailsGetter → MiniDetailsGetter → TopCommitsCache），IndexingService 标 dirty 全量重建。
- PermanentGraph 内存上限：`PERMANENT_GRAPH_MAX_NODES=10000`（~1MB 上限）。滚动加载时超出上限的旧 commit 从 PermanentGraph 移除（滑动窗口，仅保留可视区域 ±5 屏的 commit）。
- 多 root 合并后 PermanentGraph 上限：后置到 3.3.4-d（本提案仅单 root）。

**理由**：双 200MB 上限（IndexingService + vcslog）= 400MB，加 VFS 50MB + 基础 30MB = 480MB 逼近 500MB 红线，与"低资源消耗"定位冲突。共享 200MB 全局上限 + PermanentGraph 滑动窗口避免 OOM（参考项目记忆 `experience_vfs-cache-unbounded-shutdown-serial-symlink-loop` 教训：HashMap 无上限大仓库 OOM）。

## D17: PermanentGraph refresh 增量对齐算法——ref hash 变化触发增量加载 + 版本号比对丢弃旧结果

**决定**：PermanentGraph refresh 算法：
1. 比较新旧 refs 的 commit_hash，hash 变化的 ref 触发该 ref 可达 commits 的增量加载。
2. 新 refs 触发可达 commits 加载。
3. 删除 refs 仅移除 ref 标签，不删 commit 节点。
4. 全量重建触发条件：commit 数增长 > 10% 或 PermanentGraph 内存超限（PERMANENT_GRAPH_MAX_NODES）。
5. refresh 任务带版本号，旧 refresh 结果（版本号不匹配）丢弃，避免覆盖新 HEAD 的 PermanentGraph。
6. refresh 任务支持 CancellationToken，用户切换分支时旧 refresh 取消。

**理由**：spec 仅说"refresh 时增量对齐"但算法未定义，实现时可能 stale PermanentGraph。版本号比对 + CancellationToken 避免并发 refresh 风暴覆盖（参考 file-indexing cancel/dirty 机制）。

## D18: 边界场景覆盖——空仓库/detached HEAD/shallow clone/worktree/非 UTF-8/并发 refresh/git log 超时/SQLite 损坏/HEAD 移动/git 未安装

**决定**：spec.md 补充以下 P0 边界 Scenario（共 10 个）：
1. 空仓库（0 commit）→ read_recent_commits 返回空 DetailedLogData → UI 显示"仓库无提交"空状态，不报错。
2. detached HEAD → get_current_branch 返回 None → HEAD 标识仅显示 hash + "detached"。
3. shallow clone → 检测 `git rev-parse --is-shallow-repository` → grafted parent 跳过不警告（区别于 D15 的"缺失 parent 警告"）→ UI 提示历史不完整。
4. worktree 子目录 → root 解析为 worktree 路径 → 多 worktree 共享 PermanentGraph（按 .git 路径去重）但 HEAD 独立。
5. 非 UTF-8 commit message → `String::from_utf8_lossy` 降级（U+FFFD 替换）→ full_message 截断用 `chars().take(N)` 而非字节切片（避免 panic，参考项目记忆 `experience_rust-str-byte-slice-utf8-boundary-panic`）。
6. 并发 refresh → 旧 refresh 任务取消（CancellationToken）+ PermanentGraph RwLock 保护 + 版本号比对丢弃旧结果（见 D17）。
7. git log 超时 → 标记仓库为 "slow repo" → 后续请求用更小 `--max-count`（如 100）分页加载 → UI 提示"大仓库，加载缓慢"。
8. SQLite 索引损坏（3.3.4-b）→ SQLITE_CORRUPT 检测 + 删除损坏 db + 降级 VCS 阶段过滤 + 后台重建。
9. HEAD 移动期间详情面板取消 → 详情加载任务带版本号 → HEAD 移动取消旧任务 → 详情面板清空或提示"HEAD 已移动，请重新选择"。
10. git 未安装 → 检测 git 可执行文件不存在 → UI 显示"Git 未安装"空状态 + 安装引导链接，不报错、不 panic。

**理由**：spec 当前 13 个 Scenario 仅覆盖 happy path，10 个 P0 边界场景未覆盖任一发生均导致 UI panic 或功能不可用。复用现有代码库的 cancel/dirty/canonicalize/chars().take(N) 模式。

## D19: 3.3.3 Diff 框架未交付——Diff 预览占位提示 + props 契约（嵌套渲染 + 复用 editor-framework）

**决定**：3.3.3 Diff 框架未交付前，详情面板 Diff 预览显示占位提示"Diff 框架未就绪"（带 info 图标，不可点击）。3.3.3 交付后按 props 契约接入 **VcsLogDiffPreview**（统一命名，非 FrameDiffPreview）。

**Diff 预览渲染路径**（D19-b）：**嵌套在 VcsLogDetailPanel 内**（非独立 editor Tab），避免扩展 D5 tabType 枚举 + editor store API + mainView 切换冲突。CodeMirror 实例生命周期由 VcsLogDetailPanel 自行管理（onBeforeUnmount view.destroy），与 EditorPane 的实例管理逻辑独立。

**Diff 预览技术栈**（D19-a）：3.3.3 交付时 **复用 editor-framework 的 CodeMirror 6 + vscode-textmate 高亮体系**（`frontend/src/editor/textmate` + `textmateHighlight` + `theme`），commit 间代码 Diff 需语法高亮提升可读性。

**文件内容获取 API**（D19-c）：3.3.3 交付时新增 `GET /api/vcslog/:project_id/commit/:hash/file/:path` 端点获取 commit 版本文件内容（before/after），路径经 sanitize_path + ensure_within 校验。本提案不实现此端点（3.3.3 范围），D24 预留。

**props/emits 契约**（D19-d）：
- props: `commitHash, parentHash, projectId, fileType, isBinary, changes, selectedFile`
- emits: `parent-change, file-select`
- VcsChange.is_binary 通过 props.isBinary 传递给 VcsLogDiffPreview

**性能策略**（D19-e）：Diff 预览分页加载（与 changes 分页一致，> 1000 分页）+ CodeMirror 实例懒加载（仅用户点击文件时初始化）。

**op_in_progress 关系**（D19-f）：Diff 预览在 op_in_progress 时不禁用（仅读操作，不修改仓库状态）。

**切换父 commit 下拉框 UI**（D19-g）：位置在修改文件列表上方，样式自定义 `.vcslog-parent-select`（禁用 el-select），选项为 parent hash + short message。

**理由**：3.3.3 与 3.3.4 并行，3.3.3 未交付前 vcslog-framework 不应阻塞。嵌套渲染避免 D5 tabType 枚举扩展。复用 editor-framework CodeMirror + TextMate 确保语法高亮一致性。3.3.3 交付后按契约对接。

## D20: VcsChange 独立类型——与 3.3.2 工作区 Change 区分

**决定**：VcsChange 是 commit 历史快照（不可变），3.3.2 Change 是工作区变更（可变），两者独立类型，不共享。VcsChange 字段：`path: String`、`old_path: Option<String>`（for rename）、`change_type: VcsChangeType`（M/A/D/R）、`is_binary: bool`。

**理由**：commit 历史快照与工作区变更生命周期与失效策略不同，复用类型会导致失效策略冲突（与 D9 trigram 不共享类型一致）。VcsChange 标记 is_binary 复用现有 `api.rs:1483` 的 `\0` 检测模式。

## D21: editor store 渲染路径接线前置依赖（RepoView mainView='editor' → EditorArea）

**决定**：vcslog-framework 须先补"editor store → RepoView mainView='editor' → EditorArea 渲染"接线（当前 EditorArea.vue/EditorPane.vue 已实现但未接线到 RepoView，是 dead code）。在 RepoView.vue 新增 `mainView: 'editor'` 状态 + `watch editorStore.activeTab` 自动切换 mainView='editor'。项目树点击文件时 editor.openFile → openTabs 填充 → RepoView watch 触发 mainView='editor' → EditorArea 渲染 EditorPane。

**理由**：D5 的"EditorPane 检测 tabType==='vcs-log' 渲染 VcsLogPanel"建立在此渲染路径上。当前 App.vue:131 调用 editor.openFile 但 RepoView 无 watch，openTabs 是 dead code（参考项目记忆 experience_vfs-module-implemented-but-not-wired-to-routes 教训）。必须先接线才能让 VcsLog Tab 渲染。

## D22: 工具窗口模式注册位置——bottom 新建 VcsLog 工具窗口（非复用 left Changes）

**决定**：工具窗口模式（`vcslog_show_in_editor=false`）时，注册 `side: 'bottom'` 的新 VcsLog 工具窗口（非复用 left Changes——当前 Changes 在 left 且无 component，与 spec 描述的"底部 Changes"不符）。VcsLog 工具窗口 component 接收 `:log-id`/`:log-filter` props（非 `:project-id`），需扩展 `IdeToolWindowPane.vue` 支持 `v-bind="$attrs"` 透传任意 props（当前硬编码 `:project-id`）。工具窗口标题栏须补充齿轮图标 + 收起箭头（ui-framework A17 要求，当前只有关闭按钮）。

**理由**：ui-framework 当前 Changes 工具窗口在 left 且无 component，与 spec"底部 Changes 工具窗口的 Log Tab"描述不符。bottom 新建 VcsLog 工具窗口避免与 Changes 冲突。props 透传支持 VcsLog 专属字段。齿轮图标 + 收起箭头对齐 A17。

## D23: VcsLogContextMenu 启用条件——前端 repo store op_in_progress 判断

**决定**：VcsLogContextMenu 菜单项启用/禁用条件由前端 repo store 的 `repo.status?.op_in_progress` 判断（无需新增后端 API）：
- Copy SHA / Compare / Create Branch From Here：始终启用（detached HEAD 时 Create Branch From Here 高亮引导）
- Show Diff with Local：启用条件 commit 不是当前 HEAD
- GoTo Parent/Child：启用条件有 parent/child 节点（merge commit 有 2+ parent，root commit 无 parent）
- Cherry-pick / Revert / Reset：禁用条件 `op_in_progress !== null`（merge/rebase/cherry-pick/revert 进行中）OR commit 是 merge commit（Cherry-pick/Revert 禁用，git 会报错）

**理由**：复用现有 repo store 的 op_in_progress 信号（RepoView.vue:494 已用），无需新增后端 API。避免用户在 op_in_progress 时点击导致仓库状态破坏。

## D24: 后端 API 端点契约——6 个新端点 + project_id 直接作为 repo_id

**决定**：新增 6 个 VcsLog API 端点：
- `GET /api/vcslog/:project_id/commits?page=&per_page=&filter=<JSON>` → `{ commits: Vec<VcsShortCommitDetails>, has_more: bool, cursor: Option<String> }`（分页，默认 per_page=100，max 1000）
- `GET /api/vcslog/:project_id/refs` → `Vec<VcsRef>`
- `GET /api/vcslog/:project_id/commit/:hash` → `VcsFullCommitDetails`
- `GET /api/vcslog/:project_id/commit/:hash/changes` → `Vec<VcsChange>`
- `GET /api/vcslog/:project_id/containing-branches/:hash` → `Vec<VcsRef>`
- `POST /api/vcslog/cache/invalidate`（全局清空，无 :project_id；须 CSRF + check_csrf_and_host）

**project_id vs repo_id 映射**：3.3.1 交付前，API 端点 `:project_id` 直接作为 `repo_id` 传给 VcsLogProvider（即 `ProjectInfo.id` 充当 `repo_id`）；3.3.1 交付后，若 GitRepository.id 与 ProjectInfo.id 不同，需在 handler 内通过 `GitRepositoryManager.get_by_project_id(project_id).id` 解析。本提案按 3.3.1 前的等价关系实现。

**filter 参数序列化**：简单过滤（Branch/Author/Date/Hash/Parent/Range）用 query params（`?branch=main&branch=dev&author=alice`），Structure filter 超 100 条时切换 POST 端点（`POST /api/vcslog/:project_id/commits/filter` with body `{ paths: [...] }`），Text search 用 `?grep=<pattern>&regex=true&case_sensitive=false`。

**新旧 API 共存**：旧 `/api/repos/:id/log` 和 `/api/repos/:id/graph` 保留 1 release 周期（标记 deprecated，响应头加 `Deprecation: true`），前端用 `vcslog_show_in_editor` 设置项切换（true → 新 API，false → 旧 API），v0.3.0 删除旧 API。

**理由**：6 个端点覆盖 VcsLog 所有功能。project_id 直接作为 repo_id 避免 3.3.1 交付时接口契约变更。filter 序列化支持 Structure filter 1000+ 路径。新旧 API 共存避免破坏现有功能。

## D25: VcsLogProvider 注入——AppState 新增字段 + 3.4.2 前 MockVcsLogProvider

**决定**：AppState 新增 `pub vcslog_provider: Arc<dyn VcsLogProvider>` 字段（Send + Sync）。3.4.2 前，生产环境注入 `MockVcsLogProvider`（返回空 DetailedLogData + UI 提示"VCS Log Provider 未实现，等待 3.4.2 Git Log 集成"），非 501（避免 UI 报错）。测试环境通过 `cfg(test)` 或 env var 切换 Mock 行为（返回固定 commit 列表）。3.4.2 交付时替换为 `GitLogProvider` 实例，AppState 构造点单点修改。MockVcsLogProvider 实现位置：`backend/src/vcslog/api/mock.rs`（便于单测 + E2E 复用），Mock 数据用静态 JSON（小仓库/空仓库/超时/错误场景）+ 动态生成（大仓库用 `git fast-import` 生成临时仓库）。

**理由**：AppState 字段新增让 VcsLogProvider 可注入。3.4.2 前 Mock 避免功能不可用。Mock 位置在 vcslog/api/mock.rs 便于复用。

## D26: 错误码实现范围——本提案仅 2 个 + 2 个后置到 3.3.4-b

**决定**：本提案仅实现 2 个新错误码：
- `VCS_LOG_PERMANENT_GRAPH_OVERFLOW`（HTTP 507，PermanentGraph 超限）——本提案实现
- `VCS_LOG_REF_RESOLUTION_FAILED`（HTTP 404，ref 不存在）——本提案实现

`VCS_LOG_INDEX_CORRUPT`（422）和 `VCS_LOG_INDEX_BUILD_FAILED`（500）后置到 3.3.4-b（SQLite 索引子 change）。error.rs 新增对应 `pub fn vcs_log_permanent_graph_overflow(msg)` 和 `pub fn vcs_log_ref_resolution_failed(msg)` 构造器。

**CSRF token 描述修正**：CSRF token 是进程级常量（AppState.csrf_token 在进程启动时生成一次），不会过期。403 仅在 token 不匹配时返回（多实例/配置错误），前端 403 时提示"CSRF 校验失败，请刷新页面重新加载"（重新加载 index.html 获取新 meta token），不描述"自动刷新 CSRF token"。

**超时处理**：git log 超时复用现有 `AppError::git_timeout`（HTTP 504 Gateway Timeout），前端 client.js 已有 5xx 自动重试一次，504 触发重试，仍失败提示"git log 超时，请稍后重试"。

**理由**：错误码分阶段实现避免本提案引入未用错误码。CSRF token 进程级常量描述避免误导。超时复用现有 504 避免新增错误码。

## D27: E2E 测试套件——vcslog-framework-test.mjs + timeout 180s + run-verification.sh 接入

**决定**：新建 `frontend/tests/vcslog-framework-test.mjs`（独立套件，不扩展 audit-fix-test.mjs），timeout 180s（覆盖大仓库 fixture + 并发 refresh 场景）。16 个 E2E 用例（VL-01~VL-16）覆盖 13 happy path Scenario + 8 个 P0 边界 Scenario（VL-11 git log 超时/VL-13 git 未安装建议降级为单测 mock）。**接入 run-verification.sh**（在 file-indexing-test.mjs 后插入，参考项目记忆 experience_new-e2e-not-wired-into-run-verification 教训）。复用 helpers.mjs 的 `makeReporter`/`pageApi`/`injectCsrf`/`TEST_PORT`/`gitIn`。CSRF token 动态获取（从 index HTML meta 标签，参考项目记忆 experience_e2e-csrf-token-must-be-fetched-dynamically）。

**性能验收降级**：criterion 基准改为 `std::time::Instant` 简单计时 + `cargo test --release` 断言（不引入 criterion dev-dependency，避免增加编译时间 ~10-30s + 体积，参考项目记忆 experience_heimdall-low-memory-positioning-vs-index-cache-design-tension）。100 万 commit 大仓库 fixture 不在 E2E 中真实生成（耗时过长），改为单测 Instant 计时 + 人工验收。

**理由**：独立套件避免 audit-fix-test.mjs 过大。180s timeout 覆盖大仓库。接入 run-verification.sh 避免 orphan test。Instant 计时避免 criterion 体积冲突。大仓库 fixture 降级避免 E2E 超时。

## D28: Alt+G 应用级注册 + Welcome 禁用 + 快捷键自定义 Non-goal

**决定**：Alt+G 在 App.vue 应用级 keydown 注册（对齐 Ctrl+Alt+S 模式，onMounted/onBeforeUnmount 配对），通过当前激活的 project 路由 Alt+G 到对应 RepoView 的 `editor.openVcsLogTab(projectId)`。**无项目（Welcome Tab）时 Alt+G 禁用**（无 project_key 无法开 Log Tab）。**快捷键自定义 Non-goal**（ui-framework SettingsDialog 未交付快捷键自定义页，本提案不实现）。Alt+G 与现有快捷键无冲突（Grep 确认无 Alt+G 占用）。

**理由**：应用级注册避免 RepoView 卸载时未注销 + 多 RepoView 实例冲突。Welcome 禁用避免无 project_key 时报错。快捷键自定义后置避免范围蔓延。

## D29: 主题切换 SVG 重绘策略 + 滚动位置持久化 Non-goal

**决定**：主题切换时 VcsLogGraphTable 的 SVG 分支线/节点圆点用 CSS 变量（`var(--ide-vcslog-edge-width)`/`var(--ide-vcslog-node-radius)`）+ currentColor 自动响应（无需手动 watch theme store 重绘）。GraphColorGetter 的 branch head 特殊颜色用 CSS 变量（`var(--ide-vcs-branch-bg)`）而非 JS 常量，主题切换时自动响应。**滚动位置持久化 Non-goal**（3.3.4-c 多 Log Tab 持久化时再考虑，本提案不持久化滚动位置）。

**Welcome 接入 Non-goal**（3.3.4-c 多 Log Tab 持久化时再考虑 Welcome 显示"最近 Log Tab"入口）。**状态栏 Log 信息显示 Non-goal**（避免状态栏信息过载，Log 加载中/过滤命中 N 条不在状态栏显示）。**深链接 Non-goal**（不支持直接访问 `/vcslog/:projectId/:logId`，全部通过 editor store openTabs 机制）。

**理由**：CSS 变量自动响应避免手动重绘。滚动位置/Welcome/状态栏/深链接后置避免范围蔓延。

## D30: VcsLog CSS 变量定义与命名归一化——用现有 variables.css 变量名

**决定**：VcsLog 组件**归一化用现有 variables.css 已定义的变量名**（非新增 20+ 变量）：
- `--ide-text` → `--ide-fg`
- `--ide-text-secondary` → `--ide-fg-secondary`
- `--ide-hover-bg` → `--ide-bg-stripe-hover`
- `--ide-accent-bg` → `--ide-highlight-light`
- `--ide-toolbar-bg` → `--ide-bg-toolbar`
- `--ide-bg-secondary` → `--ide-bg-content`
- `--ide-text-disabled` → `--ide-fg-disabled`
- `--ide-error` → `--ide-fg-error`
- `--ide-accent-hover` → `--ide-highlight`
- VcsLog 专用新增变量（仅 4 个）：`--ide-vcslog-row-height: 28px`、`--ide-vcslog-node-radius: 4px`、`--ide-vcslog-edge-width: 1.5px`、`--ide-vcslog-branch-color-N`（N=0..7，8 色循环色板）

**理由**：CSS 变量大范围未定义 + 命名漂移导致主题切换失效（P0 风险）。归一化用现有变量名避免新增 20+ 变量，仅新增 4 个 VcsLog 专用变量。

## D31: 分支线多色着色算法——8 色循环色板 + branch head 分配

**决定**：单 root 内多分支用 8 色循环色板（蓝/绿/红/紫/橙/青/粉/黄，CSS 变量 `--ide-vcslog-branch-color-0` 至 `--ide-vcslog-branch-color-7`），branch head commit 按出现顺序分配色板颜色，子 commit 继承 first parent 颜色，merge commit 用 first parent 颜色。GraphColorGetter JS 实现按 branch head 索引 mod 8 取色。

**理由**：spec 仅说"按 root 着色"（多 root 后置），单 root 内多分支如何着色完全未定义（P0）。IntelliJ VcsLog 核心视觉特征是每条分支一种颜色。

## D32: 节点圆点形状差异化——normal 实心圆/merge 空心圆/root 方块

**决定**：节点圆点形状按 commit 类型差异化：
- normal commit = 实心圆 `<circle fill>`
- merge commit = 空心圆带边框 `<circle fill="none" stroke>`
- root commit（无 parent）= 方块 `<rect>`

**理由**：spec 仅说"节点圆点 r=4"，未定义 normal/merge/root 不同形状（P1）。IntelliJ VcsLog 用不同形状区分 commit 类型。

## D33: VcsLogContextMenu 分组分隔线 + 快捷键 + 图标

**决定**：VcsLogContextMenu 8 项分 5 组用 `<hr>` 分隔：
1. Copy SHA
2. Compare / Show Diff with Local
3. GoTo Parent / GoTo Child
4. Cherry-pick / Revert / Reset
5. Create Branch From Here

每项右侧显示快捷键（Cherry-pick=Ctrl+Shift+C、Revert=Ctrl+Alt+Z、Reset=Ctrl+Alt+H、Create Branch=Ctrl+Alt+B）。每项左侧 SVG inline 图标（Copy=剪贴板、Compare=对比、Cherry-pick=樱桃、Revert=回退箭头、Reset=重置、Create Branch=分支）。

**理由**：spec 列出 8 项但未定义分组/快捷键/图标（P1）。IntelliJ VcsLog 用分隔线分组 + 快捷键 + 图标提升视觉识别度。

## D34: VcsLogTooltip 完整内容 + 延迟实现

**决定**：VcsLogTooltip 补充 branches + tags 两行（共 6 行：hash + author + date + subject + branches + tags）。延迟显示 500ms + 延迟隐藏 200ms 用 setTimeout 实现（注释已承诺但代码缺失）。多行布局：hash 大字号 + author 小字号灰色 + subject 正常字号 + branches/tags chip 行。

**理由**：spec tooltip 内容不完整（缺 branches + tags，P1）+ 延迟未实现（P1）。

## D35: VcsLogRefLabel 紧凑模式 SimpleRefGroup + HEAD 标签

**决定**：VcsLogRefLabel 紧凑模式（COMPACT_REFERENCES_VIEW=true）多个同 type ref 合并成 SimpleRefGroup，显示为 `branch1, branch2 (+N)` 折叠 chip + 点击展开。HEAD 标签用特殊金色边框 + "HEAD" 文字，排在 labels 首位。

**理由**：spec 说"紧凑模式合并同 type ref"但未定义 UI 形态（P1）+ HEAD 特殊标识未实现（P1）。

## D36: VcsLogFilterBar 8 类过滤完整实现 + chip 行 + 清除按钮

**决定**：VcsLogFilterBar 补 6 类下拉（Branch 多选/Author 多选/Date 范围/Structure 文件选择器/Parent 单选/Range ref 表达式），自定义组件（不用 el-*）。过滤条件 chip 行（已应用过滤条件显示为 chip + × 按钮清除）。清除过滤按钮在过滤栏右侧。

**理由**：spec A4 定义 8 类过滤，当前仅实现 2/8 类（P1）。IntelliJ VcsLog 过滤栏布局完整。

## D37: 空状态/加载中/加载错误/git 未安装四态 UI 设计

**决定**：四态 UI 设计：
- 空仓库：SVG 图标（不用 emoji 📋）+ "仓库无提交"文案
- 加载中：骨架屏（复用 EditorPane.vue 骨架屏模式）+ "加载中..."文案
- 加载错误：错误图标 + 错误文案 + 重试按钮
- git 未安装：引导图标 + "Git 未安装"文案 + 安装引导链接

**理由**：spec D18 要求 git 未安装引导，当前组件无该状态（P1）+ 空状态用 emoji 与 IntelliJ 经典 SVG 图标风格不符（P1）+ 加载中无骨架屏（P1）。

## D38: VcsLogGraphTable 实际渲染逻辑 + 边界场景补充

**决定**：VcsLogGraphTable 替换 mock 数据，从 store.visibleGraph 读取真实 EdgePrintElement + NodePrintElement，edgesFor 实现分支线绘制。补充边界场景：
- octopus merge（parents > 5）折叠为 "+N more" 标签 + GraphLayoutBuilder 列位置上限 20
- 网络驱动器仓库降级（禁用 VFS watcher 改 60s 轮询 + git log 超时 30s）
- 仓库锁定降级（.git/index.lock 重试 3 次 + 提示关闭其他 Git 工具）
- VFS watcher 失效降级（fallback 60s 轮询 + UI 提示）
- Range filter git rev-parse 语法（白名单扩展 `~` `^` `@{}` + 拒绝 `--` 子串）
- 过滤无匹配空状态（"无匹配 commit" + "清除过滤"按钮）
- 超大 commit message 内存保护（full_message 硬上限 64KB + MiniDetailsGetter 不缓存 > 4KB）
- 多 root 仓库降级（检测 > 10 submodule 仅主 root + UI 提示）
- 正则超时降级（100ms 超时 fallback 字面量搜索 + UI 提示）

**理由**：VcsLogGraphTable 是 mock 简化版（P0）+ 6 个 P0 边界场景未覆盖（octopus merge/网络驱动器/仓库锁定/SQLite 权限/VFS watcher 失效/Range filter 语法）+ 4 个 P1 边界场景未覆盖。

## D39: vcslog-provider-contract.md 接口契约文档 + Alt+G 快捷键 + RepoView mainView 切换 + E2E 选择器迁移

**决定**：补充 4 项 P0 虚假承诺（scope 合理性审视发现）：
1. **vcslog-provider-contract.md 创建**：含 trait 方法签名 + 行为契约 + Mock 实现示例 + 错误码 + 3.4.2 实现指引（含 repo_id 映射 + git log 流式读取要求）
2. **Alt+G 应用级快捷键注册**：App.vue onKeydown 扩展 Alt+G 分支 + 路由到当前 RepoView.openVcsLogTab
3. **RepoView mainView='graph' 切换**：RepoView.vue:227 切换渲染 VcsLogGraphTable.vue + 旧 LogGraph.vue 标记 deprecated
4. **E2E 选择器迁移**：audit-fix-test.mjs A3/A6 + phase2-ui-test.mjs U2 选择器从 `.graph-body`/`.graph-row`/`.log-graph` 迁移到 `.vcslog-graph-body`/`.vcslog-graph-row`/`.vcslog-graph`

**理由**：spec D11/D25/D28 声明但 worktree 未实现（P0 虚假承诺）。必须在 Shape 阶段补齐避免 Build 阶段发现是 dead commitment。

# Open questions

所有用户可见决定已确认（D1-D39）。无未解决问题。

# Verification expectations

- 后端构建（`cargo build --release`）成功，新增 `async-trait` + `lru` 依赖编译通过（**rusqlite 后置到 3.3.4-b，本提案不引入**）。
- 前端构建（`npm run build`）成功，新增 `vcs-log/` 组件无 Element Plus 依赖（旧 LogGraph.vue 保留过渡期）。
- 单元测试覆盖：Log 数据模型不变量（eq/hash 仅看 hash、CommitId = hash + repo_id 跨平台归一化）、VcsLogProvider trait Mock（含空仓库/detached HEAD/超时/错误场景）、PermanentGraph 构建（parent 引用完整性 + shallow clone grafted parent）、VisibleGraph 过滤、两层降级触发（FilterKind 标记 Memory/Vcs）、多 Log Tab 隔离、PermanentGraph 跨 Tab 共享、PermanentGraph 内存上限保护（滑动窗口）、PermanentGraph refresh 增量对齐算法、VcsChange 独立类型（is_binary 检测）、非 UTF-8 commit message 降级（chars().take(N) 截断）。
- E2E 测试覆盖：打开项目→Log 加载→图表渲染→点击节点→详情面板→过滤→新开 Tab→设置切换 show_in_editor→Tab 关闭清理缓存→空仓库空状态→detached HEAD 标识→并发 refresh 取消→HEAD 移动详情面板取消→git 未安装引导。
- 现有 E2E 套件不回归（diff/conflict/graph/blame 视图不受影响，旧 LogGraph.vue 保留兼容）。
- 性能验收区分单测/E2E/人工：
  - 单测（criterion 基准）：内存命中过滤 < 500ms。
  - E2E：功能正确性（不测时间，避免 flaky）、PermanentGraph 内存上限保护（节点数 > 10000 触发滑动窗口）。
  - 人工：单仓库 1000 commit 首次加载 < 2s、内存占用 < 200MB（与 IndexingService 共享全局上限）。
- VcsLogProvider 接口契约文档：独立文件 `docs/comet/changes/vcslog-framework/vcslog-provider-contract.md`，含所有 trait 方法签名 + 行为契约 + Mock 实现示例。
