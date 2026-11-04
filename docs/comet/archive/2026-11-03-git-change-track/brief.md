# 目标

参考 Rebased（DetachHead/rebased）项目的 git4idea 插件 `GitChangeProvider` / `GitIndexStatusUtil` / `GitFileStatus` / `GitStageTracker` / `GitStageLineStatusTracker` / `ChangeListManagerImpl` 抽象，为 Heimdall VCS 平台抽象层建立 Git 变更跟踪机制：`git status --porcelain` 解析器统一、`GitFileStatus` 数据模型、XY → `ChangeType` 分类、`ConflictType` 冲突识别、`ChangeListManager` 变更集合管理、Editor Gutter 行级状态标注、Staging Area 双路状态跟踪、刷新触发机制。本 change 替换 MVP 版分散在 `git.rs::parse_status` / `process/output.rs::GitStatusParser` / `project/tree.rs::parse_porcelain_status` 三处的重复 porcelain 解析逻辑，统一为 `crates/git-changes/` 单一权威实现，为后续 3.4.3 提交工作流、3.4.9 文件历史与 Annotate 提供变更数据源。

# 范围

## 来源覆盖

来源文档：`<本地知识库>/proposals/phase-2-vcs-platform/02-change-tracking.md`，读取状态 `complete`。

| 来源单元（章节） | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由/替代关系 |
|----|----|----|----|----|----|----|
| §1 目标与范围 / §1.1 一句话目标 | complete | 实现 ChangeProvider + porcelain 解析 + 变更分类 + ChangeListManager + Editor Gutter + Staging Area + 刷新触发 | spec §概述 / §Requirement: ChangeProvider | A1 | covered | 当前有效可执行单元 |
| §1.2 功能范围（实现） | complete | 7 项功能（ChangeProvider/porcelain 解析/变更分类/ChangeListManager/Editor Gutter/Staging Area/刷新触发） | spec §Requirement: 各子项 | A1-A7 | covered | 当前有效可执行单元 |
| §1.3 不实现的内容 | complete | 排除项（Git 仓库模型已在 3.3.1 实现/提交流程 3.4.3/Diff 渲染 3.3.3/文件历史 3.4.9） | spec §Non-goals | — | non-goal | 明确排除 |
| §2 上游依赖 | complete | 依赖 3.3.1 GitRepository、3.1.3 VFS、3.1.4 进程执行、3.1.5 凭证 | spec §Architecture §Dependencies | — | background | 背景信息 |
| §3.1 ChangeProvider 触发与流程 | complete | 触发时机（dirty scope/状态变化/手动 refresh/命令完成）+ getChanges() 9 步流程 | spec §Requirement: ChangeProvider / §Refresh Trigger | A1, A7 | covered | 当前有效可执行单元 |
| §3.2 porcelain v1 解析格式 | complete | 命令构造 + XY 字符集 + `-z` NUL 分隔 + 版本兼容 | spec §Requirement: Porcelain Parser | A2 | covered | 当前有效可执行单元 |
| §3.3 变更分类（XY → ChangeType） | complete | C/A → ADDED, U → MERGED_WITH_CONFLICTS, M → MODIFIED, D → DELETED, R → MODIFIED, T → MODIFIED | spec §Requirement: Change Classification | A3 | covered | 当前有效可执行单元 |
| §3.4 冲突组合识别 | complete | (D,D)/(A,A)/(T,T)/(U,*)/(*,U) 5 种冲突组合 | spec §Requirement: Conflict Detection | A3.1 | covered | 当前有效可执行单元 |
| §3.5 Staging Area 状态模型 | complete | GitStageTracker 项目级 + RootState + GitFileStatus 字段与派生判断 | spec §Requirement: Stage Tracker | A5 | covered | 当前有效可执行单元 |
| §3.6 Editor Gutter 集成 | complete | unstaged 实心/staged 边框/同行半圆角/行高 0 三角形 + Popup 操作 | spec §Requirement: Editor Gutter | A4 | covered | 当前有效可执行单元 |
| §3.7 ChangeListManager 角色 | complete | 项目级核心组件 + LocalChangeList 集合 + getStatus + waitForUpdate | spec §Requirement: ChangeListManager | A6 | covered | 当前有效可执行单元 |
| §3.8 用户感知行为 | complete | 修改文件→Changes 自动显示/Gutter 彩色/未跟踪 `?`/解决冲突后移至普通变更 | spec §Requirement: User-Visible Behavior | A1, A4, A6 | covered | 当前有效可执行单元 |
| §4.1 关键 Rust crate 拆分建议 | complete | 4 crate：rebased-changes / rebased-git-status / rebased-stage-tracker / rebased-line-status | spec §Architecture §Workspace Layout | A8 | covered | 当前有效可执行单元（用户确认采用单 crate `git-changes` 子模块拆分，见 D1） |
| §4.2 关键数据结构 | complete | Change / ChangeType / ConflictType / GitFileStatus / ChangeList / ChangeListManager / GitStageTracker / LineStatusTracker | spec §Data Structures | — | covered | 当前有效可执行单元 |
| §4.3 关键流程 | complete | 7 步骤（dirty scope→ChangeListManager→GitChangeProvider→git status→GitFileStatus→Change→ChangelistBuilder→Gutter/Staging） | spec §Requirement: Refresh Trigger / ChangeProvider | A1, A7 | covered | 当前有效可执行单元 |
| §4.4 必须决策的技术选型点 | complete | 7 个决策点 | spec §Decisions | — | covered | 用户决策已确认（D2-D8） |
| §4.5 跨平台注意事项 | complete | 路径编码/路径分隔符/CRLF | spec §Cross-Platform | A9 | covered | 当前有效可执行单元 |
| §5 验收标准 | complete | 功能 9 项 + 性能 4 项 + 兼容性 3 项 | spec §Requirement: 各 Scenario | A1-A10 | covered | 当前有效可执行单元 |
| §6 关键参考代码路径 | complete | Rebased 原仓库 Java/Kotlin 路径表 | spec §References | — | background | 实现参考（Heimdall 用 Rust 重写） |
| §7 风险与缓解 | complete | 4 项风险 + 4 项缓解 | spec §Risks | — | background | 背景信息 |
| §8 会话指引 | complete | 单一会话 + 报告清单 | spec §Architecture | — | background | 背景信息 |

## 用户决策汇总

- **D1 代码组织**：新建**单一 crate `crates/git-changes/`**，内部按 `status.rs` / `change.rs` / `stage_tracker.rs` / `line_status.rs` / `manager.rs` 子模块拆分，不进一步拆 4 个 crate。理由：4 crate 边界紧密耦合（`GitFileStatus` 被 4 个模块共享），单 crate 子模块拆分既能隔离实现细节、又能避免 4 crate 之间的循环依赖与 `pub` 暴露成本；与 `git-repo`（单 crate 含 `lib.rs` + `state.rs`）保持一致。
- **D2 变更刷新调度策略**：混合策略——VFS notify 事件触发（debounce 100-250ms 合并）+ 关键 git 命令执行后主动刷新 + 用户手动 Refresh（既有 `force=true` 端点）三路触发；定时轮询作为兜底（每 60s，沿用 git-repo-model D8 兜底机制）。理由：纯事件驱动会漏事件，纯轮询延迟高；混合策略覆盖 VFS 事件丢失场景。
- **D3 `git status` 执行频率与缓存**：节流合并——500ms 内多次 dirty 合并为一次 `git status`；缓存复用既有 `state.locks.guard().cache`（`RepoGuard.cache: RwLock<Option<StatusCacheEntry>>` + `inflight: Mutex<Option<OnceCell>>` singleflight），TTL 2s，dirty 标记触发立即失效。理由：复用既有缓存基础设施，避免重复实现。
- **D4 Staging Area 模式默认启用**：**默认启用** Staging Area 三方状态投影（HEAD↔Staged↔Local），Gutter 同时显示 staged（HEAD↔Staged，边框）+ unstaged（Staged↔Local，实心）两路行级标注，同行既有 staged 又有 unstaged 时显示半圆角矩形。理由：前置条件全部具备（3.3.1 GitRepository + 3.3.3 Diff 框架 similar crate + 3.1.4 进程执行 均已实现）；本 change 实现 `GitStageLineStatusTracker` 双 DocumentTracker + BlockMerger，完全对齐 Rebased `GitStageLineStatusTracker` 规格；用户明确不裁剪。
- **D5 LineStatusTracker 实现粒度**：**行级**（非字符级），对齐 Rebased `LineStatusTracker` 默认行级粒度。理由：字符级性能开销大且 CodeMirror 6 gutter 渲染行级即可；行级满足"绿色 Added/黄色 Modified/灰色 Deleted"用户感知行为。
- **D6 变更列表（Changelists）支持范围**：**仅默认 changelist**，不实现用户自定义 changelist。理由：Rebased 自定义 changelist 持久化到 `workspace.xml`，Heimdall 无此持久化层；自定义 changelist 用户价值低（Heimdall 定位为低内存 Web Git 工具，非全功能 IDE）；提案 §6.1 核心功能验收未要求自定义 changelist；默认 changelist 满足所有功能验收；后续无明确 change 补齐（用户确认不实现）。
- **D7 Editor Gutter 渲染**：**CodeMirror 6 GutterMarker + Decoration.line**（原生扩展），非 Canvas/SVG。理由：CodeMirror 6 提供原生 gutter 扩展点（`gutter()` / `GutterMarker` / `RangeSet`），性能优于 Canvas/SVG；与既有 `foldGutter()` 共存；渲染规则（unstaged 实心/staged 边框/同行半圆角）通过 CSS class + 标记实现。
- **D8 子模块变更跟踪**：**递归跟踪**，为每个子模块单独调度 `git status --porcelain`，子模块内部变更细节完整显示。理由：用户明确不裁剪；前置条件具备（3.3.1 已实现子模块识别 + 3.1.4 进程执行）；大仓库性能风险通过 500ms 节流 + singleflight 缓存（D3）+ 子模块并发上限（如 4）缓解；父仓视角通过 `git status --porcelain` 输出的子模块路径条目识别子模块有变更，递归跟踪补充子模块内部细节。

# 非目标

- Git 仓库模型本身（已在 3.3.1 git-repo-model 实现，本 change 复用 `GitRepository` / `GitRepositoryManager` / `GitCommandRunner` trait）
- 提交流程本身（留给 3.4.3 提交工作流；本 change 仅提供变更数据源，不实现 commit/stage/unstage 命令本身——既有 `/repos/:id/stage`/`unstage`/`commit` 路由保持不变）
- Diff Viewer 渲染（已在 3.3.3 diff-framework 实现，本 change 仅在 Editor Gutter 内调用 `LineStatusTracker`，不重写 Diff Viewer）
- 文件历史与 Annotate（留给 3.4.9）
- Staging Area 三方状态投影（HEAD/Staged/Local）的完整实现（本 change 实现 `GitStageTracker` 数据结构 + `GitStageLineStatusTracker` 双 DocumentTracker + BlockMerger + 三方投影；本 change 范围内完整实现，不留给后续 change）
- 用户自定义 changelist 持久化（无 `workspace.xml` 等价持久化层；用户确认不实现）
- 字符级 LineStatusTracker（仅行级）
- 既有 `/repos/:id/*` MVP 路由的接口签名与响应结构变更（保持向后兼容；本 change 允许在该路由处理函数末尾追加 `mark_dirty` 调用，best-effort，不改变响应结构）

# 验收示例

- A1 修改文件后 Changes 视图自动显示变更（延迟 < 1 秒）
- A2 `git status --porcelain` 输出正确解析为变更列表（含 `-z`/rename/copy/conflict）
- A3 XY 组合正确分类为 ChangeType（ADDED/MODIFIED/DELETED/RENAMED/COPIED/TYPE_CHANGED/MERGED_WITH_CONFLICTS）
- A3.1 冲突组合正确识别（DD/AA/CC/UU/AU/UA/DU/UD）
- A4 Editor Gutter 显示彩色标识（绿色 Added/黄色 Modified/灰色 Deleted）+ staged/unstaged 区分（三方投影 HEAD↔Staged↔Local，同行半圆角矩形）
- A5 Staging Area 三方状态跟踪（GitStageTracker 数据结构 + GitStageLineStatusTracker 双 DocumentTracker + BlockMerger，staged/unstaged 双路投影）
- A6 ChangeListManager 持有 LocalChangeList 集合 + getStatus 查询 + 手动 Refresh 触发
- A7 刷新触发机制（VFS notify + 命令完成 + 手动 Refresh 三路）
- A8 单 crate `git-changes` 子模块拆分 + 接入 workspace
- A9 跨平台（路径编码 UTF-8/Windows `\` `/` 转换/CRLF 不影响 Gutter）
- A10 性能（单仓库变更检测 < 500ms / 大仓库 < 2s / Gutter 更新 < 200ms / 不阻塞 UI 主线程）

# 约束与不变量

沿用 Phase 1/2/3 已确认并归档的约束与不变量（见 `docs/comet/specs/heimdall/spec.md` 与各归档 spec），本次增量：

1. **路由语法**：新增端点使用 axum 0.7 语法（`:id`/`:repo_id`），不用 0.8 的 `{id}`；多段路径走 body/query 参数；既有 `/repos/:id/status` 路由的响应结构保持向后兼容（`StatusResponse` 字段不删除，仅追加新字段 `changes_v2` 为可选）。
2. **Git 命令参数数组模式**：禁止 shell 拼接，沿用 `GitExecutor::run_raw` / `run_utf8` 的 `&[&str]` 数组模式；`git status` 命令固定为 `["status", "--porcelain=v1", "-z", "-M", "--untracked-files=all"]`（复用既有 `run_porcelain_status`）。
3. **写操作锁**：新增端点无写操作（仅 GET）；既有 `/repos/:id/stage`/`unstage`/`commit`/`diff/lines` 写端点保持既有锁机制（`InterProcessLock` RAII + `probe_index_lock` + CSRF/Host 校验），本 change 仅在这些写端点末尾追加 `mark_dirty` 调用。
4. **超时**：`git status` 沿用 `SIMPLE_OP_TIMEOUT`（15s）；`LineStatusTracker` 计算（纯内存）无 IO 超时。
5. **不破坏既有 porcelain 解析契约**：`git.rs::parse_status` 迁移到 `crates/git-changes/src/status.rs::parse_status` 后，既有 `StatusResponse` 结构与字段语义保持不变（`staged`/`unstaged`/`untracked`/`conflicted` 四组 + `ChangeEntry { path, status, staged, conflicted, binary }`）；`project/tree.rs::parse_porcelain_status` 与 `process/output.rs::GitStatusParser` 删除并改为调用 `crates/git-changes` 的统一解析器。
6. **`ChangeEntry.status` 枚举化**：`model.rs::ChangeEntry.status: String` 改为 `status: ChangeType`（枚举），序列化为单字符字符串（"M"/"A"/"D"/"R"/"U"/"C"/"T"）保持 JSON 向后兼容；前端无需改动（既有字符串字面值匹配继续生效）。
7. **不引入新依赖**：本 change 不新增 Cargo 依赖；CodeMirror 6 gutter 扩展使用既有 `@codemirror/view` 的 `gutter()` / `GutterMarker` / `Decoration` API（已在 `frontend/package.json` 中）。
8. **测试隔离**：新增 E2E 测试套件 `frontend/tests/git-change-track-test.mjs`，纳入 `scripts/run-verification.sh`；测试后端必须设 `HEIMDALL_CONFIG_PATH` 指向临时目录、`HEIMDALL_PORT=2652`、单实例后端（`taskkill //F //IM heimdall.exe` 前置）。

# 决策

- **D1 代码组织**：单 crate `crates/git-changes/`，子模块 `status.rs`（porcelain 解析 + GitFileStatus）/ `change.rs`（Change + ChangeType + ConflictType + XY→ChangeType 分类）/ `stage_tracker.rs`（GitStageTracker + RootState 双路投影）/ `line_status.rs`（LineStatusTracker 行级状态计算）/ `manager.rs`（ChangeListManager + LocalChangeList + ChangeProvider）。理由：4 crate 边界紧密耦合，单 crate 子模块拆分避免循环依赖与 `pub` 暴露成本。
- **D2 变更刷新调度策略**：混合策略——VFS notify + 命令后主动刷新 + 手动 Refresh 三路触发，60s 定时兜底。理由：覆盖 VFS 事件丢失场景。
- **D3 `git status` 频率与缓存**：500ms 节流合并 + 复用既有 `state.locks.guard().cache` singleflight + TTL 2s + dirty 立即失效。理由：复用既有缓存基础设施。
- **D4 Staging Area 默认三方投影**：默认启用三方状态（HEAD↔Staged↔Local），GitStageLineStatusTracker 双 DocumentTracker + BlockMerger，Gutter 同时显示 staged（边框）+ unstaged（实心）两路行级标注，同行半圆角矩形。理由：前置条件全部具备，完全对齐 Rebased 规格。
- **D5 LineStatusTracker 行级**：行级粒度，对齐 Rebased 默认。理由：字符级性能开销大，行级满足用户感知。
- **D6 仅默认 changelist**：不实现用户自定义 changelist。理由：Heimdall 无 `workspace.xml` 持久化层，自定义 changelist 用户价值低。
- **D7 CodeMirror 6 原生 Gutter**：`GutterMarker` + `Decoration.line` + CSS class，非 Canvas/SVG。理由：CodeMirror 6 原生扩展点性能优于 Canvas/SVG，与既有 `foldGutter()` 共存。
- **D8 子模块递归跟踪**：递归跟踪子模块内部变更，为每个子模块单独调度 `git status --porcelain`。理由：用户明确不裁剪；大仓库性能风险通过 500ms 节流 + singleflight 缓存（D3）+ 子模块并发上限缓解。

# 待解决问题

- CONFIRM: 用户已确认（2026-10-28）目标、范围、关键决定 D1-D8、验收标准 A1-A10、非目标。推进到 Build。
  - **目标**：参考 Rebased git4idea 抽象，为 Heimdall 建立 Git 变更跟踪机制（porcelain 解析统一 + GitFileStatus + ChangeType 分类 + ChangeListManager + Editor Gutter 三方投影 + Staging Area 三方状态 + 刷新触发 + 子模块递归跟踪），替换 MVP 三处重复 porcelain 解析为单 crate `git-changes` 单一权威实现。
  - **范围**：8 项功能（ChangeProvider/porcelain 解析/变更分类/ChangeListManager/Editor Gutter 三方投影/Staging Area 三方状态/刷新触发/子模块递归跟踪）+ 单 crate `git-changes` 子模块拆分 + 接入 workspace + 跨平台处理。
  - **关键决定**：D1 单 crate 子模块拆分；D2 混合刷新策略；D3 500ms 节流 + 复用既有缓存；D4 Staging Area 默认三方投影（GitStageLineStatusTracker 双 DocumentTracker + BlockMerger）；D5 行级 LineStatusTracker；D6 仅默认 changelist；D7 CodeMirror 6 原生 Gutter；D8 子模块递归跟踪（并发上限 4）。
  - **验收标准**：A1-A10（10 项，含功能 8 项 + 架构 1 项 + 跨平台 1 项 + 性能 1 项），含子模块递归跟踪 A8.4-A8.7 + 三方投影 A5.8-A5.14。
  - **非目标**：Git 仓库模型本身、提交流程本身、Diff Viewer 渲染、文件历史、自定义 changelist 持久化、字符级 LineStatusTracker、既有路由响应结构破坏性变更。

# 验证预期

- 单元测试（`crates/git-changes/src/status.rs` / `change.rs` / `stage_tracker.rs` / `line_status.rs` 内联 `#[cfg(test)]`）：
  - porcelain 解析：normal/rename/copy/conflict UU/DD/AA/CC/AU/UA/DU/UD/untracked/ignored/empty/MM 双组
  - XY → ChangeType 分类：C/A→ADDED, U→MERGED_WITH_CONFLICTS, M→MODIFIED, D→DELETED, R→MODIFIED, T→MODIFIED
  - ConflictType 冲突组合：5 种组合 + 8 种 XY 变体
  - GitStageTracker 三方投影：has_head/has_staged/has_local 状态投影
  - GitStageLineStatusTracker 双 DocumentTracker + BlockMerger：StagedRange hasStaged/hasUnstaged 双标志
  - LineStatusTracker 行级状态：新增/删除/修改行 + staged/unstaged 区分
- 集成测试（`backend/src/api.rs` 内联或 `crates/git-changes/tests/`）：
  - `GET /repos/:id/status` 调用 `crates/git-changes` 解析器，返回既有 `StatusResponse` 结构
  - `GET /projects/:id/tree` 调用 `crates/git-changes` 解析器，返回 path→status 映射
  - 关键 git 命令后 `mark_dirty` 调用触发缓存失效
  - 子模块递归跟踪（含并发上限 4 + 失败降级）
- E2E 测试（`frontend/tests/git-change-track-test.mjs`）：
  - A1 修改文件后 Changes 视图自动显示变更（< 1s）
  - A2 porcelain 解析（含 rename/copy/conflict）
  - A3 XY 分类
  - A4 Editor Gutter 彩色标识 + 三方投影（staged 边框/unstaged 实心/同行半圆角）
  - A5 Staging Area 三方状态（GitStageLineStatusTracker）
  - A6 ChangeListManager + 手动 Refresh
  - A7 三路刷新触发
  - A8 单 crate 接入 workspace + 子模块递归跟踪
  - A9 跨平台（Windows 路径分隔符 + CRLF）
  - A10 性能（< 500ms / < 2s / < 200ms）
- 验证命令：`bash scripts/run-verification.sh`（含 `git-change-track-test.mjs`），3 连跑稳定 + 断言鉴别力受控实验
