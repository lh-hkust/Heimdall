# Outcome

参考 `D:\OpenSource\DetachHead\rebased`（从 JetBrains IDE 内置 Git 管理独立出的项目），实现 **Heimdall（海姆达尔）**——一个后端进程极低内存占用（RSS < 50MB、基线 < 10MB，不含浏览器）的 Web 架构可视化 Git 管理工具。分阶段交付（Phase 1：11 项；Phase 2：8 项；Phase 3：8 项），目标为覆盖《功能特性清单》全部 27 项功能。"全部功能"以该封闭清单为准；经 `rebased-project-analysis.md` 盘点后未列入清单的 rebased 特性一律视为 Non-goal，如需纳入须发起新的 Shape 评审。交付前须产出《功能覆盖矩阵》：rebased 分析报告中每个功能 → {Phase1/2/3 清单项 | Non-goal | 不适用（含理由）}，作为"全部功能"目标的验收依据。

## Source coverage

### 来源文档

- **原始构想文档**：`<local-workspace>\知识管理\ai-coding\ai-coding-proj\rebased-web\rebased-web-原始构想.md` — complete
- **参考项目**：`D:\OpenSource\DetachHead\rebased` — complete（通过 subagent 全量分析）
- **路径选择交互参考**：`D:\GitRepo\developer\RepoHarbor\frontend\src\components\FolderPickerModal.tsx` — complete
- **路径选择 Mockup 参考**：`D:\GitRepo\developer\RepoHarbor\docs\mockups\folder-picker-modal-mockup.html` — complete

### 来源单元覆盖状态

| 来源单元 | 覆盖状态 | 映射 |
|---------|---------|------|
| 极低内存占用 | complete | → Spec: 非功能约束-内存 |
| Web 架构跨平台 | complete | → Spec: 架构-Web |
| 分阶段交付 | complete | → Spec: 交付计划 |
| 浏览器中渲染 Git 管理窗口 | complete | → Spec: 功能-主界面 |
| 支持选择本地路径作为项目 | complete | → Spec: 功能-项目管理-路径选择 |
| 项目数据管理（历史项目、视图还原） | complete | → Spec: 功能-项目管理-数据管理 |
| 交互 Modal 允许不同（需评审） | complete | → Spec: 约束-交互差异 |
| 数据存储方式允许不同 | complete | → Spec: 约束-存储差异 |
| 参考 rebased 全部功能特性 | complete | → Spec: 功能特性清单 |
| 参考 FolderPickerModal 交互 | complete | → Spec: 功能-路径选择 |

### 分析报告

已保存至 `<local-workspace>\知识管理\ai-coding\ai-coding-proj\rebased-web\analysis\rebased-project-analysis.md`

# Scope

## 功能特性清单（参考 rebased 全部功能）

### Phase 1（MVP）— 12 项功能
1. 项目选择（路径选择 Modal，参考 RepoHarbor FolderPickerModal）+ git init
2. 仓库状态显示（变更/暂存/未跟踪文件列表）
3. 基本提交（全文件暂存/取消暂存，提交消息编辑）+ 文件回滚（discard，按状态定义语义）
4. 分支列表、创建和切换（含智能 stash：stash → checkout → unstash）
5. 基本 Diff 查看器（并排对比，文件级，staged/unstaged 双模式）
6. 远程操作（fetch/pull/push，pull 支持 merge/rebase/ff-only 策略）— 没有 push 的 Git 工具不具备日常可用性
7. Reset（--soft/--mixed）— 用户提交后撤销的安全网
8. 提交历史查看（git log --oneline 简要列表，分页）
9. 基本 Merge（非冲突场景，默认 --no-ff）+ merge 中止逃生路径（git merge --abort）— pull 产生分叉时的合并需求；冲突状态必须可恢复
10. Clone（克隆远程仓库）— 首次使用门槛，Phase 3 太远
11. 最小凭证检测（警告制，不阻断操作）
12. Stash 最小恢复子集（查看/应用/删除 stash 的只读+恢复能力，供智能 checkout 冲突后恢复用户变更）

### Phase 2
12. 行级暂存（在 Diff 视图中按行选择提交范围，`git apply --cached --unidiff-zero`）
13. 三路冲突解决（三栏 Web Diff/Merge 组件）
14. Git 日志图（提交历史可视化）
15. Stash 管理（完整 UI：stash/unstash/drop）
16. Tag 管理（创建/删除/推送）
17. Blame/Annotate（行级 blame）
18. Reset（--hard）
19. 项目历史管理（最近项目列表持久化、视图状态还原）
20. 分支删除（含未合并分支的确认流程）

### Phase 3
20. Cherry-pick
21. 交互式 Rebase（pick/reword/fixup/squash/drop）
22. Worktree 支持
23. 子模块支持
24. 远程仓库管理（添加/删除/重命名远程）
25. Revert
26. .gitignore 管理
27. Commit 搜索

- **项目名**：Heimdall（海姆达尔）
- **后端**：Rust（极低内存，编译为单文件）
- **前端**：Vue 3 + Element Plus
- **Git 交互**：Git CLI（与 rebased 一致，兼容性最佳）
- **部署模式**：桌面应用内嵌 Web 服务器（单可执行文件，启动后自动打开浏览器）

# Non-goals

- 不实现 IDE 功能（代码编辑、语法高亮、调试等）—— Heimdall 只关注 Git 管理；Diff 视图仅支持查看与行级暂存/回滚，不支持修改文件内容
- 不替代完整 Git CLI —— 是 Git 的可视化前端，不是 Git 的重新实现
- 不实现 GitHub/GitLab 特定集成（PR/Issue 管理）—— 后续可扩展
- 不实现 Mergetool 集成（使用内置三路冲突解决组件，Phase 2）
- 不实现 Git LFS 支持
- 不实现 GPG 签名管理
- 不实现自定义 Git Hook 编辑
- 不实现多仓库同时打开：同一后端实例同一时刻仅允许一个活动仓库；多个浏览器标签页不得各自打开不同仓库（后端强制单活动项目）。"最近项目列表"仅用于切换，不用于并行打开
- 不提供远程/局域网访问：服务仅绑定 127.0.0.1 供本机浏览器使用，不是可部署的 Web 服务形态
- 不实现用户认证、多用户协作或数据共享
- 不实现插件/扩展系统
- 不提供 Git 凭证的输入与存储 UI：凭证检测仅做提示，实际认证委托系统 git credential helper / OS keychain
- 不实现自动更新、代码签名与安装器（分发现采用单文件交付）
- 不做实时文件系统监听：变更列表刷新仅依赖用户手动刷新 + Git 写操作完成后的自动刷新（文件系统监听为 Phase 2+ 候选）
- 不追求超出《功能特性清单》的功能覆盖：分析报告中存在但未列入清单的 rebased 特性默认不在范围内，纳入需经评审
- 首版仅提供中文 UI，不做多语言 i18n；主题仅明/暗两档

# Acceptance examples

## Scenario: 打开项目（有变更）
Given 用户已启动 Heimdall 且浏览器已打开主界面且待打开仓库包含一个未跟踪文件
When 用户点击"打开项目"并在路径选择 Modal 中选择该 Git 仓库路径
Then 主界面显示该仓库的变更文件列表且该未跟踪文件显示在未跟踪分组中且当前分支名显示在顶部分支选择器中且仓库状态标签显示为"有变更"

## Scenario: 打开项目（干净）
Given 用户已启动 Heimdall 且浏览器已打开主界面且待打开仓库工作区干净
When 用户点击"打开项目"并在路径选择 Modal 中选择该 Git 仓库路径
Then 主界面变更文件列表为空且当前分支名显示在顶部分支选择器中且仓库状态标签显示为"干净"

## Scenario: 切换分支（无冲突）
Given 仓库有未提交的工作区变更且存在目标分支
When 用户在分支列表中选择目标分支并选择"智能切换"
Then 系统自动 stash 变更并切换到目标分支且自动 unstash 变更且变更列表重新加载且当前分支名更新为目标分支名且分支列表中目标分支高亮且工作区变更文件保留在变更列表中

## Scenario: 切换分支（有冲突）
Given 仓库有未提交的工作区变更且目标分支与当前分支有冲突文件
When 用户选择"智能切换"且 unstash 时产生冲突
Then 显示冲突提示对话框列出冲突文件名且工作区保持切换后的分支状态且冲突文件在变更列表中标记为"冲突"状态且冲突文件以红色图标标识

## Scenario: 提交变更（全文件）
Given 仓库有已修改但未暂存的文件
When 用户选择文件并点击"暂存"并输入提交消息并点击"提交"
Then 创建新的 Git 提交且暂存区清空且已提交文件不再显示在变更列表中且提交历史列表新增一条记录且提交消息显示在历史列表中

## Scenario: 查看 Diff
Given 仓库有已修改的文件
When 用户点击变更文件名
Then 显示并排 Diff 视图左侧显示 HEAD 版本内容右侧显示工作区版本内容且新增行绿色背景且删除行红色背景且左侧显示 HEAD 行号右侧显示工作区行号

## Scenario: 文件回滚
Given 仓库有已修改但未暂存的文件
When 用户选择文件并点击"回滚变更"
Then 显示确认对话框列出文件名且确认后文件内容恢复到 HEAD 版本且变更列表中该文件消失且工作区文件内容与 HEAD 一致

## Scenario: 打开非 Git 目录
Given 用户选择了一个不包含 .git 的目录
When 路径选择 Modal 确认
Then 显示"该目录不是 Git 仓库"提示并提供"初始化 Git 仓库"按钮和"重新选择"按钮且点击"初始化"后执行 git init 并进入仓库主界面

## Scenario: 空仓库
Given 仓库已 git init 但无任何提交
When 用户打开该仓库
Then 显示"空仓库"状态标签且变更列表显示所有文件为未跟踪状态且分支列表为空且提交按钮禁用且提交历史列表为空

## Scenario: 路径包含中文和空格
Given 仓库路径包含中文字符或空格
When 用户打开该仓库并执行状态查询和提交和分支切换操作
Then 状态查询返回正确文件列表且提交成功创建 commit 且分支切换后 HEAD 指向目标分支且无乱码或路径解析错误

## Scenario: 二进制文件 Diff
Given 仓库有一个二进制文件被修改
When 用户点击该文件查看 Diff
Then 显示"二进制文件，无法显示 Diff"提示且不尝试渲染文件内容且文件列表中该文件标记为"二进制"图标

## Scenario: 暂存后外部修改
Given 用户已暂存文件 A 且外部编辑器修改了文件 A 的工作区版本
When 用户刷新仓库状态
Then 文件 A 同时出现在已暂存列表和未暂存列表中且已暂存 Diff 显示暂存版本与 HEAD 的差异且未暂存 Diff 显示工作区版本与暂存版本的差异

## Scenario: 内存占用
Given Heimdall 后端进程已启动且未打开任何项目（按约束 #1 的测量口径：Linux 取 /proc/<pid>/status 的 VmRSS，Windows 取 Private Working Set，macOS 取 footprint）
When 采集基线 RSS 后打开一个中型仓库（小于 10k 文件，SSD 存储）并执行状态查询和 Diff 操作
Then 基线 RSS 小于 10MB（Windows/macOS 放宽至 ≤12MB）且操作后后端进程 RSS 小于 50MB（不含浏览器内存与 git 子进程）

## Scenario: 状态刷新性能
Given 中型仓库（小于 10k 文件，SSD 存储）
When 执行仓库状态刷新（端到端口径：用户点击"刷新"到变更列表 DOM 更新完成，Playwright 计时）
Then 端到端刷新时间小于 500ms

## Scenario: 跨平台运行
Given Windows 10/11（windows-latest）、Linux（ubuntu-latest）、macOS 12+（macos-latest）三个 CI runner
When 在各平台上启动 Heimdall 并打开仓库并执行状态查询和提交和分支切换操作
Then 状态查询返回正确分支名和文件列表且提交操作创建新 commit 且分支切换后 HEAD 指向目标分支且路径格式正确处理（`git rev-parse --show-toplevel` 与 UI 显示路径经 dunce::canonicalize 后一致）

## Scenario: fetch 操作
Given 仓库已配置远程 origin 且 origin 指向本地 bare 仓库（file:// 协议，可离线自动化）
When 用户点击"Fetch"按钮
Then 后端执行 git fetch origin 且远程分支列表更新且界面显示"Fetch 完成"提示且无工作区文件变更

## Scenario: pull 操作（无冲突）
Given 仓库已配置远程 origin（本地 bare 仓库）且本地分支落后于远程分支且无本地未提交变更
When 用户点击"Pull"按钮
Then 后端执行 git pull origin 且本地分支更新到远程最新提交且提交历史列表新增远程提交记录且变更列表保持为空

## Scenario: push 操作
Given 仓库已配置远程 origin（本地 bare 仓库）且本地分支有未推送的提交
When 用户点击"Push"按钮
Then 后端执行 git push origin 且推送成功后界面显示"Push 完成"提示且提交历史中本地与远程分支位置标记一致

## Scenario: push 被拒绝（non-fast-forward）
Given 本地 bare 仓库被 clone 成 A、B 两份且 B 先提交并 push 且 A 再提交
When A 中用户点击"Push"按钮
Then 后端执行 git push origin 失败（non-fast-forward）且界面显示"推送被拒绝，远程有新提交"提示且建议先 pull 且本地提交不受影响

## Scenario: pull 操作（产生冲突）
Given 仓库已配置远程 origin（本地 bare 仓库）且本地分支有未推送提交且远程分支有本地没有的提交且本地与远程修改了同一文件且无未提交变更
When 用户点击"Pull"按钮
Then 后端执行 git pull origin 且合并冲突产生且界面显示冲突提示且冲突文件在变更列表中标记为"冲突"状态且本地未推送提交仍存在且状态标签显示"Merge in progress"

## Scenario: fetch 失败（远程不可达）
Given 仓库已配置远程 origin 且该远程地址无效或不可达
When 用户点击"Fetch"按钮
Then 后端执行 git fetch origin 失败且界面显示"Fetch 失败"错误提示且远程分支列表保持不变且工作区文件无变更且后续状态查询正常

## Scenario: reset --soft
Given 仓库最近一次提交为 HEAD 且 HEAD 有父提交
When 用户选择"Reset --soft"并确认
Then HEAD 移动到 HEAD~1 且暂存区保留原 HEAD 的变更内容且工作区文件不变且变更列表中暂存区显示这些变更

## Scenario: reset --mixed
Given 仓库最近一次提交为 HEAD 且 HEAD 有父提交
When 用户选择"Reset --mixed"并确认
Then HEAD 移动到 HEAD~1 且暂存区清空且工作区文件内容不变且变更列表中这些变更显示为未暂存状态

## Scenario: 提交历史查看
Given 仓库有多个提交
When 用户打开提交历史面板
Then 显示提交列表按时间倒序排列且每条记录显示 commit hash 前 7 位和提交消息首行和作者名和相对时间且支持滚动加载更多

## Scenario: 基本 Merge（--no-ff 合并提交）
Given 当前在 feature 分支且有未合并到 main 的提交且 main 分支无新提交
When 用户切换到 main 并选择"合并 feature 分支"（默认 --no-ff）
Then 后端执行 git merge feature --no-ff 且合并成功且提交历史新增一条 merge commit 且变更列表为空且分支列表中 feature 分支仍在

## Scenario: 基本 Merge（fast-forward）
Given 当前在 feature 分支且有未合并到 main 的提交且 main 分支无新提交
When 用户切换到 main 并选择"合并 feature 分支"且选择 fast-forward 模式
Then 后端执行 git merge feature --ff-only 且合并成功且 main 分支 HEAD 更新为 feature 分支的提交且提交历史新增 feature 分支的提交记录且无 merge commit 且变更列表为空

## Scenario: Merge 中止（merge --abort）
Given 仓库正在进行 merge 且存在冲突文件且用户决定放弃本次合并
When 用户点击"中止合并"按钮
Then 后端执行 git merge --abort 且仓库恢复到 merge 前状态且"Merge in progress"状态标签消失且冲突文件从变更列表消失且本地分支与提交不受影响

## Scenario: Clone 远程仓库
Given 用户输入远程仓库 URL（本地 bare 仓库 file:// 协议）和本地目标路径
When 用户点击"Clone"按钮
Then 后端执行 git clone 且克隆完成后自动打开该仓库且界面显示仓库状态和变更文件列表且项目添加到最近项目列表

## Scenario: Clone 目标路径已存在
Given 用户输入的本地目标路径已存在且包含文件
When 用户点击"Clone"按钮
Then 后端不执行 git clone 且界面显示"目标路径已存在，请选择其他路径"提示且最近项目列表无新增项目

## Scenario: 凭证检测——已配置
Given 用户已配置 SSH key（如 ~/.ssh/id_ed25519）或已配置 credential helper
When 用户执行 push 操作
Then 不显示凭证警告且后端不拦截且 push 正常执行

## Scenario: 凭证检测——未配置
Given 用户尝试执行 push 或 pull 操作且后端检测到未配置 SSH key 且未配置 credential helper 且 SSH agent 无加载 key
When 用户点击"Push"按钮
Then 界面显示"未检测到 Git 凭证配置"警告提示且提供"查看配置指南"链接且 push 操作继续执行（警告制不阻断）且若 git 认证失败则显示"认证失败"错误提示且本地仓库状态无变化

## Scenario: Diff 渲染性能
Given 仓库有一个 5000 行的源文件被修改且产生约 500 行变更
When 用户点击该文件查看 Diff（前端用 performance.mark 在渲染起点埋点）
Then Diff 视图在 200ms 内完成渲染且并排视图正确显示所有变更行且以固定速度连续滚动 5 秒期间浏览器主线程 Long Task（>50ms）次数不超过 3 次

## Scenario: 大型仓库性能边界
Given 仓库有 50000 个文件（夹具由测试脚本批量创建后单次提交）且工作区有 500 个变更文件
When 用户打开该仓库并执行状态查询
Then 状态查询在 3 秒内完成（该上限为大型仓库专用，不受约束 #9 放宽条款影响）且变更文件列表分页显示前 100 个且滚动期间主线程 Long Task（>50ms）次数不超过 3 次且后端进程 RSS 增量不超过 30MB（打开前后各采样一次对比）

## Scenario: detached HEAD 状态
Given 仓库当前处于 detached HEAD 状态（如 checkout 到特定 commit）
When 用户打开仓库主界面并尝试提交
Then 分支选择器显示"HEAD detached at <commit-hash-7>"且分支列表中无分支高亮且提交按钮被禁用且若强行提交后端返回 422/DETACHED_HEAD 且不创建提交

## Scenario: merge 进行中状态
Given 仓库正在进行 merge 且存在冲突文件
When 用户打开仓库主界面
Then 状态标签显示"Merge in progress"且变更列表中冲突文件标记为"冲突"状态且提交按钮禁用且显示"解决冲突后继续 merge"提示

## Scenario: 并发请求处理
Given 用户快速连续点击"刷新状态"按钮 5 次
When 后端收到 5 个并发状态查询请求
Then 后端通过读锁并行处理且只执行一次实际 git status 命令且返回缓存结果给所有请求且界面只刷新一次

## Scenario: 批量暂存
Given 仓库有 10 个已修改但未暂存的文件
When 用户全选这 10 个文件并点击"暂存"
Then 后端执行一次 git add 命令包含所有 10 个文件路径且暂存成功后所有 10 个文件移入暂存区列表且未暂存列表清空

## Scenario: 提交消息为空
Given 仓库有已暂存但未提交的文件
When 用户在提交消息输入框留空并点击"提交"
Then 提交被拒绝且后端返回 HTTP 400 且不创建 Git 提交且暂存区保持不变且界面显示"提交消息不能为空"提示

## Scenario: 取消暂存
Given 仓库有已暂存但未提交的文件
When 用户选择该文件并点击"取消暂存"
Then 后端执行 git reset -- <file> 且该文件移入未暂存列表且暂存区列表移除该文件且工作区文件内容不变

## Scenario: 回滚已暂存文件（禁用语义）
Given 仓库有已暂存但未提交的文件
When 用户对已暂存文件尝试"回滚变更"
Then "回滚变更"操作被禁用且界面提示"请先取消暂存"且文件内容保持不变

## Scenario: 回滚未跟踪文件（强确认）
Given 仓库有未跟踪文件
When 用户选择该文件并点击"回滚变更"
Then 显示强确认对话框（提示该操作将删除文件）且确认后文件被删除且变更列表中该文件消失

## Scenario: push 无远程
Given 仓库未配置任何远程（git remote 列表为空）
When 用户点击"Push"按钮
Then 界面显示"未配置远程仓库"提示且后端返回 NO_REMOTE 错误且不执行 push 且工作区无变更

## Scenario: 切换不存在的分支
Given 仓库分支列表不包含分支 "no-such-branch"
When 用户请求切换到 "no-such-branch"
Then 后端返回"分支不存在"错误（HTTP 404 / BRANCH_NOT_FOUND）且界面显示错误提示且当前分支保持不变且工作区无变更

## Scenario: 创建分支并切换
Given 仓库当前在 main 分支且工作区干净
When 用户输入新分支名 "feature-x" 并勾选"创建后切换"
Then 后端执行 git checkout -b feature-x 且当前分支变为 feature-x 且分支列表新增 feature-x 且后续提交记录在 feature-x 分支上

## Scenario: reset 无提交时
Given 仓库已 git init 但无任何提交且工作区有未跟踪文件
When 用户尝试执行 Reset --soft 或 Reset --mixed
Then Reset 操作被禁用且后端返回"仓库无提交"错误（HTTP 422 / EMPTY_REPO）且不执行 reset 且工作区无变更

## Scenario: Diff 不存在的路径
Given 仓库已打开且变更文件列表已加载
When 用户请求查看一个仓库中不存在的路径的 Diff
Then 后端返回"文件不存在"错误（HTTP 404）且界面显示错误提示且 Diff 视图不渲染且应用不崩溃

## Scenario: 分支名含特殊字符
Given 仓库存在分支名包含空格、#、中文等特殊字符的本地分支
When 用户在分支列表中选择该分支并执行"智能切换"
Then 切换成功且当前分支名完整正确显示且 HEAD 指向该分支且后续状态查询与提交操作正常

## Scenario: 非 UTF-8 文件名
Given 仓库存在文件名使用非 UTF-8 编码（如 Windows GBK 或 Latin-1）的文件且有该文件的变更
When 用户打开仓库并执行状态查询和 Diff 和提交
Then 状态查询返回该文件名且应用不崩溃且 Diff 视图可打开或显示"无法渲染"提示且提交成功

# Constraints and invariants

## 约束

1. **极低内存占用**：以后端进程为口径（不含浏览器，git 子进程另行核算、不计入）。
   - 测量工具：Linux 取 `/proc/<pid>/status` 的 VmRSS；Windows 取进程 Private Working Set；macOS 取 footprint。
   - 测量时机：基线 = 进程启动完成、且尚未接受任何静态资源/API 请求时；项目内存 = 打开中型仓库并完成一次状态查询与一次 Diff 后的增量。
   - 预算：后端进程 RSS < 50MB；基线 Linux < 10MB、Windows/macOS ≤ 12MB。若 Windows 实测超出，触发预算重新评审（而非无限放宽）。
2. **Web 架构**：前端运行在浏览器中，后端提供 REST API 服务，绑定 127.0.0.1
3. **跨平台**：支持 Windows、Linux、macOS；所有 git 命令统一加 `git -c core.quotepath=false ...` 保证非 ASCII 路径以原始 UTF-8 输出
4. **交互 Modal 允许不同**：与桌面版不同的交互方式允许，但重新设计的 Modal 需经过评审
5. **数据存储方式允许不同**：不要求与桌面版相同的数据存储方式
6. **单文件分发**：编译为单个可执行文件，rust-embed 内嵌前端静态资源；构建配置 `opt-level="z"`、`lto="thin"`、`strip=true`、`panic="abort"`，前端按需引入（unplugin-auto-import），dist 目标 ≤ 1.5MB（min），内嵌前 gzip 预压缩
7. **安全防护**：路径遍历校验（所有路径参数校验在项目仓库目录内）+ Git 命令注入防护（参数数组模式，禁止 shell 字符串拼接）+ 本地请求防护（写操作校验自定义 Header `X-Heimdall-CSRF`；校验 Host 头仅接受 `127.0.0.1:<port>` 与 `localhost`；服务启动时生成随机 token 注入首页并参与 API 校验，防御 DNS rebinding 与跨站简单请求）+ 请求体大小限制（1MB）
8. **写操作超时**：简单操作 15s 超时，复杂操作（fetch/push/pull/clone）120s 超时；等锁超时与命令执行超时分别定义（见 Spec 超时语义）
9. **性能前提条件**：性能指标基于 SSD 存储 + <10k 文件的中型仓库，大型仓库（>10k 文件）允许放宽；50000 文件 3s 为大型仓库专用上限
10. **凭证交互**：所有 git 命令统一注入 `GIT_TERMINAL_PROMPT=0` 与 `GIT_SSH_COMMAND="ssh -o BatchMode=yes -o ConnectTimeout=5"`，防止无 TTY 环境下的认证挂起；凭证检测为警告制，不阻断操作

## 不变量

1. Git 操作语义必须与 Git CLI 一致（不引入非标准 Git 行为）
2. 所有 Git 写操作（commit/checkout/merge/rebase/reset/stash/cherry-pick/revert/fetch/pull/push/clone）必须有锁机制，防止并发冲突；进程内锁 + 跨进程锁分离设计（见 Spec 锁机制）
3. 项目 ID = 路径 SHA-256 哈希前 32 字符 hex，projects 和 repos 共用同一 id
4. 所有 API 返回统一错误 JSON 格式 `{ "error": { "code": "...", "message": "..." } }` + HTTP 状态码映射
5. Git 进程调用必须使用 `tokio::process::Command`（非 `std::process::Command`），在 async 上下文中不阻塞 Tokio 运行时
6. 进程内锁必须使用 `tokio::sync::RwLock`（非 `std::sync::RwLock`），兼容 async 上下文
7. CPU 密集/同步 IO 操作（diff/status 输出解析、大 JSON 序列化、路径规范化）必须使用 `tokio::task::spawn_blocking` 或 `tokio::fs`，禁止在 async 上下文直接使用 `std::fs` 大文件 IO 阻塞事件循环
8. 并发控制获取顺序固定：先获取 Semaphore permit，再获取 repo 锁，避免环形等待死锁

# Decisions

1. **项目命名**：Heimdall（海姆达尔）—— 北欧神话中守护彩虹桥的神，能看见万物，寓意对 Git 仓库全知全视
2. **后端技术栈**：Rust —— 极低内存（<10MB 基线），单线程 Tokio（`#[tokio::main(flavor = "current_thread")]`），`opt-level="z"`, `panic="abort"`，可编译为单文件分发
3. **Git 交互方式**：Git CLI —— 与 rebased 一致，兼容性最佳，支持所有 Git 功能，通过 `tokio::process::Command` 进程调用 + `tokio::sync::RwLock` + Semaphore 管理并发（先 permit 后锁）
4. **前端框架**：Vue 3 + Element Plus + Pinia + vue-router —— 中文社区生态好，组件丰富，4 个 Store（project/repo/diff/ui）
5. **部署模式**：桌面应用内嵌 Web 服务器 —— rust-embed 内嵌前端静态资源，单可执行文件，启动后自动打开浏览器，绑定 127.0.0.1
6. **Phase 1 功能范围**：12 项功能（项目选择+git init、仓库状态、基本提交+文件回滚、分支列表/创建/切换、Diff 查看器、远程操作 fetch/pull/push、reset --soft/--mixed、提交历史、基本 Merge+中止逃生路径、Clone、凭证检测警告、Stash 最小恢复子集）
7. **行级暂存方案**：Phase 2 实现，使用 `git apply --cached --unidiff-zero`（非 `git add -p`），避免交互式管道复杂性
8. **路径选择方案**：后端目录浏览 API 为主方案（跨平台），浏览器 `showDirectoryPicker()` 为增强（仅 Chromium）
9. **项目历史管理降级**：从 Phase 1 降级至 Phase 2，Phase 1 仅保留最近项目列表的最小持久化（最近 N 条路径读写），保证 Clone/打开项目的最近列表可用
10. **index.lock 策略**：`.git/index.lock` 仅作为"探测对象"（检查存在性 + mtime，<120s 视为活跃锁返回 409，绝不主动删除 git 留下的锁）；Heimdall 进程间互斥改用独立锁文件（`~/.heimdall/locks/{repo-id}.lock`，`create_new` + stale 检测 + 有界重试）；git 自身报出的 index.lock 错误统一映射为 409 INDEX_LOCKED
11. **凭证检测策略**：警告制（不阻断），检测结果仅为提示；git 认证错误（`GIT_TERMINAL_PROMPT=0` 下）作为最终判定
12. **Merge 策略**：默认 `--no-ff`（与 JetBrains 系行为一致），支持 `mode: ff | no_ff | ff_only` 三值参数；Phase 1 提供 `git merge --abort` 逃生路径

# Open questions

无未解决问题。所有决策已确认。

# Verification expectations

- 交付前须产出《功能覆盖矩阵》：rebased 分析报告中每个功能 → {Phase1/2/3 清单项 | Non-goal | 不适用（含理由）}
- 阶段完成标准：每个 Phase 以其功能项对应的《验收场景》全部通过、且涉及本阶段的指标达标为完成标志；Phase 2/3 开工前须先补齐各自功能项的验收场景
- Phase 1 完成后：可在浏览器中打开 Git 仓库、查看变更、提交（全文件）、回滚文件、切换分支（智能）、创建分支、查看 Diff（staged/unstaged）、fetch/pull/push（含策略选择）、reset --soft/--mixed、查看提交历史、基本 Merge（--no-ff）与中止、Clone 远程仓库、凭证检测警告、stash 冲突恢复
- 后端进程 RSS < 50MB（基线 Linux < 10MB、Windows/macOS ≤ 12MB，按约束 #1 口径测量）
- 前端在 Chrome/Edge/Firefox 最新版本中正常运行
- 仓库状态刷新 < 500ms（中型仓库 <10k 文件，SSD 存储）
- Diff 生成 < 200ms（单文件）
- Diff 渲染 < 200ms（5000 行文件，500 行变更）
- API 响应 < 100ms（不含 Git 命令执行时间）
- 大型仓库（50000 文件）状态查询 < 3s
