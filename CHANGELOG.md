# 变更日志

本项目的所有显著变更记录于此。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.0.0/)，版本语义参考 [Semantic Versioning](https://semver.org/lang/zh-CN/)。发布流程见 `RELEASING.md`。

## [Unreleased]

## [0.3.0] - 2026-11-17

### Git Features Trainer（2026-11-16，阶段 4 · 3.5.4）

- **新增交互式教程框架**：`backend/src/trainer/`（课程目录、进度持久化、示例工程生成）
  + `trainer_api.rs` 路由 + 前端 `TrainerPanel` / `TrainerStepView` / `trainer` store，
  提供可跟做的 Git 操作步骤与进度记录；新增 `frontend/tests/git-features-trainer-test.mjs`
  覆盖框架主链路。

### Modal Commit（2026-11-12，阶段 4 · 3.5.3）

- **模态提交对话框**：`Ctrl+K` 弹出模态提交窗口（变更列表勾选、提交消息 + 历史、详细描述、
  Commit Options：amend / 签名 / sign-off / 跳过 hooks / fixup、Author 覆盖、冲突与 detached 提示），
  提交完成关闭对话框并给出通知；`Ctrl+Shift+K` 直接打开推送预检。
- **`git.non.modal.commit` 开关**（Settings → Version Control）：默认 `false`（模态，对齐 Rebased），
  切换立即生效无需重启；`true` 时 `Ctrl+K` 聚焦 Changes 工具窗口的提交消息。
- **首次启动一次性同步**：对齐上游 `ModalCommitToggler`，旧版等效 `COMMIT_FROM_LOCAL_CHANGES`
  取反写入；写入 `modal_commit_first_run_done` 标记，后续启动不覆盖用户修改；配置文件损坏时不回写。
- **Author 覆盖**：`POST /repos/:id/commit` 新增 `author`（`姓名 <邮箱>`），后端统一校验
  （控制字符/参数注入防护）后以 `git commit --author=` 生效，不修改 git 配置。
- **提交消息历史**：localStorage 环形 20 条 + 仓库最近提交 subject 合并去重（纯本地，无新表）。
- **性能**：模态对话框为按需 chunk（`ModalCommitDialog.js` 12KB / CSS 2.6KB，不进首屏）；
  设置真值在后端原子变量，前端仅启动拉取一次 + PUT 回写。
- **测试**：`frontend/tests/stage4-modal-commit-test.mjs`（48 项 API + 浏览器 E2E，3 连跑稳定，
  含受控实验 9 项变红）+ 11 项 Rust 单测；关联回归 settings-general 47/0、config-bootstrap 14/0、
  e2e-chain 9/0、stage3-12-13 45/0、ui-framework 73/0。
- **门禁修复**：GitLab 克隆页「登录」对话框从未挂载（点了没反应）已接线；补齐
  `repo.clone.urlLabel/pathLabel` i18n key；同步 `/api/about` 品牌断言；bundle 基线按实测登记
  （index.js 1,419,485B，含 3.5.1/3.5.2 之后的既有增长）并登记两个按需 chunk。

### Modal Commit 审查修复（2026-11-12）

按提案逐项复审（报告见工作区外 `heimdall-project/audit/2026-11-12-modal-commit-audit.md`，10 项）：

- **M-10（P1）**：模态对话框由父级 `v-if` 懒挂载，`el-dialog @open` 不触发 → 打开时不刷新状态、
  不加载签名配置、默认勾选失效。改用 `watch(modelValue, immediate)`，并同步初始化默认勾选
  （刷新返回仅在没有用户操作时覆盖）。
- **M-01（P1）**：签名配置与 `signing_key` 覆盖接入模态（抽出共享 `CommitSigningOptions.vue`，
  工具窗与模态共用同一实现）。
- **M-02（P1）**：Git Hook 结果接入模态——成功展示输出并等待「完成」，失败弹可读原因 + 面板展示
  `stderr`（此前只显示「Git Hooks: N」/一句 toast）。
- **M-03（P2）**：amend 与 fixup 互斥（前端 + 后端 400；`git --amend --fixup` 实测会静默按 fixup 提交）。
- **M-04/M-07/M-08（P2/P3）**：删除 `openChangesPanel` 死接线、`committed` 冗余刷新、5 个未使用 i18n key。
- **M-05（P2）**：快捷键帮助登记 `Ctrl+K`/`Ctrl+Shift+K`；设置搜索支持 `modal`/`模态`。
- **M-06（P2）**：merge/rebase 进行中禁用模态提交并提示（与工具窗语义一致）。
- **M-09（P3）**：设置/模态打开时不再响应全局提交/推送快捷键，避免弹层叠加。
- **M-11（P2，第二轮复核）**：non-modal 模式（Changes 工具窗）补齐签名配置与 Hook 结果展示/错误详情，
  与编辑器区语义一致（此前只转发 `signing_key`，失败仅一句 toast）。
- **M-12（P3）**：成功路径仅在确有 Hook 输出时停留对话框（签名-only 提交照常关闭）；
  删除已无监听的 `committed` 事件声明。

### GitHub 集成（2026-11-09，阶段 4 · 3.5.1）

- **新增 `github` crate**：GitHub 账户/令牌、远程 URL 识别、REST 客户端（ETag 条件请求 +
  TTL 缓存 + 限流感知 + 5xx 重试）、PR / Review / Issue / check-runs / Share Project。
- **令牌只进 OS keychain**：账户清单（`github_accounts.json`）仅含登录名与服务器，
  序列化/接口响应均不含令牌；登录同时登记 git HTTPS 凭证，push/pull 的 askpass 可直接复用。
- **认证**：个人访问令牌（含固定登录名校验）+ OAuth Device Flow（github.com，GHE 仅令牌）。
- **新增路由**：`/api/github/accounts*`、`/api/github/repos`、`/api/repos/:id/github/*`
  （PR 列表/详情/创建/合并/关闭/重开、Review 与行内评论/线程 resolve、Issue、CI 检查、
  Actions schema 元信息、Share Project）；全部写端点走 CSRF + Host 双校验。
- **前端**：底部 `GitHub` 工具窗口（PR / Issue 列表、详情抽屉、创建 PR、评审与行内评论、
  CI 状态、检出 PR 分支、Share Project），设置页新增「GitHub 账户」页，克隆对话框新增
  GitHub 仓库标签页（搜索 + 一键选择）。
- **测试**：`github` crate 47 项单元/集成测试（本地 axum mock，无真实 GitHub 调用）+
  `frontend/tests/stage4-github-test.mjs`（50 项 API 契约）+ `github-ui-wiring-test.mjs`
  （10 项浏览器接线回归）；两套件均 3 连跑稳定。
- **路由清单工具**：`gen-api-route-manifest.mjs` 支持多源文件（api.rs + github_api.rs），
  M8 契约测试继续覆盖新增端点。

### GitHub 集成审查修复（2026-11-10）

- **远程识别**：GitLab/Gitea 等第三方远程不再被误识别为 GitHub（fallback 仅 github.com/已登录服务器）。
- **写后缓存**：创建 PR/评论/合并等写操作后清空条件请求缓存，列表/详情立即可见。
- **元信息端点**：reviewers/labels/assignees 改走 GitHub 专用端点，失败以 `warnings` 透传。
- **缓存/重试**：仅幂等方法（GET/HEAD/PUT/DELETE）在 5xx/429 时重试；POST 不重试避免重复创建。
- **限流**：额度查询改为实时 `GET /rate_limit`，失败回退响应头快照。
- **详情聚合**：PR 详情返回 `threads`/`conversation`/`partial_errors`；鉴权/限流错误不再被吞成空列表。
- **线程/对话**：支持已解决/未解决状态与双向切换；PR 会话评论可读可发。
- **Issue**：新增 Issue 详情聚合端点与 UI 详情抽屉、加载更多。
- **Share Project**：UI 入口在“无 GitHub 远程”场景可用；已有 origin 时返回 409 保护现有远程配置，
  且 `context` 返回 `has_origin`，前端不再展示必然失败的入口。
- **删除远程分支**：新增端点与 PR 合并后的清理按钮。
- **账户语义**：未知账户 404；GET 检查端点不再强制 CSRF；账户文件损坏先备份；
  多账户 git 鉴权固定跟随全局默认账户。
- **清理**：删除未接线的 6 个只读端点与 6 个前端包装、2 个 crate 方法；补齐文案与 i18n；
  `get_rate_limit`/`clear_cache`/`delete_branch` 全部接线。

### GitHub 集成剩余能力补齐（2026-11-10，阶段 4 收尾）

- **PR Diff + Review**：新增 `GithubPrDiff.vue`，按 patch 行号渲染变更并内嵌 review threads，
  支持行内评论/回复/解决、Reactions；详情抽屉整合。
- **Suggested Change**：解析 ```suggestion 并应用写回本地文件（分支/行号/路径守卫 + 原子写）。
- **Reactions**：PR 与行内评论的 reactionGroups 聚合 + toggle 端点 + UI。
- **Pending review**：详情展示当前用户未提交评审，支持丢弃。
- **筛选与预览**：PR 支持 assignee/reviewer 过滤（走 `/search/issues`）；
  创建 PR 前可 compare base...head 预览变更文件。
- **多远程与 GHE**：项目上下文返回全部 GitHub 远程并可切换 PR 远程；
  GHE 支持 `/meta` 版本检测（设置页展示）。
- **多账户 git 鉴权**：项目/默认账户选择写入 host→login 偏好，askpass 优先精确取凭证。
- **Actions**：后端内置 workflow/action schema 子集校验（YAML/必填键/job/step/runs），
  面板可校验编辑器当前文件；保留 schemastore 参考入口。
- **Tasks 适配**：`GET /repos/:id/github/tasks` 输出 Issue→任务实体（过滤 PR），
  供提案 5 Tasks 平台直接消费。
- **Token 体验**：登录对话框提供带 scopes 的 Token 创建链接；check 返回 `missing_scopes` 并提示。
- **测试**：crate 47+19；backend github_actions 7；stage4-github 75 ×3；
  UI 接线 10 ×3；api-contract 14。

### 串联链路与可用性度量（2026-11-06，R5）

- **修复 Diff 行尾噪声（P0）**：`git diff` 增加 `--ignore-cr-at-eol`、commit diff 比较前归一 CRLF；
  100 行文件仅改行尾时不再显示 100 删除 + 100 新增（原行为让用户无法定位真实改动）。
- **修复未知 API 被 HTML 200 掩盖（P1）**：`/api/*` 未匹配路由返回 JSON 404；
  缺失静态资源返回 404（不再用 200 + 提示页冒充成功）。
- **平台无关**：`run-verification.sh` 增加 `run_with_timeout`（timeout/gtimeout/perl 兼容），
  macOS 可直接跑；CI 三平台矩阵（windows/macos/ubuntu），desktop-soak 同步三平台。
- **新增三道门禁**（接入 run-verification 与 CI）：
  - `api-contract-test.mjs`：JSON 契约、未知 API 404、CSRF 403/放行；
  - `e2e-chain-test.mjs`：点击→请求→CSRF→后端状态变化 + 4xx/HTML-on-API 哨兵；
  - `diff-quality-test.mjs`：变更行数/上下文/行内高亮/冲突块比例等可读性指标。
- **文档**：新增 `docs/engineering/ux-metrics.md`（可用性指标与视觉工具适用性）；
  `defect-patterns.md` 增补 P7（跨层链路无哨兵）/P8（可用性无度量）/P9（脚本绑定单一 OS）。

### 交付全周期门禁（2026-11-06）

- **Agent Preflight（提交前强制）**：版本一致性、rustfmt（仅变更 .rs）、ESLint（零 warning）、
  i18n 静态守卫、品牌/许可头、bundle 预算、Rust 告警/clippy 棘轮（`ci/quality-baseline.json`）。
  入口：`node scripts/agent-preflight.mjs [--full]`（bash/powershell 包装同目录）。
- **CI**：`feature/**` 的 push 与 PR 均触发；新增 ESLint/i18n/品牌/bundle 步骤、
  `desktop-soak` job（桌面模式存活 >200s）与安装器覆盖矩阵步骤。
- **发行形态测试**：桌面长稳（>200s 存活）、项目选择器真实加载、CSRF 跨重启自愈、
  安装器运行中覆盖/静默无模态（`HEIMDALL_INSTALLER_E2E=1`）。
- **规范与模板**：`docs/engineering/delivery-gates.md`、`defect-patterns.md`、
  验收矩阵模板、缺陷逃逸复盘模板；AGENTS.md 增补“交付门禁（提交前必读，强制）”。


## [0.2.1] - 2026-10-20

### Phase 3 diff 缺陷 hotfix + 审计修复轮（2026-10-20）

- **冲突行级三路对齐**：`conflict_versions` 端点新增 `blocks` 字段（`diff3_blocks` LCS 三路对齐），每块标注 `type=context|conflict` + ours/theirs/base 行内容 + 行号范围；前端 ConflictViewer 渲染 block-list（context 块单行显示，conflict 块三栏对齐 + 高亮），替代原整文件 `<pre>` 渲染。
- **冲突行级采纳/丢弃**：`resolve_conflict` 端点支持逐块 choices `[{block, choice, manual?}]`，`reconstruct_from_choices` 按块重组文件（context 取 ours，conflict 按 choice 取对应侧，无 choice 保留冲突标记）；前端每冲突块加"采纳 ours/theirs/手动合并"按钮 + 已解决计数 + 合并结果预览；保留 legacy 整文件 choice 模式（向后兼容）。
- **ProjectList P0 修复**：`projects` 未定义致 TypeError → storeToRefs 规范化（store 替换数组引用时模板自动更新）。
- **虚拟滚动 spacer 占位**：DiffViewer/LogGraph/BlameView 加 paddingTop/paddingBottom 占位总行高，修正 scrollHeight；长行溢出修复（min-width: max-content / title tooltip）。
- **head 端点 op_in_progress**：对齐 spec 契约，head 响应注入 `op_in_progress` 字段（与 status 端点共用 `git.op_in_progress` 判别器）。
- **LogGraph 接入 Cherry-pick/Revert/右键菜单**：补双入口（与 CommitHistory 统一交互），emit 事件给 RepoView 统一处理。
- **CommitDetailDrawer 实现**：新建组件替代 ElMessageBox.alert 降级方案，展示提交详情 + 直接发起 Cherry-pick/Revert。
- **.gitignore 入口移至变更 tab ops 行**：与变更文件操作同区。
- **search hash 前端即时报错**：非 hex 输入即时 ElMessage 报错。
- **RebaseDialog 起始 ref 变更自动重载 todo**：防抖 300ms watch + 卸载清理，避免用户改起点后仍用旧列表误操作。
- **revert/cherry-pick 空提交检测补 stdout 流**：git 空 revert 时 "nothing to commit" 输出在 stdout（stderr 空），后端原仅查 stderr 返回 500 GIT_ERROR；4 处空提交检测改为 stdout+stderr 双流检查，返回 409 EMPTY_COMMIT。
- **已知限制**：DiffViewer 左右列独立滚动（垂直同步是行对齐核心需求，保留整文件水平滚动）；行级 stash（Git 原生不支持行级 stash，避免有风险的虚假功能）。

## [0.2.0] - 2026-10-17

### 后台运行 + 系统托盘 + 开机自启（2026-10-17）

- 默认端口号设计为 **2652**（含义：Heimdall 守护 Bifröst——`26`=Bifröst 映射，`52`=「我守护」寓意），与测试端口保持单一端口源（SSOT）；默认端口被占用时自动回退随机空闲端口（而非直接退出），`HEIMDALL_PORT` 显式端口冲突仍直接退出（保持测试确定性）。
- Windows release 构建切换为 GUI 子系统（`windows_subsystem = "windows"`），双击 `heimdall.exe` 无 CMD 窗口弹出；新增 `--show-console` 参数用 `AllocConsole` 临时创建控制台用于调试。
- 新增系统托盘（`tray-icon` crate）：独立线程运行 Win32 消息泵，右键菜单含「打开页面」「退出」；点击「打开页面」打开浏览器，点击「退出」触发 graceful shutdown 并移除托盘图标。
- 安装向导快捷方式选项页新增「开机自动启动 Heimdall」复选框（默认勾选），勾选时写入注册表 `HKCU\...\Run\Heimdall`；卸载时无条件清理该注册表项；静默安装默认启用开机自启。
- 新增 `backend/src/tray.rs`（Windows 条件编译，跨平台安全）。
- 更新 README（后台运行/托盘/开机自启说明）、CHANGELOG、spec delta（`docs/comet/changes/background-tray-autostart/`）。

### Phase 2 实现（2026-10-15）

- 后端：新增 14 个 API 路由（行级暂存、三路冲突解决 GET/POST、rebase abort/continue、日志图、Blame、Tag CRUD+推送、Stash 查看、分支删除）+ 对应 Git 方法（`line_stage`/`build_unidiff_patch`/`conflict_versions`/`conflict_kind_async`/`graph`/`blame`/`tags`/`stash_show`/`rebase_abort`/`rebase_continue`/`branch_delete`）。
- 前端：新增 7 个组件（MainAreaHeader/ConflictViewer/LogGraph/BlameView/StashDialog/TagDialog/BranchDeleteDialog），更新 4 个组件（DiffViewer 行选择/ResetDialog --hard/ChangeFileList 冲突可点击/BranchSelector 删除入口），RepoView 改造为多文档区架构。
- 测试：新增 3 个 API 级 E2E 套件（295 断言）+ 1 个 UI 渲染套件（50 断言），覆盖 40 个验收场景。
- 暗色模式：App.vue watchEffect + main.js dark/css-vars.css + 54 处 CSS 主题变量 + BlameView PALETTE 响应主题。
- 图标体系：接入 @element-plus/icons-vue 全局注册，emoji 统一替换为 el-icon。
- 验证规范：run-verification.sh 全套件加 timeout 包裹；AGENTS.md 新增验证执行规范。
- 完整验收证据见 `docs/comet/archive/2026-10-15-heimdall-phase2/verification.md`（40/40 验收通过）。

### 构建与安装向导特性（2026-10-16）

- 新增 `scripts/build-dist.sh` 一键构建脚本：产出 Windows 便携版 zip + NSIS 安装包 exe + sha256 校验和（版本一致性校验、npm build → cargo build 单次内嵌、NSIS 缺失报错指引、探测 tauri/Program Files 位置的 makensis）。
- 新增 `scripts/cleanup-portable.sh` 便携版清理脚本（删除解压目录与 `~/.heimdall/` 程序数据，含目录名防误删校验）。
- 新增 NSIS 安装向导（`installer/`）：中英双语（按系统 UI 语言自动选择 + 手动切换）、安装路径选择 + 空目录校验 + 磁盘空间检查、开始菜单/桌面快捷方式、系统卸载记录（含 DisplayIcon）、App Paths 注册（Win+R heimdall 启动）、进程检测（按路径匹配，仅提示手动关闭不自动 kill）、卸载确认删除程序数据（默认保留）、升级检测旧版提示卸载、静默安装 `/S /D=`。
- CI（`.github/workflows/ci.yml`）新增 `build-dist` job：windows runner 执行构建 + NSIS 编译验证 + 静默安装/卸载 E2E smoke test + 上传发行 artifact。
- 新增 `frontend/tests/build-dist-test.mjs`（62 项自动化验收，含真实 NSIS 编译断言）。
- 新增占位图标 `assets/heimdall.ico`（多尺寸 16~256）+ NSIS 位图。
- 新增 `docs/verification-principles.md` 验证原则文档（禁止交互弹窗式自动化验证、要求真实编译断言等），并接入 `AGENTS.md`/`CONTRIBUTING.md` 引用。
- README.md 新增「下载与安装」章节（便携版/安装包使用说明）；RELEASING.md 新增「发行产物构建」章节。
- 完整验收证据见 `docs/comet/changes/build-install-wizard/verification.md`（34 项验收）。

## [0.1.0] - 2026-10-14

### 项目初始化（2026-10-12）

- 项目立项（Comet Native 工作流，change：`rebased-web-git-tool`）。
- 产出项目简介（`docs/comet/archive/2026-10-13-rebased-web-git-tool/brief.md`）与规格（`specs/heimdall/spec.md`）：27 项功能清单（Phase 1：12 项 / Phase 2：8 项 / Phase 3：8 项，含重编号项）、48 项验收场景、内存/性能约束、安全约束。

### Phase 1 实现（2026-10-13）

- 后端：Rust + Axum + tokio（current_thread）实现全部 REST API（项目打开/初始化、仓库状态、提交、回滚、分支、Diff、远程 fetch/pull/push、reset、提交历史、merge/abort、clone、凭证检测、stash）。
- 前端：Vue 3 + Element Plus + Pinia 实现主界面（变更列表、Diff 并排视图、分支选择器、提交编辑器、远程操作、Reset、历史、Merge、Clone 对话框等），大 Diff 虚拟滚动。
- E2E：Playwright 套件覆盖 48 项验收（smoke / extended / clone / abort / blocked-harness / comprehensive / memory 等），见 `frontend/tests/`。
- 产物：release 二进制 2.7MB，Windows WorkingSet 基线 11.7MB（≤12MB 预算）。

### Phase 1 审计修复（2026-10-13）

- 第一轮：修复 13 项 P0 与 15 项 P1 缺陷（`2fd45e1`）。
- 第二轮：修复 3 项严重 + 4 项中等缺陷，含计时问题（`9e71edf`）。
- 第三轮：修复 Windows 大 Diff（>64KB pipe 缓冲区）导致的 GIT_TIMEOUT 死锁，回归测试见 `frontend/tests/pipe-buffer-deadlock-test.mjs`；按 spec 语义修正 A40（回滚已暂存文件）与 A41（回滚未跟踪文件）（`856bc4a`）。
- 第四轮 + 代码整洁度：清理死代码/重复，补 CI 与文档（`b7fa363`）；修复浏览器打开使用 127.0.0.1 被代理拦截及测试模式浏览器循环（`d663f5c`）。
- 第五轮：修复状态缓存与 Diff 交互缺陷（`8697e52`）。
- 验收凭据重写：48/48 验收项逐条映射到真实测试断言（见 `verification.md` 审计更新段）。

### 过程规范与文档（2026-10-14）

- 新增 `CONTRIBUTING.md`（人工贡献指南：环境、构建测试、提交规范、PR 流程、勿提交清单）。
- 新增 `AGENTS.md`（AI Agent 指引：项目速览、命令速查、提交规范、代理注意事项），与 `CONTRIBUTING.md` 互相引用。
- 新增 `RELEASING.md`（发布流程与版本单一源说明）。
- 版本一致性校验：`run-verification.sh` 开头对比 `backend/Cargo.toml` 与 `frontend/package.json` 的 `version`，不一致即失败（见 `RELEASING.md`）。

> 完整验收证据见 `docs/comet/archive/2026-10-13-rebased-web-git-tool/verification.md`（48/48 验收项通过）。
