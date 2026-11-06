# R3 审计修复验证报告

> 审计报告：`audit/2026-11-06-R3-阶段3完成轮复审报告.md`
> 分支：`feature/r3-audit-fixes`（worktree `.worktrees/r3-fixes`，基线 `feature/git-core@118b236`）
> 验证日期：2026-11-06（Windows 11 / Git 2.56 / Node 25 / Chrome headless）

## 1. 关闭的问题

| 编号 | 级别 | 修复 | 证据 |
|---|---|---|---|
| J2 i18n 门禁红 | P1 | RepoView 19 处硬编码中文迁入 `r3.*` i18n key | `r2-i18n-check` **7/7 passed, 0 failed** |
| A1 工具窗提交丢弃选项 | P2 | `ChangesPanel.handleCommit` 全量透传 amend/sign/signoff/no_verify/signing_key/fixup | UI：勾 amend 提交后 commit 数不变、父提交不变 |
| A2 fixup 无 UI | P2 | `CommitEditor` 新增 Fixup 开关 + 目标（HEAD/最近提交） | UI：生成 `fixup! ` commit |
| A3 冲突误报“异常终止” | P2 | `stderr_detail` 仅在无退出码时附加提示；merge 冲突专用中文 | API：冲突消息不含“异常终止” |
| A4 应用摘要被改写 | P2 | 分类器只处理**以 git 标记开头**的 stderr；应用层摘要原样保留 | HTTP：hook 失败 `HOOK_FAILED` 不再变“文件不存在” |
| B1 annotated tag target | P3 | `for-each-ref` 增加 `%(*objectname:short)`，annotated 取 peel 后 commit | API：target == `tag^{commit}` |
| C1 push refs 非结构化 | P3 | `PushOutcome.ref_updates[{flag,from,to,summary}]` + API 字段 | API 断言新分支 push 返回 from/to |
| C2 PR 链接缺失 | P2 | remote 消息提取 `pull_request_links`（GitHub/GitLab/Gitea/Gitee） | Rust 单测 2 条含边界标点 |
| E1 工具窗冲突不进三栏 | P2 | ChangesPanel 冲突行 → drawer + `ConflictViewer`，复用同一 store/API | UI：drawer 内 `.conflict-viewer` |
| E2 冲突消息中英混排 | P3 | stash/pull/行级冲突改中文摘要（原始 stderr 保留在 detail） | 代码 + 既有冲突测试 |
| F1 stash 英文时间 | P3 | `%at` + `relative_time()` | API：日期中文，无 `ago/minute` |
| G2 文件历史英文时间 | P3 | `%at` + `relative_time()` | API：历史日期中文 |
| H2 工具窗 VcsLog 右键无消费者 | P2 | 动作下沉 `useVcsLogContextActions`，`VcsLogPanel` 内消费；编辑器/工具窗共用 | UI：工具窗 Create Branch 弹出输入框 |
| J1 无验收记录 | P1 | 新增 `2026-11-06-stage3-acceptance-matrix/verification.md`（3.4.3–3.4.11 逐项） | 文档 |
| J3 测试仅 API | P2 | 新增 `stage3-r3-regressions-test.mjs`（15 断言：4 条 UI + API） | 3 连跑 15/0 |
| J5 the project 版权头 | P2 | 10 个文件统一 `Heimdall Project / SPDX-License-Identifier: MIT` | `grep -rl "the project"` = 0 |
| K1 ahead/behind 陈旧文案 | P3 | 状态栏点击显示真实 upstream/ahead/behind | 代码 |
| K2 VcsLogPanel 注释 | P3 | 更新为 Panel 内消费 | 代码 |

### 已由后续批次关闭（本轮复核确认）

| 编号 | 证据 |
|---|---|
| D1 内存内 Rebase 预览 | 3.4.14 `POST /rebase/preview`（`stage3-14-15` 38/0） |
| G1 Editor Annotate | 3.4.16（`stage3-16-17` 30/0；1000 行 blame 263–279ms） |
| H1 子模块 Diff | 3.4.17（`stage3-16-17`） |
| I1 全局 gitignore | 3.4.19（`gitignore/global` + UI 选项） |
| I2 info-exclude worktree 路径 | 3.4.19 `worktree_gitdir` |
| B2 分支 last_* 空 | 3.4.20 `branches_all` 单次 `for-each-ref` |
| B3 分支重命名校验 | 已校验空/空白/`..`/前导 `-` |

## 2. 门禁与回归

| 门禁 | 结果 |
|---|---|
| `r2-i18n-check.mjs` | **7/7 passed, 0 failed**（修复前 6/7） |
| `stage3-r3-regressions-test.mjs` | **15 passed, 0 failed** ×3 连跑 |
| `stage3-remaining-test.mjs` | 36/0 |
| `phase3-e2e-test.mjs` | 71/0 |
| `git-log-integration-test.mjs` | 42/0 |
| `stage3-18-test.mjs` | 28/0（100k 索引） |
| `stage3-14-15-test.mjs` | 38/0 |
| Rust 单测（error/push links/log_index） | error 2、push link 1、log_index 7 通过 |

3 连跑：

```
run1: ===== R3 audit regressions: 15 passed, 0 failed =====
run2: ===== R3 audit regressions: 15 passed, 0 failed =====
run3: ===== R3 audit regressions: 15 passed, 0 failed =====
```

## 3. 受控实验（鉴别力）

真实回退 5 处接线并重编译前后端：
- ChangesPanel 只转发 message/description（A1）；
- CommitEditor emit `fixup: null`（A2）；
- 工具窗冲突分支禁用（E1）；
- VcsLogPanel 不消费右键动作（H2）；
- annotated tag 不 peel（B1）。

结果：**5 条断言 FAIL / exit=1**（A1、A2、H2、E1、B1）。还原后重编译 15/0。

> 说明：实验脚本在 H2/E1 失败时曾中断，已把等待改为“断言失败但继续”，确保一次实验覆盖后续 API 断言；A3/F1 的植入未生效（未计入上述 5 条），不虚报。

## 4. 举一反三（同类型缺陷扩散排查）

| 模式 | 排查范围 | 结果 |
|---|---|---|
| 两套 UI 路径语义分叉 | 工具窗 ChangesPanel vs RepoView；VcsLogPanel vs EditorPane | 提交选项、冲突入口、VcsLog 动作已统一/下沉 |
| 错误消息二次改写 | `AppError::user_message` 所有调用；hook/merge/stash/pull | 分类器仅处理 git 标记开头；冲突/暂存消息中文化 |
| 英文相对时间 | blame/stash/file history | blame 已中文；stash/history 改 epoch+`relative_time` |
| gitdir 路径解析 | gitignore get/put/add、stash、worktree、submodule | info-exclude 已统一 `worktree_gitdir` |
| 硬编码中文 | 9 个迁移文件全量扫描（静态守卫） | 0 处；CI 门禁转绿 |
| 版权头 | 全仓 `grep the project` | 0 处 |
| 陈旧注释/文案 | ahead/behind、VcsLogPanel、annotated tag | 已更新 |
| 测试只测 API | 新增 4 条 UI 断言（amend/fixup/冲突三栏/工具窗日志菜单） | 均有“剥离→变红”实验 |

## 5. 未关闭/限制

1. **J4 编译警告**：仍约 100+ 条（历史遗留未用导出/字段）；`snapshotLayout` 仍无生产消费者。本轮未做全量清理。
2. **C2 GCM/SSH passphrase**：PR 链接与 pre-push 已有；GCM 集成、真实 SSH passphrase prompt 未实现/验证，已在验收矩阵标为非目标/后续。
3. **E2 部分消息**：git 原始英文仍可能出现在 `detail`（用于排障），用户可见摘要已中文；未逐一翻译所有后端英文错误。
4. **跨平台/Unicode/64 位 SHA-256**：仅 Windows + SHA-1 仓库实测。
5. **性能**：A1/A2 等 UI 路径未单独做 <500ms 计时（沿用既有性能结论）。
6. J1 验收矩阵中 ⚠️ 项（GPG 真签、10MB 大文件、1000 文件 Stash、Unicode 等）仍需在发布前补齐或明确接受。

## 6. 变更文件

- 后端：`backend/src/git.rs`、`backend/src/error.rs`、`backend/src/api.rs`
- 前端：`CommitEditor.vue`、`ChangesPanel.vue`、`VcsLogPanel.vue`、`EditorPane.vue`、`RepoView.vue`、`App.vue`、`CommitEditor.vue`、`api/index.js`、`i18n/zh-CN.js`
- 新增：`frontend/src/composables/useVcsLogContextActions.js`、`frontend/tests/stage3-r3-regressions-test.mjs`
- 文档：`docs/comet/changes/2026-11-06-stage3-acceptance-matrix/verification.md`、本报告
- 脚本：`scripts/run-verification.sh/.ps1`（新增 240s 套件）
- 版权头：vcs-log 8 个组件 + settings/vcsLog store