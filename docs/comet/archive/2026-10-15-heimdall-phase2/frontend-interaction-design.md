# Phase 2 前端交互设计细化

本文件在 `brief.md` 与 `delta.yaml` 基础上，将 Phase 2 的 9 项功能落到现有前端组件的具体交互设计与改造点上。内容为设计细化（Design 前置产出），供 Build 阶段直接执行；不改变 brief 范围与验收语义。

## 0. 现状盘点（前端改造基线）

| 组件/文件 | 现状 | Phase 2 角色 |
|-----------|------|--------------|
| `frontend/src/views/RepoView.vue` | 主视图：左 Tab（变更/提交/远程）+ 右 Diff 区；顶部 BranchSelector + 刷新 + Stash 面板 | 新增 Tab（日志图、Tags、Blame、冲突解决入口）、view-state 还原的挂载点 |
| `frontend/src/components/DiffViewer.vue` | 虚拟滚动双栏 Diff，只读展示 | 行级暂存/取消/回滚的选中与操作按钮；行状态着色 |
| `frontend/src/components/ChangeFileList.vue` | 四分组文件列表（已暂存/已修改/未跟踪/冲突） | 冲突分组改为可点击打开三栏合并视图；行级操作模式复用现有分组 |
| `frontend/src/components/StashRestorePanel.vue` | 顶栏 popover：列表 + 应用/应用并删除/删除 | 补齐"输入消息 + 暂存变更"创建入口与空态 |
| `frontend/src/components/ResetDialog.vue` | soft/mixed 两种模式 | 增加 hard 模式与强确认文案 |
| `frontend/src/components/MergeDialog.vue` | no_ff/ff/ff_only 合并 | 不变；冲突后引导进三栏视图 |
| `frontend/src/components/BranchSelector.vue` | 分支列表 + 新建/切换 | 增加"删除分支"入口与未合并强确认 |
| `frontend/src/stores/repo.js` | 状态/分支/log/stash/remotes 聚合 | 增加 tags、graph、blame、冲突相关 action |
| `frontend/src/api/index.js` | 现有 API 封装 | 增加 Phase 2 全部 API 封装 |
| `frontend/src/api/client.js` | axios `timeout: 15000`，GET 失败重试一次 | **需支持按请求覆盖超时**（tag push、blame 大文件、fetch/pull 120s） |
| `frontend/src/views/ProjectList.vue` | 最近项目列表 + 打开/克隆/设置 | 不变（Phase 1 已覆盖项目历史列表持久化） |
| `frontend/src/router.js` | 3 条路由（/、/repo/:id、/settings） | 新增 `/repo/:id` 内子视图容器（或保持单页 Tab 结构） |
| `frontend/src/stores/ui.js` | theme | 不变 |

## 1. 行级暂存（line-staging）

### 交互设计

- **入口**：`DiffViewer.vue` 增加行选择能力。当前双栏合并行（`rows` computed）中，**仅对 `+`/`-` 行可选中**；`context` 行不可选（选择只会造成 patch 上下文混乱）。
- **行状态着色**（新增，区别于现有 plus/minus 底色）：
  - 未暂存变更行：保持现有 `+` 绿 / `-` 红底色
  - 已暂存变更行：蓝色左边框 + 浅蓝底色（仅暂存 Diff 视图可见，作为"已暂存"标识）
  - 选中行：黄色高亮（`outline`/背景叠加）
- **选择交互**：
  - 单击行 → 选中该行；`Shift+单击` → 区间选择（按合并行序号）；拖拽 → 范围选择（可选做，验收场景未强制拖拽，单击+Shift 已覆盖"选中行"语义）
  - 选中行高亮，可跨 hunk（跨多个变更块），与"跨 hunk 选择"验收一致
- **操作按钮**（DiffViewer 顶部工具条，按 mode 区分）：
  - `mode=unstaged`：显示「暂存选中行」「回滚选中行」
  - `mode=staged`：显示「取消暂存选中行」
  - 无选中行时按钮禁用；选中行数为 0 时禁用
- **边界禁用**：
  - `diff.binary === true`：三个按钮全部禁用 + 提示"二进制文件无法行级操作"
  - 未跟踪文件（diffStore.mode==='untracked'）：按钮禁用 + 提示"新文件尚未纳入版本控制"（沿用现有空态文案）
  - 已删除文件（status D）：后端拒绝，前端基于 `status` 的 `D` 禁用行级按钮
- **前端只传范围**：`emit('stage-lines', { path, action, ranges })`，ranges 由选中行的**文件绝对行号**计算——注意：行号取自 `DiffLine.left_number/right_number`，不是渲染行号。前端须按 action 取对应侧：
  - `stage`/`revert`（对未暂存工作区）：用 `left_number`（工作区行号）——对 `+` 行在未暂存 Diff 中只有 right_number……需后端规定：**行级 patch 生成的行号语义以后端为准**（后端对工作区内容重算行号），前端只传"变更行区间"的原始行号集合，后端校验。前端约束：单选/多选必须落在同一文件的变更行上；ranges 去重合并为 `[{from,to}]`。
- **操作后刷新**：`repo.refreshStatus()` + 重新加载当前文件 unstaged/staged diff（DiffViewer 保持当前路径）。

### 与现有 DiffViewer 的改造点

- 给 `rows` 增加 `selectable` 与 `absLine`（左右侧绝对行号）字段
- 新增 `selectedRows` 状态 + `mousedown/shift` 区间逻辑
- 顶部新增操作栏（v-if mode !== 'untracked' && !binary）
- 新增行状态 class（staged-blue / selected-yellow）

### 交互状态矩阵

| 场景 | mode | 选中 | 按钮状态 | 结果 |
|------|------|------|----------|------|
| 未暂存 Diff 选中变更行 | unstaged | 有 | 暂存/回滚可用 | `git apply --cached` / `-R` |
| 暂存 Diff 选中变更行 | staged | 有 | 取消暂存可用 | `git apply -R --cached` |
| 跨 hunk 选中 | unstaged | 多 hunk | 一次操作 | 一次 patch 应用 |
| 二进制文件 | any | - | 全禁用 | 提示 |
| 未跟踪文件 | untracked | - | 全禁用 | 提示"新文件尚未纳入版本控制" |
| 已删除文件 | unstaged | - | 全禁用 | 后端拒绝 400 |

## 2. 三路冲突解决（conflict-resolution）

### 交互设计

- **入口**：`ChangeFileList.vue` 冲突分组当前仅展示不可点击；改造为可点击，`@open-file` 携带 `mode='conflict'`；RepoView 收到后打开新组件 `ConflictResolver.vue`（替代右侧 Diff 区，或叠加层）。
- **三栏视图**（新组件 `ConflictResolver.vue`）：
  - 布局：左栏 ours、中栏 base、右栏 theirs；下方/右侧为合并结果栏
  - 加载：`GET /repos/:id/conflict/:path` 返回 `{ path, type: 'UU'|'DU'|'UD'|'DD'|'AA'|..., base, ours, theirs, lines: [...] }`
  - 冲突块高亮：冲突块区域左右栏对应行以红色/黄色高亮，块边界清晰
- **逐块操作**：每个冲突块显示操作按钮「保留 ours」「保留 theirs」「手动合并」：
  - ours/theirs：将对应侧块内容写入结果栏
  - 手动合并：结果栏该块变为可编辑 textarea（文件 >1MB 时后端拒绝手动合并，前端根据响应禁用该按钮）
- **类型矩阵前端行为**：
  - UU：三栏 + 逐块合并可用
  - DU：ours 栏显示"已删除"占位；操作仅「接受删除」「接受 theirs」
  - UD：theirs 栏显示"已删除"占位；操作仅「接受 ours」「接受删除」
  - DD：直接显示"双方均已删除"，提供「保留删除」
  - AA：base 栏为空，仅 ours/theirs 两栏 + 逐块合并
  - rename（RU/DR 等）：三栏不适用，显示"rename 冲突不支持合并视图"，仅「接受 ours / 接受 theirs」
- **保存**：`POST /repos/:id/conflict/:path/resolve`，body 为块级选择序列 `{ blocks: [{id, choice: 'ours'|'theirs'|'manual', content?}] }` 或完整内容 `{ content }`；成功后 `git add` 标记解决，关闭视图，刷新 status。
- **rebase 场景**：
  - RepoView 顶部在 `repo.status.rebase_in_progress` 时显示「变基进行中」badge + 「中止变基」按钮（`POST /repos/:id/rebase/abort`）+ 冲突解决完成后「继续变基」（`POST /repos/:id/rebase/continue`）
  - 三栏视图 ours/theirs 标签在 rebase 场景互换文案（左栏"被变基分支"、右栏"上游分支"），语义由后端字段返回明确，前端直接渲染后端给的标签
- **冲突解决进度**：冲突分组逐个解决，全部解决后 `merge_in_progress`/`rebase_in_progress` 消失，状态自动刷新。

### 组件清单

- 新增 `frontend/src/components/ConflictResolver.vue`（三栏 + 结果栏 + 块操作）
- 新增 `frontend/src/components/ConflictBlock.vue`（单冲突块渲染，可复用）
- `ChangeFileList.vue` 冲突分组可点击
- `RepoView.vue` 集成 rebase 状态条

### 交互状态矩阵

| 冲突类型 | 三栏 | 可用操作 | 结果栏 |
|----------|------|----------|--------|
| UU | 三栏全 | 保留 ours/theirs/手动合并 | 逐块合并 |
| DU | ours 占位 | 接受删除 / 接受 theirs | 二选一 |
| UD | theirs 占位 | 接受 ours / 接受删除 | 二选一 |
| DD | 全占位 | 保留删除 | 删除 |
| AA | base 空 | 逐块合并 | 逐块 |
| rename | 禁用三栏 | 接受 ours/theirs | 二选一 |

## 3. Git 日志图（log-graph）

### 交互设计

- **入口**：左 Tab 新增「日志图」（`name='graph'`），替换现有 CommitHistory 列表，或作为 CommitHistory 的扩展视图。
- **渲染**：新组件 `LogGraph.vue`：
  - 节点：提交 hash 前 7 位 + 消息首行 + 作者 + 相对时间
  - 边：以 `%P` 父提交列表为权威数据绘制；graph 前缀辅助布局
  - 当前分支提交高亮（后端返回 `current` 标记或前端按 HEAD hash 匹配）
  - 分叉/合并可辨识：merge commit 双父边
- **数据**：`GET /repos/:id/graph?page=1&per_page=100`；返回 `{ nodes: [{hash, parents, author, relative_date, message, current}], has_more }`
- **分页与边连续性**：
  - 采用**游标式续传**：请求 `page=N` 时后端返回该页起始 hash 的父集合作为续传锚点；前端在渲染第 N+1 页时，以第 N 页末尾节点的父 hash 对齐衔接（第 N 页末尾分支的边在第 N+1 页延续不断裂）
  - 简化方案（Build 可选）：一次拉全量设上限（如 5000 提交），超出走游标分页。验收 A17 要求"120 个提交跨页不断裂"，用游标续传可精确满足
- **滚动加载**：容器 `scroll` 到底部触发 `loadMore`（与 CommitHistory 的 `load-more` 模式一致）
- **线性历史退化**：无分叉时渲染单一主干线（无错误分支线）；merge commit 渲染双入边。

### 组件清单

- 新增 `frontend/src/components/LogGraph.vue`
- `RepoView.vue` 左 Tab 新增 pane

## 4. Stash 管理完整 UI（stash-management）

### 交互设计

- **入口**：现有 `StashRestorePanel.vue` popover 扩展：
  - 顶部新增「消息输入框 + 「暂存变更」按钮」
  - 复选项「包含未跟踪文件」（`git stash push -u`），默认勾选（与 Phase 1 `include_untracked=true` 默认一致）
  - 无变更时（`repo.status.clean`）点击 → 提示"无变更可暂存"，不调用后端
  - 创建成功后：`repo.loadAll` 刷新 + 关闭输入框
- **列表**：现有 应用 / 应用并删除 / 删除 三按钮保留；每条记录显示消息 + 相对时间
- **应用冲突**：`handleApplyStash` 捕获 CONFLICT 错误 → 显示冲突提示「Stash 应用冲突，可手动解决后删除该 stash」，并触发 `refreshStatus`（冲突文件进入"冲突"分组，用户可走手动解决路径）
- **删除后序号重排**：后端返回重排后的列表，前端全量刷新（现有 `stashList` 逻辑已满足）
- **查看 stash 内容**：brief 提及"查看"，delta 未列 API；Build 若实现则用 `git stash show` 新增 `GET /repos/:id/stash/:id/show`，前端在 popover 内展示文件清单（可选能力，验收不强制）

### 改造点

- `StashRestorePanel.vue` 增加创建区
- `RepoView.vue` `handleApplyStash` 增加冲突分支

## 5. Tag 管理（tag-management）

### 交互设计

- **入口**：左 Tab 新增「标签」（`name='tags'`），新组件 `TagPanel.vue`：
  - 列表：Tag 名 + 指向的提交（后端返回 `{ name, ref, annotated }`，annotated 展示区分标识「annotated」）
  - 创建：输入 Tag 名 + 可选起点 ref（默认 HEAD）→ `POST /repos/:id/tags`
  - 删除：确认框 → `DELETE /repos/:id/tags/:name`（本地删除）
  - 推送：选择远程（默认 origin）→ `POST /repos/:id/tags/:name/push`，按钮 loading，120s 复杂操作
- **错误处理**：
  - 重名：409 TAG_EXISTS → 提示「Tag 已存在」
  - 非法名称：400 → 提示非法字符
  - 推送已存在远程 Tag：后端返回明确错误 → 提示且本地 Tag 保留
- **前端校验**：创建前前端粗校验非法字符（` ~^:?*[`、空格、`..`、以 `/` 结尾、以 `-` 开头等），减少无效请求（后端仍须权威校验）

### 组件清单

- 新增 `frontend/src/components/TagPanel.vue`
- `RepoView.vue` 左 Tab 新增 pane

## 6. Blame/Annotate（blame）

### 交互设计

- **入口**：Diff 区顶部新增「Blame」按钮（仅当有当前文件且非 untracked/binary 时可用）。点击后 Diff 区切换为 `BlameView.vue`；提供返回按钮切回 Diff。
- **渲染**：`BlameView.vue`：
  - 每行左侧：commit hash 缩写（8 位）+ 作者 + 相对时间，右侧代码内容，行对齐（等宽字体）
  - 相同提交的连续行可合并显示（可选优化）
- **分页加载**：
  - 后端 `GET /repos/:id/blame?path=...&from=N&to=M` 返回 `{ lines: [{hash, author, time, line_no, content}], total }`（大文件 `-L from,to` 分段）
  - 前端初始加载 500 行，滚动到底部追加下一段（每次 500 行）；滚动期间避免主线程 Long Task（虚拟滚动/分段渲染，>50ms 次数不超过 3）
- **禁用**：
  - 二进制：显示「二进制文件无法 Blame」，不调用后端
  - 未跟踪：显示「新文件尚未纳入版本控制」
  - 空文件/无提交：显示空态

### 组件清单

- 新增 `frontend/src/components/BlameView.vue`
- `DiffViewer.vue`/RepoView 增加 Blame 入口与返回

## 7. Reset --hard（reset-hard）

### 交互设计

- **改造** `ResetDialog.vue`：
  - radio 增加 hard 项：`--hard（丢弃工作区与暂存区变更）`
  - hard 选中时显示红色警示条「将丢弃工作区与暂存区全部变更，不可恢复」
  - 确认按钮文案改为「确认 Reset --hard」（危险操作红色样式）
- **RepoView.handleReset**：
  - hard 模式强确认文案追加未跟踪文件保留说明：「已跟踪变更将被清除，未跟踪文件保留」
  - merge/rebase in-progress 时后端拒绝（MERGE_IN_PROGRESS）；前端在 `merge_in_progress || rebase_in_progress` 时禁用 hard 选项并提示「合并/变基进行中，请先中止」
- **成功后**：`repo.loadAll` 刷新 + 关闭对话框

### 交互状态矩阵

| 状态 | hard 选项 | 确认文案 |
|------|-----------|----------|
| 正常 | 可用 | 丢弃工作区与暂存区变更 |
| merge/rebase in-progress | 禁用 | 请先中止合并/变基 |

## 8. 项目历史管理（project-history）

### 交互设计

- **保存时机**：RepoView `onUnmounted` 触发 `PUT /projects/:id/view-state`（保存一次），保存内容：
  - `leftTab`（当前 Tab：changes/commits/remote/graph/tags）
  - `selectedFile`（当前 Diff 文件 path）+ `diffMode`（unstaged/staged/untracked）
  - `logPage`（提交分页位置，可选）
- **还原时机**：RepoView `onMounted` 在 `loadAll` 后读取 `GET /projects/:id/view-state`：
  - 还原 `leftTab`（不存在的 Tab 名回退 'changes'）
  - 还原选中文件：若该文件仍在变更列表中（按 path 匹配 staged/unstaged/untracked），自动加载其 Diff；否则 Diff 区显示空态（失效状态降级，不崩溃）
- **注意**：view-state 保存为离开时**一次 PUT**；不要每次操作都 PUT（避免与后端 write 并发语义冲突）。浏览器刷新/关闭时 `onUnmounted` 不保证触发——Build 阶段补充 `beforeunload`/路由守卫兜底（尽力而为，验收以"重新打开同一仓库"为准）。

### 改造点

- `RepoView.vue` `onMounted`/`onUnmounted` 增加还原/保存逻辑
- `api/index.js` 增加 `getViewState(id)`/`saveViewState(id, state)`

## 9. 分支删除（branch-delete）

### 交互设计

- **入口**：`BranchSelector.vue` 的 el-dropdown 菜单增加 divided 项「🗑 删除分支...」（`command="__delete__"`，与现有 `__create__` 模式一致），打开删除对话框 `DeleteBranchDialog`：选择要删除的分支（下拉列表，当前分支 disabled）+ 确认。
- **流程**：
  1. 用户在删除对话框选择分支并确认 → `DELETE /repos/:id/branches/:name`
  2. 已合并：后端直接删除成功 → 刷新分支列表，成功提示
  3. 未合并：后端返回 409（含未合并提交列表）→ 前端 `ElMessageBox.confirm` 强确认「分支 x 有 N 个未合并提交，强制删除将丢失这些提交，确认强制删除？」→ 确认后带 `{ force: true }` 重试删除，执行 `git branch -D`
  4. 取消则分支保留
- **错误处理**：当前分支删除 → 400 提示「不能删除当前分支」；分支不存在 → 404
- **含斜杠分支名**：`feature/foo` 由后端 `{*name}` 通配段处理，前端直接传全名
- 说明：不用 dropdown 每项内嵌删除按钮（el-dropdown-item 不适合内嵌操作按钮），采用独立删除对话框与新建分支对话框并列，交互一致。

### 组件清单

- `BranchSelector.vue` 增加「删除分支」菜单项
- 新增 `DeleteBranchDialog.vue`（分支选择 + 删除确认）
- `api/index.js` 增加 `deleteBranch(id, name, force)`

## 10. 跨功能交互约束（关键设计决策）

### 10.1 axios 超时需按请求覆盖

`client.js` 全局 `timeout: 15000` 会截断 120s 复杂操作（tag push、fetch/pull、blame 大文件分段）。Build 必须让 `client.get/post` 支持 per-request `timeout`：

```js
// client.js 增加
export const withTimeout = (cfg) => ({ timeout: 120000, ...cfg })
```

API 层对复杂操作传 `{ timeout: 120000 }`；GET 失败重试逻辑保留（对复杂操作同样适用）。注意：**超时语义对齐后端**——tag push 用 120s，普通写操作保持 15s。

### 10.2 虚拟滚动与行级选中冲突

`DiffViewer.vue` 的虚拟滚动只渲染可见行。行级选中基于**合并行索引**（rows 数组内索引），选中状态存于 `Set<number>`（合并行索引），虚拟滚动时选中行即使滚出视口也保留状态；回滚/暂存时按绝对行号重算。**选中状态不能只存 DOM**。

### 10.3 视图状态与 Tab 结构

新增 graph/tags 两个 Tab 后 `leftTab` 取值域扩大；view-state 还原时对未知 Tab 名回退。现有 el-tabs 结构不需改路由（保持单页），避免 router 改动引入回归。

### 10.4 写操作统一走既有守卫

所有新写操作（行级暂存、冲突 resolve、tag 创建/删除/推送、rebase abort/continue、分支删除、reset hard）均使用现有 `write_guard`（Host + CSRF + index.lock probe），前端一律携带 CSRF header（现有拦截器已全局注入，无需改动）。

### 10.5 刷新语义

行级操作/冲突解决/stash 创建/tag 操作/分支删除成功后统一 `repo.loadAll(id)`（或 `refreshStatus` + 局部刷新），保持列表与 Diff 同步；复杂操作（push/fetch/pull）沿用 `remote.operating` loading 态。

## 11. 组件改造清单汇总

| 组件 | 动作 | 功能 |
|------|------|------|
| `DiffViewer.vue` | 改造 | 行选中 + 行级操作按钮 + 状态着色 |
| `ConflictResolver.vue` | 新增 | 三栏冲突解决 |
| `LogGraph.vue` | 新增 | 日志图 |
| `StashRestorePanel.vue` | 改造 | 创建入口 + 冲突引导 |
| `TagPanel.vue` | 新增 | Tag 管理 |
| `BlameView.vue` | 新增 | Blame 视图 |
| `ResetDialog.vue` | 改造 | hard 模式 |
| `BranchSelector.vue` | 改造 | 分支删除菜单项 |
| `DeleteBranchDialog.vue` | 新增 | 分支删除对话框（未合并强确认） |
| `ChangeFileList.vue` | 改造 | 冲突文件可点击打开合并视图 |
| `RepoView.vue` | 改造 | 新 Tab、rebase 状态条、view-state 还原/保存、各 handler |
| `api/index.js` | 改造 | 新增 Phase 2 API 封装 |
| `api/client.js` | 改造 | per-request timeout |
| `stores/repo.js` | 改造 | tags/graph/blame/conflict action |

## 12. 与验收场景的对齐检查

- A1-A8（行级暂存）：DiffViewer 选中 + 按钮 + 禁用矩阵覆盖
- A9-A15（冲突解决）：ConflictResolver 类型矩阵 + rebase abort/continue 覆盖
- A16-A19（日志图）：LogGraph 游标续传 + merge 双父边覆盖
- A20-A23（Stash）：创建入口 + 冲突引导覆盖
- A24-A27（Tag）：TagPanel 创建/删除/推送 + 错误处理覆盖
- A28-A30（Blame）：BlameView 分段加载 + 禁用覆盖
- A31-A33（Reset hard）：对话框 hard 模式 + merge 防护覆盖
- A34-A36（项目历史）：RepoView 还原/保存覆盖
- A37-A40（分支删除）：BranchSelector 删除 + 强确认覆盖
