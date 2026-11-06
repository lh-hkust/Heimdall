# 阶段 3（3.4.3–3.4.11）验收矩阵

> 目的：关闭 R3 审计 J1「9 份提案没有 change 级验收记录」。
> 口径：✅ 已实现并有自动化/实测证据；⚠️ 部分（说明缺口）；❌ 未实现；「非目标」为明确不做。
> 证据来源：各专项 change 的 `docs/comet/changes/*/verification.md`、`frontend/tests/stage3-*.mjs`、
> R3 审计实测（API/UI）与 R3 修复批次 `stage3-r3-regressions-test.mjs`。
> 更新：2026-11-06（R3 审计修复后）。

## 3.4.3 提交工作流

| 验收项 | 状态 | 说明/证据 |
|---|---|---|
| Commit 对话框显示变更列表 | ✅ | `RepoView` / 工具窗 `ChangesPanel` 共用 `ChangeFileList` |
| 暂存/取消暂存 | ✅ | `stage3-remaining` API + UI |
| 提交成功/空消息拦截 | ✅ | API 400；`stage3-r3-regressions` 工具窗提交路径 |
| Pre-check 链失败中止 | ✅ | `PRE_CHECK_FAILED`（空暂存等） |
| Git Hook 执行/hook 失败中止 | ✅ | `HOOK_FAILED`；R3-A4 修复消息不被二次分类 |
| GPG 签名 | ⚠️ | 代码/签名配置缓存/签名错误码已交付；本机无 GPG 用户密钥，未做真实签名提交 |
| Amend | ✅ | 编辑器区 + 工具窗（R3-A1 透传，提交数不变） |
| Fixup | ✅ | R3-A2 新增 UI（目标 HEAD/最近提交），生成 `fixup!` commit |
| Rebase/Cherry-pick 冲突后 Continue | ✅ | `stage3-14-15` / `stage3-remaining` |
| 性能（对话框/1000 文件/提交 <1s） | ⚠️ | 提交 1.5-1.9s（含 git spawn，见 3.4.14 报告）；对话框/1000 文件未单独计时 |
| git 2.20+/三平台/Hook 脚本类型 | ⚠️ | 仅 Windows + git 2.56；shell hook 已测，python hook 未测 |

## 3.4.4 分支与 Tag

| 验收项 | 状态 | 说明/证据 |
|---|---|---|
| 本地/远程/全部分支 | ✅ | `branches_all` 单次 `for-each-ref`，含 last_commit/author/date |
| 创建（HEAD/远程/指定 commit） | ✅ | 分支管理 + 右键 Create Branch（编辑器与工具窗共用） |
| 切换（干净/自动 stash） | ✅ | 3.4.20 / 3.4.12 自动 stash |
| 删除（已合并/强制） | ✅ | BranchDeleteDialog |
| 重命名 | ✅ | 含空值/`-`/空白/`..` 校验（B3 复核已具备） |
| lightweight / annotated Tag | ✅ | B1 修复：annotated 返回 peel 后 commit target |
| 删除 Tag | ✅ | 本地/远程删除 |
| 模糊搜索/分组 | ✅ | BranchManagerDialog |
| 性能（<100 分支 <500ms；>1000 <2s） | ✅ | 1000 分支 1–1.4s（3.4.19/20 报告） |
| Unicode/三平台 | ⚠️ | 未构造 Unicode 分支名；仅 Windows |

## 3.4.5 Push / Pull / Fetch

| 验收项 | 状态 | 说明/证据 |
|---|---|---|
| Push HTTP/HTTPS | ✅ | 本地 `file://` bare 实测（3.4.13）；真实 HTTPS 远程未在 CI 测 |
| Push SSH | ⚠️ | ASKPASS/keyring 已接；真实 SSH 网络未实测 |
| Pull merge/rebase | ✅ | 3.4.12/13 + `stage3-remaining` |
| Fetch | ✅ | refs/prune 结构化 |
| Push 拒绝提示 Pull/Force | ✅ | 409 `PUSH_REJECTED` + 引导 |
| Pull 冲突进入冲突流程 | ✅ | CONFLICT + 冲突列表 |
| HTTP 凭证 prompt/缓存 | ✅ | keyring + 401 重试 |
| SSH passphrase 缓存 | ⚠️ | 已有 keyring/ASKPASS 通道；passphrase prompt 场景未端到端验证 |
| Push 结果通知 | ✅ | 成功/拒绝/远程消息 |
| PR 链接解析 | ✅ | R3-C2：`pull_request_links` 从 remote 消息提取（单测覆盖 GitHub/GitLab） |
| Pre-push Check（受保护分支） | ✅ | `push_preview` + `requires_confirm`（3.4.13） |
| 结构化 ref 结果 | ✅ | R3-C1：`ref_updates[{flag,from,to,summary}]` |
| 性能（<5s / Fetch <30s / 解析 <100ms） | ⚠️ | push preview 0.8–1.7s；解析未单独计时 |
| git 2.20+/四协议/GCM/三平台 | ⚠️ | `git://` 未启用；GCM 未集成（明确非目标）；仅 Windows |

## 3.4.6 Merge / Rebase / Cherry-pick

| 验收项 | 状态 | 说明/证据 |
|---|---|---|
| Merge ff/no_ff/squash | ✅ | API + UI |
| Merge 冲突进入冲突流程 | ✅ | 409 + 冲突列表；A3 文案修复 |
| Rebase / Interactive | ✅ | pick/reword/squash/fixup/drop |
| 内存内 Rebase 预览 | ✅ | 3.4.14 `POST /rebase/preview`（近似、只读） |
| Cherry-pick 单个/多个 | ✅ | 3.4.14 旧→新归一化 + 批量 UI |
| Cherry-pick 冲突 | ✅ | CONFLICT + applied/conflict_at |
| Continue/Skip/Abort | ✅ | rebase/cherry-pick/revert + merge |
| Update Project 单/多仓 | ✅ | 3.4.6 + UI |
| 成功后 Log 刷新 | ✅ | 操作后 loadAll/图刷新 |
| 性能（Merge/Rebase <2s；预览 <1s；对话框 <500ms） | ✅/⚠️ | 预览 0.53–0.67s；Merge/Rebase 1.3–1.9s；对话框未单独计时 |
| git 2.20+/三平台 | ⚠️ | 仅 Windows |

## 3.4.7 冲突解决

| 验收项 | 状态 | 说明/证据 |
|---|---|---|
| Merge/Rebase/Cherry-pick 冲突列表 | ✅ | `status.conflicted` + 类型 |
| 双击冲突文件打开三栏 UI | ✅ | 编辑器区；R3-E1 补齐工具窗（drawer + ConflictViewer） |
| Ours/Merged/Theirs | ✅ | 3.4.15 三栏 |
| 中栏编辑/实时校验 | ✅ | 标记检测、保存不误 add |
| Continue 门禁/成功 | ✅ | 全部解决后启用 |
| Abort/Skip | ✅ | 含 Skip 预览确认 |
| GitRepositoryState 显示 | ✅ | 状态栏 MERGING/REBASING 等 |
| 二进制 Use Ours/Theirs | ✅ | 3.4.15 |
| 性能（检测 <500ms；三栏 <1s；Continue <2s） | ✅/⚠️ | Continue <2s；冲突检测/三栏未逐项计时 |
| 三平台 | ⚠️ | 仅 Windows |

## 3.4.8 Stash

| 验收项 | 状态 | 说明/证据 |
|---|---|---|
| Stash 默认/include_untracked/keep_index | ✅ | 3.4.8 API/UI |
| Pop/Apply | ✅ | 含冲突 CONFLICT |
| 列表/Drop/Clear | ✅ | F1 修复：中文相对时间 |
| 自动 stash（分支切换/Pull/Merge/Rebase） | ✅ | 3.4.12/14 自动 stash + 恢复 |
| Unstash 冲突进入冲突流程 | ✅ | CONFLICT + 冲突列表；消息中文化 |
| Stash Diff 显示 | ⚠️ | 有 stash 列表/应用；独立 stash diff 视图未做 |
| 性能（<2s / 列表 <500ms / 1000 文件 <10s） | ⚠️ | 未单独计时 |
| 三平台/格式兼容 | ⚠️ | 仅 Windows + git 2.56 |

## 3.4.9 文件历史与 Annotate

| 验收项 | 状态 | 说明/证据 |
|---|---|---|
| 文件历史 + --follow + 字段 | ✅ | G2 修复中文相对时间 |
| 双击历史条目显示 Diff | ✅ | CommitDetailDrawer |
| Annotate 命令/数据 | ✅ | 3.4.16 `/blame` + summary |
| Editor Gutter 显示/合并/悬停/点击/关闭 | ✅ | 3.4.16 全部实现，`stage3-16-17` 30/0 |
| Annotate 加载 <2s（1000 行） | ✅ | 探针 263–279ms |
| 大文件 10MB+ <5s | ⚠️ | 大文件不自动 annotate（按需加载未实现） |
| Gutter 不卡顿 | ⚠️ | CodeMirror 虚拟化；10k 行 Long Task 未计时 |
| git 2.20+/三平台/Unicode | ⚠️ | 仅 Windows；Unicode 作者名未测 |

## 3.4.10 Diff 集成

| 验收项 | 状态 | 说明/证据 |
|---|---|---|
| DiffProvider 接口 | ✅ | `DiffManager` + 算法层 |
| Revision 四态（WorkingTree/Index/Commit/Head） | ✅ | 3.4.17 `/revision-content` |
| Binary/`git show`/`cat-file` | ✅ | 二进制/Missing 语义 |
| 子模块 Diff（旧/新 + 提交列表） | ✅ | 3.4.17 `/submodule-diff` + UI 横幅/对话框 |
| Changes/历史/Gutter 双击/点击 Diff | ✅ | Changes/历史；Annotate gutter 点击 commit 详情（Diff 抽屉） |
| 单文件 Diff <500ms / 缓存 <100ms | ✅/⚠️ | revision 缓存 2–3ms；冷 Diff 未逐项计时 |
| 10MB/并发 10 文件 | ⚠️ | 未测 |
| 三平台/Unicode/子模块三平台 | ⚠️ | 仅 Windows + file:// 子模块 |

## 3.4.11 .gitignore

| 验收项 | 状态 | 说明/证据 |
|---|---|---|
| 单文件/批量 ignore 检查 | ✅ | check-ignore（verbose 来源/规则/行号） |
| verbose 来源 | ✅ | source/pattern/line |
| Store Dir / 创建 .gitignore / 添加规则 | ✅ | 3.4.11 + 3.4.19 |
| 添加后未跟踪消失 | ✅ | E2E |
| 目标：项目根/子目录/全局 | ✅ | 3.4.19 全局 `core.excludesFile` |
| .git/info/exclude | ✅ | 3.4.19 修复 worktree gitdir 路径 |
| 性能（检查 <100ms；1000 文件 <2s；添加 <500ms） | ⚠️ | 1000 路径检查 ~1s（3.4.19）；其余未计时 |
| git 2.20+/三平台/Unicode | ⚠️ | 仅 Windows |

## 明确非目标/后置

- Git Credential Manager 集成（Windows 专属）——现有 keyring + 401 重试覆盖，GCM 作为后续增强。
- `git://` 明文协议（安全风险，不启用）。
- SSH passphrase 的交互式缓存需真实 SSH 环境验证，列为后续。
- 3.4.8 Stash Diff 独立视图、10MB 大文件 Annotate/Diff 性能列为后续。
- 三平台/Unicode/64 位 SHA-256 仓库未在 CI 覆盖，发布前需补。

## 审计问题关闭对照

| 审计项 | 状态 | 修复/证据 |
|---|---|---|
| A1 工具窗丢弃 amend/sign/signoff/no_verify | ✅ | ChangesPanel 全量透传；`stage3-r3-regressions` amend 提交数不变 |
| A2 fixup 无 UI | ✅ | CommitEditor Fixup 目标选择；生成 `fixup!` commit |
| A3 “子进程异常终止”误判 | ✅ | `stderr_detail` 仅在无退出码时提示；merge 冲突专用中文 |
| A4 应用摘要被改写 | ✅ | 分类器仅处理以 git 标记开头的 stderr；hook 消息保留 |
| B1 annotated tag target | ✅ | peel `%(*objectname:short)` |
| B2 分支 last_* 空 | ✅ | 已在 3.4.20 实现（单次 for-each-ref） |
| B3 分支重命名校验 | ✅ | 已实现空/空白/`..`/`-` 校验 |
| C1 push refs 未结构化 | ✅ | `ref_updates` 字段 |
| C2 PR 链接/Pre-push | ✅/⚠️ | PR 链接解析 + push_preview；GCM/SSH passphrase 非目标 |
| D1 内存内 Rebase 预览 | ✅ | 3.4.14 |
| E1 工具窗冲突不进三栏 | ✅ | 工具窗 conflict drawer |
| E2 冲突消息中英混排 | ✅（主要） | stash/pull/行级冲突改中文摘要；git 原始 detail 保留 |
| F1 stash 英文时间 | ✅ | epoch + `relative_time` |
| G1 Editor Annotate | ✅ | 3.4.16 |
| G2 文件历史英文时间 | ✅ | epoch + `relative_time` |
| H1 子模块 Diff | ✅ | 3.4.17 |
| H2 工具窗 VcsLog 右键无消费者 | ✅ | 动作下沉 `VcsLogPanel` composable |
| I1 全局 gitignore | ✅ | 3.4.19 |
| I2 info-exclude worktree 路径 | ✅ | 3.4.19 `worktree_gitdir` |
| J1 无验收矩阵 | ✅ | 本文档 |
| J2 i18n 门禁红 | ✅ | 19 处清零，`r2-i18n-check` 7/7 |
| J3 测试仅 API | ✅ | 新增 15 条 UI+API 断言 |
| J4 编译警告/死代码 | ⚠️ | 部分（未清理全部 109 warnings）；`snapshotLayout` 仍无生产消费者 |
| J5 the project 版权头 | ✅ | 10 个文件统一 Heimdall/MIT |
| K1 ahead/behind 陈旧文案 | ✅ | 显示真实 upstream/ahead/behind |
| K2 VcsLogPanel 注释 | ✅ | 更新 |

## 分支覆盖矩阵（修复批次）

| 分支 | 覆盖 |
|---|---|
| 工具窗 amend 开/关 | 开 ✅（提交数不变）；关 ✅（普通提交） |
| fixup 开/关，目标 HEAD/指定 commit | 开（HEAD）✅；指定 commit 走同一 `fixup` 参数，未单独 E2E |
| 工具窗冲突/普通文件 | 冲突 ✅（三栏）；普通 ✅（编辑器） |
| VcsLog 右键动作（工具窗/编辑器） | 工具窗 Create Branch ✅；编辑器同一 Panel 组件共享 |
| hook 失败/成功 | 失败 ✅；成功 ✅（普通提交） |
| stash/文件历史日期 | 中文 ✅ |
| push 新分支/已有分支 | 新分支 ✅；非快进拒绝 → 409 既有测试 |