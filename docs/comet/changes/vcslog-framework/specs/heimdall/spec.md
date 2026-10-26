## Requirement: vcslog-framework VcsLog 框架核心基座（3.3.4-a）

为 Heimdall 实现 VcsLog 框架核心基座，提供与具体 VCS 解耦的 Log 数据模型、VcsLogProvider 抽象、PermanentGraph/VisibleGraph 图表渲染、过滤两层降级（Memory → VCS，Index 阶段后置到 3.3.4-b）、内存缓存与编辑器窗口模式 UI 集成契约，保留 Rebased "Log 默认在编辑器窗口" 的核心定制，为 3.4.2 Git Log 集成提供 Provider 实现契约。本次为阶段 2 VCS 平台抽象的 3.3.4-a（核心基座），依赖 3.2.1 UI 框架（已交付）、3.1.3 VFS（已交付）、3.1.4 进程执行框架（已交付）；不实现 GitLogProvider 具体实现、`git log` 命令构造与解析、Git Refs 管理、GPG 签名加载、Git Log Diff Handler（属 3.4.2 Git Log 集成）。SQLite 持久化索引、多 root 合并、多 Log Tab 持久化作为 3.3.4-b/c-d 后置子 change。

### 模块拆分

在 `backend/src/vcslog/` 下拆分子模块（非独立 crate，与 Heimdall 单 crate 结构一致）：

- `vcslog/api/`：Log 数据模型（TimedVcsCommit、VcsShortCommitDetails、VcsCommitMetadata、VcsFullCommitDetails、VcsRef、VcsRefType、VcsUser、CommitId）、VcsLogProvider trait、RefsLoadingPolicy、VcsChange、DetailedLogData、VcsLogFilter。
- `vcslog/graph/`：PermanentGraph、VisibleGraph、GraphLayout、GraphLayoutBuilder（简化版）、分支线计算。
- `vcslog/data/`：VcsLogData、VcsLogRefresher（含 refresh 增量对齐算法 + CancellationToken）、VcsLogFilterer、VcsLogSorter、TopCommitsCache、MiniDetailsGetter、CommitDetailsGetter。
- `vcslog/ui/`：定义 UI 框架契约（前端实现图表/详情/过滤 UI 的 API 契约）。
- `vcslog/tabs/`：VcsLogTabsManager 契约（前端持有 logId + PermanentGraph 引用，后端无状态）。

**不引入 `vcslog/editor/` 子模块**（VcsLogVirtualFileSystem/VcsLogFile/VcsLogEditor 三层抽象在 Web 端过度设计，改用 editor store `tabType` 判别）。
**不引入 `vcslog/index/` 子模块**（SQLite 索引后置到 3.3.4-b）。

### VcsLogProvider trait 与 async 方法

VcsLogProvider trait 使用 `async-trait` crate 定义 async 方法，所有方法返回 `Future<Output = AppResult<T>>`。trait 对象须可被 Mock（`Box<dyn VcsLogProvider>`），3.4.2 GitLogProvider 实现前用 Mock VcsLogProvider 验证 UI 框架。trait 须 `Send + Sync`。

**关键变更**：VcsLogProvider trait 方法接收 `repo_id: String`（兼容 3.3.1 GitRepository.id），而非 `root: PathBuf`。3.3.1 交付后 VcsLogProvider 接收 `repo_id` 即 GitRepository.id，无需接口契约变更。3.4.2 GitLogProvider 实现时通过 `GitRepositoryManager.get(repo_id)` 解析 root。

trait 关键方法（对应 Rebased `VcsLogProvider.kt`）：

- `read_recent_commits(repo_id, requirements, refs_loading_policy) -> DetailedLogData`：推荐入口，挂起函数。
- `read_all_hashes(repo_id, commit_consumer) -> ()`：全量 hash 扫描，用于持久索引构建（3.3.4-b 实现）。
- `read_metadata(repo_id, hashes, consumer) -> ()`：按 hash 列表读取 `VcsCommitMetadata`。
- `read_full_details(repo_id, hashes, commit_consumer) -> ()`：读取 `VcsFullCommitDetails`（含 changes）。
- `get_commits_matching_filter(repo_id, filter_collection, graph_options, max_count) -> Vec<Hash>`：过滤条件下推到 VCS 命令（VCS 阶段降级）。
- `get_current_user(repo_id) -> VcsUser`、`get_current_branch(repo_id) -> Option<String>`、`get_containing_branches(repo_id, hash) -> Vec<VcsRef>`、`resolve_reference(ref, repo_id) -> Option<Hash>`、`is_full_hash(repo_id, hash) -> bool`。
- `subscribe_to_root_refresh_events(repo_ids, refresher) -> ()`：订阅 VCS 变更事件。
- 属性查询常量：`LIGHTWEIGHT_BRANCHES`、`SUPPORTS_INDEXING`、`SUPPORTS_LOG_DIRECTORY_HISTORY`、`HAS_COMMITTER`。

**不提前定义 `get_signature_status` 方法**（3.4.2 时再添加，trait 可扩展非破坏性变更）。

RefsLoadingPolicy 枚举：

- `FromLoadedCommits`：仅加载与已加载 commits 相关的 refs（快速首屏）。
- `LoadAllRefs { previously_loaded_refs: Vec<VcsRef> }`：加载全部 refs，带 previously_loaded_refs 用于增量。

### Log 数据模型

#### TimedVcsCommit 层次结构

- `TimedVcsCommit`：带时间戳的 commit 节点。字段：`id: Hash`（40 位 SHA-1 或 64 位 SHA-256）、`parents: Vec<Hash>`（父 commit hash 列表，merge commit 有 2+ 个）、`timestamp: i64`（epoch 秒）。`eq`/`hash` 仅依据 `id`（与 root、timestamp、parents 无关）。
- `VcsShortCommitDetails`：继承 TimedVcsCommit，新增表格行最少字段：`repo_id: String`、`subject: String`、`author: VcsUser`、`committer: VcsUser`、`author_time: i64`、`commit_time: i64`。
- `VcsCommitMetadata`：继承 VcsShortCommitDetails，新增 `full_message: String`（截断用 `chars().take(N)` 而非字节切片，避免非 UTF-8 panic）。
- `VcsFullCommitDetails`：继承 VcsCommitMetadata，新增 `changes: Vec<VcsChange>`（含 `get_changes(parent_index)` 方法）。

#### VcsRef 与 VcsUser

- `VcsRef`：引用抽象。字段：`commit_hash: Hash`、`name: String`、`ref_type: VcsRefType`、`repo_id: String`。
- `VcsRefType`：枚举（`Branch`、`Tag`、`RemoteBranch`）。方法：`is_branch() -> bool`、`background_color() -> Color`。
- `VcsUser`：用户。字段：`name: String`、`email: String`。`VcsUserRegistry` 跨 repo 收集与去重（按 email 去重，email 为空时按 name fallback）。
- `CommitId`：不可变值对象。字段：`hash: Hash`、`repo_id: String`。`eq`/`hash` 依据 `hash + repo_id`（不同 repo 内同 hash 视为不同 CommitId）。**repo_id 跨平台归一化**（canonicalize + merge_separators + 正斜杠序列化，复用 `config/mod.rs::project_key` 算法，参考项目记忆 `experience_vfs-cache-unbounded-shutdown-serial-symlink-loop` 教训）。

#### VcsChange（独立类型，与 3.3.2 工作区 Change 区分）

- `VcsChange`：commit 历史快照（不可变）。字段：`path: String`、`old_path: Option<String>`（for rename）、`change_type: VcsChangeType`（M/A/D/R）、`is_binary: bool`。
- `VcsChangeType`：枚举（Modified/Added/Deleted/Renamed）。
- 与 3.3.2 工作区 Change（可变）独立类型，不共享（生命周期与失效策略不同）。
- `is_binary` 复用现有 `api.rs:1483` 的 `\0` 检测模式。

#### 关键不变量

- **Hash 唯一性**：同一 repo 内 hash 唯一；TimedVcsCommit 系列的 `eq`/`hash` 仅看 hash。
- **Parent 引用完整性**：PermanentGraph 构建时校验 parent hash 必须在已加载集合中，缺失则跳过并日志警告（不 panic）。**shallow clone 的 grafted parent 跳过不警告**（区别于普通缺失 parent）。
- **Topo 顺序**：VcsLogSorter.sortByDateTopoOrder 用 Kahn 算法（BFS 拓扑序），同拓扑层级按 commit_time 降序（最近 commit 排前），merge commit 拓扑层级 = max(parents 层级) + 1。同时间戳 commit 用 hash 作为二级排序键（稳定排序）。
- **Refs 完整性**：refresh 时增量对齐（见 D17），避免遗漏新 tag 指向未加载 commit。

### PermanentGraph 与 VisibleGraph

#### PermanentGraph 构建

- `PermanentLinearGraphImpl`：节点（0..N-1）与有向边（子→父）。
- `PermanentCommitsInfoImpl<CommitId>`：外部 CommitId 与内部 nodeId 双向映射。
- `GraphLayoutImpl`：分支线在每一行的列位置（由 `GraphLayoutBuilder` 计算）。
- `branches_commit_id: HashSet<CommitId>`：被识别为分支头的 commit 集合，用于着色与折叠。

#### GraphLayoutBuilder 分支线计算

GraphLayoutBuilder 复刻 Rebased 算法（参考 `platform/vcs-log/graph/src/com/intellij/vcs/log/graph/impl/permanent/GraphLayoutBuilder.kt`）：

1. 按 commit time 倒序遍历 commits。
2. 为每个 commit 分配一个"列位置"（column），规则：
   - 初始 commit（无 parent）分配列 0。
   - 非 merge commit：继承第一个 parent 的列位置。
   - merge commit：选择第一个 parent 的列位置，其他 parents 分配新列（递增）。
3. 分支线（edge）从子 commit 列延伸到父 commit 列，merge commit 的多 parent 列延伸形成分支线。
4. 列位置稳定（不随过滤变化），保证 PermanentGraph 在 refresh 间稳定。

#### VisibleGraph 过滤后视图

- `VisibleGraphImpl`：由 PermanentGraph + 过滤后的 matching_commits 生成。
- `EdgePrintElement` 与 `NodePrintElement`：由 VisibleGraphImpl 生成，供前端 VcsLogGraphTable 自定义绘制。
- 当前 HEAD 标识：特殊图标，排在 labels 首位。
- Ref 标签（Branch/Tag/RemoteBranch）：由 VcsLogLabelPainter 绘制。
- 紧凑模式（`COMPACT_REFERENCES_VIEW=true`）：多个同 type ref 合并成 SimpleRefGroup。

#### 图表交互

- 点击节点 → 详情面板与 Diff 预览刷新。
- 右键节点 → ContextMenu（Copy SHA、Compare、Show Diff with Local、GoTo Parent/Child、Cherry-pick、Revert、Reset、Create Branch From Here）。
- Hover → tooltip 显示 commit 摘要。
- 键盘：`Ctrl+L` 聚焦文本过滤、`Left/Right` 父子 commit 跳转、`Alt+G` 新开 Log Tab、`Find` → GoToHashOrRefAction。

### 过滤与两层降级（Memory → VCS，Index 阶段后置到 3.3.4-b）

#### 8 类过滤

- **Branch filter**：多选本地/远端分支。
- **Author/User filter**：从 VcsUserRegistry 列出。
- **Date filter**：after/before 日期范围。
- **Text search**：`--grep` 模式，支持正则与大小写（正则长度 < 100 字符 + 超时 100ms 防 ReDoS）。
- **Structure filter**：按文件/目录过滤（转 `-- <path>`）。
- **Parent filter**：过滤 merge/普通 commit（`--min-parents`/`--max-parents`）。
- **Range filter**：`ref1..ref2` 表达式（ref1/ref2 用白名单校验 `[a-zA-Z0-9._/-]`，转义后传给 git log 防 shell 注入）。
- **Hash filter**：commit hash 前缀（支持 SHA-1/SHA-256）。

#### 过滤组合语义

- **多类过滤 AND 组合**：Branch=main AND Author=alice（同时满足）。
- **同类多值 OR 组合**：Branch=[main, dev] = main OR dev。
- **Range filter 与其他 filter AND 组合**。

#### 两层降级（Memory → VCS，Index 阶段后置）

- **Memory 阶段触发**：TopCommitsCache 非空 + filter 仅含 Memory 可处理的类型（Branch/Author/Date/Hash）。
- **Memory miss → VCS**：TopCommitsCache 查询无结果 OR filter 含 Text/Structure/Parent/Range（Memory 无法处理）OR commit 数 > TopCommitsCache 容量（1000）。
- **VCS 阶段**：调 provider.get_commits_matching_filter 下推到 VCS 命令（3.4.2 实现）。
- **Index 阶段（后置到 3.3.4-b）**：本提案空实现，3.3.4-b 实现 SQLite + trigram 持久索引。
- **FilterKind 性能分层**：Memory → Vcs（Index 后置）。
- 过滤响应：内存命中 < 500ms、VCS 命中取决于 VCS。

### SQLite 持久化索引（后置到 3.3.4-b，本提案不实现）

**本提案 Index 阶段空实现**（trait 方法保留，3.3.4-b 实现）。SQLite 后端、message trigram、VcsLogBigRepositoriesList、VcsLogCachesInvalidator、`vcslog_indexing_enabled` + `vcslog_big_repo_threshold` 设置项均后置到 3.3.4-b 子 change。3.3.4-b 将评估 rusqlite bundled（+1.5-2MB，+20-27%）vs sled（纯 Rust，+500KB-1MB）vs 跳过持久索引的取舍。

本提案过滤两层降级：Memory（TopCommitsCache + MiniDetailsGetter）→ VCS（provider.get_commits_matching_filter）。Index 阶段空实现，3.3.4-b 实现。

### Log 内存缓存（与 IndexingService 共享 200MB 全局索引内存上限）

- `TopCommitsCache`：缓存最近 N 条 commit 的 metadata（默认 N=1000），用环形缓冲（Vec + 容量限制）实现。
- `MiniDetailsGetter`：VcsShortCommitDetails 内存缓存（LRU，默认 5000 条），用 `lru` crate（轻量级，无 unsafe，current_thread tokio 友好）。
- `CommitDetailsGetter`：VcsFullCommitDetails 缓存（LRU，默认 100 条），用 `lru` crate。
- LRU 策略：基于 `lru` crate（非 moka/caffeine——moka async 复杂度过高，caffeine 是 JVM 库 Rust 不可用）。
- **与 IndexingService 共享 200MB 全局索引内存上限**（`GLOBAL_INDEX_MEMORY_LIMIT_BYTES=200MB`）：vcslog LRU 优先淘汰（CommitDetailsGetter → MiniDetailsGetter → TopCommitsCache），IndexingService 标 dirty 全量重建。避免双 200MB 上限（IndexingService + vcslog = 400MB）逼近 500MB 红线。
- **PermanentGraph 内存上限**：`PERMANENT_GRAPH_MAX_NODES=10000`（~1MB 上限）。滚动加载时超出上限的旧 commit 从 PermanentGraph 移除（滑动窗口，仅保留可视区域 ±5 屏的 commit）。超限降级为最近 N 条子图 + 日志警告 + UI 提示。

### 编辑器窗口模式（Rebased 定制，editor store Tab 类型判别）

#### 默认编辑器窗口模式（不引入 VcsLogVirtualFileSystem/VcsLogFile/VcsLogEditor 三层抽象）

- 默认 `vcslog_show_in_editor=true`（Rebased 行为），Log 显示在编辑器窗口 Tab。
- 在现有 `editor` store 的 `openTabs` 数组中新增 `tabType: 'file' | 'vcs-log'` 字段，VcsLog Tab 用 `tabType === 'vcs-log'` 标识。
- VcsLog Tab 专属字段：`logId`（UUID）、`logProjectId`、`logFilter`（VcsLogFilter 快照）。**`tab.path` 设为 `vcs-log://<logId>`**（非 null——path=null 会破坏 editor.js 8 处 `t.path === path` 索引逻辑；`vcs-log://<logId>` 不会与文件路径冲突，因文件路径无 `://` 协议前缀）。
- `EditorPane.vue` 模板层早分支：`<VcsLogPanel v-if="tab?.tabType === 'vcs-log'" :log-id="tab.logId" :log-project-id="tab.logProjectId" :log-filter="tab.logFilter" @close @activate @filter-change @refresh />`，**早于 detectFileType 调用**（避免对 `vcs-log://` 路径调用文件类型检测）。
- **VcsLogPanel.vue props/emits 契约**：props `{ logId, logProjectId, logFilter }`（不传整个 tab 对象），emits `['close', 'activate', 'filter-change', 'refresh']`。
- **关闭 Tab 双向同步顺序**：先 `vcsLog.closeLogTab(logId)`（清理 logTabs + PermanentGraph 引用计数），后 `editor.closeTab(tab.path)`。try/catch 包裹，一方失败另一方仍执行。createLogTab 失败回滚：先创建 vcsLog.logTabs 条目，再 push editor.openTabs；editor push 失败时 `vcsLog.logTabs.delete(logId)` 回滚。
- **前置依赖**：editor store openTabs 渲染路径接线——当前 EditorArea.vue/EditorPane.vue 已实现但未接线到 RepoView（dead code）。vcslog-framework 须先补"editor store → RepoView mainView='editor' → EditorArea 渲染"接线（在 RepoView.vue 新增 mainView='editor' 状态 + watch editorStore.activeTab 自动切换）。
- 多 Log Tab：每个 Tab 独立 logId（UUID），独立 MainVcsLogUi。
- 入口动作：`Alt+G` 新开 Log Tab（**App.vue 应用级 `keydown` 注册**，对齐现有 Ctrl+Alt+S 模式，非 RepoView.vue 注册——避免卸载时未注销 + 多 RepoView 实例冲突；通过当前激活的 project 路由 Alt+G 到对应 RepoView）。无项目（Welcome Tab）时 Alt+G 禁用（无 project_key 无法开 Log Tab）。
- 关闭 Tab 时 `editor.closeTab` 与 `vcsLog.closeLogTab` 用 try/catch 双向同步（先 vcsLog 后 editor），一方失败另一方仍执行，避免幽灵 logTab 持续占用 PermanentGraph 内存。

#### PermanentGraph 跨 Tab 共享（按 project_key）

- 前端 vcsLog store 维护 `permanentGraphs: Map<project_key, PermanentGraph>`（JS 对象引用，非 Rust Arc），同一仓库多 Tab 共享同一份 PermanentGraph。
- **PermanentGraph 须用 `markRaw()` 标记**（跳过 Vue 深度响应式追踪，避免 1000+ commit 节点拖慢 vdom diff），用 `shallowRef` 包裹触发更新（不可变更新模式）。**VisibleGraph 用 `reactive({})` 深度追踪**（小数据量）。
- 每 Tab 仅持有独立 VisibleGraph + filter（`logTabs: Map<logId, VcsLogState>`）。
- **Map 响应式策略**：`ref(new Map())` + `triggerRef(logTabs)` 强制触发（Vue 3.3+ API，Map.set 后手动触发依赖更新，避免 Vue 3.0-3.3 Map 响应式追踪不稳定问题）。
- 关闭 Tab 时检查 project_key 是否还有其他 Tab 引用，无引用才释放 PermanentGraph。
- 5 Tab 同仓库内存：2.1 MB（PermanentGraph）+ 5 × 100KB（VisibleGraph）= 2.6 MB（vs 独立 10.5 MB，节省 75%）。

#### 工具窗口模式（可选）

- 显示位置：底部 Changes 工具窗口的 "Log" Tab。
- 设置切换：Settings > Version Control > Log，选项 "Show the log in the editor window"，默认开启。
- `vcslog_show_in_editor` 默认 `true`（Rebased 行为）。
- UI 上有 "Rebased setting" 灰徽标识这是 Rebased 专属设置。

#### 跨模式切换

- 设置变更后，IdeVcsLogManager 重新选择 UI 宿主。
- `vcslog_show_in_editor=true` 时打开 VcsLog Tab（editor store openTabs），旧工具窗口 UI 被 dispose。
- `vcslog_show_in_editor=false` 时关闭编辑器 Tab（editor store openTabs 过滤 tabType==='vcs-log'），工具窗口 UI 创建。
- 切换不重启应用（Web 架构下无需重启）。用 `v-show` 而非 `v-if`（避免 DOM 销毁/创建时序，参考项目记忆 `experience_pinia-setup-store-reactive-proxy-after-push`）。切换失败时回滚到原 UI + 显示错误提示。

### Log 详情面板

- **Hash 与作者面板**：显示 commit hash、author、committer、author_time、commit_time。
- **Commit message 面板**：显示 subject + full_message，支持 navigate 回调。full_message 截断用 `chars().take(N)` 而非字节切片（避免非 UTF-8 panic）。超长 message（> 4KB）TopCommitsCache 仅缓存前 1KB，完整 message 按需加载（点击详情面板时 read_metadata 单条读取）。
- **Refs 面板**：显示指向该 commit 的 Branch/Tag/RemoteBranch（受 `vcslog.max_branches_shown`（默认 5）/ `vcslog.max_tags_shown`（默认 5）限制）。
- **Containing Branches 面板**：显示包含该 commit 的分支列表。
- **修改文件列表**：基于 VcsFullCommitDetails.changes，显示 path + 变更类型（M/A/D/R）+ 二进制图标（is_binary）。changes > 1000 分页加载（前 100 + "显示更多"）。
- **Diff 预览**：3.3.3 Diff 框架未交付前显示占位提示"Diff 框架未就绪"，3.3.3 交付后按 props 契约（`<VcsLogDiffPreview :commitHash :parentHash :projectId>`）接入 FrameDiffPreview。merge commit 多 parent 默认选择 first parent（对齐 Rebased），详情面板提供"切换父 commit"下拉框。二进制文件 Diff 预览显示 "Binary file not shown"（不调用 Diff 框架）。
- **GPG 签名状态**：UI 预留四态（Verified 绿色对勾/Unverified 红色叉/Unknown 灰色问号/None 无标识），3.4.2 实现前默认显示 Unknown（"签名状态未知"，避免用户误以为未签名）。tooltip 文案：Verified="签名已验证"、Unverified="签名验证失败"、Unknown="签名状态未知"、None="未签名"。**本提案不提前定义 VcsLogProvider trait 的 `get_signature_status` 方法**（3.4.2 时再添加，trait 可扩展非破坏性变更）。

### 多 Log Tab（前端持有 logId + PermanentGraph 引用，后端无状态）

#### 多 Log Tab

- 每个 Log Tab 分配 UUID logId，新增 `frontend/src/stores/vcsLog.js` Pinia setup store 维护 `logTabs: Map<logId, VcsLogState>`（用 Map 而非数组，避免索引漂移）。`editor` store 的 `openTabs` 数组与 `vcsLog` store 的 `logTabs` Map 通过 `tab.logId` 关联。
- **PermanentGraph 跨 Tab 共享**：前端 vcsLog store 维护 `permanentGraphs: Map<project_key, Arc<PermanentGraph>>`，同一仓库多 Tab 共享同一份 PermanentGraph，每 Tab 仅持有独立 VisibleGraph + filter。
- 每个 Tab 独立过滤 + 独立 MainVcsLogUi，互不干扰。
- `Alt+G` 新开 Log Tab，关闭 Tab 后清理对应 logId 的缓存 + 检查 project_key 是否还有其他 Tab 引用，无引用才释放 PermanentGraph。
- **后端无状态**（REST API），前端持有 logId + PermanentGraph 引用，后端不维护 logId → VcsLogData 映射（避免破坏 REST 无状态架构）。
- 关闭 Tab 时 `editor.closeTab` 与 `vcsLog.closeLogTab` 用 try/catch 双向同步，一方失败另一方仍执行，避免幽灵 logTab。

#### 多 root 合并（后置到 3.3.4-d，本提案仅单 root）

- `VcsLogMultiRepoJoiner` 按 commit time 合并多仓库的 PermanentGraph，分支线按 root 着色区分。
- 合并算法：各 root 的 PermanentGraph 节点按 timestamp 归并排序（O(N log K)，N=总 commit 数，K=root 数），边保持原 root 内的 parent 关系，branch_heads 取并集。
- 合并后 PermanentGraph 独立上限：`MERGED_GRAPH_MAX_NODES=50000`（~5MB 上限），超限按 root 优先级（最近活跃 root）截断。
- **本提案仅支持单 root**，多 root 合并后置到 3.3.4-d（依赖 3.3.1 Git 仓库模型的多仓库映射）。

### VcsLog 设置项（1 个新增，2 个后置到 3.3.4-b）

本提案仅新增 1 个 VcsLog 设置项，复用现有 `GET/PUT /api/settings/general` 端点（与 file-indexing 一致，**后端 API 而非 localStorage**）：

- `vcslog_show_in_editor`（默认 true，Rebased 行为）：控制 Log 显示位置（编辑器窗口 vs 工具窗口）。**前后端字段命名归一化**：后端 snake_case `vcslog_show_in_editor`，前端 camelCase `showLogInEditor`（与现有 settings.js store 字段一致）。

`vcslog_indexing_enabled` 和 `vcslog_big_repo_threshold` 后置到 3.3.4-b（SQLite 索引子 change）。

**settings.js store 改造**：现有 settings.js 用 localStorage，须新增 `loadFromBackend() / saveToBackend()` 方法处理 `vcslog_show_in_editor`（与 file-indexing 一致用后端 API），其他设置项暂保留 localStorage（后续统一迁移）。**settingsTree keywords 字段扩展**：VersionControlSettings 页新增 `keywords: ['vcs log', 'editor window', 'log tab']` 字段，SettingsDialog.vue 的 `matchesSearch()` 扩展匹配 keywords（当前仅匹配 title，与 ui-framework A11"按 title 与 keywords 过滤"要求不一致）。**Rebased setting 灰徽**：复用 ui-framework A11 已交付的 `rebased: true` 标记。

写端点（`PUT /api/settings/general`）须 `check_csrf_and_host` 双校验；GET 读端点用 `check_host`。**CSRF token 是进程级常量**（AppState.csrf_token 在进程启动时生成一次），不会过期。403 仅在 token 不匹配时返回（多实例/配置错误），前端 403 时提示"CSRF 校验失败，请刷新页面重新加载"（重新加载 index.html 获取新 meta token）。

### 后端 API 端点契约（6 个新端点）

新增 6 个 VcsLog API 端点：

- `GET /api/vcslog/:project_id/commits?page=&per_page=&filter=<JSON>` → `{ commits: Vec<VcsShortCommitDetails>, has_more: bool, cursor: Option<String> }`（分页，默认 per_page=100，max 1000）
- `GET /api/vcslog/:project_id/refs` → `Vec<VcsRef>`
- `GET /api/vcslog/:project_id/commit/:hash` → `VcsFullCommitDetails`
- `GET /api/vcslog/:project_id/commit/:hash/changes` → `Vec<VcsChange>`
- `GET /api/vcslog/:project_id/containing-branches/:hash` → `Vec<VcsRef>`
- `POST /api/vcslog/cache/invalidate`（全局清空，无 :project_id；须 CSRF + check_csrf_and_host）

**project_id vs repo_id 映射**：3.3.1 交付前，API 端点 `:project_id` 直接作为 `repo_id` 传给 VcsLogProvider（即 `ProjectInfo.id` 充当 `repo_id`）；3.3.1 交付后，若 GitRepository.id 与 ProjectInfo.id 不同，需在 handler 内通过 `GitRepositoryManager.get_by_project_id(project_id).id` 解析。

**filter 参数序列化**：简单过滤（Branch/Author/Date/Hash/Parent/Range）用 query params（`?branch=main&branch=dev&author=alice`），Structure filter 超 100 条时切换 POST 端点（`POST /api/vcslog/:project_id/commits/filter` with body `{ paths: [...] }`），Text search 用 `?grep=<pattern>&regex=true&case_sensitive=false`。

**新旧 API 共存**：旧 `/api/repos/:id/log` 和 `/api/repos/:id/graph` 保留 1 release 周期（标记 deprecated，响应头加 `Deprecation: true`），前端用 `vcslog_show_in_editor` 设置项切换（true → 新 API，false → 旧 API），v0.3.0 删除旧 API。

### VcsLogProvider 注入（AppState 新增字段 + 3.4.2 前 MockVcsLogProvider）

AppState 新增 `pub vcslog_provider: Arc<dyn VcsLogProvider>` 字段（Send + Sync）。3.4.2 前，生产环境注入 `MockVcsLogProvider`（返回空 DetailedLogData + UI 提示"VCS Log Provider 未实现，等待 3.4.2 Git Log 集成"），非 501（避免 UI 报错）。测试环境通过 `cfg(test)` 或 env var 切换 Mock 行为（返回固定 commit 列表）。3.4.2 交付时替换为 `GitLogProvider` 实例，AppState 构造点单点修改。MockVcsLogProvider 实现位置：`backend/src/vcslog/api/mock.rs`（便于单测 + E2E 复用），Mock 数据用静态 JSON（小仓库/空仓库/超时/错误场景）+ 动态生成（大仓库用 `git fast-import` 生成临时仓库）。

### 错误码实现范围（本提案仅 2 个 + 2 个后置到 3.3.4-b）

本提案仅实现 2 个新错误码：
- `VCS_LOG_PERMANENT_GRAPH_OVERFLOW`（HTTP 507，PermanentGraph 超限）——本提案实现
- `VCS_LOG_REF_RESOLUTION_FAILED`（HTTP 404，ref 不存在）——本提案实现

`VCS_LOG_INDEX_CORRUPT`（422）和 `VCS_LOG_INDEX_BUILD_FAILED`（500）后置到 3.3.4-b（SQLite 索引子 change）。error.rs 新增对应 `pub fn vcs_log_permanent_graph_overflow(msg)` 和 `pub fn vcs_log_ref_resolution_failed(msg)` 构造器。

**超时处理**：git log 超时复用现有 `AppError::git_timeout`（HTTP 504 Gateway Timeout），前端 client.js 已有 5xx 自动重试一次，504 触发重试，仍失败提示"git log 超时，请稍后重试"。

### VcsLogContextMenu 启用条件（前端 repo store op_in_progress 判断）

VcsLogContextMenu 菜单项启用/禁用条件由前端 repo store 的 `repo.status?.op_in_progress` 判断（无需新增后端 API）：
- Copy SHA / Compare / Create Branch From Here：始终启用（detached HEAD 时 Create Branch From Here 高亮引导）
- Show Diff with Local：启用条件 commit 不是当前 HEAD
- GoTo Parent/Child：启用条件有 parent/child 节点（merge commit 有 2+ parent，root commit 无 parent）
- Cherry-pick / Revert / Reset：禁用条件 `op_in_progress !== null`（merge/rebase/cherry-pick/revert 进行中）OR commit 是 merge commit（Cherry-pick/Revert 禁用，git 会报错）

### 前端 UI 还原 IntelliJ 经典风格

新增 `frontend/src/components/vcs-log/` 目录下的全部组件（VcsLogPanel/VcsLogGraphTable/VcsLogFilterBar/VcsLogDetailPanel/VcsLogRefLabel/VcsLogContextMenu/VcsLogTooltip）全部自定义（不用 `el-*`），对齐 IntelliJ 经典风格。**CSS 变量用 `var(--ide-*)`（ui-framework variables.css 已定义的 IntelliJ 经典 UI 变量，如 `--ide-bg`/`--ide-border`/`--ide-accent`/`--ide-git-modified`），禁用 `var(--el-*)`（Element Plus 变量，与 ui-framework A17"不套用 Element Plus 默认主题"冲突）**。新增 VcsLog 专用 CSS 变量：`--ide-vcslog-row-height: 28px`、`--ide-vcslog-node-radius: 4px`、`--ide-vcslog-edge-width: 1.5px`、`--ide-vcs-branch-bg`/`--ide-vcs-tag-bg`/`--ide-vcs-remote-bg`（Ref 标签配色）。**选择器命名规范**：所有新组件用 `vcslog-` 前缀（`.vcslog-graph-body`/`.vcslog-graph-row`/`.vcslog-detail-panel`/`.vcslog-ctx-menu`/`.vcslog-filter-bar`/`.vcslog-ref-label`），避免与旧 LogGraph.vue 的 `.graph-body`/`.graph-row` 选择器冲突。现有 `LogGraph.vue` 保留不动（phase-1 简化版），vcslog-framework 交付时**立即切换 `RepoView.vue mainView === 'graph'` 渲染新 `VcsLogGraphTable.vue`**（避免 dead code，参考项目记忆 experience_vfs-module-implemented-but-not-wired-to-routes），旧 LogGraph.vue 标记 deprecated 保留 1 release 周期后删除。**E2E 选择器同步迁移**：`audit-fix-test.mjs` A3/A6 + `phase2-ui-test.mjs` U2 的 `.graph-body`/`.graph-row`/`.log-graph` 选择器立即迁移到 `.vcslog-graph-body`/`.vcslog-graph-row`/`.vcslog-graph`。

- SVG 渲染分支线 + 节点圆点 + Ref 标签，配合虚拟滚动（仅渲染可视区域）。
- 分支线颜色按 root 着色区分（多 root 合并场景）。
- 节点圆点颜色由 GraphColorGetter 提供（branch head 特殊颜色）。
- Ref 标签紧凑模式：多个同 type ref 合并成 SimpleRefGroup。
- 自定义 `VcsLogRefLabel.vue`（圆角矩形 + 背景色 + 边框，不用 `el-tag`）。
- 自定义 `VcsLogContextMenu.vue`（绝对定位 div，不用 `el-dropdown`）。
- 自定义空状态占位（图标 + 文本，不用 `el-empty`）。
- 与 ui-framework/file-indexing 已落地的轻量化方向一致。

### 与现有 log-graph 的关系（替代策略）

vcslog-framework 完成后，删除现有 `frontend/src/components/LogGraph.vue` + `backend/src/git.rs::graph()` 函数 + `/api/repos/:id/graph` 路由，用 `VcsLogGraphTable.vue` + `VcsLogProvider.read_recent_commits` + `/api/vcslog/:project_id/commits` 替代。过渡期保留旧 LogGraph.vue 1 个 release 周期（标记 deprecated），新组件稳定后删除。避免保留两套 Log 数据路径形成 dead code（参考项目记忆 `experience_vfs-module-implemented-but-not-wired-to-routes.md` 教训）。

### 现有 git.rs graph() 重构（流式读取）

现有 `backend/src/git.rs::graph()` 函数（一次性读取全部 stdout）必须重构为流式读取（`tokio::process::Command` + `AsyncBufReadExt::lines()` + 每行 `yield_now`），避免大仓库（100 万+ commit）阻塞 current_thread reactor。重构后 `graph()` 作为 `GitLogProvider`（3.4.2 实现 VcsLogProvider trait）的具体方法，保留旧路由 `/api/repos/:id/graph` 作为薄包装（过渡期兼容），vcslog-framework 完成后由 `/api/vcslog/:project_id/commits` 替代。流式读取 + 每行 `yield_now` 是 file-indexing 已验证的模式（`indexing/mod.rs:418`）。

### Scenario: 打开项目自动加载 Log 并显示在编辑器窗口 Tab

WHEN 用户打开一个含 `.git` 的项目
THEN 后端 VcsLogProvider.read_recent_commits 被调用加载首批 commits（默认 1000 条）
AND 前端创建 VcsLogFile（路径 `vcs-log://<logId>`）并接入 editor store.openTabs
AND 编辑器区域显示 Log Tab，Tab 标题为 "VCS Log"
AND PermanentGraph 构建完成，图表显示分支线 + 节点圆点 + Ref 标签
AND 当前 HEAD commit 节点显示特殊图标，排在 labels 首位
AND 滚动到底自动加载更多 commit（VisiblePackRefresher）

### Scenario: 点击 commit 节点刷新详情面板

WHEN 用户点击 Log 图表中的某个 commit 节点
THEN 右侧详情面板显示该 commit 的 hash、author、committer、author_time、commit_time
AND Commit message 面板显示 subject + full_message
AND Refs 面板显示指向该 commit 的 Branch/Tag/RemoteBranch（受 max_shown 限制）
AND Containing Branches 面板显示包含该 commit 的分支列表
AND 修改文件列表显示 path + 变更类型（M/A/D/R）
AND Diff 预览显示与父 commit 的 Diff（复用 3.3.3 Diff 框架）
AND GPG 签名状态显示三态占位（Verified/Unverified/Unknown）

### Scenario: 文本过滤三层降级

WHEN 用户在过滤栏输入文本搜索词（如 "fix bug"）
THEN VcsLogFilterer 首先尝试 Memory 阶段过滤（TopCommitsCache + MiniDetailsGetter）
AND 若 Memory 命中（commit 数 < 1000），返回匹配 commit 列表，响应时间 < 500ms
WHEN Memory 不足（commit 数 >= 1000）
THEN 降级到 Index 阶段（SQLite + message trigram 查询）
AND 若 Index 命中，返回匹配 commit 列表，响应时间 < 2s
WHEN Index 不足（trigram 未覆盖，如新 commit 未索引）
THEN 降级到 VCS 阶段（provider.get_commits_matching_filter 下推到 VCS 命令）
AND 返回 VCS 命令匹配的 commit 列表

### Scenario: Alt+G 新开 Log Tab

WHEN 用户在 Log Tab 中按 `Alt+G`
THEN 前端创建新 Log Tab，分配新 UUID logId
AND 新 Tab 独立过滤 + 独立 MainVcsLogUi，与原 Tab 互不干扰
AND 后端 VcsLogTabsManager 维护新 logId → VcsLogData 映射
WHEN 用户关闭 Log Tab
THEN 前端清理对应 logId 的 VcsLogTabState
AND 后端清理对应 logId 的缓存与索引

### Scenario: 设置切换 Log 显示位置

WHEN 用户在 Settings > Version Control > Log 中切换 "Show the log in the editor window" 选项
THEN `PUT /api/settings/general` 端点更新 `vcslog_show_in_editor` 值（须 CSRF + check_host 双校验）
AND 若切换为 false，旧编辑器 Tab 被 dispose，工具窗口 UI 创建
AND 若切换为 true，工具窗口 UI 被 dispose，VcsLogFile 重新打开为编辑器 Tab
AND 切换不重启应用

### Scenario: 大仓库跳过索引（3.3.4-b 实现，本提案仅 VCS 过滤）

WHEN 用户打开一个 commit 数超过 `vcslog_big_repo_threshold`（默认 100000，3.3.4-b 实现设置项）的仓库
THEN 所有过滤请求走 VCS 阶段降级（provider.get_commits_matching_filter）
AND UI 显示提示 "大仓库，仅 VCS 过滤"（3.3.4-b 实现索引跳过后改为 "大仓库，索引已禁用"）

### Scenario: 多 root 项目 Log 合并显示（3.3.4-d 实现，本提案仅单 root）

WHEN 用户打开一个含多个 Git root 的项目（3.3.4-d 实现）
THEN VcsLogMultiRepoJoiner 按 commit time 合并多仓库的 PermanentGraph
AND 合并后的图表显示统一时间线
AND 分支线按 root 着色区分（不同 root 不同颜色）
AND 边保持原 root 内的 parent 关系
AND 合并后 PermanentGraph 节点数超过 `MERGED_GRAPH_MAX_NODES=50000` 时按 root 优先级截断

### Scenario: 清空所有 VcsLog 缓存（3.3.4-b 实现 SQLite 清空，本提案仅内存缓存）

WHEN 用户调用 `POST /api/vcslog/cache/invalidate` 端点（须 CSRF + check_host 双校验）
THEN 清空所有内存缓存（TopCommitsCache、MiniDetailsGetter、CommitDetailsGetter）
AND 3.3.4-b 实现后：关闭所有 db Connection（drop）→ 删除 .db 文件 → 下次访问时重建
AND 清理期间用 RwLock 保护，访问 Log 返回 "缓存重建中" 降级响应
AND 下次访问 Log 时重新加载

### Scenario: TimedVcsCommit 不变量 eq/hash 仅看 hash

WHEN 两个 TimedVcsCommit 实例的 hash 相同但 repo_id/timestamp/parents 不同
THEN 这两个实例 `eq` 返回 true
AND 这两个实例的 hash 值相同（`hash` 一致）
WHEN 两个 VcsShortCommitDetails 实例的 hash 相同但 repo_id 不同
THEN 这两个实例 `eq` 返回 true（TimedVcsCommit 层级）
AND 但 CommitId（hash + repo_id）`eq` 返回 false（不同 repo 视为不同 CommitId）
AND CommitId 的 repo_id 跨平台归一化（canonicalize + merge_separators + 正斜杠序列化）

### Scenario: PermanentGraph parent 引用完整性

WHEN PermanentGraph 构建时遇到一个 commit 的 parent hash 不在已加载集合中
THEN 跳过该 parent 边（不 panic）
AND 日志警告 "parent hash not found in loaded commits: <hash>"
AND 该 commit 仍加入 PermanentGraph（作为孤立节点）
WHEN shallow clone 的 grafted parent 不在已加载集合中
THEN 检测 `git rev-parse --is-shallow-repository` 返回 true
AND grafted parent 跳过不警告（区别于普通缺失 parent）
AND UI 提示 "shallow clone，历史不完整"

### Scenario: VcsLog 设置项切换 indexing_enabled（3.3.4-b 实现，本提案仅 show_in_editor）

WHEN 用户切换 `vcslog_show_in_editor`（本提案实现）
THEN `PUT /api/settings/general` 端点更新值（须 CSRF + check_host 双校验）
AND 若切换为 false，旧编辑器 Tab 被 dispose（v-show 非 v-if），工具窗口 UI 创建
AND 若切换为 true，工具窗口 UI 被 dispose，VcsLog Tab 重新打开为编辑器 Tab
AND 切换不重启应用
WHEN 用户切换 `vcslog_indexing_enabled`（3.3.4-b 实现）
THEN 取消所有正在进行的索引扫描 + 关闭 db Connection + 删除 .db 文件（true→false）
OR 对所有已打开项目触发 VcsLogPersistentIndex::rebuild（false→true，与 file-indexing false→true 一致）

### Scenario: 空仓库显示空状态

WHEN 用户打开一个刚 `git init` 的空仓库（0 commit）
THEN VcsLogProvider.read_recent_commits 返回空 DetailedLogData
AND PermanentGraph 构建空图，VisibleGraph 空图
AND UI 显示 "仓库无提交" 空状态（图标 + 文本，不用 el-empty）
AND 不报错、不 panic
AND HEAD 标识隐藏，过滤栏禁用

### Scenario: detached HEAD 标识显示

WHEN 用户处于 detached HEAD 状态（checkout 到 commit hash）
THEN VcsLogProvider.get_current_branch 返回 None
AND HEAD 标识仅显示 hash + "detached" 提示，不显示分支 label
AND 分支线绘制不受影响
AND 右键菜单 "Create Branch From Here" 高亮引导用户回到分支

### Scenario: 非 UTF-8 commit message 降级

WHEN commit message 含非 UTF-8 字节（如旧 git 仓库 Latin-1 编码）
THEN VcsLogProvider 用 `String::from_utf8_lossy` 降级（U+FFFD 替换无效字节）
AND UI 显示乱码 + 提示 "编码非 UTF-8"
AND full_message 截断用 `chars().take(N)` 而非字节切片（避免 panic，参考项目记忆 experience_rust-str-byte-slice-utf8-boundary-panic）

### Scenario: 并发 refresh 取消机制

WHEN 用户快速切换分支（git checkout branch1 → branch2 → branch3）
THEN 旧 refresh 任务取消（CancellationToken 触发）
AND PermanentGraph 用 RwLock 保护，refresh 完成后原子替换
AND 旧 refresh 结果（版本号不匹配）丢弃，避免覆盖新 HEAD 的 PermanentGraph
AND refresh 触发条件：VFS watcher 检测 .git/refs 变化 + debounce 防抖

### Scenario: git log 超时降级

WHEN git log 子进程超时（COMPLEX_OP_TIMEOUT=120s）
THEN 标记仓库为 "slow repo"
AND 后续请求用更小 `--max-count`（如 100）分页加载
AND UI 显示 "大仓库，加载缓慢" 提示
AND 索引构建在后台继续（3.3.4-b 实现，不阻塞 UI）

### Scenario: SQLite 索引损坏自动重建（3.3.4-b 实现）

WHEN SQLite 打开失败/查询返回 SQLITE_CORRUPT
THEN 自动删除损坏 db 文件
AND 降级到 VCS 阶段过滤（Memory → VCS，Index 阶段跳过）
AND 后台重建索引
AND UI 显示 "索引损坏，正在重建" 提示

### Scenario: HEAD 移动期间详情面板取消

WHEN 用户点击 commit 节点 A → 详情加载中 → HEAD 移动到 B
THEN 详情加载任务带版本号
AND HEAD 移动触发新 refresh（版本号递增）
AND 旧详情加载任务取消（版本号不匹配）
AND 详情面板清空或显示 "HEAD 已移动，请重新选择"

### Scenario: git 未安装显示引导

WHEN 检测 git 可执行文件不存在（PATH 中无 git）
THEN VcsLogProvider 所有方法返回 AppError::git_error
AND UI 显示 "Git 未安装" 空状态 + 安装引导链接
AND 不报错、不 panic

### Scenario: PermanentGraph 内存上限保护

WHEN PermanentGraph 节点数超过 `PERMANENT_GRAPH_MAX_NODES=10000`（~1MB 上限）
THEN 滑动窗口淘汰：超出上限的旧 commit 从 PermanentGraph 移除
AND 仅保留可视区域 ±5 屏的 commit
AND 日志警告 "PermanentGraph 超限，启用滑动窗口"
AND UI 提示 "仓库过大，仅显示最近 N 条"
WHEN vcslog 内存 + IndexingService 内存超过 `GLOBAL_INDEX_MEMORY_LIMIT_BYTES=200MB`
THEN vcslog LRU 优先淘汰（CommitDetailsGetter → MiniDetailsGetter → TopCommitsCache）
AND IndexingService 标 dirty 全量重建

### Scenario: worktree 子目录作为 root

WHEN 用户打开 `git worktree add` 创建的子目录
THEN root 解析为 worktree 路径（非 .git 路径）
AND VcsLogProvider 用 `--git-dir`/`--work-tree` 区分
AND 多 worktree 共享 PermanentGraph（按 .git 路径去重）但 HEAD 独立
AND UI 显示当前 worktree 名

### Scenario: PermanentGraph refresh 增量对齐算法

WHEN refresh 触发（VFS watcher 检测 .git/refs 变化）
THEN 比较新旧 refs 的 commit_hash
AND hash 变化的 ref 触发该 ref 可达 commits 的增量加载
AND 新 refs 触发可达 commits 加载
AND 删除 refs 仅移除 ref 标签，不删 commit 节点
AND 全量重建触发条件：commit 数增长 > 10% 或 PermanentGraph 内存超限
AND refresh 任务带版本号，旧 refresh 结果（版本号不匹配）丢弃

### Scenario: octopus merge 折叠显示

WHEN commit 有超过 5 个 parents（octopus merge）
THEN GraphLayoutBuilder 折叠多余 parents 为 "+N more" 标签
AND 列位置上限 20，溢出时降级为单列布局
AND UI 显示 "octopus merge，已折叠" 提示
WHEN 用户点击 "+N more" 标签
THEN 展开显示全部 parents

### Scenario: 网络驱动器仓库降级

WHEN 用户打开网络驱动器（SMB/NFS）上的 Git 仓库
THEN 检测 root 在网络驱动器（Windows `\\` / Linux NFS mount）
AND 标记仓库为 "remote drive"
AND 禁用 VFS watcher 改用 60s 轮询
AND git log 超时阈值降为 30s
AND UI 显示 "网络驱动器，性能受限" 提示

### Scenario: 仓库锁定降级

WHEN git log 失败检测到 .git/index.lock 存在
THEN 重试 3 次（每次间隔 500ms）
WHEN 仍失败
THEN UI 显示 "仓库被另一进程锁定，请关闭其他 Git 工具" 提示
AND 降级到上次缓存的 PermanentGraph

### Scenario: VFS watcher 失效降级

WHEN VFS watcher 启动失败（inotify 不支持 NFS/CIFS）
THEN fallback 60s 轮询 refresh
AND UI 显示 "文件监听不可用，已降级为定时刷新" 提示
AND refresh 仍按增量对齐算法执行

### Scenario: Range filter git rev-parse 语法支持

WHEN 用户输入 Range filter `HEAD~5..HEAD`
THEN 白名单校验扩展为 `[a-zA-Z0-9._/~-]`（含 `~` `^` `@{}`）
AND 拒绝 `--` 子串（防 git option 注入）
AND 转义后传给 git log

### Scenario: 过滤无匹配空状态

WHEN 用户输入过滤条件无匹配 commit
THEN VisibleGraph 空图
AND UI 显示 "无匹配 commit，请调整过滤条件" 空状态
AND 显示 "清除过滤" 按钮
AND 区别于 "仓库无提交" 空状态

### Scenario: 超大 commit message 内存保护

WHEN commit message 超过 64KB
THEN VcsCommitMetadata.full_message 截断为前 64KB + "..."
AND tooltip 显示完整长度
AND MiniDetailsGetter 不缓存 > 4KB 的 full_message
AND TopCommitsCache 仅缓存前 1KB

### Scenario: 多 root 仓库降级（本提案单 root）

WHEN 用户打开 monorepo 含超过 10 个 submodule
THEN 检测 .gitmodules 含 > 10 submodule
AND 仅加载主 root
AND UI 显示 "多 root 合并待 3.3.4-d 实现，当前仅显示主 root" 提示

### Scenario: 正则超时降级

WHEN Text search 正则匹配超过 100ms
THEN fallback 字面量搜索（regex=false）
AND UI 显示 "正则超时，已降级为字面量搜索" 提示

### Scenario: VcsLog CSS 变量归一化 + 分支线多色着色

WHEN 主题切换（亮色/暗色/github）
THEN VcsLog 组件用归一化的 variables.css 变量名（--ide-fg/--ide-fg-secondary/--ide-bg-stripe-hover 等）
AND 4 个 VcsLog 专用变量（--ide-vcslog-row-height/--ide-vcslog-node-radius/--ide-vcslog-edge-width/--ide-vcslog-branch-color-N）
AND 分支线按 8 色循环色板着色（branch head 按出现顺序分配，子 commit 继承 first parent 颜色）
AND 主题切换时 CSS 变量自动响应

### Scenario: 节点圆点形状差异化

WHEN VcsLogGraphTable 渲染 commit 节点
THEN normal commit 渲染为实心圆 `<circle fill>`
AND merge commit 渲染为空心圆带边框 `<circle fill="none" stroke>`
AND root commit（无 parent）渲染为方块 `<rect>`

### Scenario: VcsLogContextMenu 分组 + 快捷键 + 图标

WHEN 用户右键 commit 节点
THEN VcsLogContextMenu 显示 8 项分 5 组（用 `<hr>` 分隔）
AND 每项右侧显示快捷键（Cherry-pick=Ctrl+Shift+C 等）
AND 每项左侧显示 SVG inline 图标

### Scenario: VcsLogTooltip 完整内容 + 延迟

WHEN 用户 Hover commit 节点
THEN 延迟 500ms 显示 tooltip
AND tooltip 含 6 行（hash + author + date + subject + branches + tags）
AND 鼠标移开延迟 200ms 隐藏

### Scenario: VcsLogRefLabel 紧凑模式 + HEAD 标签

WHEN 多个同 type ref 指向同一 commit
THEN 紧凑模式合并为 SimpleRefGroup（显示 `branch1, branch2 (+N)` 折叠 chip）
AND 点击展开显示全部 ref
AND HEAD 标签用特殊金色边框 + "HEAD" 文字排在 labels 首位

### Scenario: VcsLogFilterBar 8 类过滤完整 + chip 行 + 清除按钮

WHEN 用户点击过滤栏
THEN 显示 8 类过滤（Branch/Author/Date/Text/Structure/Parent/Range/Hash）
AND 已应用过滤条件显示为 chip 行（`Branch: main ×`）
AND 过滤栏右侧显示 "清除过滤" 按钮

### Scenario: 空状态/加载中/加载错误/git 未安装四态 UI

WHEN 仓库无 commit
THEN 显示 SVG 图标 + "仓库无提交"文案（不用 emoji）
WHEN 加载中
THEN 显示骨架屏（复用 EditorPane.vue 模式）+ "加载中..."文案
WHEN 加载错误
THEN 显示错误图标 + 错误文案 + 重试按钮
WHEN git 未安装
THEN 显示引导图标 + "Git 未安装"文案 + 安装引导链接

### Scenario: VcsLogGraphTable 实际渲染逻辑

WHEN VcsLogGraphTable 渲染图表
THEN 从 store.visibleGraph 读取真实 EdgePrintElement + NodePrintElement
AND edgesFor 实现分支线绘制（SVG line/path）
AND 节点圆点按 commit 类型差异化渲染
AND 分支线按 8 色循环色板着色

### Scenario: vcslog-provider-contract.md 接口契约文档

WHEN vcslog-framework 交付
THEN 创建 `docs/comet/changes/vcslog-framework/vcslog-provider-contract.md`
AND 含 VcsLogProvider trait 方法签名 + 行为契约
AND 含 MockVcsLogProvider 实现示例
AND 含错误码（VCS_LOG_PERMANENT_GRAPH_OVERFLOW/VCS_LOG_REF_RESOLUTION_FAILED）
AND 含 3.4.2 实现指引（repo_id 映射 + git log 流式读取要求）

### Scenario: Alt+G 应用级快捷键 + RepoView mainView 切换 + E2E 选择器迁移

WHEN 用户按 Alt+G
THEN App.vue 应用级 keydown 注册响应
AND 路由到当前激活项目的 editor.openVcsLogTab(projectId)
AND 无项目（Welcome Tab）时 Alt+G 禁用
WHEN vcslog-framework 交付
THEN RepoView.vue mainView='graph' 切换渲染 VcsLogGraphTable.vue
AND 旧 LogGraph.vue 标记 deprecated
AND E2E 选择器从 .graph-body/.graph-row/.log-graph 迁移到 .vcslog-graph-body/.vcslog-graph-row/.vcslog-graph
