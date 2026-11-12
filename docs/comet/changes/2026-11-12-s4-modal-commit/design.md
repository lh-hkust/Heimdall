# 3.5.3 Modal Commit 设计与决策记录

> 分支：`feature/modal-commit`（worktree `.worktrees/modal-commit`，基线 `feature/third-party@e1e8ad4`）
> 提案：[`phase-4-third-party/03-modal-commit.md`](../../../../proposals/phase-4-third-party/03-modal-commit.md)
> 上游依赖：3.4.3 提交工作流（已实现：`POST /api/repos/:id/commit` + checkin hook 链）、
> 3.1.1 配置中心化（`config.toml` + `GET/PUT /api/settings/general`）、3.2.1 UI 框架（Element Plus）

## 1. 目标回顾

把 Rebased 默认的「模态提交流」还原到 Heimdall：用户按 `Ctrl+K` 弹出**模态提交对话框**（变更列表 +
提交消息 + Commit Options + Amend/Author），提交完成后关闭对话框并给出通知；把 Settings →
Version Control 的 `git.non.modal.commit` 作为唯一开关，切换后立即生效（无需重启）。

与上游的差异（有意为之）：Heimdall 只有 Git 一个 VCS、没有 IntelliJ 的 Advanced Settings 框架、
没有代码分析/格式化引擎。这些差异在下述决策里逐条落地，而不是假装对齐。

## 2. 架构总览

```
┌──────────────────────────── 前端 (Vue 3 + Element Plus) ────────────────────────────┐
│ App.vue                                                                              │
│  ├─ keydown: Ctrl+K ──► openCommit() ──► settingsStore.commitMode                    │
│  │                              ├─ 'modal'     → <ModalCommitDialog>(defineAsyncComponent) │
│  │                              └─ 'non-modal' → tw.activate('changes') + 'heimdall:commit-focus' │
│  ├─ keydown: Ctrl+Shift+K ──► dispatchRepoAction('push')（复用 3.4.13 推送预检）      │
│  └─ Git 菜单「提交...」 ──► ctx.openCommit()（与快捷键同一入口）                      │
│                                                                                      │
│ stores/settings.js  nonModalCommit + commitMode getter  ←→  PUT/GET /settings/general│
│ components/ModalCommitDialog.vue   （按需 chunk：ModalCommitDialog.js/.css）           │
│ composables/useCommitMessageHistory.js （localStorage 环形 20 条 + repo.log subject） │
│ toolwindow/ChangesPanel.vue 监听 'heimdall:commit-focus' → 聚焦提交消息输入框          │
└──────────────────────────────────────────────────────────────────────────────────────┘
                                        │ 同一套提交 API（POST /repos/:id/commit）
┌───────────────────────────────────────▼──────────────────────────────────────────────┐
│ 后端                                                                                  │
│ config/mod.rs  AppConfig { git_non_modal_commit, modal_commit_first_run_done,         │
│                            provenance(serde skip) }                                    │
│                ensure_modal_commit_first_run_sync()  （启动期一次，读-改-写落盘）       │
│ state.rs       AppState.git_non_modal_commit: Arc<AtomicBool> + getter/setter         │
│ api.rs         GET/PUT /settings/general 增加 git_non_modal_commit（部分更新语义）      │
│ git.rs         CommitSpec.author → 校验 + `git commit --author=...`                   │
│ model.rs       CommitReq.author                                                       │
│ main.rs        启动顺序：ensure_modal_commit_first_run_sync() → AppConfig::load()     │
└──────────────────────────────────────────────────────────────────────────────────────┘
```

## 3. 提案 13 个决策问题的答案

> 提案 §4 只列问题要求会话确认。本轮为无人值守开发：按「与现有架构一致 / 不假装实现 /
> 可自动断言之」三条原则定值，记录于此供后续审阅推翻。

| # | 问题 | 决策 | 理由 |
|---|------|------|------|
| 1 | Commit Mode 抽象机制（扩展点 vs 枚举+开关） | **单布尔配置 + 前端 getter**，不做扩展点 | 只有 Git 一个 VCS，扩展点是没有第二个实现的抽象税。`settingsStore.commitMode` 是唯一读取点，禁止各入口自判布尔 |
| 2 | Modal 与 Non-Modal 的 UI 共用程度 | **共享数据源与提交 API，UI 独立** | 与上游一致（共用 checkin 链、UI 独立）。模态对话框复用 `repo` store / `repo.stage|unstage|commitChanges`，不复制提交语义；不强行复用 `CommitEditor` 的布局（模态需要两栏 + 文件勾选） |
| 3 | `VcsStartupActivity` 等价机制 | 启动期一次调用（`main` 中 `ensure_modal_commit_first_run_sync()`） | 只需一次，不引入通用「启动后任务」框架；失败不阻塞启动 |
| 4 | 跨项目设置广播 | 后端 `AtomicBool` 为真值，前端 store 单例投影，PUT 响应回写即"广播" | Heimdall 是单实例单窗口（127.0.0.1 + 单例互斥），不存在需要跨进程通知的第二个打开者；所有视图读同一 store |
| 5 | 模态 Dialog 形态 | Element Plus `el-dialog`（遮罩 + 860px + `ESC` 关闭 + `Ctrl/Cmd+Enter` 提交） | 标准交互且可被 Playwright 断言；**点击遮罩不关闭**（防误触丢失输入），与 IntelliJ 行为一致 |
| 6 | Commit Options 内容 | 仅 Git 原生能力：amend / GPG-SSH 签名 / sign-off / 跳过 hooks / fixup / Author | 格式化、代码分析、TODO 扫描需要分析引擎（阶段 1~3 未实现），**明确不假装提供**；UI 上给出说明文案 |
| 7 | 提交消息历史 | localStorage 环形 20 条 + `repo.log` 最近 subject，按首行去重合并 | 属于开发者本地输入痕迹，无需服务端持久化；避免为新表引入 IO/竞态 |
| 8 | 与 Advanced Settings 框架集成 | 不引入框架；设置项落在 Settings → **Version Control**（`git.non.modal.commit` 中文页内英文标签沿用现有页风格） | 项目没有 Advanced Settings；现有设置对话框即「分类树 + 页面」结构 |
| 9 | Mercurial / DVCS 抽象 | 不保留 | 仅支持 Git（项目定位） |
| 10 | 默认值 | `false`（模态），对齐 Rebased | 验收 5.1 |
| 11 | Advanced Setting 存储格式 | `config.toml` 字段 `git_non_modal_commit` / `modal_commit_first_run_done` | 与 3.2.4 配置中心化一致（TOML + 原子写 + 进程内读写锁） |
| 12 | 首次启动标记存储 | `config.toml` 布尔字段（跨项目共享一次性标记） | 无需新增文件；随配置一起备份/迁移 |
| 13 | Modal Commit 测试策略 | API + 浏览器 E2E（`frontend/tests/stage4-modal-commit-test.mjs`），提交结果一律断言 `git log`/`config.toml`，拒绝"响应自证" | 满足 `docs/verification-principles.md`：可断言、可重复、有鉴别力 |

## 4. 关键实现说明

### 4.1 首次启动同步（`ModalCommitToggler` 等价）

```rust
// config/mod.rs
if !self.modal_commit_first_run_done {
    if self.provenance.source == ConfigSource::ParseFailed { return false; } // 不回写坏配置
    if !self.provenance.modal_commit_explicit {                               // 尊重显式配置
        self.git_non_modal_commit = !LEGACY_COMMIT_FROM_LOCAL_CHANGES;        // true → false（模态）
    }
    self.modal_commit_first_run_done = true;
}
```

三个细节（都是真实缺陷的预防）：

1. **读-改-写路径不应用 `HEIMDALL_PORT`**：落盘走 `load_for_update_async()`，否则测试/临时端口会被
   写进用户 `config.toml`（项目已知缺陷模式，`settings-general-test` 有专门断言）。
2. **坏配置不回写**：`ConfigSource::ParseFailed` 时不落盘，避免把用户手工待修复的文件洗成默认值。
3. **显式配置优先**：`provenance.modal_commit_explicit` 由 `from_toml_str` 用 `toml::Value` 探测
   （一次解析，不重复读文件），用户显式写的值不会被首次同步覆盖。

### 4.2 设置 API 的部分更新语义

`PUT /settings/general` 沿用 `Option<T>` patch：只更新显式提供的字段。
新增 `git_non_modal_commit` 后，只传 `{ indexing }` 或 `{ store_project_settings_in_project_root }`
的旧客户端/旧测试**不会**重置模态开关（E2E C4 断言）。

### 4.3 文件勾选语义（模态对话框）

IntelliJ 的模态对话框允许勾选「本次提交哪些文件」。Heimdall 的提交模型是「已暂存」，
因此对话框在**提交前**把勾选差异转成 `stage`/`unstage` 增量（复用既有命令路径），
而不是新增 `git commit -- <paths>` 后端分支：

- 默认勾选 = 当前已暂存文件；
- 勾选未暂存/未跟踪文件 → 提交前 `stage`；
- 取消勾选已暂存文件 → 提交前 `unstage`；
- 有未解决冲突 → 提交按钮禁用并展示原因（后端也会 409 兜底）。

好处：只有一条提交路径（hooks/签名/amends 语义不重复实现），且行为可预测（取消对话框不改变暂存区）。

### 4.4 Author 覆盖（`git commit --author`）

- 后端 `git::validate_commit_author` 统一校验：非空、≤256、无控制字符、不以 `-` 开头、
  形如 `姓名 <邮箱>`（含 `@`、`>` 在末尾）。非法值在拼 argv **之前**失败，杜绝参数注入。
- `CommitSpec.author` 只在本次命令拼接 `--author=`，不写任何 git 配置。
- 前端做同规则预校验（只为一句话提示，最终以后端为准），断言落到 `git log --format='%an <%ae>'`。

### 4.5 性能

- 模态对话框是**按需 chunk**（`ModalCommitDialog.js` 12KB / `.css` 2.6KB），不进首屏；
  index.js 相对 base 仅 +4.8KB（i18n 文案 + store 映射 + 入口路由）。
- 设置真值在后端 `AtomicBool`，前端只在启动时拉一次、PUT 后回写，不做轮询。
- 对话框打开时强制刷新一次仓库状态（避免陈旧快照），之后复用 SSE 事件刷新。

## 5. 未实现 / 明确排除

| 项 | 状态 | 原因 |
|---|------|------|
| Commit Options：格式化代码 / 代码分析 / TODO 扫描 | ❌ 未实现 | Heimdall 无分析引擎（阶段 1~3 范围外）；UI 已注明，不假装可用 |
| Mercurial / 其他 DVCS 的 modal commit | ❌ 不在范围 | 仅 Git |
| 跨进程设置广播（多开浏览器窗口即时同步） | ❌ 未做 | 单实例单窗口架构；如需多窗口另立提案 |
| `--author` 旁的历史作者选择器（Author 下拉） | ⚠️ 手填 | 需求只要 Author 选项；自动补全需读取 `git shortlog`，成本与收益不匹配 |

## 6. 审查修复（2026-11-12）

> 审查报告：`heimdall-project/audit/2026-11-12-modal-commit-audit.md`（工作区外知识库，未入库）。
> 结论：提案 5.1/5.2/5.4/5.5 完整落地；5.3/5.6 存在「已实现未接线」与「懒挂载钩子不触发」共 10 项问题，
> 本轮的修复不改变既有决策，只补齐接线与一致性。

| ID | 问题 | 修复 |
|---|---|---|
| M-01 | 签名配置/`signing_key` 覆盖未接入模态 | 抽出 `CommitSigningOptions.vue`（`display: contents` 保持原布局），`CommitEditor` 与模态共用；模态打开时 `getSigningConfig()`，提交转发 `signing_key`；配置未知时给中性提示 |
| M-02 | Hook 结果在模态路径丢失 | 模态内置 `CommitHooksPanel`：成功且有 hooks → 保留对话框 + 「完成」按钮；失败 → 展示 `err.hooks` + `ElMessageBox(detail)`（复用 `repo.hookRejectedTitle`） |
| M-03 | amend 与 fixup 可同时提交 | 前端互斥 watch（与工具窗一致）+ 后端 `validate_commit_options()` 返回 400（`git --amend --fixup` 实测不报错、静默按 fixup 提交） |
| M-04 | `openChangesPanel` 死接线 | 删除 action context 中的废弃字段 |
| M-05 | 快捷键帮助/设置搜索未登记新入口 | 帮助新增 `Ctrl+K`/`Ctrl+Shift+K`；VCS 页 keywords 增加 `modal`/`模态`/`commit dialog` |
| M-06 | merge/rebase 进行中无语义 | 模态读取 `op_in_progress`：禁用提交 + 可见提示（与 `ChangesPanel`: `staged>0 && !opInProgress` 对齐） |
| M-07 | `committed` 事件只做重复刷新 | 删除事件与监听（`commitChanges` 内已 `loadAll`），少一轮 `/status` + `/diff/stat` |
| M-08 | 未使用 i18n key | 删除 `commitSuccess`/`pushAfterCommit`/`hookRejectedTitle`/`focusInToolWindow`/`optionSign` |
| M-09 | 弹层可叠加打开 | 设置/模态打开时忽略 `Ctrl+K`、`Ctrl+Shift+K` |
| M-10 | `v-if` 懒挂载下 `@open` 不触发 | 改用 `watch(modelValue, …, { immediate: true })`；默认勾选在 setup 阶段同步初始化，刷新返回仅在用户未操作时覆盖（identity guard）；补 `/status` 与默认勾选断言 |
| M-11 | non-modal 工具窗未接签名配置与 Hook 结果 | `ChangesPanel` 接入 `getSigningConfig()` + `CommitHooksPanel`，错误按 `HOOK_*`/`SIGNING_*` 分类（与 RepoView 同语义） |
| M-12 | `postCommit` 条件过宽 + 死事件 | 仅「存在 Hook 输出」才停留；删除未使用的 `committed` 事件声明 |

关键教训（与 R4 P0-2 `FolderPickerModal` 同类）：**懒挂载组件的初始化必须用 `onMounted`/`watch(immediate)`，
不能依赖 `el-dialog` 的 `@open`**。旧 E2E 只断言「文件列表有内容」，而页面级 `loadAll` 恰好已填充数据，
掩盖了「打开钩子未执行」——本轮补的 `E21a`（真实 `/status` 请求 + 默认勾选 + 按钮可用）才具备失败能力。
