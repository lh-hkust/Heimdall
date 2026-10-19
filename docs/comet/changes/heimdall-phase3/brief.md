# 目标

为 **Heimdall（海姆达尔）**——极低内存占用的 Web 架构可视化 Git 管理工具——交付 **Phase 3** 功能。Phase 3 是项目分阶段交付（Phase 1 已归档 48/48 验收通过、Phase 2 已归档 40/40 验收通过）的第三阶段，在 Phase 1/2 基础上补齐更完整的 Git 交互能力。

# 范围

## Source coverage

### 来源文档

| 来源 | 读取状态 | 说明 |
|------|---------|------|
| `<local-workspace>\知识管理\ai-coding\ai-coding-proj\rebased-web\analysis\rebased-project-analysis.md` 第八节「建议的功能优先级」 | complete | 用户指定的本次需求来源：Phase 3 为 6 项（远程操作 fetch/push/pull、Cherry-pick、交互式 Rebase、Worktree 支持、子模块支持、Clone 操作） |
| `docs/comet/specs/heimdall/spec.md`（当前正式 Spec） | complete | 项目正式交付计划：Phase 3 为 8 项（Cherry-pick、交互式 Rebase、Worktree、子模块、远程仓库管理、Revert、.gitignore 管理、Commit 搜索） |
| `docs/comet/archive/2026-10-15-heimdall-phase2/brief.md` | complete | Phase 2 归档 brief：明确「远程 Tag 删除归 Phase 3 远程管理」「fixup/squash 前缀补全（Phase 3）」 |
| 现状盘点（backend/src + frontend/src 全量调查） | complete | fetch/pull/push、Clone、remote 列表在 Phase 1 已实现并验收通过；cherry-pick、交互式 rebase、worktree、submodule、remote CRUD、revert、gitignore、commit search 无任何残留实现 |

### 来源单元覆盖状态

| 来源单元 | 覆盖状态 | 映射 |
|---------|---------|------|
| 分析报告 Phase 3（6 项）：远程操作、Cherry-pick、交互式 Rebase、Worktree、子模块、Clone | complete（范围待用户确认） | 远程操作（fetch/push/pull）与 Clone 在 Phase 1 已实现；Cherry-pick、交互式 Rebase、Worktree、子模块为增量 |
| 正式 Spec Phase 3（8 项）：Cherry-pick、交互式 Rebase、Worktree、子模块、远程管理、Revert、.gitignore、Commit 搜索 | complete（范围待用户确认） | 与用户来源 4 项重叠；远程管理/Revert/.gitignore/Commit 搜索为用户来源未列出的额外项 |
| Phase 1 已交付：fetch/pull/push、Clone、remote 列表（只读） | complete（现状盘点） | 作为 Phase 3 基线，不重复实现，仅回归验证 |

## 本次需求（用户确认：正式 Spec 8 项全量）

用户指定分析报告第八节 Phase 3（6 项）为需求来源，经澄清确认按项目正式 Spec 的 Phase 3 计划交付**全部 8 项**（与 Phase 2「按正式 Spec 全量交付」先例一致）。已实现的远程操作（fetch/push/pull）与 Clone 作为既有基线，仅回归验证不重复实现。本次 8 项增量：

1. **Cherry-pick**：将选定提交应用到当前分支
2. **交互式 Rebase**：pick/reword/fixup/squash/drop 提交序列编辑
3. **Worktree 支持**：创建/删除/列出 worktree
4. **子模块支持**：子模块列表/添加/更新/初始化
5. **远程仓库管理**：添加/删除/重命名远程、设置 URL、远程 Tag 删除
6. **Revert**：反转提交（提交级 `git revert`）
7. **.gitignore 管理**：查看/编辑/追加规则
8. **Commit 搜索**：按消息/作者/hash 搜索提交

# 非目标

- 不实现 Phase 4+ 功能（目前未规划）
- **不重复实现** Phase 1 已验收的远程操作（fetch/pull/push）与 Clone（作为基线仅回归验证）
- 不实现 IDE 功能（代码编辑、语法高亮、调试等）
- 不替代完整 Git CLI（子模块高级管理、worktree 复杂场景仍以 git 原生能力为准）
- 不做实时文件系统监听（延续 Phase 1/2 约束）
- 不做多仓库并行打开（后端强制单活动项目）
- 不实现 Git LFS、GPG 签名管理、自定义 Hook 编辑、插件系统、用户认证
- 不实现 annotated Tag 创建（延续 Phase 2；远程 Tag 删除本次实现）
- 交互式 Rebase 不实现 rebased 的 in-memory rebase（基于 `GitObjectRepository` 直接重写提交对象的性能路径）——Heimdall 采用标准 `git rebase -i` + 序列编辑器注入，冲突场景复用 Phase 2 冲突解决

# 验收示例

## Scenario: Cherry-pick 单提交
Given 仓库当前分支为 main 且存在另一分支 feature 含一个未合并到 main 的提交 C
When 用户在提交历史中选择提交 C 并点击"Cherry-pick"
Then 后端执行 `git cherry-pick <C>` 且当前分支新增一个内容与 C 相同的提交且提交历史列表新增该提交且变更列表为空

## Scenario: Cherry-pick 冲突
Given 仓库当前分支与待 cherry-pick 提交修改了同一文件的同一区域
When 用户执行 Cherry-pick
Then 后端返回 CONFLICT 且工作区产生冲突文件且冲突文件在变更列表中标记为"冲突"状态且提供"中止"（`git cherry-pick --abort`）与"继续"（`git cherry-pick --continue`）操作

## Scenario: Cherry-pick 中止
Given 仓库 cherry-pick 冲突中
When 用户点击"中止 Cherry-pick"
Then 执行 `git cherry-pick --abort` 且仓库恢复到 cherry-pick 前状态且工作区变更保留

## Scenario: 交互式 Rebase 基本
Given 当前分支有 4 个提交（HEAD~3 到 HEAD）且基于 main
When 用户选择"交互式 Rebase"并选择起点 main
Then 显示提交列表且用户可对每个提交选择 pick/reword/fixup/squash/drop 且确认后按序执行且分支历史重写为所选操作的结果

## Scenario: 交互式 Rebase——reword
Given 当前分支有 3 个提交
When 用户对中间提交选择 reword 并输入新消息
Then 该提交消息更新为输入的新消息且其他提交不变且提交总数不变

## Scenario: 交互式 Rebase——squash
Given 当前分支有 3 个提交
When 用户对最后两个提交选择 squash
Then 这两个提交合并为一个提交且提交总数减少 1 且合并后消息包含被 squash 提交的消息

## Scenario: 交互式 Rebase——drop
Given 当前分支有 3 个提交
When 用户对中间提交选择 drop
Then 该提交从历史中移除且其变更不再出现在该分支且其他提交不变

## Scenario: 交互式 Rebase——冲突处理
Given 交互式 Rebase 过程中产生冲突
When 用户解决冲突后点击"继续 Rebase"
Then 执行 `git rebase --continue` 且 rebase 继续完成且分支历史按所选操作重写

## Scenario: Worktree 创建
Given 仓库存在分支 feature
When 用户打开 Worktree 面板并选择"从 feature 创建新 Worktree"
Then 后端执行 `git worktree add <path> feature` 且 Worktree 列表新增该条目且新目录存在且检出 feature 分支

## Scenario: Worktree 列表
Given 仓库有主工作区与 2 个 linked worktree
When 用户打开 Worktree 面板
Then 显示所有 worktree（主工作区 + linked）且每条显示路径/分支/HEAD 提交且可区分主工作区与 linked

## Scenario: Worktree 删除
Given 仓库有一个已清理的 linked worktree
When 用户选择删除该 worktree
Then 后端执行 `git worktree remove <path>` 且 Worktree 列表移除该条目且目录被删除

## Scenario: 子模块列表
Given 仓库配置了子模块（.gitmodules 声明）
When 用户打开子模块面板
Then 显示子模块列表（路径/URL/当前提交）且子模块数量与 .gitmodules 声明一致

## Scenario: 子模块更新
Given 仓库有已初始化的子模块
When 用户在子模块面板点击"更新"
Then 后端执行 `git submodule update --recursive` 且子模块更新到父仓库记录的提交

## Scenario: 远程添加
Given 仓库当前无远程或已有远程
When 用户在远程管理对话框输入名称与 URL 并点击"添加"
Then 后端执行 `git remote add <name> <url>` 且远程列表新增该远程

## Scenario: 远程重命名
Given 仓库有远程 origin
When 用户将 origin 重命名为 upstream
Then 后端执行 `git remote rename origin upstream` 且远程列表更新且引用该远程的跟踪分支更新

## Scenario: 远程删除
Given 仓库有远程 temp
When 用户选择删除该远程
Then 后端执行 `git remote remove temp` 且远程列表移除该远程

## Scenario: 远程 Tag 删除
Given 仓库有已推送到远程的 tag v1.0
When 用户删除该 tag 并勾选"同时删除远程 tag"
Then 后端执行 `git push origin :refs/tags/v1.0` 且远程不再包含该 tag 且本地 tag 已删除

## Scenario: Revert 提交
Given 仓库 HEAD 提交 C 修改了文件 A
When 用户选择提交 C 并点击"Revert"
Then 后端执行 `git revert <C>` 且新增一个反转提交且文件 A 恢复到 C 之前的状态

## Scenario: Revert merge commit 拒绝
Given 仓库存在 merge commit
When 用户尝试 Revert 该 merge commit
Then 后端返回 400/422 错误提示 merge commit 不可直接 Revert 且不创建提交

## Scenario: .gitignore 查看与追加
Given 仓库有 .gitignore 文件或 .git 目录
When 用户打开 .gitignore 管理面板并追加规则 `*.log`
Then 规则写入 .gitignore 且以 `*.log` 结尾的未跟踪文件从变更列表消失

## Scenario: Commit 搜索——按消息
Given 仓库有多个提交且部分提交消息含关键词 "fix"
When 用户在搜索框输入 "fix"
Then 显示消息包含 "fix" 的提交列表且结果按时间倒序

## Scenario: Commit 搜索——按 hash
Given 仓库有提交 hash 以 abc1234 开头
When 用户输入 "abc1234"（≥7 字符）
Then 显示该提交且高亮

## Scenario: Commit 搜索——按作者
Given 仓库有多个作者的提交
When 用户输入作者名 "Test"
Then 显示该作者的提交列表

# 约束与不变量

沿用 Phase 1/2 已确认并归档的约束与不变量（见 `docs/comet/specs/heimdall/spec.md`），本次增量：

1. 所有 Phase 3 写操作（cherry-pick、rebase、worktree add/remove/lock/unlock、submodule、remote add/remove/rename/set-url、revert、gitignore 写入、远程 tag 删除）必须走既有锁机制（进程内 RwLock + 跨进程锁 + CSRF/Host 校验 + index.lock 探测），Git 命令参数数组模式禁止 shell 拼接
2. 复杂操作（fetch/push/pull/clone/cherry-pick/rebase/worktree add/submodule update/add/远程 tag 删除）120s 超时，简单操作（revert/remote CRUD/gitignore）15s 超时（沿用现有 SIMPLE_OP_TIMEOUT/COMPLEX_OP_TIMEOUT）
3. **路由语法**：全部新端点使用 axum 0.7 语法（`:id`/`:name`），不用 0.8 的 `{id}`；多段路径（worktree path）一律走 body/query 参数，**禁止** wildcard 中间段（matchit 只允许通配在路径末尾，`{*path}/lock` 注册即 panic）；远程名用 `:name` 单段（远程名不含 `/`）
4. **操作状态判别器**：status/head 响应新增 `op_in_progress: "merge"|"rebase"|"cherry-pick"|"revert"|null`（探测 MERGE_HEAD / rebase-merge|rebase-apply / CHERRY_PICK_HEAD / REVERT_HEAD / .git/sequencer）；cherry-pick 与 revert 内部共用 sequencer（CHERRY_PICK_HEAD）；既有 merge/rebase 进行中守卫统一改用该字段
5. **CommitEntry 扩展 parents**：`git log` 格式化串加 `%P`，前端据此禁用 merge commit 的 Revert
6. 交互式 Rebase 采用 `GIT_SEQUENCE_EDITOR` + `GIT_EDITOR` 双脚本注入（env 注入非 shell 拼接）：todo 预演用 `git rev-list --reverse --topo-order --no-merges <upstream>..HEAD` 只读生成（**不执行真 rebase**）；reword/squash 消息用消息队列文件 + GIT_EDITOR 脚本注入；POST /rebase 校验 entries 与 rev-list 集合一一对应、首项非 squash/fixup、至少保留一个非 drop 项、upstream 非 HEAD、op_in_progress 非空拒绝；冲突场景复用 Phase 2 三路冲突解决 + rebase abort/continue（continue 携带消息队列）；临时脚本与消息队列文件用后清理
7. Cherry-pick/Revert 冲突场景复用 Phase 2 冲突解决 + 各自 abort/continue/skip；空提交策略采用 `git cherry-pick --skip`（明确提示用户）；提交存在性校验用 `<hash>^{commit}`
8. Worktree 列表解析 `git worktree list --porcelain`（branch 行剥 `refs/heads/` 前缀，主工作区按 path==repo root 判定）；**删除默认 `git worktree remove`（无 --force）**，有未提交变更时 git 报错映射 WORKSPACE_DIRTY，前端显式勾选"强制删除"才追加 `--force`；禁止删除主工作区；path 校验：绝对路径、非主工作区、不在已存在 worktree 内
9. 子模块能力边界（对齐 rebased 现状）：**列表/更新/添加**；更新统一 `git submodule update --init --recursive`（`--init` 使未初始化子模块也被初始化）；`git config -f .gitmodules --list --null` 解析（NUL 分隔）；`git submodule status` 前缀映射（`-`=未初始化、`+`=检出不同提交、`U`=冲突、空格=正常）；无 HEAD 空仓库返回空列表
10. 远程管理：`git remote add/rename/remove/set-url`；**URL 协议白名单**——remote add/set-url 与 submodule add 复用 `is_allowed_clone_url`（拒绝 `ext::` 等，报 BAD_REQUEST）；重名映射 REMOTE_EXISTS（409）；远程 Tag 删除 `git push <remote> :refs/tags/<name>`（120s 超时，远程不存在映射 404）
11. Revert：`git revert <commit>`（AUTO_COMMIT 语义）；merge commit 禁止直接 Revert（`git rev-list --parents -n 1` 数父 >1 → 400 REVERT_MERGE_COMMIT）；revert 冲突走 `git revert --abort/--continue`
12. Commit 搜索：按 type 传单参数（message→`--grep`、author→`--author`）＋ `--fixed-strings --regexp-ignore-case --date-order`（`--fixed-strings` 避免正则元字符 500）；hash 类型 `git log <q> -1`（≥7 字符前缀，歧义映射 404）；消息/作者搜索模式 ≥3 字符否则 400；响应含 has_more 分页标记
13. .gitignore：PUT 仅全量覆盖、POST /add 仅追加；追加处理空文件/尾换行/CRLF；写入后 mark_dirty + 前端 `refreshStatus(true)` 强制刷新（绕过后端 2s 缓存）
14. 新增测试沿用既有 E2E 模式：`frontend/tests/*.mjs`，HEIMDALL_PORT=2652，Playwright 驱动；远程类测试用本地 bare 仓库（file:// 协议）；子模块 fixture 需 `protocol.file.allow=always` + URL 用 file:// 正斜杠；测试文件提交前 `node --check` 验证语法
15. 前端 API 超时覆盖：复杂操作（cherry-pick/rebase/worktree add/submodule update/add/远程 tag 删除）每请求覆盖 `timeout: 120000`，避免前端 15s 默认超时误杀
16. **冲突横幅跨 tab 可见**：cherry-pick/revert/rebase 从"提交"tab 发起，冲突后前端**自动切换到"变更"tab**（或渲染全局级横幅），保证操作发起处与处理处不分离；`op_in_progress` 非空时顶栏显示醒目状态条（合并原有 merge/rebase 两个独立 tag 为单一"操作中：X"tag），承载"前往处理"跳转与中止/继续入口；横幅保留为常驻状态直到 `op_in_progress` 清空
17. **冲突横幅组件化**：抽 `OperationBanner.vue`，按 `op_in_progress` 映射标题（"Merge 冲突"/"变基冲突"/"Cherry-pick 冲突"/"Revert 冲突"）+ `show-icon` + 类型色 + 图标（merge=Share、rebase=RefreshRight、cherry-pick=CopyDocument、revert=RefreshLeft）；按钮固定 order `[中止(danger text)] [跳过(text，仅 EMPTY 时)] [继续(primary)]`；"继续"以 `op_in_progress===X && !conflicted?.length` 禁用 + tooltip"还有 N 个冲突文件未解决"
18. **提交行操作入口**：CommitHistory/LogGraph 提交行用**右键上下文菜单**承载 Cherry-pick/Revert/详情（对齐 GitKraken/SourceTree/VS Code 心智，可发现性优于 hover 按钮）；多提交场景保留复选框多选 + 批量按钮（仅在有选中时出现）；提交行加 `data-hash` 属性供测试定位；Cherry-pick 批量按钮 tooltip/确认文案注明"将按旧→新顺序依次应用"
19. **写入口进行中禁用**：`op_in_progress` 非空时统一置灰所有会与 sequencer 冲突的入口（commit/checkout/create/delete-branch/Reset/merge/Stash 创建/Cherry-pick/Revert/交互式 Rebase）+ tooltip"Cherry-pick/Revert/Rebase 进行中"；进行中禁用靠前端置灰而非后端 409 兜底
20. **顶栏按钮收敛**：Worktree/Submodule 收敛为"仓库管理"下拉按钮（含两项入口），顶栏只保留高频操作；交互式 Rebase 放提交 tab history-head（带图标与"日志图"区分）；.gitignore 入口放变更 tab ops 行 + **未跟踪文件组每行"忽略"快捷入口**（自动 append 规则 + refreshStatus）
21. **UI 一致性规范**：新对话框沿用既有范式——宽度梯度 460/520/560/620/640px（Rebase 620、Worktree 640、RemoteManage 560、Submodule 560、Gitignore 640、Cherry-pick 确认 480）；`el-form label-width="100px"` + `size=small`；**列表一律自绘 flex 行 + border-bottom + el-empty image-size=40**（不引入 el-table——Rebase todo/Worktree/Submodule/Remote 列表沿用 StashDialog/TagDialog 范式）；危险操作复用 ResetDialog 的"强确认 alert + checkbox"模式；CommitHistory 行高提到 34-36px；LogGraph 操作组 hover 覆盖显示
22. **RebaseDialog 交互**：todo 列表自绘行 `[el-select(action, 96px)] [hash7(mono)] [消息(flex:1, ellipsis)] [↑↓ 按钮]`；reword 用**行内展开 textarea**（点击行展开，浅色底 + 圆角）；列表顶部常驻标签"自上而下 = 最早 → 最新"；首行禁用 squash/fixup 选项；todo 加载三态（加载中/失败/空）且加载失败禁用确认按钮；默认起始 ref `@{upstream}` 无上游时回退探测 `main`/`master`；对话框 `width="620px"` + 列表 `max-height: 50vh; overflow: auto`
23. **长操作阶段反馈**：网络类 120s 操作（submodule add/update、远程操作）loading 文案分阶段（"正在初始化子模块…"/"正在克隆 <url>…"）；submodule add 前提示"将克隆远程仓库，可能耗时"；本地长操作给"若长时间无响应可安全取消"提示
24. **Worktree/Submodule 列表两行布局**：主行 = 路径(mono, flex:1, ellipsis + tooltip) + 操作按钮组；副行 = 分支 tag + HEAD hash7 + 锁定 Lock 图标（字号 12px 灰）；主工作区加 `el-tag type="primary"`"主"标识 + 行背景；Worktree 路径输入用文本 + 轻量浏览选择目录（**不复用"打开项目"FolderPickerModal**——语义冲突：worktree 要求路径不存在或为空，而 FolderPicker 校验 Git 仓库）；submodule path 是仓库相对路径用文本输入
25. **force push 二次强确认**（既有遗留一并修复）：RemotePanel push popover 勾选 `--force` 后需 ElMessageBox 二次确认（对齐 Reset --hard 模式）
26. **空提交对话框出口**：EMPTY_COMMIT 对话框只给"跳过/中止"两个出口（**不给纯"取消"**——取消会困在 sequencer）；横幅同步提供 skip 按钮（skip 出口不独占于对话框）；cherry-pick 与 revert 共用同一套空提交组件逻辑
27. **搜索交互**：CommitHistory 顶部独立一行 `[el-input(clearable + prefix-icon Search)] [el-select(类型 90px)]`（size=small）；输入变化重置 page=1 + `AbortController` 丢弃过期响应；按 type 分别阈值（hash 7、其余 3）；结果行复用提交行渲染（含右键菜单）+ 命中关键词 `<mark>` 高亮；结果分页用"加载更多"按钮 + has_more（不复用 PaginationBar）；搜索态退出/切 tab 恢复普通历史；点击结果 → CommitDetailDrawer

# 决策

1. **Phase 3 范围**：按正式 Spec 8 项全量交付（用户 2026-10-19 确认）：Cherry-pick、交互式 Rebase、Worktree、子模块、远程仓库管理、Revert、.gitignore 管理、Commit 搜索 + **operation-state 操作状态判别器（基础能力）**。用户指定分析报告第八节为需求来源（6 项），其中远程操作与 Clone 已在 Phase 1 实现，经澄清确认按正式 Spec 全量补齐（与 Phase 2 先例一致）
2. **交互式 Rebase 方案**：`git rebase -i` + `GIT_SEQUENCE_EDITOR`/`GIT_EDITOR` 双脚本 env 注入（后端生成脚本、前端展示提交列表让用户编辑动作），不使用交互式 stdin；todo 预演用 `git rev-list --reverse` 只读生成；reword/squash 消息用消息队列文件注入；冲突复用 Phase 2 三路冲突解决与 rebase abort/continue（continue 携带消息队列）
3. **Cherry-pick/Revert 方案**：`git cherry-pick <hash>` / `git revert <hash>`；冲突返回 CONFLICT + 复用冲突解决与 abort/continue/skip；空提交 `--skip`；merge commit 禁 Revert（REVERT_MERGE_COMMIT）
4. **Worktree 方案**：`git worktree list --porcelain` 列表 + `git worktree add` 创建 + `git worktree remove`（默认）/`--force`（显式勾选）+ lock/unlock；**path 走 body/query 参数**（避免 matchit wildcard 中间段 panic）；UI 为独立面板（"仓库管理"下拉进入）
5. **子模块方案**：对齐 rebased 现状：列表（`.gitmodules` 解析 + `git submodule status`）+ 更新（`git submodule update --init --recursive`）+ 添加（`git submodule add`，120s 超时 + URL 白名单）
6. **远程管理方案**：`git remote add/rename/remove/set-url`（URL 白名单 + REMOTE_EXISTS）；远程 Tag 删除 `git push <remote> :refs/tags/<name>`（归属 Phase 3 远程管理，Phase 2 明确为非目标）
7. **.gitignore 管理方案**：PUT 全量覆盖 + POST /add 追加（含 `.git/info/exclude` 可选）+ 未跟踪文件行"忽略"快捷入口；变更后强制刷新仓库状态使忽略规则即时生效
8. **Commit 搜索方案**：`git log --grep/--author`（`--fixed-strings`）+ hash 前缀匹配；按 type 传单参数；前端搜索框 + 结果列表 + 共享 CommitDetailDrawer
9. **操作状态判别器**：status/head 增加 `op_in_progress` 字段（merge/rebase/cherry-pick/revert），前端冲突横幅按该字段渲染操作类型与中止/继续按钮组；CommitEntry 增加 `parents` 字段供 merge commit 禁用 Revert；抽 `OperationBanner.vue` 统一横幅渲染
10. **测试策略**：新增 Phase 3 E2E 套件（每功能独立 .mjs 文件，远程/子模块用本地 bare 仓库 file:// fixture），追加进 run-verification.sh；交互验收遵循审视结论的"纯 API / 混合 / 纯 UI"分类矩阵，6 个系统性交互缺口（继续按钮 conflicted 条件、op_in_progress 写入口禁用、空提交无纯取消、首行 squash/fixup 禁用、主工作区按钮禁用、无远程时 fetch/pull/push 禁用）纳入 phase3-ui-test.mjs 必测集
11. **前端交互设计**（经 UX subagent 审视细化，2026-10-19）：冲突横幅跨 tab 可见 + 自动切 tab；提交行右键菜单 + data-hash；写入口进行中置灰；顶栏"仓库管理"收敛；Worktree 路径轻量浏览（不复用 FolderPicker）；Rebase todo 自绘列表 + 行内展开 reword；长操作分阶段 loading；force push 二次强确认；列表两行布局；空提交双出口；搜索防抖 + 类型阈值

# 待解决问题

- 无未解决问题（Q1 已由用户确认：范围 = 正式 Spec 8 项全量 + operation-state 基础能力）

# 验证预期

- 新增 9 项功能（operation-state + 8 项 Phase 3）的验收场景全部通过（Cherry-pick、交互式 Rebase、Worktree、子模块、远程管理、Revert、.gitignore、Commit 搜索）
- 后端构建（cargo build --release）、前端构建（vite build）、既有 E2E 回归套件全部通过
- 不破坏 Phase 1/2 已验收行为（48 + 40 项回归）
- 新增测试文件提交前 `node --check` 验证语法
