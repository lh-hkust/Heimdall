# 3.4.12 + 3.4.13 实现与验证报告

> 分支：`feature/s3-4-12-13-signing-auth`（worktree `.worktrees/s34-12-13`，基线 `feature/git-core@b49b10a`）
> 提案：[`12-commit-signing-and-hooks.md`](../../../../proposals/phase-3-git-core/12-commit-signing-and-hooks.md)、
> [`13-remote-auth-and-push-guard.md`](../../../../proposals/phase-3-git-core/13-remote-auth-and-push-guard.md)
> 验证日期：2026-11-05（Windows 11 / Git 2.56.0.windows.2 / GnuPG 2.4.9 / Node 25 / Chrome headless）

## 1. 交付范围

### 1.1 3.4.12 提交签名与 Hook 兼容

| 能力 | 实现 |
|------|------|
| 签名配置读取/缓存 | `backend/src/signing.rs`：`user.signingkey` / `gpg.format` / `gpg.program` / `gpg.ssh.program` / `commit.gpgsign`、git 版本探测；`GET /repos/:id/signing-config`；按「仓库 config + 用户 gitconfig mtime」版本失效，TTL 5s 兜底 |
| 签名提交 | `CommitReq.sign` + `signing_key`；GPG（openpgp）与 SSH（git ≥2.34）；按提交 `git -c user.signingkey=<key> -S`，不修改配置；30s `Signing` 超时档；错误码 `SIGNING_NOT_CONFIGURED` / `SIGNING_NOT_SUPPORTED` / `SIGNING_FAILED` / `SIGNING_TIMEOUT`（detail 保留 gpg 原文） |
| Hook 执行引擎 | `backend/src/hooks.rs`：自行执行 pre-commit → prepare-commit-msg → commit-msg（之后 `git commit --no-verify -F`，避免重复执行）；`core.hooksPath`、shebang/扩展名解释器（sh/.bat/.cmd/.ps1/.py/.exe）、60s 超时（仓库级 `heimdall.hookTimeoutMs` 可调）、stdout/stderr 各 256KB 截断、结构化 `hooks[]`、`HOOK_TIMEOUT` / `HOOK_INTERPRETER_MISSING` |
| prepare-commit-msg | 临时消息文件 + hook 后读取最终消息；响应返回 `message`（被修改后） |
| no_verify | 跳过全部 hook、响应 `hooks_skipped=true`、INFO 审计日志 |
| 前端 | `CommitEditor` 签名开关（GPG/SSH 文案）、按提交覆盖 key、配置提示；`CommitHooksPanel` 折叠展示 hook stdout/stderr/exit/截断/超时；错误弹窗含 hook 输出 |

### 1.2 3.4.13 远端认证、Push 预检与协议矩阵

| 能力 | 实现 |
|------|------|
| HTTP Basic 认证挑战 | `backend/src/auth.rs` + fetch/pull/push 包装：认证失败且非重试 → `401 AUTHENTICATION_REQUIRED`，响应 `error.challenge{kind,host,scheme}`（不含 userinfo）；带 `auth_retry=true` 再失败 → `401 AUTHENTICATION_FAILED`（不弹二次） |
| 凭证写入 | `POST /repos/:id/auth/http-credential`（host 由 remote URL 解析，写 keychain + 索引；不回显密码）；askpass 子进程继承 `HEIMDALL_CONFIG_PATH`，修复测试/多实例下的索引隔离 |
| SSH passphrase | `POST /repos/:id/auth/ssh-passphrase`（`ssh:key:<sha256[..16]>` 索引）；二进制新增 `_heimdall-ssh-askpass` 子命令（按 prompt 中 key 路径归一化后查 keychain）；`SSH_ASKPASS`/`SSH_ASKPASS_REQUIRE=force` 注入，`GIT_SSH_COMMAND` 改为 `BatchMode=no`（无缓存口令时 askpass 快速失败，不挂死） |
| Push 预检 | `GET /repos/:id/push/preview?remote=&branch=`：ahead_count + 前 50 条提交、>50MB 大文件（`rev-list --objects` + `cat-file --batch-check` 单次 stdin 批处理）、受保护分支（默认 main/master/release/*，`HEIMDALL_PROTECTED_BRANCHES` 可覆盖） |
| 强制推送约束 | 裸 `--force` → 400 `FORCE_NOT_ALLOWED`；受保护分支 `--force-with-lease` 未带 `confirm_force` → 409 `CONFIRM_REQUIRED` |
| Fetch 增强 | `POST /fetch {remote|all, prune, refspec}`；`git fetch --porcelain` 单次子进程分类 new/updated/deleted；响应 `{fetched:[{remote,ref_name,old_hash,new_hash,kind}]}` |
| 前端 | `RemotePanel` Fetch `--all/--prune` 选项、仅「安全强制推送」；`PushPreviewDialog`（领先提交/大文件/受保护分支确认）；`AuthDialog`（HTTP 用户名/令牌或 SSH passphrase，保存后自动重试一次） |

## 2. 关键决策

1. **自行执行 hooks**：为满足 Windows 后缀解释器、输出截断、60s 超时与 prepare-commit-msg 采用，按 git 顺序自行执行后以 `--no-verify` 提交；`fixup` 提交仍交由 git 原生 hook（保持既有语义，未纳入结构化输出）。
2. **签名配置缺失不静默**：按提案 §3.1.1 要求 `user.signingkey`，缺失返回 400 + 配置命令；SSH 格式额外要求 git ≥2.34。
3. **按提交覆盖 key**：使用 `git -c user.signingkey=<key> -S`，只影响本次命令，不写用户配置。
4. **签名超时档**：新增 `GitCommandBudget::Signing`=30s，避免 pinentry 等待被 Local(15s) 误杀。
5. **SSH askpass 路径**：`SSH_ASKPASS` 直接 exec，不能带引号（Windows 上带引号会被当作文件名 → `cannot spawn ... Permission denied`）；同时注入 `HEIMDALL_CONFIG_PATH`，使 askpass 子进程与主进程共享凭证索引。
6. **认证重试语义**：前端在写凭证后仅重试一次并带 `auth_retry=1`；后端据此切换 `AUTHENTICATION_REQUIRED` → `AUTHENTICATION_FAILED`，避免无限弹窗。
7. **Push 保护范围**：普通推送保持向后兼容（不强制确认，仅预检展示）；**强制推送**才要求受保护分支显式 `confirm_force`，且禁止裸 `--force`。
8. **Fetch 分类不增加子进程**：使用 `git fetch --porcelain`（old/new 由 git 直接给出），符合提案「复用 fetch 输出」要求。
9. **hook 超时测试可调**：仓库配置 `heimdall.hookTimeoutMs`（优先级低于 `HEIMDALL_HOOK_TIMEOUT_MS`），测试设 1500ms 验证超时与进程树清理，生产默认 60s。
10. **Git 环境**：`BatchMode=yes → no` + `SSH_ASKPASS_REQUIRE=force`；`core.sshCommand` 的用户显式配置仍会被 `GIT_SSH_COMMAND` 覆盖（见 §6 限制）。

## 3. 验收矩阵

### 3.1 3.4.12

| # | 验收项 | 覆盖状态 | 证据 |
|---|--------|---------|------|
| 12.1 | 未配置签名 + `sign=true` → 400 `SIGNING_NOT_CONFIGURED` + 指引 | ✅ | E2E 断言 code + message 含 `user.signingkey` |
| 12.2 | 配置 GPG key 后签名成功，`--show-signature` Good signature | ✅ | E2E 临时 `GNUPGHOME`（`gpg.program` 包装脚本）+ `git verify-commit` 退出 0 + Good signature |
| 12.3 | SSH 签名成功，`%G?` 返回 `G` | ✅ | E2E 临时 ed25519 + `allowedSignersFile`，`%G?=G` |
| 12.4 | `signing_key` 覆盖仓库默认 key 且不改配置 | ✅ | E2E：默认 key 设为无效值，提交仍成功；`git config user.signingkey` 未变 |
| 12.5 | GPG passphrase 错误 → 可行动错误 | ⚠️ | `classify_signing_error` 单测覆盖 Bad passphrase/no secret key；未构造真实错口令 E2E |
| 12.6 | hook 失败 → 409 `HOOK_FAILED`，detail + 结构化 stdout/stderr | ✅ | E2E `error.hooks[0].stderr` 含 HOOK-BLOCKED |
| 12.7 | `no_verify=true` 成功且 `hooks_skipped=true`，hook 确实未执行 | ✅ | E2E marker 文件不存在 |
| 12.8 | `core.hooksPath` 自定义目录生效 | ✅ | E2E 自定义目录 hook 写 marker + `hooks.length=1` |
| 12.9 | python / batch / PowerShell hook 在 Windows 执行 | ✅ | E2E `.py`（python 可用）/ `.bat` / `.ps1` 各写 marker |
| 12.10 | hook 超时 → 409 `HOOK_TIMEOUT` 且无残留进程 | ✅ | E2E `heimdall.hookTimeoutMs=1500`，`sleep 30` 被终止；PID 检查无残留 |
| 12.11 | prepare-commit-msg 修改后的消息进入 commit | ✅ | E2E 响应 message + `git log %B` 含 PREPARED-BY-HOOK |
| 12.12 | 签名配置读取 <100ms / 缓存命中 <5ms | ⚠️ | 缓存命中 3/3/3ms ✅；冷读含 2 次 git 子进程（本机 spawn 170-250ms）未达 <100ms |
| 12.13 | 256KB 输出截断不卡 UI | ⚠️ | 截断逻辑单测；未构造 256KB hook 输出 E2E |
| 12.14 | 三平台 hook 矩阵 / 中文或空格路径 | ⚠️ | 仅 Windows 实测；未覆盖 Linux/macOS 与中文/空格路径 |

### 3.2 3.4.13

| # | 验收项 | 覆盖状态 | 证据 |
|---|--------|---------|------|
| 13.1 | 无凭证访问受保护 HTTPS → `AUTHENTICATION_REQUIRED` + challenge | ✅ | E2E 本地 Basic Auth 静态 HTTP 服务，challenge.kind=http-basic、host=localhost:port |
| 13.2 | 弹窗写 token 后自动重试成功、凭证持久化 | ✅ | E2E `auth/http-credential` → `auth_retry=true` fetch 成功取到 `http-only` ref；凭证写入 keychain+索引 |
| 13.3 | 错误凭证只重试一次 → `AUTHENTICATION_FAILED`，无二次 challenge | ✅ | E2E 覆盖错误密码 → 401 且无 challenge |
| 13.4 | 带 passphrase 的 SSH key 首次弹窗、缓存后再次使用 | ⚠️ | 存储 + `_heimdall-ssh-askpass` 输出 passphrase 有 E2E；真实 sshd 传输未验证（环境无 sshd，需人工验收） |
| 13.5 | ssh-agent 已加载 key 时不弹窗 | ⚠️ | 未验证（无 sshd/agent 场景） |
| 13.6 | push 被拒（non-fast-forward）引导 + 预检信息 | ⚠️ | 原 Push 拒绝引导保留；预检独立覆盖；未在 E2E 构造服务端拒绝 |
| 13.7 | Push 预检返回 ahead_count / 大文件 / 受保护分支 | ✅ | E2E：4 ahead、60MB `big.bin`、main `requires_confirm=true` |
| 13.8 | 强制推送未确认时后端拒绝 | ✅ | E2E 裸 `--force`→400 `FORCE_NOT_ALLOWED`；受保护分支 lease 未确认→409 `CONFIRM_REQUIRED` |
| 13.9 | fetch `--all --prune` 生效、分类正确 | ✅ | E2E new / deleted / all=true |
| 13.10 | push `remote_messages` 含 PR 提示时 UI 可点击 | ⚠️ | 既有解析/展示保留；本 E2E 使用本地 bare 无 PR 消息，未断言可点击 |
| 13.11 | 凭证读取（缓存命中）<50ms；弹窗 <500ms | ⚠️ | 未单独计时；askpass 单进程读取 keychain 为毫秒级，未形成断言 |
| 13.12 | push preview <500ms（1000 commit/1000 文件） | ❌ 未达成 | 实测 821-1753ms（4 次 git 子进程，本机单 spawn 170-250ms）；本机环境下限，未做对象级缓存 |
| 13.13 | fetch 分类不增加额外子进程 | ✅ | 单次 `fetch --porcelain` |
| 13.14 | HTTPS / SSH / git:// / file:// 四协议 | ⚠️ | file://（origin）与 HTTPS Basic Auth（本地服务）实测；SSH 传输/git:// 未测（需 sshd/git daemon） |
| 13.15 | Windows GCM 存在时不被绕过 | ⚠️ | 测试显式 `credential.helper=''` 避免弹出 GCM；GCM 交互边界未验证 |
| 13.16 | 三平台/Unicode 路径 | ⚠️ | 仅 Windows；未构造 Unicode/空格路径 |

## 4. 性能实测（本机，最终 3 连跑）

| 指标 | 目标 | run1 / run2 / run3 | 判定 |
|------|------|--------------------|------|
| signing-config 缓存命中 | <5ms | 3 / 3 / 3 ms | ✅ |
| push preview（ahead 4 + 60MB） | <500ms | 962 / 950 / 922 ms | ❌ 本机 git spawn 下限 |
| 1000 路径 check-ignore（回归参考） | <2s | 同前批次 0.77-1.09s | ✅ |
| hook 超时检测（配置 1.5s） | 及时返回 | <15s（实测约 2s） | ✅ |
| hook 输出截断 | 256KB | 单测 | ⚠️ 无 E2E |

## 5. 测试与鉴别力

### 5.1 套件

- `frontend/tests/stage3-12-13-test.mjs`：45 断言（API + Playwright UI），已接入 `scripts/run-verification.sh` / `.ps1`（420s）。
- 后端单测：`signing::tests` 8、`hooks::tests` 4、`auth::tests` 4 全通过。

### 5.2 3 连跑

```
run1: ===== 3.4.12 + 3.4.13: 45 passed, 0 failed =====
run2: ===== 3.4.12 + 3.4.13: 45 passed, 0 failed =====
run3: ===== 3.4.12 + 3.4.13: 45 passed, 0 failed =====
```

### 5.3 受控实验（鉴别力）

真实回退核心接线并重新编译：
- `resolve_commit_key` 缺失 key 不再报错；
- 提交不再追加 `-S`；
- `fetch_opts` 返回空数组；
- `run_commit_hooks` 直接返回空结果；
- 认证失败不做 challenge/重试映射；
- push preview 返回空对象、移除 force/confirm 约束。

结果：**17 条断言 FAIL、exit=1**（UI hook 用例因 hook 被剥离而超时异常），覆盖签名配置、签名验证、hook 矩阵、超时、fetch 分类、认证 challenge 与重试、推送预检等核心断言。还原后重新编译，45/0。

### 5.4 回归

| 套件 | 结果 |
|------|------|
| `stage3-remaining-test.mjs` | 36 passed, 0 failed |
| `phase3-e2e-test.mjs` | 71 passed, 0 failed |
| `phase2-stash-tag-blame-reset-history-branch-test.mjs` | 118 passed, 0 failed |
| `phase3-ui-smoke-test.mjs` | 16 passed, 1 failed（U6 `banner gone after abort`；**基线既有**：`handleOpAbort` 在 `b49b10a` 即使用 `ElMessageBox.confirm`，该测试自基线起未接受确认框；本批次未修改该路径/测试） |
| `r2-i18n-check.mjs` | 6/7；迁移文件残留中文 27（基线）→ 19（本分支，减少 8 处），无新增中文 |
| `check-testing-guidelines.sh` | 通过（新增 hook 子进程统一 `CREATE_NO_WINDOW`） |

## 6. 已知限制

1. **真实 SSH 传输/sshd 场景未验证**：本环境无 sshd；SSH passphrase 仅验证存储 + askpass 子进程输出；ssh-agent 场景未测。
2. **GPG 错口令/无 secret key 分类**仅有单元测试；真实 pinentry 交互需人工验收。
3. **`core.sshCommand` 用户配置仍会被 `GIT_SSH_COMMAND` 覆盖**（BatchMode=no + askpass 需要）；提案「保留用户显式设置」未实现，标注后续修复。
4. **push preview <500ms 未达成**：本机 4 次 git 子进程 821-1753ms；需要对象级/提交级缓存。
5. **Hook 输出 256KB 截断**仅单测；未构造大输出 E2E。
6. **fixup 提交**不使用自定义 hook 引擎（由 git 原生处理），无结构化 hooks 输出。
7. 三平台、Unicode/空格路径、git:// 协议、Windows GCM 交互边界未验证。
8. `/repos/:id/fetch` 响应由 `{fetched:true}` 改为 `{fetched:[...]}`（提案契约）；仓库内既有测试/前端无依赖该布尔值。

## 7. 变更文件

后端：
- 新增 `backend/src/signing.rs`、`backend/src/hooks.rs`、`backend/src/auth.rs`
- `backend/src/error.rs`（SIGNING_* / HOOK_TIMEOUT / HOOK_INTERPRETER_MISSING / AUTHENTICATION_REQUIRED / CONFIRM_REQUIRED / FORCE_NOT_ALLOWED + `extra`/`with_detail`）
- `backend/src/git.rs`（`CommitSpec`/`commit_spec`、`push_preview`、`fetch_opts`、受保护分支匹配）
- `backend/src/api.rs`（commit 签名+hook 集成、signing-config、push preview、auth 端点、fetch/pull/push 认证映射与 force 约束）
- `backend/src/model.rs`、`backend/src/main.rs`（`_heimdall-ssh-askpass` 子命令）、`backend/src/state.rs`（签名配置缓存）、`backend/src/process/git_executor.rs`（Signing 超时档、askpass/SSH 环境、去引号路径）、`backend/src/credential/askpass.rs`

前端：
- 新增 `CommitHooksPanel.vue`、`AuthDialog.vue`、`PushPreviewDialog.vue`
- `CommitEditor.vue`、`RemotePanel.vue`、`RepoView.vue`、`api/index.js`、`api/error.js`、`stores/remote.js`、`i18n/zh-CN.js`

测试与脚本：
- 新增 `frontend/tests/stage3-12-13-test.mjs`
- `scripts/run-verification.sh`、`scripts/run-verification.ps1`