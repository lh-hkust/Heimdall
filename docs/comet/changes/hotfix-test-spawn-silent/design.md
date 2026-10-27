# 修复方案

## 1. 前端测试：git spawn 统一静默（`windowsHide: true`）

`helpers.mjs` 的 `gitIn` 是前端测试 git 调用的**唯一集中点**（所有 suite import 它）；`phase2-*`/`phase3-*`/`pipe-buffer-deadlock`/`vfs` 等 suite 还各自定义了本地 `gitRaw`/`git` 变体。修复策略：给所有 `spawnSync('git', ...)` 调用点显式加 `windowsHide: true`（Windows 有效，非 Windows 平台该选项被忽略，行为不变）。

涉及文件：
- `frontend/tests/helpers.mjs` — `gitIn`（核心，覆盖全部 import 它的 suite）
- `frontend/tests/phase2-conflict-graph-test.mjs` — `gitRaw`
- `frontend/tests/phase2-stash-tag-blame-reset-history-branch-test.mjs` — 本地 `gitRaw`/`git`
- `frontend/tests/phase2-ui-test.mjs` — `gitRaw`
- `frontend/tests/phase3-e2e-test.mjs` — `git`/`gitRaw`
- `frontend/tests/phase3-ui-smoke-test.mjs` — `gitRaw`
- `frontend/tests/pipe-buffer-deadlock-test.mjs` — `gitIn` 复用 helpers（已覆盖）+ 直接 `spawnSync('git', ['diff', ...])`
- `frontend/tests/vfs-test.mjs` — 直接 `spawnSync('git', ...)`
- `frontend/tests/diff-fix-test.mjs` — 直接 `spawnSync('git', ...)`
- `frontend/tests/process-exec-test.mjs` — `setupTempRepo` 直接 `spawnSync('git', ...)`
- `frontend/tests/e2e-extended.mjs` — `git` 直接 `spawnSync`
- `frontend/tests/e2e-smoke.mjs`、`a40a41-final.mjs` 等 — 复用 `gitIn`（helpers 已覆盖，无需改）

## 2. 后端 Rust 单测：git spawn 统一 `CREATE_NO_WINDOW`

`backend/src/process/git_executor.rs` 测试模块中 `setup_temp_repo()` 与 `large_output_no_deadlock` 用 `std::process::Command::new("git")` 直接 spawn（7 处），未设 `CREATE_NO_WINDOW`。Windows 下从无窗口测试会话 spawn 会弹窗 + 可能触发 MSYS2 孙进程 ERROR_NO_DATA。修复：提取 `fn git_cmd(dir: &Path) -> std::process::Command` helper，统一设置 `creation_flags(CREATE_NO_WINDOW)`（仅 `cfg(target_os = "windows")`），替换全部 7 处。

## 3. 镜像脚本套件列表对齐

`scripts/run-verification.ps1` 补全 `run-verification.sh` 已含的 7 个套件：
- `credential-store-test.mjs`（180s，-NoProxy，独立 spawn 后端）
- `editor-framework-test.mjs`（300s，-NoProxy）
- `file-indexing-test.mjs`（120s，-NoProxy）
- `phase3-e2e-test.mjs`（300s，-NoProxy）
- `phase3-ui-smoke-test.mjs`（150s，-NoProxy）
- `project-model-test.mjs`（120s，-NoProxy）
- `settings-general-test.mjs`（180s，-NoProxy，独立 spawn 后端）

保持与 sh 镜像的套件顺序与超时一致。

## 4. 清理调试残留

删除未跟踪文件 `frontend/tests/debug-probe.mjs`、`frontend/tests/editor-framework-ipv4-tmp.mjs`（调试残留，AGENTS.md do-not-commit 清单明确禁止入库）。

## 5. 验证

- 后端：`cargo test`（dev + release）全绿
- 前端：`bash scripts/run-verification.sh` 全绿（Windows）
- 弹窗检查：验证期间 PowerShell 查询 `conhost` 窗口计数不异常增长；`git add`/`commit` 无 0x800700e8 错误
