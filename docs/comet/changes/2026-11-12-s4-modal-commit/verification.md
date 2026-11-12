# 3.5.3 Modal Commit 实现与验证报告

> 分支：`feature/modal-commit`（worktree `.worktrees/modal-commit`，基线 `feature/third-party@e1e8ad4`）
> 提案：[`phase-4-third-party/03-modal-commit.md`](../../../../proposals/phase-4-third-party/03-modal-commit.md)
> 决策记录：[`design.md`](./design.md)
> 验证日期：2026-11-12（Windows 11 · Rust 1.88 · Node 25 · headless Chromium）

## 1. 交付范围

| 能力 | 实现 |
|---|---|
| 模态开关 `git.non.modal.commit` | `AppConfig.git_non_modal_commit`（默认 `false` = 模态）+ `AppState` 原子值 + `GET/PUT /api/settings/general` 部分更新 + `config.toml` 持久化 |
| 首次启动同步（`ModalCommitToggler` 等价） | `AppConfig::ensure_modal_commit_first_run_sync()`：`main` 在 `AppConfig::load()` **之前**执行；旧版等效 `COMMIT_FROM_LOCAL_CHANGES` 取反写入；一次性标记 `modal_commit_first_run_done`；显式配置不覆盖；坏配置不回写 |
| 设置变更立即生效 | `PUT` 更新内存原子值 + 响应回写前端 store（`settingsStore.commitMode` getter），无需重启 |
| 模态提交对话框 | `ModalCommitDialog.vue`（按需 chunk）：变更列表 + 勾选、提交消息 + 历史、详细描述、Commit Options（amend / 签名 / sign-off / 跳过 hooks / fixup）、Author、冲突/Detached/空暂存提示、`Ctrl/Cmd+Enter` 提交、`ESC` 关闭 |
| 提交入口路由 | `Ctrl+K` → `modal` 弹对话框 / `non-modal` 激活 Changes 工具窗并聚焦提交消息；Git 菜单「提交...」同一入口；`Ctrl+Shift+K` → 推送预检 |
| 提交后反馈 | 对话框关闭 + `ElNotification`（提交 subject + Hook 数 + `Ctrl+Shift+K` 提示）+ 仓库状态刷新 |
| 提交消息历史 | `composables/useCommitMessageHistory.js`：localStorage 环形 20 条 + `repo.log` subject 合并去重 |
| Author 覆盖 | `CommitReq.author` → `git::validate_commit_author`（防参数注入）→ `git commit --author=`；不写任何 git 配置 |
| 测试 | Rust 单测 11 项 + 新 E2E 套件 `frontend/tests/stage4-modal-commit-test.mjs`（48 项，API + 浏览器） |

## 2. 验收标准对照（提案 §5）

自动化套件：`frontend/tests/stage4-modal-commit-test.mjs`（下表 `A*/B*/C*/D*/E*` 编号即套件内 `check()` 名称）。

| 提案验收项 | 状态 | 证据（断言） |
|---|---|---|
| 5.1 Advanced Setting `git.non.modal.commit` 存在，默认 `false` | ✅ | **A1**（GET 返回 false + 首次启动写盘）、**A2**（config.toml `git_non_modal_commit = false`） |
| 5.1 用户可在 Settings → Version Control 切换 | ✅ | **E12**（`settings-modal-commit` 复选框存在且初值勾选 = 模态）、**E13**（取消勾选 Apply → PUT `git_non_modal_commit=true`） |
| 5.1 切换后立即生效，无需重启 | ✅ | **E14/E15**（切为非模态后 Ctrl+K 立刻聚焦工具窗）、**E16**（切回模态后 Ctrl+K 立刻弹窗）；后端 **C2** |
| 5.1 切换后所有打开的项目收到广播 | ✅（单实例架构） | **C3/C5**（config.toml 持久化 + 重启保持）、store 单例投影（design §3-4） |
| 5.1 `PUT` 部分更新语义（不误重置） | ✅ | **C4**（仅传 `indexing` 时 `git_non_modal_commit` 不变） |
| 5.2 首次启动执行一次 | ✅ | **A2**（写入标记 `modal_commit_first_run_done = true`）、**B1**（标记已存在 → 显式 `true` 不被覆盖） |
| 5.2 读取 `COMMIT_FROM_LOCAL_CHANGES` 反值写入 | ✅ | `LEGACY_COMMIT_FROM_LOCAL_CHANGES = true` → 取反 `false`；**A2** + 单测 `modal_commit_first_run_sync_sets_modal_and_marker` |
| 5.2 后续启动不再执行 / 不覆盖用户修改 | ✅ | **B1** + 单测 `..._runs_once`（第二次调用返回 false） |
| 5.2 配置文件损坏不得被覆盖 | ✅ | **B2**（坏 TOML 启动后文件逐字节不变）+ 单测 `..._skips_broken_config_file` |
| 5.3 `false` 时 Ctrl+K 弹出模态 Commit Dialog | ✅ | **E2** |
| 5.3 显示变更列表与文件树 | ✅ | **E3**（已修改 + 未跟踪文件行渲染）、**E5/E6**（勾选与提交按钮联动） |
| 5.3 提交消息输入框（含最近提交历史） | ✅ | **E10**（历史下拉包含刚提交的消息，来源 localStorage + repo.log） |
| 5.3 Commit Options 弹窗（格式化/分析/TODO） | ⚠️ 部分 | Git 原生 Options 全量提供（**E4** amend + author；sign/signoff/no-verify/fixup 与工具窗共用 `commitChanges` 选项，语义由 `stage3-12-13` 45 项覆盖）。格式化/代码分析/TODO 扫描需分析引擎，**明确不实现**（design §5） |
| 5.3 Amend、Author 选项 | ✅ | **E4**（控件存在）、**E8**（Author 落盘到提交对象）、**D2/D3**（覆盖/回落） |
| 5.3 选择文件 → 消息 → options → Commit | ✅ | **E6/E7/E8/E9**（未勾选的未跟踪文件未被提交） |
| 5.3 触发 checkin handler 链（before/commit/after） | ✅ | 与工具窗共用 `POST /repos/:id/commit`（hooks 自行执行）；**E8** 断言提交真实落库；`stage3-12-13` 45/0（hooks/签名/输出面板）回归通过 |
| 5.3 提交完成 → 关闭对话框 → 通知 | ✅ | **E7**（对话框 DOM 卸载）、**E9**（通知含 subject + Ctrl+Shift+K） |
| 5.3 提交后 Ctrl+Shift+K 打开 Push Dialog | ✅ | **E17**（真实 `GET /push/preview` 200） |
| 5.4 `true` 时 Ctrl+K 聚焦 Changes 工具窗口 | ✅ | **E14**（不弹对话框 + 工具窗可见）、**E15**（焦点进入提交消息输入框） |
| 5.5 文案正确 / 分组 Version Control | ✅ | **E12**（"Use modal commit interface for Git" 位于 VCS Settings 页）+ i18n key `settings.vcs.nonModalCommit` / `modalCommitHint` |
| 5.5 Rebased 默认 `false` | ✅ | **A1/E12**（默认模态、复选框默认勾选） |
| 5.6 与 checkin handler 协作 | ✅ | 共用后端提交流程；**D2–D5** Author 校验与注入防护；`stage3-12-13` 全绿 |

## 3. 分支覆盖矩阵（`docs/verification-matrix.md` 模板）

| 验收项 | 覆盖分支 | 触发方式 | 断言 |
|---|---|---|---|
| 首次同步 | 配置文件不存在 / 已存在且标记存在 / 解析失败 | A / B1 / B2 | 写盘值 + 标记 + 文件逐字节不变 |
| 显式配置 | 已显式写 `git_non_modal_commit` | B1 + 单测 | 不被覆盖 |
| 设置切换 | `false→true`、`true→false`、未传字段（partial patch） | C2/C4、E13/E16 | 响应值 + config.toml + store 行为 |
| 提交入口 | modal / non-modal / 无项目（禁用） | E2、E14、既有 C3-C4 菜单禁用回归 | 对话框可见性 / 工具窗 / 焦点 |
| Author | 合法覆盖 / 缺省回落 / 缺尖括号 / 含换行注入 / 空 | D2/D3/D4/D5 | `git log --format=%an <%ae>`、400、HEAD 未前进 |
| 文件勾选 | 勾选未跟踪 / 不勾选已暂存（未提交） | E6/E9 | `git status --porcelain` |
| 错误路径 | 无暂存提交按钮禁用 | E5 | 按钮 disabled（列表加载完成后断言，避免空窗恒真） |

## 4. 验证证据

### 4.1 单元/集成测试（Rust）

```bash
cargo test --manifest-path backend/Cargo.toml --bin heimdall modal_commit   # 7 passed
cargo test --manifest-path backend/Cargo.toml --bin heimdall commit_author  # 4 passed
```

覆盖：默认值、TOML 回读、首次同步幂等、显式配置尊重、坏配置跳过、provenance 不落盘、
AppState 配置初始化与运行时切换、Author 合法/非法/注入。

### 4.2 E2E 套件（首版 48 项，3 连跑稳定；审查修复后扩至 69 项，见 §8）

```bash
cd frontend && timeout 300 node tests/stage4-modal-commit-test.mjs
```

| 轮次 | 构建形态 | 结果 | 退出码 |
|---|---|---|---|
| #1 | 模态对话框静态引入 | `48 passed, 0 failed` | 0 |
| #2 | 模态对话框静态引入 | `48 passed, 0 failed` | 0 |
| #3 | 模态对话框静态引入 | `48 passed, 0 failed` | 0 |
| #4 | 受控实验还原后 | `48 passed, 0 failed` | 0 |
| #5 | **最终版**（`defineAsyncComponent` 按需 chunk） | `48 passed, 0 failed` | 0 |
| #6 | **最终版**（按需 chunk） | `48 passed, 0 failed` | 0 |
| #7 | **最终版**（按需 chunk） | `48 passed, 0 failed` | 0 |
| #8 | **合并后**（feature/third-party `75775e0`） | `48 passed, 0 failed` | 0 |

> 3 连跑判定以最终版（#5–#7）为准；#1–#3 为按需 chunk 改造前的同套件结果，#8 验证合入公共分支后行为一致。

套件自带后端实例（动态空闲端口 + 临时 `HEIMDALL_CONFIG_PATH`），不占用 2652，不污染 `~/.heimdall`。

### 4.3 受控实验（断言鉴别力）

真实回退两处核心接线后跑同一套件：

- 前端：`App.openCommit()` 去掉 `non-modal` 分支（恒走模态）；
- 后端：`CommitSpec.author` 固定为 `None`（丢弃 Author 覆盖）。

结果：`39 passed, 9 failed`，**exit=1**，变红项：

```
FAIL D2 Author 覆盖真实写入提交对象（git log 断言，不是响应自证）
FAIL D4 非法作者（缺 <邮箱>）→ 400
FAIL D4 非法作者未产生提交
FAIL D5 作者含换行（参数注入）→ 400
FAIL E8 Author 覆盖写入提交对象
FAIL E14 非模态模式 Ctrl+K 不弹模态对话框
FAIL E14 非模态模式 Ctrl+K 打开 Changes 工具窗口
FAIL E15 前置：工具窗提交消息输入框可用（暂存非空）
FAIL E15 非模态模式 Ctrl+K 后焦点进入提交消息输入框
```

还原后恢复 `48 passed / exit=0`（上表 #4）。证明断言不是"元素存在即通过"，而是有失败能力。

### 4.4 关联回归（防止改动扩散破坏既有能力）

| 套件 | 结果 | 关注点 |
|---|---|---|
| `settings-general-test.mjs` | **47 passed / 0 failed** | `PUT /settings/general` 往返、CSRF、config.toml 持久化、端口不被 env 覆盖 |
| `config-bootstrap-test.mjs` | **14 passed / 0 failed** | 启动时不再无条件改写坏配置；端口/环境变量优先级 |
| `e2e-chain-test.mjs` | **9 passed / 0 failed** | UI 提交 → git log 真变；CSRF 全覆盖 |
| `stage3-12-13-test.mjs`（3.4.12/3.4.13） | **45 passed / 0 failed** | 提交 hooks/签名/跳过 hooks/push 预检（与本次提交路径共用） |
| `ui-framework-test.mjs` | **73 passed / 0 failed** | 设置对话框结构/Apply/A18 初值一致性 |

### 4.5 交付门禁

```bash
node scripts/agent-preflight.mjs --full
# [preflight] PASS（passed=10, failed=0, skipped=0）
```

含 rustfmt（变更文件）、ESLint（`--max-warnings 0`）、i18n 静态守卫、品牌/许可、bundle 预算、
Rust 告警棘轮、clippy 棘轮、Vue 模式/路由清单。

## 5. 门禁修复（基线红项，非本次功能引入）

`feature/third-party@e1e8ad4` 上 preflight 本就为红，本次为避免把红门禁带入公共分支一并修复：

| 项 | 现场 | 修复 |
|---|---|---|
| ESLint 3 error / 10 warning | `CloneDialog.vue` 未使用的 `GitlabLoginDialog`/`onGitlabLogin`；`stores/gitlab.js` 未使用导入；gitlab 组件模板换行告警 | **发现真实缺陷并修复**：GitLab 克隆页「登录」按钮只改 `gitlabLoginVisible`，对话框从未挂载 → 补挂载；其余为 `eslint --fix` 格式化与死导入清理（`gitlabCreateIssueNote` 未接线属 3.5.2 Issues UI 范围，见 §6） |
| i18n 缺失 key | `repo.clone.urlLabel` / `repo.clone.pathLabel`（UI 直接显示 key 字面量） | 补 key |
| `/api/about` 断言过期 | 测试仍断言 detachhead/Rebased 品牌，实际返回 Heimdall 品牌 | 测试断言同步到 `backend/src/brand/mod.rs` 真值（14/0） |
| bundle 预算 | 基线 1,400,000；`feature/third-party` 在 3.5.1/3.5.2 合入后实测 **1,414,655**（已超） | 模态对话框改为**按需 chunk**（首屏只 +4,830B，实测 1,419,485）；`ci/quality-baseline.json` 登记 index.js 实测值与两个新 chunk，并在 `_comment` 记录理由 |

> 二进制体积：当前 release `heimdall.exe` 11.24MB（上限 12MB）。该增量来自 3.5.1/3.5.2 的
> GitHub/GitLab 依赖，本次仅新增约 5KB 前端资源，未改变量级。

## 6. 未实现 / 已知边界

| 项 | 状态 | 说明 |
|---|---|---|
| Commit Options 的格式化/代码分析/TODO 扫描 | ❌ | 无分析引擎；UI 文案已注明，不假装可用（design §5） |
| GitLab Issues UI 未接线 | ⚠️ 既有缺口（3.5.2 范围） | `gitlabIssueDetail`/`gitlabCreateIssueNote` 已有 API 与 store 字段，但 GitLab 面板没有 Issues 页签。本次仅移除未使用导入以过 ESLint；**功能缺口保留原状并在此登记**，避免"删导入 = 修好"的假象 |
| 多浏览器窗口的设置即时同步 | ❌ | 单实例单窗口架构；PUT 响应回写 store 即满足"所有打开项目" |

## 7. 复现命令

```bash
# 构建（顺序不可颠倒：前端产物被后端内嵌）
cd frontend && npm ci && VITE_E2E=1 npm run build && cd ..
touch backend/src/main.rs && cargo build --release --manifest-path backend/Cargo.toml

# 新套件
cd frontend && npm ci
timeout 300 node tests/stage4-modal-commit-test.mjs

# 单元测试
cargo test --manifest-path backend/Cargo.toml --bin heimdall modal_commit
cargo test --manifest-path backend/Cargo.toml --bin heimdall commit_author
```

## 8. 审查修复验证（2026-11-12）

> 审查报告：`heimdall-project/audit/2026-11-12-modal-commit-audit.md`（工作区外，未入库；10 项：P1 3 / P2 4 / P3 3）。
> 修复提交：见 `feature/modal-commit-audit` 分支；本套件检查项由 48 扩至 **69**。

### 8.1 修复与断言映射

| 审查项 | 修复 | 断言（套件内 check 名） |
|---|---|---|
| M-01 签名未接线 | 共享 `CommitSigningOptions` + `getSigningConfig` + `signing_key` 转发 | `E21`（配置提示可见）、`E22`（**拦截真实 POST** 断言 body 含 `"signing_key":"MODAL-SIGN-KEY"`） |
| M-02 Hook 结果丢失 | 模态内置 `CommitHooksPanel`；成功保留对话框、失败弹 detail | `E26`（面板含 `MODAL-HOOK-OK` + `pre-commit`）、`E27`（完成后仍打开）、`E28`（完成关闭 + 提交落库）、`E29`（失败弹窗含 stderr）、`E30`（面板含 stderr + HEAD 未前进） |
| M-03 amend/fixup 冲突 | 前端互斥 + 后端 400 | `E23`（两次互斥断言）、`D6`（API 400 + HEAD 未前进）、Rust 单测 `commit_options_tests`（2 项） |
| M-04 死接线 | 删除 `openChangesPanel` | 静态：`grep -rn openChangesPanel frontend/src` 无引用（ESLint/预检兜底） |
| M-05 发现性 | 快捷键帮助 + 设置搜索关键词 | `E19`（搜索 "modal" 定位 VCS Settings）、`E20`（帮助含 `Ctrl+K`/`Ctrl+Shift+K`） |
| M-06 进行中语义 | `op_in_progress` 禁用 + 提示 | `E24`（**真实 merge 状态**：解决冲突未提交 → 按钮禁用 + 提示含 merge） |
| M-07 冗余刷新 | 删除 `committed` 事件/监听 | 行为：提交后不再额外请求 `/status`（`commitChanges` 内 `loadAll` 已覆盖）；无独立断言（死代码由 lint/审阅保证） |
| M-08 死文案 | 删除 5 个未使用 key | `r2-i18n-check`（key 唯一/引用存在）+ 人工核对 |
| M-09 弹层叠加 | 设置/模态打开时忽略全局提交快捷键 | `E25`（设置打开时 Ctrl+K 不叠加） |
| M-10 懒挂载钩子 | `watch(immediate)` + 同步默认勾选 + identity guard | `E21a`（打开触发 `/status`；已暂存文件默认勾选；按钮可用） |

### 8.2 3 连跑（最终构建）

```bash
cd frontend && timeout 420 node tests/stage4-modal-commit-test.mjs
```

| 轮次 | 结果 | 退出码 |
|---|---|---|
| #1 | `69 passed, 0 failed` | 0 |
| #2 | `69 passed, 0 failed` | 0 |
| #3 | `69 passed, 0 failed` | 0 |

### 8.3 受控实验（鉴别力）

真实回退 4 处接线后跑同一套件（同一构建流程）：

- M-10：恢复 `@open`、删除 modelValue watcher；
- M-01：`signing_key` 固定为 `undefined`；
- M-02：永不进入 Hook 面板分支（`if (false)`）；
- M-06：`canSubmit` 去掉 `!opInProgress` 条件。

结果：`64 passed, 5 failed`，**exit=1**，变红项：

```
FAIL E21a 打开对话框触发一次 /status 刷新（M-10）
FAIL E22 模态提交请求体转发 signing_key（M-01）
FAIL E24 merge 进行中提交按钮禁用（M-06）
FAIL E26 提交成功后模态展示 Hook 输出（M-02）
FAIL E27 有 Hook 输出时提交后对话框保持打开（M-02）
```

还原后恢复 `69 passed / exit=0`（§8.2）。

### 8.4 关联回归（修复未破坏既有能力）

| 套件 | 结果 | 关注点 |
|---|---|---|
| `stage3-12-13-test.mjs` | **45 passed / 0 failed** | `CommitEditor` 签名 UI 重构后（共享组件）签名开关/key 覆盖/配置提示、Hook 面板、推送预检仍通过 |
| `ui-framework-test.mjs` | **73 passed / 0 failed** | 设置对话框结构/搜索/Apply 与 A18 初值一致性 |
| `settings-general-test.mjs` | **47 passed / 0 failed** | `/settings/general` 往返、CSRF、config.toml 持久化 |
| `e2e-chain-test.mjs` | **9 passed / 0 failed** | UI 提交 → git log 真变、CSRF 全覆盖 |
| Rust 单测 | `commit_options_tests` 2 / `commit_author_tests` 4 | 组合校验与作者校验 |

### 8.5 门禁与预算

- `node scripts/agent-preflight.mjs --full` → **PASS（10/10）**。
- bundle 预算：`ModalCommitDialog.js` 12,027→14,322、`.css` 2,614→2,840、`index.js` +1,150（入口守卫与快捷键帮助），
  均为功能接线（Hook 面板 + 共享签名选项），按实测登记并在 `ci/quality-baseline.json` 的 `_comment` 说明；
  `node scripts/check-bundle-budget.mjs` → PASS。

## 9. 第二轮复核与修复（2026-11-12）

> 修复交付后按同一份报告再复核（重点：同一功能在 modal / non-modal 两个入口的接线一致性）。
> 第一轮 10 项全部确认落地；追加 2 项并修复，套件扩至 **72 项**。

| 审查项 | 问题 | 修复 | 断言 |
|---|---|---|---|
| M-11（P2） | `CommitEditor` 的另一使用方 `ChangesPanel`（non-modal 提交入口）未传 `signing-config`、未展示 Hook 结果/详情 | `ChangesPanel` 加载签名配置并传入；`handleCommit` 用 `normalizeError` 区分 `HOOK_*`（detail 弹窗）/`SIGNING_*`，成功/失败都渲染 `CommitHooksPanel` | `E15a`（签名提示非「签名配置未知」）、`E15b`（弹窗含 `TW-HOOK-BLOCKED`）、`E15b`（面板含 stderr） |
| M-12（P3） | `postCommit` 由 `showHookPanel`（含 signed）决定 → 签名-only 提交也停留；`committed` 事件为死声明 | 改判 `hooks.value.length > 0`；删除事件声明 | 代码审阅 + 既有 E7/E28（无 Hook 关闭、有 Hook 停留） |

### 9.1 3 连跑（第二轮最终构建，72 项）

| 轮次 | 结果 | 退出码 |
|---|---|---|
| #1 | `72 passed, 0 failed` | 0 |
| #2 | `72 passed, 0 failed` | 0 |
| #3 | `72 passed, 0 failed` | 0 |

### 9.2 受控实验（M-11 鉴别力）

剥离 `ChangesPanel` 的签名配置与 Hook 处理（恢复旧的「一句 toast」）后：`69 passed, 3 failed`，**exit=1**，变红项：

```
FAIL E15a 非模态工具窗展示真实签名配置（M-11）
FAIL E15b 工具窗 Hook 失败弹出可读原因（M-11）
FAIL E15b 工具窗展示 Hook stderr（M-11）
```

还原后恢复 `72 passed / exit=0`。

### 9.3 关联回归（第二轮）

| 套件 | 结果 | 关注点 |
|---|---|---|
| `stage3-r3-regressions-test.mjs` | **15 passed / 0 failed** | 工具窗提交/fixup/冲突 + Hook 失败摘要（本次改动直接相关） |
| `audit-ui-fix-test.mjs` | **33 passed / 0 failed** | Changes 工具窗真实内容、菜单/布局回归 |
| `stage3-12-13-test.mjs` | **45 passed / 0 failed** | 签名 UI（共享组件）与 Hook 输出面板 |
| `e2e-chain-test.mjs` | **9 passed / 0 failed** | UI 提交 → git log 真变（工具窗提交路径） |
| `agent-preflight --full` | **PASS（10/10）** | 门禁全绿 |
| bundle 预算 | PASS（index.js 1,421,918；`ModalCommitDialog` 14,316） | 工具窗接线 +1.3KB，按实测登记 |
