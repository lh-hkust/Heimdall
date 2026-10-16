#!/usr/bin/env bash
# Heimdall Phase 1 verification runner: starts backend, runs E2E suites.
# Used by the Comet Runtime check plan.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$SCRIPT_DIR"

# Version consistency check: backend (Cargo.toml) and frontend (package.json)
# must declare the same version. This is the single source of truth for the
# release process (see RELEASING.md); the check blocks verification when the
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

# Kill any stale backend process that may still hold the test port.
# Windows: taskkill the heimdall.exe binary if present.
taskkill //F //IM heimdall.exe 2>/dev/null || true
# Also try to free port 2652 via netstat-identified PID (best effort).
PORT_PID=$(netstat -ano 2>/dev/null | grep ':2652' | grep LISTENING | awk '{print $NF}' | head -n1 || true)
if [ -n "${PORT_PID:-}" ]; then
  taskkill //F //PID "$PORT_PID" 2>/dev/null || true
fi
# Wait briefly for the port to be released.
sleep 1

# Start the backend on a fixed test port.
# Log goes to backend/target/ (gitignored) so it never pollutes the repo.
HEIMDALL_PORT=2652 "$ROOT/backend/target/release/heimdall" > "$ROOT/backend/target/verify.log" 2>&1 &
BACKEND_PID=$!
trap 'kill $BACKEND_PID 2>/dev/null || true' EXIT

# Wait for the backend to accept connections (max 15s).
for i in $(seq 1 30); do
  if curl -s -o /dev/null "http://localhost:2652/api/fs/drives" 2>/dev/null; then
    break
  fi
  sleep 0.5
done

# Run the E2E suites (each exits non-zero on failure).
# Every suite is wrapped in `timeout` per AGENTS.md「验证执行规范」: a suite that
# hangs (backend saturated, git op stuck) fails fast instead of blocking the
# whole script. Phase 2 suites use the mandated 60s/180s/120s limits.
cd "$ROOT/frontend"
timeout 120s node tests/e2e-smoke.mjs
timeout 120s node tests/e2e-extended.mjs
timeout 120s node tests/clone-test.mjs
timeout 120s node tests/abort-test.mjs
timeout 600s node tests/blocked-harness.mjs
timeout 120s node tests/remaining-tests.mjs
timeout 300s node tests/comprehensive-harness.mjs
timeout 180s node tests/memory-test.mjs
timeout 120s node tests/a40a41-final.mjs
# pipe-buffer-deadlock is self-contained but reuses the shared backend when
# HEIMDALL_PORT is set (see file header); no second backend instance is spawned.
timeout 120s node tests/pipe-buffer-deadlock-test.mjs
timeout 120s node tests/audit3-discard-test.mjs
timeout 120s node tests/audit3-reset-test.mjs
timeout 180s node tests/coverage-gap-test.mjs

# Phase 2 suites (line staging, conflict resolution, log graph, stash, tag,
# blame, reset --hard, project history, branch delete).
# NO_PROXY is required because the corporate proxy intercepts localhost
# fetches; without it, Node's built-in fetch fails with ECONNREFUSED.
# Timeouts follow AGENTS.md: 行级暂存 60s、冲突图 180s、stash-tag 120s。
NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_PORT=2652 timeout 60s node tests/phase2-line-staging-test.mjs
NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_PORT=2652 timeout 180s node tests/phase2-conflict-graph-test.mjs
NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_PORT=2652 timeout 120s node tests/phase2-stash-tag-blame-reset-history-branch-test.mjs
# Phase 2 UI 渲染套件（Playwright DOM 断言：ConflictViewer/LogGraph/Stash/Tag/
# Blame/DiffViewer 行选择/暗色模式/Reset hard）。
NO_PROXY="localhost,127.0.0.1" no_proxy="localhost,127.0.0.1" HEIMDALL_PORT=2652 timeout 180s node tests/phase2-ui-test.mjs

echo "All verification suites passed."
