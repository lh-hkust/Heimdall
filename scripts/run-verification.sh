#!/usr/bin/env bash
# Heimdall Phase 1 verification runner: starts backend, runs E2E suites.
# Used by the Comet Runtime check plan.
# 警告：脚本启动的 backend 与用户桌面实例共用默认端口 2652（AGENTS.md 单实例
# 后端约束），且「后台运行 + 托盘」套件需要独占 2652 —— 运行前请手动退出
# Heimdall 桌面实例（托盘「退出」）以免数据丢失。
# 套件自身只终止自己 spawn 的进程（按 PID / 按端口），不再全量 taskkill
# `/IM heimdall.exe`（那会杀掉其它并发会话的后端）。
#
# R3 修复（R2 审计 §8.2 P1）：去掉 `set -e`。原实现首个失败套件即中止脚本。
# 现改为「记录失败但继续跑完，最后汇总退出码」，单套件仍由 timeout 保证失败快，
# 但不再屏蔽后续套件。注意：前置硬性检查（版本不一致/二进制超限）仍立即退出。
set -uo pipefail

# 记录失败套件（末尾据此返回非零，CI 仍能感知失败）
FAILED_SUITES=()
FAILED=0
# 用法：<suite 命令> || fail_suite "<label>"
fail_suite() {
  echo "FAIL: $1（失败或超时，继续执行后续套件）" >&2
  FAILED=1
  FAILED_SUITES+=("$1")
}

# L1.4 修复（test-infra-ui-coverage）：套件超时后清理 chromium 子进程。
# 背景：`timeout Ns node tests/x.mjs` 超时后只杀 node 直接子进程，但 Playwright
# 启动的 chromium 是 node 的孙进程，可能残留（headless chrome 进程累积导致
# 主机内存压力 + 端口占用）。每个套件后调用此函数清理无窗口 headless chrome。
# 精确匹配测试用 chrome（--user-data-dir 含 test 或 headless），不杀用户 Chrome。
cleanup_chromium() {
  if [ "$(uname -s)" = "Linux" ] || [ "$(uname -s)" = "Darwin" ]; then
    pkill -f "chrome.*--headless" 2>/dev/null || true
  else
    # Windows: tasklist + taskkill 按 PID 杀无窗口 chrome（MainWindowHandle=0）
    # 且命令行含 headless（测试用）。用 wmic 比 tasklist 更精确（可读 CommandLine）。
    # wmic 在新 Windows 11 已弃用但仍可用；不可用时退化为跳过（best-effort）。
    wmic process where "name='chrome.exe'" get ProcessId,CommandLine 2>/dev/null | \
      grep -i 'headless' | \
      awk '{print $NF}' | \
      while read -r pid; do
        [ -n "$pid" ] && taskkill //F //PID "$pid" 2>/dev/null || true
      done
  fi
}

# run_suite：封装 timeout + 失败记录 + chromium 清理。
# 用法：run_suite <label> <timeout_sec> <suite_command...>
# 示例：run_suite e2e-smoke 120s node tests/e2e-smoke.mjs
#        run_suite git-repo-model 180s env NO_PROXY=localhost,127.0.0.1 HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/git-repo-model.mjs
# 与原 `timeout Ns node tests/x.mjs || fail_suite x` 等价，但额外在超时/失败后
# 清理 chromium 残留，避免累积导致后续套件 flaky。
# 注意：env 前缀（NO_PROXY/HEIMDALL_TEST/HEIMDALL_PORT）需用 `env` 命令显式传递，
# 不能直接写 `NO_PROXY=x timeout Ns node`（shell 会把 env 当 timeout 的参数）。
# R5 平台无关：macOS 自带没有 GNU timeout；优先 timeout/gtimeout，退化到 perl alarm。
# 旧实现直接调用 timeout，导致 macOS 上 run-verification.sh 全部套件 127（command not found）。
run_with_timeout() {
  local secs="$1"; shift
  if command -v timeout >/dev/null 2>&1; then
    timeout "$secs" "$@"
  elif command -v gtimeout >/dev/null 2>&1; then
    gtimeout "$secs" "$@"
  elif command -v perl >/dev/null 2>&1; then
    perl -e 'alarm shift; exec @ARGV' "$secs" "$@"
  else
    # 最后兜底：无超时能力时仍执行（CI 有 job-level timeout，本地自行注意）
    "$@"
  fi
}
run_suite() {
  local label="$1"; shift
  local timeout_sec="$1"; shift
  # G4 e3：逐套件计时 + 失败输出落盘。
  # tee 保留实时输出；set -o pipefail（第 13 行）使管道状态 = 套件退出码；
  # 成功即删日志（只留失败套件的）——此前两轮偶发红的逐套件失败断言全靠人工
  # 复跑补测，落盘后失败现场可直接取证。
  local log_dir="$ROOT/backend/target/verify-logs"
  mkdir -p "$log_dir"
  local log_file="$log_dir/$label.log"
  local start_ts
  start_ts=$(date +%s)
  if run_with_timeout "$timeout_sec" "$@" 2>&1 | tee "$log_file"; then
    echo "SUITE $label $(( $(date +%s) - start_ts ))s/$timeout_sec"
    rm -f "$log_file"
    return 0
  fi
  echo "SUITE $label $(( $(date +%s) - start_ts ))s/$timeout_sec FAIL"
  fail_suite "$label"
  cleanup_chromium
  echo "  失败输出已留存: $log_file" >&2
  return 1
}

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# 脚本位于 <repo>/scripts/，仓库根是其父目录（R2 修复：迁移到 scripts/ 后 ROOT 未同步）。
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

# 本机公司代理会拦截对 localhost/127.0.0.1 的回环访问（AGENTS.md 本地代理注意事项）。
# 脚本自包含：无论调用方环境是否设置，统一绕过代理，保证 Runtime 检查计划可重复执行。
export NO_PROXY="localhost,127.0.0.1"
export no_proxy="localhost,127.0.0.1"

# Version consistency check: backend (Cargo.toml) and frontend (package.json)
# must declare the same version. This is the single source of truth for the
# release process (see docs/how-to/releasing.md); the check blocks verification when the
# two drift apart.
BACKEND_VERSION=$(grep -m1 '^version' "$ROOT/backend/Cargo.toml" | sed -E 's/^version[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/')
FRONTEND_VERSION=$(grep -m1 '"version"' "$ROOT/frontend/package.json" | sed -E 's/.*"version"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/')
if [ -z "$BACKEND_VERSION" ] || [ -z "$FRONTEND_VERSION" ]; then
  echo "error: cannot read version fields (backend='${BACKEND_VERSION}', frontend='${FRONTEND_VERSION}')" >&2
  exit 1
fi
if [ "$BACKEND_VERSION" != "$FRONTEND_VERSION" ]; then
  echo "error: version mismatch: backend=$BACKEND_VERSION frontend=$FRONTEND_VERSION" >&2
  echo "fix: align the version in backend/Cargo.toml and frontend/package.json (see RELEASING.md)" >&2
  exit 1
fi
echo "version consistency OK ($BACKEND_VERSION)"

# Release binary size assertion: catch_unwind 需要默认 unwind（panic=abort 移除），
# 体积上限 12MB（R3 P2 统一：与 scripts/run-verification.ps1 / spec A8.1 / E2E 一致）。
# 用户明确「二进制上限可放宽 12MB 甚至 40MB 内均可，内存消耗极低才是核心目标」；
# 当前实测约 6.99MB，8MB 阈值余量仅 12.6% 偏紧，12MB 保留合理增长空间。
# 二进制需先构建（scripts/build-dist.ps1 或 cargo build --release）。
#
# V-2 修复（R5 / R4 审计 §4）：测试构建必须用 `VITE_E2E=1 npm run build`——
# `frontend/src/main.js:16` 仅在 `DEV || VITE_E2E==='1'` 下暴露 `window.__pinia`，
# VL-17 的 3 条 store 鉴别力断言依赖 `__pinia`（`waitForFunction(pinia._s.has('vcsLog'))`）。
# 不带 VITE_E2E 的 dist 会让 VL-17 永远超时（R3/R4 多轮 39/1 或 40/0 的真因之一）。
# 发行构建（build-dist.*）**不**设 VITE_E2E——生产 dist 不应暴露内部引用。
BIN_PATH="$ROOT/backend/target/release/heimdall.exe"
BIN_SIZE_LIMIT_BYTES=$((12 * 1024 * 1024))
if [ -f "$BIN_PATH" ]; then
  BIN_SIZE_BYTES=$(stat -c %s "$BIN_PATH" 2>/dev/null || wc -c < "$BIN_PATH")
  if [ "$BIN_SIZE_BYTES" -gt "$BIN_SIZE_LIMIT_BYTES" ]; then
    echo "error: release binary size ${BIN_SIZE_BYTES}B exceeds limit ${BIN_SIZE_LIMIT_BYTES}B (12MB)" >&2
    exit 1
  fi
  echo "release binary size OK ($((BIN_SIZE_BYTES / 1024))KB, limit 12MB)"
  # V-2 预检：dist 必须含 `__pinia`（VITE_E2E=1 构建标志），否则 VL-17 鉴别力断言不可执行
  if grep -q "__pinia" "$ROOT/frontend/dist/assets/"*.js 2>/dev/null; then
    echo "dist contains __pinia hook (VITE_E2E=1 build) OK"
  else
    echo "error: dist 缺 __pinia hook——测试构建必须用 VITE_E2E=1 npm run build（见 AGENTS.md 验证执行规范）" >&2
    echo "  fix: cd frontend && VITE_E2E=1 npm run build && cd .. && touch backend/src/main.rs && cargo build --release" >&2
    exit 1
  fi
else
  echo "warn: release binary not found at $BIN_PATH (跳过体积断言，需先构建)"
fi

# Kill any stale backend process that may still hold the test port.
# L1.3 修复（test-infra-ui-coverage）：不再用 `taskkill //F //IM heimdall.exe`
# ——该命令会杀掉**所有** heimdall.exe（包括其它并发 agent 会话的后端、用户桌面
# 实例），导致跨会话误杀。改为只杀监听 2652 端口的 heimdall 进程（按端口定位）。
# 与 scripts/run-verification.ps1 的 Stop-HeimdallOnPort 同模式。
PORT_PID=$(netstat -ano 2>/dev/null | grep ':2652' | grep LISTENING | awk '{print $NF}' | head -n1 || true)
if [ -n "${PORT_PID:-}" ]; then
  echo "清理占用 2652 的残留后端进程（PID=$PORT_PID）"
  taskkill //F //PID "$PORT_PID" 2>/dev/null || true
fi
# Wait briefly for the port to be released.
sleep 1

# Start the backend on a fixed test port.
# HEIMDALL_TEST=1 标记测试模式（跳过托盘 + 跳过自动打开浏览器），
# 与 HEIMDALL_PORT 解耦——HEIMDALL_PORT 仅控制端口，不影响桌面/测试行为。
# 详见 backend/src/main.rs 注释 + docs/explanation/design-principles.md D2/D3。
# G4 e3：共享后端配置/状态隔离——HEIMDALL_CONFIG_PATH 必须指向 config.toml
# **文件**（config_dir 取其父目录；误传目录会让全部状态静默落到该目录的父目录）。
# 每轮全量前整目录重建，避免 projects.json/log-index/diff-cache 跨轮残留；
# tracing 日志随 config_dir 落到 verify-config/logs/（stdout 重定向仍进 verify.log）。
# 此前未隔离：12-16/12-17 两轮全量向真实 ~/.heimdall/ 写入 77MB+38MB 日志。
VERIFY_CONFIG_DIR="${ROOT:?}/backend/target/verify-config"
rm -rf "$VERIFY_CONFIG_DIR"
mkdir -p "$VERIFY_CONFIG_DIR"
VERIFY_CONFIG_FILE="$VERIFY_CONFIG_DIR/config.toml"
touch "$VERIFY_CONFIG_FILE"
HEIMDALL_TEST=1 HEIMDALL_PORT=2652 HEIMDALL_CONFIG_PATH="$VERIFY_CONFIG_FILE" "$ROOT/backend/target/release/heimdall" > "$ROOT/backend/target/verify.log" 2>&1 &
BACKEND_PID=$!
trap 'kill $BACKEND_PID 2>/dev/null || true' EXIT

# Wait for the backend to accept connections (max 15s).
BACKEND_READY=0
for i in $(seq 1 30); do
  if curl -s -o /dev/null "http://localhost:2652/api/fs/drives" 2>/dev/null; then
    BACKEND_READY=1
    break
  fi
  sleep 0.5
done
# 硬性校验：所有套件都打 2652。若端口被残留进程占用，后端会静默回退到 2653，
# 导致后续每个套件都 ECONNREFUSED（历史上表现为"全部套件失败"的假象）。
# 这里必须显式失败，把根因直接暴露出来。
if [ "$BACKEND_READY" -ne 1 ]; then
  echo "error: 后端未在 2652 就绪（端口可能被残留进程占用，或后端启动失败）" >&2
  echo "       查看 $ROOT/backend/target/verify.log；若日志含 已回退到端口，" >&2
  echo "       说明 2652 被占用——请先退出 Heimdall 桌面实例后重试。" >&2
  exit 1
fi
if grep -q "已回退到端口" "$ROOT/backend/target/verify.log" 2>/dev/null; then
  echo "error: 后端回退到非 2652 端口（2652 被占用），套件将全部失败" >&2
  grep "已回退到端口" "$ROOT/backend/target/verify.log" >&2
  exit 1
fi

# Run the E2E suites (each exits non-zero on failure).
# Every suite is wrapped in `timeout` per AGENTS.md「验证执行规范」: a suite that
# hangs (backend saturated, git op stuck) fails fast instead of blocking the
# whole script. Phase 2 suites use the mandated 60s/180s/120s limits.
# R3：每个套件失败只记录（fail_suite），不中止后续套件——保证 vcslog 等
# 靠后套件始终可达；末尾按 FAILED 汇总退出码。
#
# ---- UI 文案漂移回归守卫 ----
# 入口按钮文案已从「打开项目」改为 `Open Project`（ui-framework 迁移）。全部套件
# 已改用 `.welcome-btn` class 选择器（不依赖文案）。此处残留检查作为回归守卫：
# 一旦有人重新引入按文案断言，立即失败而非默默超时。
STALE_UI_TEXT_FILES=$(grep -rl "text=打开项目" "$ROOT/frontend/tests" 2>/dev/null || true)
if [ -n "$STALE_UI_TEXT_FILES" ]; then
  echo "FAIL: 以下文件重新引入了按文案断言入口按钮（应使用 .welcome-btn 选择器）：" >&2
  echo "$STALE_UI_TEXT_FILES" | sed 's/^/  - /' >&2
  FAILED=1
fi

cd "$ROOT/frontend"
# R4-8: 4 个新 crate 单测接入 runner（此前仅靠人工跑，CI/runner 均不执行）
run_suite crate-unit-tests 120s cargo test --release -p git-remote -p git-worktree -p git-discovery -p git-repo
# git-cmd-framework：后端集成测试（AppError 5 变体 / GitCommandBudget 三档 / sanitize_args 脱敏 / GitExecutor 真实执行）
run_suite git-cmd-framework-integration 180s cargo test --release --manifest-path "$ROOT/backend/Cargo.toml" --test git_cmd_framework_integration
run_suite e2e-smoke 120s node tests/e2e-smoke.mjs
run_suite e2e-extended 120s node tests/e2e-extended.mjs
run_suite clone-test 120s node tests/clone-test.mjs
run_suite abort-test 120s node tests/abort-test.mjs
# blocked-harness 已移至所有依赖共享后端的套件之后（见 diff-fix-test 之后），
# 避免其超时连带杀死共享后端导致后续套件 ECONNREFUSED 假失败。
run_suite remaining-tests 120s node tests/remaining-tests.mjs
run_suite comprehensive-harness 300s node tests/comprehensive-harness.mjs
run_suite memory-test 180s node tests/memory-test.mjs
run_suite a40a41-final 120s node tests/a40a41-final.mjs
# pipe-buffer-deadlock is self-contained but reuses the shared backend when
# HEIMDALL_PORT is set (see file header); no second backend instance is spawned.
run_suite pipe-buffer-deadlock-test 120s node tests/pipe-buffer-deadlock-test.mjs
# process-exec-test.mjs：V1-V10 ProcessExecutor/GitExecutor 验收（执行/超时/环境清理/
#   run_utf8/并发限制/事件检测/输出解析/无弹窗/管道不死锁/行为保持）；依赖共享后端。
#   L3.4 修复：此前为孤儿套件（sh/ps1 均未纳入），接入 runner 避免 CI 永不执行。
run_suite process-exec-test 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/process-exec-test.mjs
run_suite audit3-discard-test 120s node tests/audit3-discard-test.mjs
run_suite audit3-reset-test 120s node tests/audit3-reset-test.mjs
run_suite coverage-gap-test 180s node tests/coverage-gap-test.mjs
# 3.3.1 git-repo-model：GitRepository 抽象 + /api/repositories/* REST API（180s timeout）
run_suite git-repo-model 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/git-repo-model.mjs

# Phase 2 suites (line staging, conflict resolution, log graph, stash, tag,
# blame, reset --hard, project history, branch delete).
# NO_PROXY is required because the corporate proxy intercepts localhost
# fetches; without it, Node's built-in fetch fails with ECONNREFUSED.
# Timeouts follow AGENTS.md: 行级暂存 60s、冲突图 180s、stash-tag 120s。
run_suite phase2-line-staging-test 60s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/phase2-line-staging-test.mjs
run_suite phase2-conflict-graph-test 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/phase2-conflict-graph-test.mjs
run_suite phase2-stash-tag-blame-reset-history-branch-test 120s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/phase2-stash-tag-blame-reset-history-branch-test.mjs
# Phase 2 UI 渲染套件（Playwright DOM 断言：ConflictViewer/LogGraph/Stash/Tag/
# Blame/DiffViewer 行选择/暗色模式/Reset hard）。
run_suite phase2-ui-test 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/phase2-ui-test.mjs

# ---- Phase 3 套件（cherry-pick/rebase/worktree/submodule/remote/revert/gitignore/search）----
# phase3-e2e-test.mjs：69 项 API 验收（operation-state + 8 功能核心场景）。
run_suite phase3-e2e-test 300s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/phase3-e2e-test.mjs
# phase3-ui-smoke-test.mjs：Playwright DOM 断言（仓库管理下拉/交互式 Rebase 入口/
# 管理远程/搜索框右键菜单/WorktreeDialog/冲突横幅 op_in_progress）。
run_suite phase3-ui-smoke-test 150s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/phase3-ui-smoke-test.mjs

# ---- project-model 专项套件（T0: 3.1.2 项目模型：ProjectInfo/文件树/路径穿越防护）----
run_suite project-model-test 120s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/project-model-test.mjs

# ---- 项目树文件操作专项套件（/projects/:id/file 的 create/delete/rename）----
# project-file-ops-test.mjs：A25-A28（创建/删除/重命名 + 越界拒绝 + 关键目录保护 + CSRF + 404）
run_suite project-file-ops-test 120s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/project-file-ops-test.mjs

# ---- file-indexing 专项套件（3.2.3 文件索引：索引禁用/启用/VFS/搜索/设置 + UTF-8 panic 回归）----
# file-indexing-test.mjs：FI-01~FI-12 全部验收（索引禁用路径 + 启用模式全文搜索 + 增量更新 + 中文行不 panic）
run_suite file-indexing-test 120s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/file-indexing-test.mjs

# ---- editor-framework 专项套件（3.2.2 编辑器框架：A1-A7 验收 + 分屏/标签页/高亮/大文件占位）----
# L3.3 对齐：sh 补齐 ps1 独有的 editor-framework-test（此前 sh 缺，Linux/macOS 用户走 sh 时本套件从不执行）
run_suite editor-framework-test 300s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/editor-framework-test.mjs

# ---- vfs 专项套件（T0: 3.1.3 VFS：文件树/文件内容/缓存刷新/变更监听/去抖动）----
# vfs-test.mjs：V1-V7 全部验收（find_file/list/tree/file/refresh + watcher + 缓存 TTL + 路径遍历）
run_suite vfs-test 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/vfs-test.mjs

# ---- vcslog-framework 专项套件（3.3.4-a VcsLog 框架：Log 数据模型/PermanentGraph/VisibleGraph/两层降级/编辑器窗口模式）----
# vcslog-framework-test.mjs：VL-01~VL-17 全部验收（VcsLog API 端点/commits/refs/commit/changes/
# containing-branches/cache-invalidate/空仓库/detached HEAD/CSRF/分页/filter/多次打开/响应格式/UI 渲染）
run_suite vcslog-framework-test 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/vcslog-framework-test.mjs
# vcslog-store-test.mjs：vcsLog store 响应式回归（R2 P0-6）——PermanentGraph 必须用
#   shallowRef + 每次创建新 Map 实例替换（D6 不可变更新契约）；纯 Node ESM 导入 store
#   源码，不依赖后端/浏览器，秒级完成。
run_suite vcslog-store-test 60s node tests/vcslog-store-test.mjs

# ---- git4idea-cmd-framework 专项套件（3.4.1 + 3.4.2 Git4Idea 命令框架 + Git Log 集成）----
# git4idea-cmd-test.mjs：A1~A10 全部验收（GitCommandExecutor 包装器/写操作后 refresh_state/
#   /api/repositories/:repo_id/log + /head 路由/GitLogProvider 生产实现/流式读取不阻塞 reactor/
#   head handler 统一抽象/detached HEAD/跨平台 CRLF/性能）
# A10 用 200 个真实 git commit 做性能夹具（Windows 上约 90-150s），180s 会稳定超时
# （2026-11-04 审计修复实测：放宽到 360s 后 49/0 通过，A10 断言仍有意义）。
run_suite git4idea-cmd-test 360s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/git4idea-cmd-test.mjs

# ---- git-log-integration 专项套件（3.4.2 Git Log 集成：GitLogProvider 完整实现/Parser/RefManager/Indexer/DiffHandler/SignatureLoader）----
# git-log-integration-test.mjs：A1~A11 验收（commit 列表真实数据/timestamp epoch 秒/refs 分支+Tag/
#   read_all_hashes 全量/commit Diff DiffResponse/签名四态/filter 下推/大仓库并发不阻塞）
run_suite git-log-integration-test 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/git-log-integration-test.mjs

# ---- git-change-track 专项套件（3.3.2 Git 变更跟踪：porcelain 解析/XY 分类/Gutter/StageTracker/Refresh）----
# git-change-track-test.mjs：A1-A10 验收（修改自动显示/porcelain 解析/XY 分类/Editor Gutter/三方状态/
#   ChangeListManager/Refresh 触发/crate 接入/跨平台/性能）
# R1 对齐：原行用旧 `timeout ... || fail_suite` 模式（未转 run_suite），与其他套件不一致；
#   改为 run_suite 以获得 chromium 清理与统一失败记录（对齐其他套件）。
run_suite git-change-track-test 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/git-change-track-test.mjs

# ---- 阶段 3 剩余提案（3.4.3~3.4.11）新增能力 ----
# pre-check/hook/amend、annotated tag、branch rename/scope、push 解析、merge squash/continue、
# stash keep_index/clear、文件历史、check-ignore/target、A21/A22
run_suite stage3-remaining 240s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/stage3-remaining-test.mjs
# ---- 阶段 3 补充批次 3.4.19 / 3.4.20 ----
# Store Dir ignore/全局 ignore/check-ignore 原因与批量、分支元信息/缓存/--track/1000 分支、
# 分支管理对话框（三组树/子序列搜索/键盘/虚拟列表/DOM 数）、Tag 目标选择器、Gitignore 四 tab。
run_suite stage3-19-20 240s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/stage3-19-20-test.mjs
# ---- 阶段 3 补充批次 3.4.12 / 3.4.13 ----
# 签名配置/GPG+SSH 签名/hook 矩阵（shell/bat/ps1/py/超时）/HTTP Basic 认证挑战与重试/
# push 预检与 force 约束/fetch 分类/SSH passphrase askpass/UI（签名、hook 面板、推送预检）。
run_suite stage3-12-13 420s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/stage3-12-13-test.mjs
# ---- 阶段 3 补充批次 3.4.14 / 3.4.15 ----
# plain rebase + 自动 stash + 冲突/Skip/Abort；内存内预览；多 commit cherry-pick（顺序归一化/中途冲突）；
# 冲突元数据（类型/存在性/二进制）、三栏编辑保存、Continue 门禁、状态栏、VcsLog 多选。
run_suite stage3-14-15 420s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/stage3-14-15-test.mjs
# ---- 阶段 3 补充批次 3.4.16 / 3.4.17 ----
# Annotate Gutter（作者/块合并/Not Committed/点击 Diff/持久化/缓存）+ Revision 四态内容
# （WorkingTree/Index/Head/Commit、Binary/Missing、缓存头）+ 子模块 Diff（gitlink/未初始化/UI）。
run_suite stage3-16-17 420s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/stage3-16-17-test.mjs
# ---- 阶段 3 补充批次 3.4.18 ----
# 持久化 Log 索引（后台构建/增量/100k/重启持久化/重建）+ 分页/全量 hash + A14 刷新预算。
# 运行时间较长（100k fast-import + 独立后端重启），超时放宽到 600s。
run_suite stage3-18 600s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/stage3-18-test.mjs
# ---- R3 审计回归（3.4.3/3.4.7/3.4.2 工具窗路径）----
# A1 工具窗提交选项透传、A2 fixup UI、E1 工具窗冲突三栏、H2 工具窗 VcsLog 右键动作
# + A3/A4 错误文案、B1 tag peel、F1/G2 中文时间、C1 push 结构化。
run_suite stage3-r3-regressions 240s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/stage3-r3-regressions-test.mjs
# ---- R4 发行形态回归（桌面生命周期 / 懒挂载 picker / CSRF 跨重启 / 离线横幅 / 安装器静态）----
# 该套件自主启动“桌面模式”后端（不用共享 HEIMDALL_TEST 实例），独立端口 2671。
run_suite stage4-release-runtime 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" node tests/stage4-release-runtime-test.mjs
# ---- R5 产品可用性（超大文件/未跟踪预览/+-统计/错误动作/冲突定位/刷新/U8 搜索）----
run_suite stage4-product-ux 300s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_PORT=2652 node tests/stage4-product-ux-test.mjs
# ---- 阶段 4 · 3.5.1 GitHub 集成 ----
# 本地 mock GitHub API（不访问真实 GitHub）：令牌不外泄（响应/落盘）、仓库分页、远程识别、
# PR 列表/创建/合并/详情、Issue 过滤 PR、写端点 CSRF、登出。
# 测试自带后端实例（动态空闲端口 + 临时 HEIMDALL_CONFIG_PATH + HEIMDALL_GITHUB_API_BASE），
# 不依赖共享 2652 实例，也不消耗真实 GitHub 配额。
run_suite stage4-github 300s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" node tests/stage4-github-test.mjs
# ---- 阶段 4 · 3.5.1 GitHub UI 接线 ----
# 浏览器回归：GitHub 工具窗口注册、OAuth 分支可见、非 GitHub 项目分享入口可见。
run_suite github-ui-wiring 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" node tests/github-ui-wiring-test.mjs
# ---- 阶段 4 · 3.5.3 Modal Commit ----
# 默认模态开关 + 首次启动一次性同步（不改写损坏配置）+ 运行时切换持久化 + Author 覆盖真实生效 +
# UI：Ctrl+K 弹对话框/文件勾选/消息历史/ESC/设置页切换立即生效/non-modal 聚焦工具窗/Ctrl+Shift+K 推送预检。
# 自带后端实例（动态空闲端口 + 临时 HEIMDALL_CONFIG_PATH），不依赖共享 2652 实例。
run_suite stage4-modal-commit 300s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" node tests/stage4-modal-commit-test.mjs

# ---- audit-sweep 专项套件（R4 同类模式扩散排查：traversal E2E + UI 数据流断言 + 端口泄漏断言）----
# audit-sweep-test.mjs：AS-A12traversal（indexing=false traversal 分支）+ AS-UI-flow（RepoView 搜索 DOM 渲染）
#   + AS-port-leak（update_settings 后端口未泄漏）+ AS-B-err（update_settings save 失败 500 对照基线）
# 修正 file-indexing verification.md A12 reason "代码审查确认"为实证；首次落地 docs/reference/verification-matrix.md
run_suite audit-sweep-test 120s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/audit-sweep-test.mjs

# ---- ui-framework 专项套件（3.2.1 UI 框架：三栏布局/工具窗口/项目树/主题图标/设置UI/Welcome屏）----
# ui-framework-test.mjs：A1-A17 全部验收（IDE 布局/工具窗口/项目树/主题切换/设置/Welcome/Git 功能可达 + 文件操作 API + 路径穿越防护）
run_suite ui-framework-test 120s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/ui-framework-test.mjs
# ui-framework-a33-check.mjs：A33 静态检查（拖放实现 + 品牌显示源码存在性 + emit 接线验证）
run_suite ui-framework-a33-check 30s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/ui-framework-a33-check.mjs

# ---- R2 修复轮（2026-11-04-R2 复审）专项 ----
# r2-i18n-check.mjs：i18n 目录守卫（key 唯一/迁移文件无中文/t() key 存在/渲染逐字），纯静态、秒级
run_suite r2-i18n-check 60s node tests/r2-i18n-check.mjs
# r2-ui-fix-test.mjs：关闭项目释放资源/菜单键盘/工具窗持久化/单例 SSE/设置搜索（自带 2691 后端）
run_suite r2-ui-fix 300s node tests/r2-ui-fix-test.mjs

# ---- R4 发行形态防线（用户实测：130s 自退 / 选择器懒挂载 / CSRF 跨重启）----
run_suite picker-load 180s node tests/picker-load-test.mjs
run_suite csrf-restart 200s node tests/csrf-restart-test.mjs
run_suite desktop-soak 320s env HEIMDALL_SOAK_SECONDS=200 node tests/desktop-soak-test.mjs

# ---- R5：串联与可用性度量 ----
# api-contract：未知 API 必须 JSON 404（不是 HTML 200）；写接口无 CSRF 必须 403
run_suite api-contract 90s node tests/api-contract-test.mjs
# diff-quality：100 行改 1 行只能出 2 个变更行 + 行内高亮；EOL-only 0 变更；冲突仅出冲突块
run_suite diff-quality 240s node tests/diff-quality-test.mjs
# M6：品质指标趋势（非阻断；失败只告警）
node "$ROOT/scripts/ux-metrics.mjs" --record "$ROOT/frontend/test-results/ux-metrics.json" || echo "[ux] WARN: 指标记录失败（不阻断）"
# e2e-chain：浏览器全链路（点击→请求→CSRF→后端状态变化）+ 4xx/HTML-on-API 哨兵
run_suite e2e-chain 200s node tests/e2e-chain-test.mjs
# ux-error-copy：错误 toast 含动作词、无裸技术串（M4）
run_suite ux-error-copy 150s node tests/ux-error-copy-test.mjs

# ---- 2026-11-04 审计修复专项套件（UI/主题/工具窗/Action + i18n/错误体系/编辑器设置）----
# audit-ui-fix-test.mjs：暗色桥接/底部工具窗几何/菜单反馈/changes 面板/SSE 自动刷新等 33 断言（自带后端 2682）
run_suite audit-ui-fix 240s node tests/audit-ui-fix-test.mjs
# audit-i18n-fix-test.mjs：错误码分流/单次 toast/脱敏/编辑器设置/保存后刷新等 25 断言
run_suite audit-i18n-fix 240s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/audit-i18n-fix-test.mjs

# ---- diff-framework 专项套件（3.3.3 Diff 框架：diff/chain 多文件 + word 级高亮 + 缓存 + 大文件阈值）----
# diff-framework.mjs：A1/A5/A9/A10/A11/A12/A13/A14/A15/A16/A20 验收
#   （DiffResponse 结构 + inner_fragments word 级 + POST /diff/chain 多文件 + 重复请求缓存 + DiffTooBig 不 500）
run_suite diff-framework 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/diff-framework.mjs
# diff-fix-test.mjs：冲突解决回归（B1 blocks 三路对齐 / B2 逐块 choices / B3 context 一致性）
#   R2 审计 P1：此前为孤儿套件（sh/ps1 均未纳入），且 P0-A 数据丢失正需此套件覆盖。
run_suite diff-fix-test 150s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/diff-fix-test.mjs

# ---- ui-coverage 专项套件（test-infra-ui-coverage change，L2.1-L2.3）----
# ui-coverage-test.mjs：3 个 UI 覆盖缺口场景（git 子目录识别 / close-reopen / watcher 清理）
#   每个 scenario ≥ 3 条断言；接入 runner 避免「孤儿套件」（对齐 experience_new-e2e-not-wired-into-run-verification）
run_suite ui-coverage-test 180s env NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_TEST=1 HEIMDALL_PORT=2652 node tests/ui-coverage-test.mjs

# ---- blocked-harness（置于所有依赖共享后端的套件之后）----
# fixture 会在 Windows 上创建 5000 个文件（100dir×50file）并 `git add .`。
# D-20261216-02 测试健壮性加固：原 50000 文件夹具在本机（实时防护 + MSYS git）
# 实测构造+add+commit 共 767.7s（其中 add 527s，status=0），600s 预算被夹具吃满、
# 断言未执行到。降为 5000 文件后实测夹具构造 57.9s（add 48.9s），套件单跑 ~70-75s。
# `timeout` 终止进程组时会连带杀掉共享后端 —— 若与其他需要后端的套件混排，
# 其后所有套件会 ECONNREFUSED 假失败（历史上表现为"一次全红"）。
# 这里放到最后一个依赖共享后端的套件之后；其后的 collapse-unit / port-fallback
# / tray-smoke / config-bootstrap / credential-store / settings-general 均
# 不依赖共享后端，不受影响。600s 预算维持（新夹具规模下余量充足）。
run_suite blocked-harness 600s node tests/blocked-harness.mjs
# collapse-unit.mjs：A21 折叠纯函数单测（无需后端/浏览器）
run_suite collapse-unit 60s node tests/collapse-unit.mjs

# ---- G4 哨兵断言：共享后端死目录泄漏回归（修复前必红、修复后必绿）----
# 在 kill 共享后端之前测（此后日志不再增长）。
# 先按 IDE 会话收尾语义 best-effort close 仍打开的项目（GET /api/projects → 逐个
# DELETE）——§5-3 豁免套件（phase2 系等 open 不 close）的活目录 watcher 是项目
# 存活期间的合法监听，此步释放最近列表内 ≤20 个（列表有淘汰上限，无法枚举全部），
# 收缩端态资源、不参与判红。
CSRF_TOKEN="$(curl -s http://localhost:2652/ | grep -o 'name="heimdall-csrf" content="[^"]*"' | cut -d'"' -f4)"
if [ -n "$CSRF_TOKEN" ]; then
  for proj_id in $(curl -s http://localhost:2652/api/projects | grep -o '"id":"[^"]*"' | cut -d'"' -f4); do
    curl -s -X DELETE "http://localhost:2652/api/projects/$proj_id" \
      -H "X-Heimdall-CSRF: $CSRF_TOKEN" -o /dev/null || true
  done
else
  echo "  WARN: 未能提取 CSRF token，跳过收尾 close-all" >&2
fi
# 静置 6s：等 close 的 shutdown join（≤5s）与「删夹具 → 自注销中」
# （最长 WATCHER_ROOT_LIVENESS_INTERVAL_SECS=5s）瞬态落定。
# 断言两项（任一红计入 FAILED）：walkdir WARN==0（死目录轮询落盘签名，修复前
# 两轮全量 13.5 万/6.4 万条）+ 自注销 INFO≥1（e1 生死信号）；RSS/线程仅信息输出
# （活目录残留 + 列表淘汰上限使端点绝对预算不可达，详见脚本头注）。
sleep 6
if bash "$SCRIPT_DIR/check-backend-sentinel.sh" "$BACKEND_PID" "$VERIFY_CONFIG_DIR"; then
  echo "sentinel: shared backend dead-dir leak guard OK"
else
  echo "FAIL: shared-backend-sentinel（G4 哨兵断言红，详见上方 SENTINEL FAIL 行）" >&2
  FAILED=1
  FAILED_SUITES+=("shared-backend-sentinel")
fi

# ---- 后台运行 + 系统托盘 + 开机自启 套件（feature/background-tray-autostart）----
# 这两个套件需要独立的 heimdall.exe 子进程（桌面模式，无 HEIMDALL_PORT），
# 不能与第 39 行的共享后端实例（HEIMDALL_PORT=2652）竞争端口。
# 先关闭共享后端，确保 2652 端口空闲（A1c 默认端口启动断言依赖此）。
# L1.3 修复：不再全量 taskkill //IM heimdall.exe（会误杀其它会话后端），
# 改为按 PID 杀共享后端 + 按端口清理残留。
kill $BACKEND_PID 2>/dev/null || true
sleep 1
# 按端口清理残留 heimdall（与脚本开头的清理同模式，避免误杀其它会话）
PORT_PID2=$(netstat -ano 2>/dev/null | grep ':2652' | grep LISTENING | awk '{print $NF}' | head -n1 || true)
if [ -n "${PORT_PID2:-}" ]; then
  taskkill //F //PID "$PORT_PID2" 2>/dev/null || true
fi
sleep 1

# port-fallback-test.mjs / tray-smoke-test.mjs 仅 Windows 运行（依赖 GUI 子系统二进制 .exe）。
# Linux/macOS 上 cargo 产物是 `heimdall`（无 .exe 后缀），且无托盘/Windows GUI 子系统，
# 强行运行会因 existsSync=false → exit(2)（历史实现在 errexit 下会中止整个脚本）。
# 套件内部已用 process.platform 门控（非 Windows 直接 exit 0），此处再加 shell 层门控
# 避免在无 .exe 产物时进入 timeout 调用。
if [ "$(uname -s)" = "Linux" ] || [ "$(uname -s)" = "Darwin" ]; then
  echo "SKIP: port-fallback-test.mjs / tray-smoke-test.mjs 仅 Windows 运行（依赖 GUI 子系统二进制）"
else
  # port-fallback-test.mjs：A1c 默认端口启动、A2a/A2b 端口冲突回退、A2c 显式端口冲突退出
  # 120s：本套件连续启动 3 个桌面模式实例（默认端口/冲突回退/显式冲突），
  # 60s 在 Windows 实时防护下易超时（v0.3.0 发布实测）；与同级套件保持同一预算。
  run_suite port-fallback-test 120s node tests/port-fallback-test.mjs
  # tray-smoke-test.mjs：A4a 托盘进程存活、A4b 内存预算、A4c POST /api/system/shutdown、A11a graceful shutdown 兜底
  run_suite tray-smoke-test 60s node tests/tray-smoke-test.mjs
fi

# config-bootstrap-test.mjs：A1 health phase、A3 SHUTDOWN_FILE、A4-A7 配置加载端到端、A9 about。
# 独立 spawn 后端（临时 HEIMDALL_CONFIG_PATH + SHUTDOWN_FILE），Windows 依赖 GUI 二进制。
if [ "$(uname -s)" = "Linux" ] || [ "$(uname -s)" = "Darwin" ]; then
  echo "SKIP: config-bootstrap-test.mjs 依赖 Windows GUI 子系统二进制（.exe）"
else
  run_suite config-bootstrap-test 180s node tests/config-bootstrap-test.mjs
fi

# credential-store-test.mjs：A3/A4 ASKPASS 两阶段流程、A7 API CRUD、A8 向后兼容、
# A9 多账号隔离、A10 多平台隔离、A11 认证失败检测。
# 独立 spawn 后端（临时 HEIMDALL_CONFIG_PATH + 专用端口 2960），Windows 依赖 GUI 二进制。
if [ "$(uname -s)" = "Linux" ] || [ "$(uname -s)" = "Darwin" ]; then
  echo "SKIP: credential-store-test.mjs 依赖 Windows GUI 子系统二进制（.exe）"
else
  run_suite credential-store-test 180s node tests/credential-store-test.mjs
fi

# settings-general-test.mjs：3.2.4 配置中心化 Settings API 往返 + CSRF + 持久化 +
# 注销清理端到端（close→?path→delete）+ 路径白名单 + 归属校验 + 幂等 + A3/A24 文件系统断言 +
# A20 部分更新语义 + A22 兼容端点不覆盖新字段。
# 独立 spawn 后端（临时 HEIMDALL_CONFIG_PATH + 动态空闲端口），Windows 依赖 GUI 二进制。
# 只终止自己的 child 进程（按 PID），不影响本脚本启动的共享后端。
if [ "$(uname -s)" = "Linux" ] || [ "$(uname -s)" = "Darwin" ]; then
  echo "SKIP: settings-general-test.mjs 依赖 Windows GUI 子系统二进制（.exe）"
else
  run_suite settings-general-test 180s node tests/settings-general-test.mjs
fi

# 注：build-dist-test.mjs（含 A1a/A1b 端口文档、A5c/A6b 真实 /S 安装/卸载、A6d 升级防御性删除）
# 由 CI windows runner 单独执行（.github/workflows/ci.yml 的 build-dist job），
# 不纳入 run-verification.sh 避免本地+CI 重复 makensis 编译。

# ---- 汇总（R3：不再首失败即中止；所有套件都跑完后统一报告并返回失败码）----
if [ "$FAILED" -ne 0 ]; then
  echo "" >&2
  echo "FAILED suites (${#FAILED_SUITES[@]}):" >&2
  for s in "${FAILED_SUITES[@]}"; do
    echo "  - $s" >&2
  done
  echo "Verification FAILED." >&2
  exit 1
fi

echo "All verification suites passed."
