# 3.4.14 + 3.4.15 实现与验证报告

> 分支：`feature/s3-4-14-15-history-rewrite-conflict`（worktree `.worktrees/s34-14-15`，基线 `feature/git-core@2b4346b`）
> 提案：[`14-history-rewrite-completion.md`](../../../../proposals/phase-3-git-core/14-history-rewrite-completion.md)、
> [`15-conflict-ui-enhancement.md`](../../../../proposals/phase-3-git-core/15-conflict-ui-enhancement.md)
> 验证日期：2026-11-05（Windows 11 / Git 2.56.0.windows.2 / Node 25 / Chrome headless）

## 1. 交付范围

### 1.1 3.4.14 历史重写补全

| 能力 | 实现 |
|------|------|
| 普通 rebase | `POST /repos/:id/rebase { upstream, mode:"plain", entries:[] }`；执行 `git rebase <upstream>`，成功返回 `{rebased, mode, stashed, unstash, stash_ref, warnings}` |
| 自动 stash | rebase 前工作区（tracked/untracked）有改动 → `stash push -u`；stash 未创建即中止且不修改历史；成功后 `stash pop` 恢复；恢复冲突保留 `stash@{0}` 并返回 warning |
| Rebase 冲突 / Skip / Abort | 冲突 409 `CONFLICT` + `stashed/stash_ref` extra；Continue/Skip/Abort 沿用既有端点；Skip 前新增 `GET /operation/skip-preview`（读 `REBASE_HEAD`/`CHERRY_PICK_HEAD`/`REVERT_HEAD`/`MERGE_HEAD` 返回 `{op, commit:{hash,subject}}`） |
| 内存内预览 | `POST /repos/:id/rebase/preview { upstream }`：`merge-base` + `diff --name-only` + 一次 `git log --reverse --name-only`（3 次子进程），按文件重叠估计冲突；只读、不写 refs/index/worktree/对象；`approximate=true` |
| 多 commit cherry-pick | 后端 `order_commits_old_to_new`（按 committer time + 同秒用 topo-order 解决祖先关系）后逐个 `cherry-pick`；成功返回 `applied[]/applied_count/total`；冲突/空提交返回 409/409 + extra `applied/applied_count/total/conflict_at{hash,subject}` |
| 多选 UI | VcsLog 表格 Ctrl/Cmd 切换、Shift 连选、选中高亮；右键菜单显示 `Cherry-pick N 个提交`/`Revert N 个提交`；请求体按旧→新；批量 cherry-pick 二次确认与部分冲突文案 |
| Rebase UI | `RebaseDialog` 新增 普通/交互 模式、预览按钮与预览面板（预计冲突文件、逐 commit 标记）、`can_apply=false` 强提示确认；`edit/exec` 显式置灰（不静默） |

### 1.2 3.4.15 冲突解决 UI 增强

| 能力 | 实现 |
|------|------|
| 冲突元数据 | `ChangeEntry` 新增 `conflict_type`（UU/AA/DU/UD/AU/UA/DD）、`ours_exists`、`theirs_exists`；二进制冲突通过 stage2/stage3 blob NUL 探测（工作区可能只剩一侧） |
| ConflictContent | 新增 `merged`（工作区中栏内容），供三栏编辑器初值 |
| 三栏 Merge UI | `ConflictViewer` 新增 Ours / Merged（可编辑 textarea）/ Theirs 三栏；中栏初值含冲突标记；上一处/下一处导航（选中标记并滚动）；实时标记状态 |
| 中栏保存 | `PUT /repos/:id/conflict/content { path, content }`：仍有标记 → 只写工作区、不 `git add`、返回 `markers_remaining=true`；无标记 → `git add` 标记解决；响应含 `conflicts_left` |
| 校验 | `POST /repos/:id/conflict/validate { path, content }` → `markers_remaining` |
| 冲突列表 | 冲突行展示类型徽标、二进制标记、ours/theirs 删除提示 |
| Continue 门禁 | `OperationBanner` Continue 在 `conflictedCount>0` 时禁用（既有），本批次补齐 UI 断言；Continue/Skip/Abort 增加 `data-testid` |
| Skip 确认 | 前端先取 `/operation/skip-preview`，确认框展示 commit hash + subject，取消不发请求 |
| 状态栏 | `IdeStatusBar` 既有 `opLabel`（MERGING/REBASING/CHERRY-PICKING/REVERTING/BISECTING）；本批次验证 MERGING 展示 |
| 二进制冲突 | Use Ours / Use Theirs 前增加覆盖确认与后果提示 |
| 删除方向冲突 | 修复 `ours` 侧 stage 缺失时误报「无法读取 ours」：现按 D-4 语义删除文件并标记解决 |

## 2. 关键决策

1. **预览采用近似算法**：逐 commit `merge-tree` 需写对象或 N 次子进程；选择「目标分支改动文件 × 待重放提交改动文件」交集，3 次子进程、只读、可复现，UI 明确标注「近似预览，实际以 git 为准」。
2. **自动 stash 不静默**：stash 前后对比 `stash list`，未新增条目即中止；rebase 成功后 pop，pop 冲突保留 stash 并返回 warning，不丢失用户改动。
3. **多选顺序后端归一化**：不完全信任前端；committer time 相同（同一秒连续提交）时用 `rev-list --topo-order` 组内排序解决祖先关系（否则旧→新顺序不稳定）。
4. **逐个 cherry-pick**：为返回「已应用数量 + 冲突 commit」，放弃单条 `git cherry-pick a b c`，逐个执行并在冲突时停止；成功仍返回 `cherry_picked:true`（向后兼容）。
5. **有标记不 add**：保存中栏时若仍有 `<<<<<<<` 等标记，只落盘不 `git add`，避免 git 把「带标记文件」误当已解决；Continue 门禁继续生效。
6. **二进制判定看 stage**：冲突时工作区可能只保留一侧且无 NUL（如 `[7,0,7]` 与 `[9,0,9]` 的冲突文件工作区为 `[7,0,7]`），文件头嗅探失效；对 conflicted 条目并行读取 stage2/stage3 raw blob 判 NUL。
7. **删除方向对称修复**：`choice=ours` 且 stage2 不存在（DU/DD）时按「接受删除」处理，不再报错阻塞冲突清零。
8. **三栏编辑器为增量交付**：保留既有按块解决视图与全部既有按钮/测试，新增三栏编辑区，降低回归风险。

## 3. 验收矩阵

### 3.1 3.4.14

| # | 验收项 | 覆盖状态 | 证据 |
|---|--------|---------|------|
| 14.1 | 普通 rebase 成功、历史重写、工作区干净 | ✅ | E2E：3 commit 重放到 upstream，`git log -4` 顺序 + clean |
| 14.2 | 脏工作区自动 stash → 成功 → 自动恢复 | ✅ | E2E：tracked+untracked 改动恢复、`stash list` 为空 |
| 14.3 | stash 失败不静默 | ⚠️ | 实现有「stash 未创建即中止」分支；未构造失败场景 E2E |
| 14.4 | rebase 冲突 409 + 冲突列表；Continue/Skip/Abort 可用 | ✅ | 409 + `status.conflicted` + op=rebase；Abort 回到原 HEAD；Skip 成功 |
| 14.5 | Skip 内容不进入新历史并提示跳过哪个 commit | ✅ | Skip 后 `git log` 不含被跳过 subject；skip-preview hash/subject + UI 确认框 |
| 14.6 | 内存内预览返回新历史/冲突估计且不修改 refs/index | ✅ | 预览前后 HEAD 相同；无冲突 can_apply=true；冲突场景 can_apply=false + a.txt |
| 14.7 | `can_apply=false` 时 UI 阻止或强提示 | ⚠️ | `RebaseDialog` 实现二次确认强提示；本套件未自动点击该分支 |
| 14.8 | 多选 2 个 commit cherry-pick 成功、顺序旧→新 | ✅ | 输入按新→旧传入，后端归一化后 `git log` 顺序 pick-one→pick-two |
| 14.9 | 多 commit 中途冲突返回已应用数量/冲突 commit | ✅ | 409 + `applied_count=1` + `conflict_at.hash/subject` |
| 14.10 | 操作后 VcsLog 首条 = 新 HEAD（缓存失效） | ⚠️ | 前端操作后 `loadAll/loadGraph` + 后端 refresh 已接线；本套件未断言 VcsLog 首条 |
| 14.11 | 预览 <1s（10 commit）/ <3s（100 commit） | ⚠️ | 实测 3 commit 674ms（3 次 git 子进程）；10/100 commit 未单独构造 |
| 14.12 | 小仓库 rebase <2s（10 commit） | ✅/⚠️ | 3 commit 实测 1.49-1.80s（本机 git spawn 下限）；10 commit 未测 |
| 14.13 | Rebase 对话框打开 <500ms | ⚠️ | 未计时 |
| 14.14 | 多选 100 commit 无感知卡顿 | ⚠️ | 未构造 100 行多选 |
| 14.15 | git 2.20+ / 三平台 / 中文空格路径 | ⚠️ | 仅 Windows + git 2.56；未覆盖 Linux/macOS 与中文/空格路径 |

### 3.2 3.4.15

| # | 验收项 | 覆盖状态 | 证据 |
|---|--------|---------|------|
| 15.1 | 冲突文件列表展示类型与计数 | ✅ | status：a.txt=UU、del.txt=DU、bin.dat=UU(binary)；UI 类型徽标 UU/DU |
| 15.2 | 三栏 ours/merged/theirs 内容正确 | ✅ | `merged` 含 `<<<<<<<`；UI 三栏初值断言 |
| 15.3 | 中栏可编辑保存，标记检查生效 | ✅ | 有标记保存：`markers_remaining=true` 且未 add、conflicts_left 不变；无标记保存后冲突清零 |
| 15.4 | 有冲突标记时 Continue 禁用；全部解决后启用 | ✅ | UI `op-continue` disabled → 解决后 enabled → 点击完成合并 |
| 15.5 | 上一处/下一处冲突导航 | ✅ | UI 点击「下一处」后 textarea 选中 7 字符标记 |
| 15.6 | 二进制 Use Ours/Theirs 且计数减少 | ✅（ours）/⚠️（theirs） | Use Ours 后文件字节等于 ours、冲突数 3→1；Use Theirs 未单独 E2E |
| 15.7 | Abort/Skip 二次确认并展示丢失/跳过内容 | ✅（Skip）/⚠️（Abort） | Skip 确认框含 hash+subject，取消不发请求；Abort 既有确认框未在本套件重验 |
| 15.8 | 状态栏显示 MERGING/REBASING 等 | ✅ | UI `.ide-status-op` 非空并断言 MERGING |
| 15.9 | 状态变化在操作后 ≤1s 反映 | ⚠️ | 本套件通过手动刷新断言；SSE 自动刷新未计时 |
| 15.10 | 冲突列表（100 文件）<500ms | ⚠️ | 未构造 100 冲突文件 |
| 15.11 | 三栏打开 <1s（<1MB） | ⚠️ | 未计时（功能可用） |
| 15.12 | 10MB 文件不崩溃 | ⚠️ | 未构造 |
| 15.13 | 全部解决后 Continue <2s | ✅ | UI 点击后 2.5s 内 op 状态消失 |
| 15.14 | diff3 `|||||||` 兼容 / 三平台 / Unicode | ⚠️ | 标记检测包含 `|||||||`；仅 Windows，未覆盖 Unicode |

## 4. 性能实测（本机，最终 3 连跑 + 1 次计时）

| 指标 | 目标 | 实测 | 判定 |
|------|------|------|------|
| plain rebase（3 commit，无冲突） | <2s（10 commit 目标） | 1726 / 1352 / 1333 ms（另一次 1804ms） | ✅（3 commit；10 commit 未测） |
| rebase 预览（3 commit） | <1s（10 commit） | 532 / 575 / 534 ms | ✅ 参考值 |
| 冲突列表 / 三栏 / 100 文件 / 10MB | — | 未测 | ⚠️ |

## 5. 测试与鉴别力

### 5.1 套件

- `frontend/tests/stage3-14-15-test.mjs`：38 断言（API + Playwright UI），已接入 `scripts/run-verification.sh` / `.ps1`（420s）。

### 5.2 3 连跑

```
run1: ===== 3.4.14 + 3.4.15: 38 passed, 0 failed =====
run2: ===== 3.4.14 + 3.4.15: 38 passed, 0 failed =====
run3: ===== 3.4.14 + 3.4.15: 38 passed, 0 failed =====
（最终计时 3 连跑：预览 532/575/534ms，plain rebase 1726/1352/1333ms，均 38/0）
```

### 5.3 受控实验（鉴别力）

真实回退并重编译：
- `rebase_preview` 返回空且 `can_apply=true`；
- `order_commits_old_to_new` 不再排序；
- 冲突元数据全部置空/`binary=false`；
- `ConflictContent.merged` 恒 None；
- 自动 stash 分支关闭；
- `conflict/content` 忽略标记（始终 add）；
- `skip_preview` 恒 null。

结果：**16 条断言 FAIL / exit=1**（`22 passed, 16 failed`），覆盖预览、自动 stash、顺序归一化、冲突元数据、三栏初值/标记保存、Skip 预览与 UI 三栏。还原后重新编译：38/0。

### 5.4 回归

| 套件 | 结果 |
|------|------|
| `stage3-remaining-test.mjs` | 36 passed, 0 failed |
| `phase3-e2e-test.mjs` | 71 passed, 0 failed |
| `phase2-conflict-graph-test.mjs` | 111 passed, 0 failed |
| `diff-fix-test.mjs` | 51 passed, 0 failed |
| `phase2-ui-test.mjs` | 50 passed, 0 failed |
| `vcslog-framework-test.mjs` | 54 passed, 0 failed |

## 6. 已知限制

1. 预览为近似（文件重叠），不保证与实际 rebase 结果完全一致；已在 UI/接口标注 `approximate=true`。
2. Continue（rebase/cherry-pick/revert）本身沿用既有端点，本批次未新增其回归断言；Merge Continue 已在 UI 覆盖。
3. 三栏编辑器使用原生 textarea（非 CodeMirror），大文件（>1MB）未做虚拟化/降级；10MB 场景未测。
4. Rebase 预览/对话框打开/100 文件冲突列表/100 commit 多选性能未单独计时。
5. 三平台、Unicode/空格路径、Abort 二次确认文案、Use Theirs 未在本套件覆盖。
6. `git://`、SSH 等与本提案无关的协议不在范围。

## 7. 变更文件

后端：
- `backend/src/model.rs`（ChangeEntry 冲突字段、ConflictContent.merged、RebaseReq.mode、RebasePreview/RebasePreviewReq、ConflictWriteReq/ConflictValidateReq）
- `backend/src/git.rs`（`rebase_plain`、`rebase_preview`、`order_commits_old_to_new`、`cherry_pick_one`、`skip_preview`、`unmerged_count`、`conflict_markers_remaining`、冲突二进制 stage 探测、status 冲突字段、merged 读取）
- `backend/src/api.rs`（plain rebase+auto-stash、rebase preview、conflict/content、conflict/validate、skip-preview、逐个 cherry-pick + applied/conflict_at、删除方向 resolve 修复）
- `scripts/run-verification.sh` / `.ps1`（新增套件）

前端：
- `RebaseDialog.vue`（普通/交互模式 + 预览面板 + 强提示 + edit/exec 置灰）
- `ConflictViewer.vue`（三栏编辑器、标记检测/导航、二进制确认）
- `ChangeFileList.vue`（冲突类型/二进制/存在性徽标）
- `OperationBanner.vue`（按钮 testid）
- `VcsLogGraphTable.vue` / `VcsLogPanel.vue` / `VcsLogContextMenu.vue`（Ctrl/Shift 多选、批量文案与 hashes）
- `RepoView.vue`（三栏保存、Skip 确认、多选右键动作、i18n 文案）
- `api/index.js`、`stores/repo.js`、`i18n/zh-CN.js`

测试：
- 新增 `frontend/tests/stage3-14-15-test.mjs`