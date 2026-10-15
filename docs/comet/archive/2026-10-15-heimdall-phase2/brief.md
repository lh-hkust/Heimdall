# 目标

为 **Heimdall（海姆达尔）**——极低内存占用的 Web 架构可视化 Git 管理工具——交付 **Phase 2** 功能。Phase 2 是项目分阶段交付（Phase 1 已归档、48/48 验收通过）的第二阶段，在 Phase 1 基础上补齐更高级的 Git 交互能力。

# 范围

## Source coverage

### 来源文档

| 来源 | 读取状态 | 说明 |
|------|---------|------|
| `<local-workspace>\知识管理\ai-coding\ai-coding-proj\rebased-web\analysis\rebased-project-analysis.md` 第八节「建议的功能优先级」 | complete | 用户指定的本次需求来源：Phase 2 为 5 项（行级暂存、三路冲突解决、Git 日志图、Stash 管理、Tag 管理） |
| `docs/comet/specs/heimdall/spec.md`（已归档正式 Spec，Phase 1 归档时确认） | complete | 项目正式交付计划：Phase 2 为 9 项（含 Blame/Annotate、Reset --hard、项目历史管理、分支删除） |
| `docs/comet/archive/2026-10-13-rebased-web-git-tool/brief.md` | complete | Phase 1 归档 brief，Phase 2 清单同正式 Spec（9 项） |
| rebased 项目源码（`D:\OpenSource\DetachHead\rebased`） | partial | 行级暂存参考 `GitStageLineStatusTracker`、冲突解决参考 `GitMergeHandler`/`GitConflictResolver`；Phase 1 已通过 subagent 全量分析，本次按需查阅 |

### 来源单元覆盖状态

| 来源单元 | 覆盖状态 | 映射 |
|---------|---------|------|
| 分析报告 Phase 2（5 项）：行级暂存、三路冲突解决、Git 日志图、Stash 管理、Tag 管理 | complete | → 本次需求主体的一部分 |
| 正式 Spec Phase 2（9 项）：上述 5 项 + Blame、Reset --hard、项目历史管理、分支删除 | complete（用户确认） | → 本次需求主体（9 项全量交付） |
| Phase 1 已交付：Stash 最小恢复子集、Reset --soft/--mixed、最近项目列表+view-state API、Diff 双模式 | complete（现状盘点） | → 作为 Phase 2 增量基线，不重复实现 |

## 本次需求（用户确认：正式 Spec 9 项）

用户已确认按项目正式 Spec（`docs/comet/specs/heimdall/spec.md` 交付计划）的 Phase 2 清单交付全部 **9 项**功能。经 subagent 审视细化（2026-10-15），每项的范围与边界如下：

1. **行级暂存**：在 Diff 视图中按行选择提交范围，后端生成 patch 经 `git apply --cached --unidiff-zero` 应用；支持行级暂存、行级取消暂存、行级回滚。**patch 由后端基于绝对文件行号生成**（前端只传 `{path, action, ranges}`）。边界：二进制/未跟踪/已删除文件禁用行级操作；支持跨 hunk 选择；部分暂存状态下行级回滚分两步反向 patch
2. **三路冲突解决**：三栏 Web Diff/Merge 组件，加载 ours/theirs/base 三版本（`git show :1:/:2:/:3:`），支持逐块接受 ours/theirs/手动合并，解决后 `git add` 标记完成。**并入 rebase abort/continue**（`git rebase --abort`/`--continue`，避免 pull --rebase 冲突死锁）。边界：conflicted 类型矩阵（UU/DU/UD/DD/AA/rename）分支处理，非标准冲突退化"接受一方"；merge 与 rebase 场景 ours/theirs 反转；文件 >1MB 禁止手动合并模式
3. **Git 日志图**：提交历史可视化（分支拓扑图 + 提交列表）。**父子边以 `%P` 字段为权威数据，graph 前缀仅作辅助渲染**；分页用游标式续传保证跨页边连续性
4. **Stash 管理**：完整 UI（stash/unstash/drop + 查看）。补齐 create 前端入口、查看 stash 内容（`git stash show`）、apply 冲突引导（CONFLICT 语义 + "可手动解决后 drop"）
5. **Tag 管理**：创建/删除/推送 Tag。轻量 Tag 为主，annotated tag 仅展示区分；**远程 Tag 删除为非目标**（归 Phase 3 远程管理）
6. **Blame/Annotate**：行级 blame。`git blame -L <from>,<to> --line-porcelain` 分段读取，大文件滚动增量加载；二进制/未跟踪/空文件禁用
7. **Reset（--hard）**：在 Phase 1 的 soft/mixed 基础上增加 hard 模式。merge/rebase in-progress 时拒绝或强确认；未跟踪文件不被 `--hard` 清除（git 语义）
8. **项目历史管理**：最近项目列表持久化 + 视图状态还原。保存时机 = 离开仓库时（PUT 一次）；还原时失效文件优雅降级空态
9. **分支删除**：含未合并分支的确认流程。API 用 `{*name}` 通配段（分支名可含 `/`）；禁止删除当前分支与远程跟踪分支

# 非目标

- 不实现 Phase 3 功能（Cherry-pick、交互式 Rebase、Worktree、子模块、远程管理、Revert、.gitignore、Commit 搜索）
- **远程 Tag 删除**（`git push origin :refs/tags/<name>`）——归 Phase 3 远程管理
- **独立三栏三侧 Diff 组件**（HEAD vs Staged vs Local 独立视图）——行级操作的双区展示（staged+unstaged）属行级暂存的必要子能力，独立三侧 Diff 组件不在本次范围
- 不实现 IDE 功能（代码编辑、语法高亮、调试等）——Diff 视图仅支持查看与行级暂存/回滚，不支持修改文件内容
- 不替代完整 Git CLI
- 不做实时文件系统监听（延续 Phase 1 约束）
- 不做多仓库并行打开（后端强制单活动项目）
- 不实现 Git LFS、GPG 签名管理、自定义 Hook 编辑、插件系统、用户认证
- 不实现 annotated Tag 的创建（仅轻量 Tag 创建 + annotated 展示区分）

# 验收示例

## Scenario: 行级暂存选中行
Given 仓库有已修改但未暂存的文件且该文件含多个变更块
When 用户在 Diff 视图中选择某一变更块的行并点击"暂存选中行"
Then 后端执行 `git apply --cached --unidiff-zero` 应用该 patch 且所选行移入已暂存区且未暂存 Diff 中该块消失且所选行在暂存 Diff 中显示

## Scenario: 行级取消暂存
Given 仓库有已暂存的行变更
When 用户在暂存 Diff 视图中选择行并点击"取消暂存选中行"
Then 后端执行 `git apply -R --cached`（或等价命令）且所选行移回未暂存区且工作区内容不变

## Scenario: 行级回滚
Given 仓库有已修改但未暂存的文件
When 用户在 Diff 视图中选择变更行并点击"回滚选中行"
Then 所选行恢复到 HEAD 版本内容且该行变更从 Diff 消失且工作区其余行不变

## Scenario: 三路冲突解决——加载三版本
Given 仓库 merge 产生冲突文件且存在冲突块
When 用户打开该冲突文件的合并视图
Then 显示 base/ours/theirs 三个版本内容且冲突块以高亮形式显示且用户可逐块选择"保留 ours/保留 theirs/手动合并"

## Scenario: 三路冲突解决——解决后标记
Given 仓库 merge 产生冲突文件
When 用户对每个冲突块选择接受 ours 或 theirs 并保存
Then 后端执行 `git add <file>` 标记冲突解决且冲突文件从冲突列表消失且仓库状态不再显示 Merge in progress（全部冲突解决后）

## Scenario: Git 日志图
Given 仓库有跨分支的提交历史（含分叉与合并）
When 用户打开日志图视图
Then 显示提交节点与分支拓扑连线且每个节点显示提交 hash/消息/作者/时间且当前分支的提交高亮且分叉与合并关系可辨识

## Scenario: Stash 管理——完整 UI
Given 仓库有未提交变更
When 用户在 Stash 面板输入消息并点击"暂存变更"
Then 后端执行 `git stash push -m <message>` 且工作区变干净且 Stash 列表新增一条记录且可对记录执行"应用"/"应用并删除"/"删除"

## Scenario: Tag 管理——创建/删除/推送
Given 仓库有提交且配置了远程 origin（本地 bare 仓库）
When 用户创建 Tag、删除 Tag、推送 Tag
Then 创建执行 `git tag <name>` 且删除执行 `git tag -d <name>` 且推送执行 `git push origin <name>` 且 Tag 列表随操作更新

## Scenario: Blame/Annotate
Given 仓库有已提交的文件
When 用户打开该文件的 Blame 视图
Then 显示每行代码的提交 hash 缩写/作者/提交时间且行与提交信息对齐且滚动加载更多

## Scenario: Reset --hard
Given 仓库最近一次提交为 HEAD 且 HEAD 有父提交且工作区有未提交变更
When 用户选择"Reset --hard"并强确认
Then HEAD 移动到 HEAD~1 且工作区与暂存区全部清除该变更且文件内容恢复为 HEAD~1 状态

## Scenario: 项目历史管理——最近项目与视图还原
Given 用户打开过多个仓库并调整了界面布局/选中状态
When 用户重新打开同一仓库
Then 最近项目列表保留且视图状态（布局/选中）还原到上次离开时的状态

## Scenario: 分支删除——已合并
Given 仓库有已合并到当前分支的 feature 分支
When 用户选择"删除分支"
Then 后端执行 `git branch -d feature` 且分支列表移除该分支

## Scenario: 分支删除——未合并
Given 仓库有未合并的 feature 分支
When 用户选择"删除分支"
Then 显示未合并提示与确认对话框且确认后执行 `git branch -D feature` 且分支列表移除该分支；取消则分支保留

## Scenario: 行级暂存——跨 hunk 选择
Given 文件含 3 个变更 hunk 且第 1、3 hunk 被选中
When 用户点击"暂存选中行"
Then 一次 `git apply --cached --unidiff-zero` 应用且第 1、3 hunk 移入暂存区且第 2 hunk 保留未暂存

## Scenario: 行级操作——二进制文件禁用
Given 仓库有变更的二进制文件
When 用户打开其 Diff 并尝试行级操作
Then 行级操作按钮禁用且后端拒绝返回 400 且文件无变化

## Scenario: 行级暂存——部分暂存
Given 文件某 hunk 的部分行已暂存
When 用户在未暂存 Diff 选择该 hunk 的其余行并暂存
Then 已暂存区新增所选行且未暂存区保留未选行且工作区内容不变

## Scenario: 行级回滚——部分暂存状态
Given 文件某 hunk 的部分行已暂存且其余未暂存
When 用户选中该 hunk 的未暂存行并点击"回滚选中行"
Then 后端先对已暂存部分 `-R --cached` 再对未暂存部分 `-R`（两步重算）且所选行恢复到 HEAD 内容且已暂存部分不受影响

## Scenario: 行级操作——未跟踪文件禁用
Given 仓库有未跟踪文件
When 用户打开其 Diff 并尝试行级操作
Then 行级操作按钮禁用且提示"新文件尚未纳入版本控制"

## Scenario: 三路冲突——deleted by us 类型
Given merge 冲突文件类型为 DU（ours 删除、theirs 修改）
When 用户打开三栏视图
Then base/theirs 显示内容且 ours 显示"已删除"占位且用户可选"接受删除/接受 theirs"

## Scenario: 三路冲突——both added 类型
Given 双方都新增同一路径文件（AA）
When 用户打开三栏视图
Then base 为空且仅显示 ours/theirs 且逐块合并可用

## Scenario: 三路冲突——rebase 场景反转
Given 仓库正在 rebase 且产生冲突
When 用户打开三栏视图
Then 左栏为被变基分支版本且右栏为上游版本（与 merge 场景方向相反）

## Scenario: rebase 中止
Given 仓库 rebase 冲突中
When 用户点击"中止变基"
Then 执行 `git rebase --abort` 且仓库恢复到 rebase 前状态且工作区变更保留

## Scenario: 三路冲突——部分解决与继续
Given 3 个冲突文件且解决其中 2 个
When 检查状态
Then 已解决文件从冲突列表消失且未解决文件仍在且"Merge in progress"保留；全部解决后可 commit/continue

## Scenario: 日志图——分页边连续性
Given 仓库有 120 个提交且含跨页的分叉
When 滚动加载第 2 页
Then 第 1 页末尾分支的边在第 2 页延续不断裂且无重复/缺失提交

## Scenario: 日志图——线性历史退化
Given 仓库只有线性历史（无分叉）
When 打开日志图
Then 显示单一主干线且无错误且提交顺序正确

## Scenario: 日志图——merge commit 双父边
Given 仓库有 merge commit
When 打开日志图
Then merge 节点显示两条入边（双亲）且分叉/合并关系可辨识

## Scenario: Stash——无变更时创建
Given 工作区干净
When 用户点击"暂存变更"
Then 提示"无变更可暂存"且不创建 stash 且列表不变

## Scenario: Stash——应用冲突
Given 某 stash 与工作区冲突
When 用户点击"应用"
Then 显示冲突提示且 stash 保留且冲突文件标记为"冲突"状态且用户可手动解决后 drop

## Scenario: Stash——删除后序号重排
Given 有 3 条 stash
When 删除 stash@{0}
Then 原 stash@{1} 变为列表第一项且 UI 显示正确且后续 apply 操作指向正确的 stash

## Scenario: Tag——创建重名
Given 已有 tag v1.0
When 再次创建 v1.0
Then 后端返回 409 TAG_EXISTS 且列表不变

## Scenario: Tag——非法名称
Given 用户输入含空格或 `~^:?*[` 的 tag 名
When 创建
Then 拒绝且返回 400 且不创建

## Scenario: Tag——推送已存在远程 Tag
Given 远程已有同名 tag 且本地新建同名
When 推送
Then 返回明确错误提示且本地 tag 保留且远程不变

## Scenario: Blame——大文件分段加载
Given 5000 行文件
When 打开 Blame 视图并滚动到底部
Then 后端按 `-L` 分段返回且新行追加渲染且滚动期间主线程 Long Task（>50ms）次数不超过 3

## Scenario: Blame——二进制文件禁用
Given 二进制文件
When 打开 Blame
Then 显示"二进制文件无法 Blame"且不调用后端

## Scenario: Reset --hard——merge 进行中防护
Given 仓库 merge 冲突中
When 执行 Reset --hard
Then 后端拒绝（MERGE_IN_PROGRESS 或要求先 abort）且冲突状态不变

## Scenario: Reset --hard——未跟踪文件保留
Given 工作区有未跟踪文件
When 执行 Reset --hard 并强确认
Then HEAD 移动且已跟踪变更清除且未跟踪文件保留

## Scenario: 项目历史——失效状态降级
Given 上次还原状态选中文件 X 且 X 已被提交删除
When 重新打开仓库
Then 不崩溃且 Diff 区域显示空态且列表正常

## Scenario: 项目历史——保存-还原往返
Given 用户设置左 Tab=远程并选中文件 A（unstaged 模式）
When 离开并重新打开同一仓库
Then 左 Tab 还原为远程且 Diff 自动加载 A 的 unstaged Diff（若 A 仍变更）

## Scenario: 分支删除——当前分支拒绝
Given 当前分支 feature
When 请求删除 feature
Then 返回 400 且分支保留

## Scenario: 分支删除——含斜杠分支名
Given 分支 `feature/foo`
When 请求删除
Then 路径参数正确解析且已合并则删除成功

# 约束与不变量

沿用 Phase 1 已确认并归档的约束与不变量（见 `docs/comet/specs/heimdall/spec.md`），本次增量：

1. 行级暂存使用 `git apply --cached --unidiff-zero`（非 `git add -p`）；**patch 由后端生成**（前端只传 `{path, action, ranges}`，后端根据绝对文件行号精确生成 unidiff-zero patch，通过 stdin 传入 `git apply`），避免前端行号在部分暂存/外部修改场景错位
2. 所有 Git 写操作（含行级暂存、tag 创建/删除/推送、stash 操作、冲突解决标记）必须走既有锁机制（进程内 RwLock + 跨进程锁 + CSRF/Host 校验 + index.lock 探测）
3. 冲突解决操作（`git add` 标记解决）属于写操作，需满足写操作超时语义（15s）；合并结果落盘支持块级选择序列与手动合并内容两种模式，**文件 >1MB 时禁止手动合并模式**（请求体上限约束）
4. Tag 推送属复杂操作（120s 超时），沿用 fetch/push 超时语义
5. 三路合并视图的 ours/theirs 含义：merge 场景 ours=当前分支、theirs=被合并分支；rebase 场景反转（参考 rebased 行为）；**conflicted 文件按类型矩阵分支处理**（UU/DU/UD/DD/AA/rename），非标准冲突（DU/UD/DD/AA/rename）退化为"接受一方"或禁用行级合并
6. Git 命令统一 `-c core.quotepath=false -c core.autocrlf=false`（非 ASCII 路径与字节精确语义）
7. 新增测试沿用既有 E2E 模式：`frontend/tests/*.mjs`，HEIMDALL_PORT=2652，Playwright 驱动
8. Blame 大文件按 `-L` 行范围分段读取（`git blame -L <from>,<to> --line-porcelain`），前端滚动增量加载，禁止整体加载大文件
9. Git 日志图采用 `git log --graph --date-order` + `%P` 父提交字段：**父子边以 `%P` 为权威数据，graph 前缀仅作分支可视化辅助**；分页需保证跨页边连续性（游标式续传或一次拉全量设上限）
10. **Stash 应用冲突与三路冲突解决不兼容**（stash 冲突无 stage 1/2/3）：stash 冲突走"手动编辑 + git add + drop"简化路径；三路冲突解决只服务 merge/rebase 冲突
11. 分支删除 API 用 Axum 路径通配段 `{*name}`（分支名可含 `/`，如 `feature/foo`）
12. **前端 API 超时覆盖**：`client.js` 全局 timeout=15s，Tag 推送/push/pull/fetch 等 120s 复杂操作必须每请求覆盖 `timeout: 120000`，避免前端超时误杀
13. **行级选择手势**：点击选单行、拖拽连选、Shift+点击范围扩展、Ctrl/⌘+点击追加/多段选择；上下文行可被拖选穿过但不进入 payload（payload 只收 `+`/`−` 行）
14. **行级暂存 ranges 契约**：`ranges` 每项含 `{side: "left"|"right", from, to}`（side 区分删除行/HEAD 侧与新增行/工作区侧），单一 from/to 无法表达"删除行+新增行"混合选择
15. **右主区多文档化**：RepoView 右主区升级为多文档区（Diff / 三路冲突 / Blame / 日志图），引入统一 MainAreaHeader 工具条（路径、mode chip、操作按钮、关闭）
16. **三路冲突视图布局**：两栏源（ours | theirs）+ 可折叠中间 base 栏（默认折叠）+ 底部通栏合并结果区；非冲突区域自动取 ours
17. **rebase abort/continue 入口**：位于"变更"tab 顶部横幅（merge 显示"中止合并"，rebase 显示"中止变基"，全部解决后 rebase 显示"继续变基"）
18. **已暂存行标注降级**：无独立三侧组件，unstaged 视图以 hunk 级"已暂存"蓝 chip 标注部分暂存的 hunk 头部
19. **Reset --hard 强确认形式**：checkbox "我已知晓此操作不可恢复" 勾选后才允许点"确认 Reset --hard"（danger）
20. **分支删除入口**：BranchSelector 下拉底部"删除分支..."项 → BranchDeleteDialog（搜索 + 列表 + 当前/远程跟踪分支禁用）
21. **Stash/Tag 入口**：顶栏按钮（与现有 Stash 按钮并排）→ 独立对话框；Stash 查看内容用行展开 + `git stash show` stat + unified diff `<pre>`

# 决策

1. **Phase 2 范围**：按正式 Spec 9 项全量交付（用户 2026-10-15 确认）。来源说明：用户指定了分析报告第八节为需求来源（5 项），经澄清确认与项目正式 Spec 的 9 项计划对齐，含 Blame/Annotate、Reset --hard、项目历史管理、分支删除
2. **行级暂存方案**：`git apply --cached --unidiff-zero`（非 `git add -p`）；**patch 由后端生成**（前端只做行选择与展示，传 `{path, action, ranges}`，后端基于绝对文件行号生成 patch）——理由：前端 DiffViewer 行号是渲染行号，在部分暂存/外部修改场景会错位；后端可基于工作区/staged 内容精确重算
3. **行级回滚方案**：对未暂存的行变更，后端基于工作区内容生成反向 patch（`git apply -R`）实现；**部分暂存状态下**先对已暂存部分 `-R --cached`、再对未暂存部分 `-R`（两步重算，避免上下文不匹配）
4. **三路冲突解决方案**：后端提供冲突三版本（base/ours/theirs，`git show :1:/:2:/:3:`）读取 API + resolve API（块级选择序列或完整内容落盘 + `git add`）；前端自研三栏合并视图（不引入 monaco，延续自研 Diff 策略）；**rebase abort/continue 并入本项**（否则 pull --rebase 冲突死锁）
5. **日志图方案**：后端 `git log --graph --date-order` 输出解析为节点/边数据（`%P` 为父子边权威 + graph 前缀辅助渲染）；前端 Canvas/SVG 渲染分支拓扑；分页用游标式续传保证跨页边连续性
6. **Tag 管理方案**：轻量 Tag（`git tag <name>`)为主，annotated tag 仅展示区分（`%(objecttype)`）；删除本地 `git tag -d`；推送 `git push origin <name>`（120s 超时）；**远程 Tag 删除（`git push origin :refs/tags/<name>`）为非目标**（归 Phase 3 远程管理）
7. **Reset --hard**：在既有 Reset 对话框增加 hard 模式（强确认，破坏性操作）；**merge/rebase in-progress 时拒绝或强确认**（防止静默丢失冲突状态）；未跟踪文件不被 `--hard` 清除（git 语义，验收文案精确）
8. **项目历史管理**：复用 Phase 1 的最近项目列表 + view-state API；前端补齐视图还原（左 Tab、选中文件 + Diff 模式、分页），**保存时机 = 离开仓库时**（onUnmounted/路由守卫 PUT 一次）；还原时原选中文件已失效则优雅降级空态
9. **分支删除**：`git branch -d`（已合并）/ `-D`（未合并强确认）；未合并时返回未合并提交列表；**禁止删除当前分支与远程跟踪分支**；API 用 `{*name}` 通配段支持含 `/` 分支名
10. **Blame 方案**：`git blame -L <from>,<to> --line-porcelain` 分段读取；二进制/未跟踪/空文件禁用（后端校验 + 前端禁用）
11. **Stash 冲突引导**：apply 冲突返回 CONFLICT 语义 + UI 提示"可手动解决后 drop"；与三路冲突解决分离
12. **前端交互设计**（经 UX subagent 审视细化，2026-10-15）：右主区多文档化 + MainAreaHeader 统一工具条；行级选择手势（点击/拖拽/Shift/Ctrl）与 ranges side 契约；三路冲突视图两栏源 + 可折叠 base + 底部结果区；rebase abort/continue 入口在"变更"tab 顶部横幅；已暂存行 hunk 级蓝 chip 降级；Reset --hard checkbox 强确认；分支删除入口 BranchSelector 下拉 → BranchDeleteDialog；Stash/Tag 顶栏按钮 + 对话框
13. **前端超时修复**：`client.js` 全局 15s 超时对 120s 复杂操作（Tag 推送/push/pull/fetch）必须每请求覆盖 timeout

# 待解决问题

- 无未解决问题（Q1 已由用户确认，范围 = 正式 Spec 9 项；Q2 架构审视完成，决策已细化；Q3 UX 审视完成，交互设计已细化）。

# 验证预期

- 新增 9 项功能的验收场景全部通过（行级暂存、三路冲突解决、日志图、Stash 管理、Tag 管理、Blame、Reset --hard、项目历史管理、分支删除）
- 后端构建（cargo build --release）、前端构建（vite build）、既有 E2E 回归套件全部通过
- 不破坏 Phase 1 已验收行为（48 项回归）
- 新增测试文件提交前 `node --check` 验证语法
