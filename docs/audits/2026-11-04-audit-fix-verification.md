# 2026-11-04 审计缺陷修复 · 验证报告

> **基线**：`feature/git-core` @ `5dde071`，并先合入 `origin/main`（`1776c02`）。
> **修复分支**（均从 `1776c02` 拉出，已合入 `feature/git-core`）：
> - `feature/audit-fix-git-core`（阶段 3：3.4.1 / 3.4.2）
> - `feature/audit-fix-ui`（UI 框架 / 主题 / 菜单 / 工具窗口 / 状态栏）
> - `feature/audit-fix-i18n`（i18n / 错误体系 / 编辑器设置 / VcsLog 右键）
> - `feature/audit-fix-infra`（阶段 0 基础设施 / VCS 接线 / BOM-CRLF / SSE）
> - `feature/audit-fix-integration`（合并 + 跨分支一致性修复 + 本报告）
> **审计来源**：`<local-workspace>\知识管理\ai-coding\heimdall-project\audit\2026-11-04-*`（01–07 及总览，共 148 条，去重 ≈120）。
> **日期**：2026-11-04。

---

## 0. 结论摘要

| 维度 | 结果 |
|---|---|
| 阶段 3（3.4.1 + 3.4.2）P1 | **7/7 修复**（G-01、G-02、L-01、L-02、L-03、L-04、L-05） |
| 用户 4 条反馈 | 3 条闭环（暗色主题 / 底部栏可达 / 菜单与工具窗口）、1 条大幅推进（i18n 目录 + 错误码链路，覆盖率 25%） |
| 新增/强化验收 | 新增 2 套 E2E（33 + 25 断言）、后端新增 40+ 单测/集成断言；4+2 个受控实验有“回退→变红→还原”证据 |
| 本批未覆盖 | 以“新增能力/新提案”为主的项（持久化 Log 索引、分支比较、Frame Capability、Find Action/Keymap、Shelf 等），见 §4 裁决 |

**诚实声明**：本批不是“148 条全清”。修复集中在 P1 与用户可感知缺陷、以及能让后续阶段不再返工的机制层（错误码、事件通道、进程基座、配置目录）。剩余项按 §4 的裁决分为「新建提案承接」「显式放弃」「后续 change」，没有把 blocked 项写成 passed。

---

## 1. 修复矩阵（按审计报告）

### 1.1 报告 06：阶段 3（3.4.1 / 3.4.2）

| 编号 | 状态 | 证据 / 说明 |
|---|---|---|
| G-01 时间列回归 | **fixed** | `LogCommitEntry.author_time` 保留；`date`/`relative_date` 统一走 `git_cmd::relative_time`；单测断言含“天/前”且非纯数字 |
| G-02 `%B` 含 `0x1E` 使整页 500 | **fixed** | 格式串改为 `git log -z` 的 NUL 记录分隔（NUL 不可能出现在 commit object），按 12 字段分块；坏记录 `warn!` + 跳过，不再终止整页 |
| G-03 stderr 被丢弃 | **fixed** | `spawn_log_stream` stderr→piped，EOF 后 `wait()` 取退出码；空仓库仍返回空，其它非 0 分类为 `ChildFailed` |
| G-04 `submodule add` 凭证入日志 | **fixed** | `run_utf8_with_sensitive(..., &[4])`；全仓 sweep 仅此一处残留 |
| G-05 spawn 基座分裂 | **fixed（本批补完）** | 新增 `process/spawn.rs`；ASKPASS/env 收敛为 `git_env_pairs()`（5 份→1 份）；`CREATE_NO_WINDOW` 字面量副本清零（api.rs / main.rs 由集成分支收口） |
| G-06 `Drop` 不 reap | **fixed** | `start_kill` + 专用 reaper `timeout(3s, wait)`；单测可观测 reap；验收文案同步 |
| G-07 并发 4 vs 提案 10 | **fixed** | 默认 permit 4→8 + `with_permits` 可配置；brief Source coverage 补 §5.2 |
| G-08 读路径未分类 / 日志无错误码 | **partial** | blame/rev-list/worktree-list/log-search 4 处已接 `classify_git_error`；INFO 日志 `error_code` 未加（`process/executor.rs` 非该修复员所有权，留待 executor 变更） |
| G-09 A17 30s 文案残留 | **fixed** | verification.md + comet-state.yaml 同步 15s；spec 补 `LogStream(30s)` 档 |
| G-10 “48 passed”口径失真 | **fixed** | 改为“22 集成 + 29 src 单测”；受控实验写入 verification |
| L-01 分页 1000 死路 | **fixed** | `LogDataRequirements.page` 贯通 → `--skip=(page-1)*per_page`；api 取 `per_page+1` 计算 `has_more`；超上限显式 `truncated` |
| L-02 argv 32767 上限 | **fixed** | `read_metadata` 改 `--no-walk=unsorted --stdin`（一次进程），老 git 降级 `chunk_hashes`（≤150/批）；1200 hash 单测 |
| L-03 metadata 静默丢 commit | **fixed** | 统一解析器 + `warn!` + `metadata_parse_failures` 计数随响应可见 |
| L-04 三份 11 字段解析 | **fixed** | 收敛到 `git_log_parser`；删 `parse_decoration` 死代码；`to_metadata` 真正接线 |
| L-05 `read_all_hashes` 不可达 | **fixed（显式 non-goal）** | 响应 `read_all_hashes_status="not_implemented"`；E2E 断言改名并校验该字段（不再假装可用） |
| L-06 annotated tag N+1 | **fixed** | `for-each-ref` 增 `%(*objectname)`；refs 1s TTL + HEAD/packed-refs mtime 缓存 |
| L-07 错误契约分叉 / stderr 泄漏 | **fixed** | 超时→504 `GIT_TIMEOUT`；URL userinfo 脱敏；stderr 原文只进 ERROR 日志 `detail` |
| L-08 过滤参数注入 | **fixed** | branch 规范化为 `refs/*`；`--grep=`/`--author=` 单 token；末尾 `--`；单测断言无 `--output=` 用户值 |
| L-09 commit hash 未校验 | **fixed** | `validate_commit_ref` 统一 4 个端点；短 hash → 400 |
| L-10 行内签名 | **partial** | 后端格式串 `%G?` + `signature` 字段随行返回（零额外子进程）；前端行内徽章未做（详情面板已有） |
| L-11 性能验收“假装通过” | **fixed（文档）** | A2 测试改名（20 条夹具）；A3/A19/A29 改 blocked/需人工验收 |
| L-12 恒真测试 | **fixed** | `classify_refname` 生产/测试共用；删除恒真增量过滤测试 |
| L-13 indexer 假流式 | **fixed** | 文档改“非流式（后置）”；删死导入 |
| L-14 / L-15 / L-16 | **deferred** | 死字段、无效 `parent`、请求级复用：低风险清理，列入后续 change（见 §4） |

### 1.2 报告 01：UI 框架与桌面交互

| 项 | 状态 | 证据 |
|---|---|---|
| R2 暗色主题（P1） | **fixed** | `apply()` 同时写 `data-theme` + `html.dark`；`bootstrapTheme()` 首帧前同步；Diff 色板按主题分档 |
| 底部 stripe 8×28px（P1） | **fixed** | 显式网格；底部 stripe 整行、贴底、可拖动、高度可调 |
| `changes` 工具窗空壳（P1） | **fixed** | 新增 `toolwindow/ChangesPanel.vue`（复用 ChangeFileList + CommitEditor + OperationBanner），打开即强制刷新状态 |
| R1 菜单无 Action（P1） | **fixed** | 新增 `actions/registry.js` + `definitions.js`；未实现项给「尚未实现」反馈、禁用项给原因；子项 `.stop` 修“关不掉”；接线 Clone/Exit/About/Undo/Redo；新增 Git 菜单；快捷键与实现一致 |
| R3 工具窗口能力（P1） | **partial** | 已做：底部/右栏 resizer、右键菜单（隐藏/移动/浮动占位）、View 子菜单勾选、Alt+1..9、双击最大化、布局持久化；**浮动/拆分**仍后置（提案 §7.2 已声明降级） |
| 状态栏纯静态（P2） | **fixed** | 5 项可点击（复制分支/切换行尾/编码/操作状态），仓库状态机 MERGING/REBASING/… |
| R5 设置三真值源（P1） | **partial** | 启动 `initFromBackend`；Cancel 不再回滚后端型设置；主题仍有 settings/theme 双来源（见 §4） |
| F1-01 窗口边界写而不读 | **N/A（方案 a）** | Web 页签形态无窗口 API；端点语义改为 UI 状态合并持久化，文档明确 non-goal |
| R4 两套 UI 并存 | **partial** | 保留 RepoView 作兼容视图（既有 E2E 依赖），未整体收编；列入后续结构治理 |

### 1.3 报告 02：国际化 / 错误体系

| 项 | 状态 | 证据 |
|---|---|---|
| M-01 无消息目录 | **partial** | 新增 `frontend/src/i18n/`（249 key，零依赖）；已迁移错误层、设置页、Welcome、ProjectList、TagDialog、编辑器、RepoView 部分；覆盖率约 25%，文案逐字未改 |
| M-02 错误码被丢弃 | **fixed** | `api/error.js` 归一化 `{code,message,detail,kind}`；已知 code 走目录、未知回退 message；调用层单点 toast 消除 double toast |
| M-03 未锁 `LC_ALL=C` | **fixed（集成分支补）** | `GIT_ENV_SETS` 增加 `LC_ALL/LANG/LANGUAGE=C`；单测 `git_env_locks_c_locale` |
| M-04 stderr 原文直通 UI | **fixed** | 后端 `message` 只放稳定摘要，stderr 进 `detail`；前端 message 脱敏绝对路径/URL userinfo |
| M-05 double toast | **fixed** | 请求层不再 toast；`reportError` 防重复 |
| M-06 45 个 E2E 依赖中文文案 | **partial** | 新套件用 `data-testid`/CSS 选择器；既有套件未改（清单见 i18n 报告） |
| M-07 Element Plus locale 写死 | **deferred** | 单语言项目，随阶段 5 多语言一并处理 |
| M-08 日期格式化无集中点 | **partial** | git 相对时间已统一；UI 其余时间格式未集中 |
| M-09 术语不统一 | **deferred** | 需产品文案裁决，避免破坏既有 E2E |

### 1.4 报告 03：阶段 0 基础设施

| 项 | 状态 | 证据 |
|---|---|---|
| §1 配置/状态目录分裂（P1） | **fixed** | `HeimdallDirs` 单点派生（ui-config/view-states/diff-cache/locks/logs/projects.json）；`grep join(".heimdall")` 仅剩 config/mod.rs；单测 + 实机隔离验证 |
| §2 未锁 locale（P1） | **fixed** | 见 M-03 |
| §3 超时不杀进程树（P1） | **fixed** | Win `taskkill /T /F /PID`（无窗口）；Unix 进程组；reap ≤3s；孙进程集成测试 |
| §4 输出无上限（P2） | **fixed** | `read_capped`：stdout 32MB / stderr 256KB，截断标记 + 继续排空防死锁 |
| §5 并发 4 硬编码（P2） | **fixed** | 默认 8 + 可配置 |
| §6 窗口边界写而不读（P2） | **N/A** | 同 F1-01 |
| §7 无事件出口（P2） | **fixed** | `GET /api/events` SSE + `/api/events/seq`；`ChangesPanel` 订阅并去抖刷新；SSE 不可用回退 5s 轮询 |
| §8 错误日志含 stderr 原文（P2） | **fixed** | `detail` 保留但脱敏；用户 message 不含 stderr |
| §9 keyring 静默降级（P3） | **deferred** | 需产品决策（是否显式提示） |

### 1.5 报告 04：阶段 1 平台核心（本批触及项）

| 项 | 状态 |
|---|---|
| F1-02 Frame Capability | **deferred**（需单独立项；验收 A21 已标注为“无项目时工具窗未注册”的如实描述） |
| F1-03 停靠/浮动/拆分 | **partial**（同 R3） |
| F1-04 Changes 空壳 | **fixed** |
| F2-01 编辑器硬编码暗色 | **fixed**（Compartment 化，随主题切换） |
| F3-01 / F3-02 编辑器设置不生效 | **fixed**（字号/行号/软换行 Compartment） |
| F3-03 索引开关不可达 | **fixed**（SettingsDialog 新增“文件索引”页） |
| F3-06 凭证管理不可达 | **fixed**（SettingsDialog 新增“凭证管理”页） |
| F4-01 项目树拖拽/剪切/复制/粘贴 | **deferred**（独立交互改造） |
| F4-02 文件变更不自动刷新 | **fixed**（SSE + 面板去抖刷新 + 保存后强制刷新） |
| F5-02 Reopen last projects 死控件 | **fixed**（`App.vue::reopenLastProject` 接线） |
| F6-01 保存丢 BOM / CRLF 改写 | **fixed**（`bom`/`eol` 元数据往返；显式切换才转换） |
| F8-01 配置中心化仅路径 | **deferred**（`.idea` 等价配置读写需独立提案） |
| F9-01 归档验收失真 | **partial**（本批涉及的 change 已按代码对齐；历史归档未全量重判） |

### 1.6 报告 05：阶段 2 VCS 平台（本批触及项）

| 项 | 状态 |
|---|---|
| F2-01 Changes 面板 | **fixed** |
| F2-02 状态栏仓库状态机 / ahead-behind | **partial**（状态机已显示；ahead/behind 后端无字段，展示位 + 明确反馈） |
| F2-03 多 Git root 发现 | **fixed（发现层，深度≤3 有界递归）/ partial（性能夹具未做）** |
| F2-07 变更不回传 UI | **fixed** |
| F2-08 多仓库 LocalChangeList 覆盖 | **fixed**（循环外聚合；`Change.repo_id/root`） |
| F2-09 子模块路径无仓库前缀 | **fixed**（按 root 分桶，不破坏 `git show HEAD:<path>` 语义） |
| F2-12 ③ 行级暂存 CRLF | **fixed**（按 index/HEAD blob 归一化；真实 `autocrlf=true` 测试） |
| F2-18 VcsLog 右键 9 动作 | **fixed（5 个接线 + 4 个显式“尚未实现”反馈，不静默）** |
| F2-13 Compare with Branch / F2-14 Annotate Diff / F2-19 持久化索引 / F2-20 多 root Log / F2-21 Tab 恢复 | **deferred**（新能力，见 §4） |
| F2-04/05/06/10/11/15/16/17 | **deferred / 部分文档化**（性能重构、异常路径，未在本批改） |

### 1.7 报告 07：原项目拆解遗漏（16 项裁决）

> 原则：遗漏项多为“新能力”，不适合塞进缺陷修复分支；这里给出**裁决**，并在 §4 建议承接 change，避免继续“无主”。

| 编号 | 项 | 裁决 | 理由 / 承接建议 |
|---|---|---|---|
| C-01 | Changes 视图无提案所有者 | **本批最小接线 + 需补提案** | 已把真实变更列表接入工具窗；完整暂存面板（树形分组/工具栏/右键）建议 **3.4.3a** |
| C-02 | 通知/进度/后台任务缺失 | **部分（错误通知单点化）+ 需补提案** | 统一 toast 入口已建立；进度/可取消任务建议 **3.2.5** |
| C-03 | Clone 无提案归属 | **入口已接通；规格待补** | File→Clone 已接线；浅克隆/递归/进度并入 **3.4.5** |
| C-04 | 对话框基座 | **未做，需提案** | 11 个手写 `el-dialog`，建议 **3.2.1 补充“对话框与危险操作确认规范”** |
| C-05 | Reset/Revert/Uncommit/Rollback 无主 | **接线已覆盖 Reset/Revert；验收基线待补** | 建议 **3.4.6a** 明确五模式语义与 hard reset 高危确认 |
| C-06 | Git Console | **未做** | 建议复用本批 SSE 通道，在 3.4.1 事件流上补前端 Console 面板 |
| C-07 | ahead/behind / 状态栏 Widget | **部分（状态机 + 展示位）** | 后端补 ahead/behind 字段后接线，归 **3.3.1** |
| C-08 | Compare with Branch | **未做** | 明确归 **3.4.10** 新增“引用比较”节（不再踢皮球） |
| C-09 | Find Action / Keymap | **Action 注册表已建立；命令面板未做** | 注册表是前提；Find Action 建议 **3.2.1**，Keymap 后置 |
| C-10 | Changelist | **不做（保持默认 changelist）** | 与 Tasks 集成前再裁决，避免过度设计 |
| C-11 | Patch / Shelf | **Patch 承接、Shelf 显式放弃** | Shelf 与 Stash 重叠；Patch 归 **3.4.10** |
| C-12 | `--no-verify` | **未做** | 随 **3.4.3** 提交工作流补“Skip hooks + hook 输出回显” |
| C-13 | Worktree 三处矛盾 | **文档裁决** | 已实现的 CRUD 应纳入验收；prune 明确放弃或单列；建议修订 followup 提案并纳入索引 |
| C-14 | `.gitattributes` / CRLF 提示 | **机制层已修（BOM/CRLF/行级暂存）；UI 提示后置** | 解析 `.gitattributes` 显式放弃（git 自身已处理） |
| C-15 | Commit Template | **判为非特性** | `git commit` 自读 `commit.template`；LFS/Sparse checkout 同样显式标注放弃 |
| — | 8 组越位实现 | **本批补验收基线（部分）** | reset/revert/worktree/submodule/remote/clone/search/compare 中，Reset/Revert/Clone/Submodule 已有测试与接线；其余建议“越位实现验收补录”change |

---

## 2. 验收真实性

### 2.1 构建

```bash
cd frontend && VITE_E2E=1 npm run build   # 必须先于后端（rust-embed 内嵌 dist）
cargo build --release --manifest-path backend/Cargo.toml
```

### 2.2 后端测试（最终合并态）

| 套件 | 结果 |
|---|---|
| `cargo test`（backend bin 单测） | **457 passed / 0 failed** |
| `cargo test`（集成测试） | **62 passed / 0 failed** |
| `cargo test`（workspace crate） | **68 passed / 0 failed** |

### 2.3 新增 E2E（各 3 连跑，结果序列一致）

| 套件 | 断言数 | 连跑结果 |
|---|---|---|
| `frontend/tests/audit-ui-fix-test.mjs` | 33 | 33/0 ×3（exit=0） |
| `frontend/tests/audit-i18n-fix-test.mjs` | 25 | 25/0 ×3（exit=0） |

两套已登记进 `scripts/run-verification.sh` / `.ps1`，由全量入口统一执行。

### 2.4 受控实验（回退 → 变红 → 还原）

| # | 植入缺陷 | 观察结果 | 结论 |
|---|---|---|---|
| 1 | `relative_time(author_time)` → `author_time.to_string()` | 2 条断言 FAILED | G-01 断言有鉴别力 |
| 2 | NUL 分块 → `'\x1e'` 切分 | 1 条 FAILED（两条记录只剩 1 条） | G-02 断言有鉴别力 |
| 3 | `GitStream::drop` → `start_kill + try_wait` | `test_drop_reaps_child_within_3s` FAILED（7.1s 未 reap） | G-06 断言有鉴别力 |
| 4 | `page_skip` 恒返回 0 | `test_page_skip` FAILED | L-01 断言有鉴别力 |
| 5 | 剥离 EditorPane 字号 Compartment dispatch | 22 passed / 1 failed，exit=1 | 编辑器设置断言有鉴别力 |
| 6 | 剥离 `ChangesPanel.startChangeEvents()` | 32 passed / **1 failed**（`E4 dom=true net=false`），exit=1；还原后 33/0 ×3 | SSE 自动刷新断言有鉴别力 |
| 7 | 删除 `GIT_ENV_SETS` 的 `LC_ALL/LANG/LANGUAGE` | `git_env_locks_c_locale` FAILED | M-03 断言有鉴别力（见 §8 记录） |

> 注：#6 的初版断言只看 DOM 文本，回退后仍为绿——因此改为「DOM 出现新文件 **且** 写入后确有 `/status` 请求」，才具备鉴别力。这正是本项目反复强调的“断言必须有失败能力”。

### 2.5 全量回归

见 §8（`bash scripts/run-verification.sh` 结果）。

---

## 3. 关键架构改动（超出单点修复的部分）

1. **Action 注册表**（`frontend/src/actions/`）：菜单/右键/快捷键的统一入口，未实现动作不再静默。
2. **错误契约**（`backend/src/error.rs` + `frontend/src/api/error.js`）：`code` 稳定、`message` 用户文案、`detail` 排障信息，三层分离。
3. **事件通道**（`GET /api/events` SSE + `change_seq`）：首个“后端变化 → 前端刷新”的真实通道。
4. **进程基座**（`backend/src/process/spawn.rs` + `git_executor::git_env_pairs`）：`CREATE_NO_WINDOW`/kill_on_drop/env/ASKPASS 单点化。
5. **配置目录单点派生**（`HeimdallDirs`）：测试隔离真正生效。
6. **日志解析单点化**（`git_log_parser`）：消除三份分叉实现，NUL 记录分隔彻底解决 `%B` 边界问题。

---

## 4. 已知残留与后续建议

| 编号 | 残留 | 原因 | 建议 |
|---|---|---|---|
| R-1 | 主题双真值（settings.theme vs theme store） | `stores/settings.js` 不在本批所有权内 | 统一以 settings 为真值，theme store 作运行时投影 |
| R-2 | i18n 覆盖率 25%，RepoView 仍有 165 处中文 | 迁移工作量 + 既有 E2E 文案耦合 | 先补 `data-testid`，再分批迁移（不改变文案） |
| R-3 | G-08 INFO 日志 `error_code` | `process/executor.rs` 未纳入本批 | 与进程执行变更一并补 |
| R-4 | L-10 行内签名徽章 | 前端视觉改动 | 小改动，随下次 UI 批次 |
| R-5 | F1-02 Frame Capability / F8-01 配置中心化 | 需独立设计 | 各自立项，不要塞进缺陷修复 |
| R-6 | 浮动/拆分工具窗口 | 提案 §7.2 已声明降级 | 明确验收为后置，避免再记 passed |
| R-7 | 多 root 性能夹具（10+ 仓库 <500ms） | 本批只做发现层 | 单独性能 change |
| R-8 | 持久化 Log 索引（3.3.4-b/c/d） | 从未立项 | 先立项再实现，避免“内存缓存冒充持久化” |
| R-9 | 存量归档验收未全量重判 | 范围过大 | 建议“越位实现验收补录”专项 |

---

## 5. 复现命令

```bash
# 后端
cargo test --manifest-path backend/Cargo.toml

# 新增 E2E（需先构建 dist + release 二进制）
cd frontend && VITE_E2E=1 npm run build && cd ..
touch backend/src/main.rs && cargo build --release --manifest-path backend/Cargo.toml
cd frontend && HEIMDALL_PORT=2652 node tests/audit-i18n-fix-test.mjs   # 需外部后端
cd frontend && node tests/audit-ui-fix-test.mjs                       # 自带 2682 后端

# 全量
bash scripts/run-verification.sh
```

---

## 6. 提交清单

- `feature/audit-fix-git-core`：`910c922`（代码+测试）、`ec33b80`（验收文档）
- `feature/audit-fix-ui`：`903914a`（暗色桥接）、`8a72356`（网格/Action/工具窗）、`954c443`（E2E）
- `feature/audit-fix-i18n`：`72d5470`、`972f801`、`a5471ad`、`9ab8af9`、`77fbcba`、`18686ba`
- `feature/audit-fix-infra`：`955f6bc`、`8570de3`、`d3044f4`、`ae65c27`、`e44d544`、`f105d1b`
- `feature/audit-fix-integration`：合并提交 + 一致性修复（`e696e21` 及后续）

---

## 8. 全量回归（`scripts/run-verification.sh`）与逐套件复验

### 8.1 首轮全量（合并后首跑，暴露 12 个红项）

首轮结果：**33 个套件中 12 个失败**。逐项定位后分三类：

| 类别 | 套件 | 根因 | 处置 |
|---|---|---|---|
| 本批引入 / 暴露 | `phase2-line-staging`（4 断言） | diff 缓存 key 只含工作区指纹，行级暂存只改 index → 暂存后仍返回“暂存前”的未暂存 diff | **已修**：fingerprint 对 unstaged 也纳入 index blob sha（`diff/manager.rs`）；复验 66/0 |
| 本批引入 / 暴露 | `comprehensive-harness` A14（929–1400ms） | 状态热路径重复跑 ChangeProvider + 3 个 git 子进程 | **已优化**：`?include_changes` 默认关闭 + 分支/gitdir 改纯文件读取（status 270→110ms）；A14 1834→659ms，但**仍 > 500ms 目标**（见 §8.3） |
| 本批引入 / 暴露 | `vcslog-framework` VL-03/04、VL-11 | 旧断言假设“Mock 无数据 → 404”；真实 provider 已返回 200；未知 40-hex commit 被分类成 422 REPO_CORRUPT | **已修**：测试断言改为校验响应体；`map_commit_read_error` 将 bad object 降级为 404；复验 54/0 |
| 本批引入 / 暴露 | `clone-test`（退出码） | Node 25/libuv：`fetch` keep-alive 句柄关闭中调用 `process.exit` 触发断言 | **已修**（测试侧延时退出）；复验 2/0 |
| 本批引入 / 暴露 | `phase3-e2e` | 临时目录清理 EPERM（Windows 句柄） | **已修**（`maxRetries/retryDelay` + 失败告警）；复验 71/0 |
| 测试与产品契约漂移 | `coverage-gap` S6、`ui-framework-a33` 2 条 | `.el-dialog` 多实例 strict 模式；文案迁入 i18n 目录后静态 grep 失效 | **已修**（按标题定位；静态检查同时校验 i18n key + 目录原文）；复验 66/0、23/0 |
| 本批引入 / 暴露 | `phase3-ui-smoke`（`.repo-view` 超时） | App 不消费 `#/repo/<id>` 深链 | **已修**：`syncProjectFromHash()` + `hashchange` 监听；复验 17/0 |
| 本批引入 / 暴露 | `git4idea-cmd-test`（超时） | A10 用 200 个真实 commit 做夹具，Windows 上 >180s | **已修**（runner 超时 180→360s）；复验 49/0 |

### 8.2 复验结果（最终构建）

| 套件 | 结果 |
|---|---|
| `phase2-line-staging-test` | 66 passed / 0 failed |
| `comprehensive-harness` | 81 passed / 1 failed（仅 A14 阈值，见 §8.3） |
| `coverage-gap-test` | 66 passed / 0 failed |
| `vcslog-framework-test` | 54 passed / 0 failed |
| `git4idea-cmd-test` | 49 passed / 0 failed |
| `ui-framework-a33-check` | 23 passed / 0 failed |
| `phase3-ui-smoke-test` | 17 passed / 0 failed |
| `phase3-e2e-test` | 71 passed / 0 failed |
| `clone-test` | 2 passed / 0 failed |
| `audit-ui-fix-test` | 33 passed / 0 failed ×3 |
| `audit-i18n-fix-test` | 25 passed / 0 failed ×3 |

### 8.3 基线 A/B 与仍未通过的项（如实声明）

| 套件 | 基线（5dde071 二进制） | 本批 | 结论 |
|---|---|---|---|
| `comprehensive-harness` A14 | **1834ms**（78 passed / 4 failed） | **659ms**（81 passed / 1 failed） | 性能提升 64%，但仍超 500ms；A14 是**遗留性能债**，非本批回归。剩余耗时在前端（点击+渲染），后端已降到 ~110ms |
| `tray-smoke-test` | **21 passed / 2 failed**（A4b 内存、A4c shutdown 10s） | 同样 21/2 | **基线同样失败**，非本批回归；属托盘/退出机制遗留 |
| `port-fallback-test` | exit=1（A2a 阶段即失败） | exit=1 | **基线同样失败**，环境敏感（端口占用/代理），非本批回归 |
| `blocked-harness` | 未测 | `timeout 600s` 未完成，人工终止 | 该套件在本机 >10min 不结束；未作为通过项，标注 blocked |
| `phase3-ui-smoke-test` | exit=1（`.repo-view` 超时） | 17/0 | 本批修复深链后转绿 |

> 因此 `run-verification.sh` 目前仍非全绿：红项为 `comprehensive-harness`（A14 单一阈值）、`tray-smoke-test`、`port-fallback-test`、`blocked-harness`，均已在 §8.3 给出基线对照或 blocked 标注，未用“放宽断言”掩盖。