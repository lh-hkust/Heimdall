#!/usr/bin/env bash
# Heimdall Phase 1 verification runner: starts backend, runs E2E suites.
# Used by the Comet Runtime check plan.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$SCRIPT_DIR"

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
HEIMDALL_PORT=2652 "$ROOT/backend/target/release/heimdall" > /tmp/heimdall-verify.log 2>&1 &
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
cd "$ROOT/frontend"
HEIMDALL_PORT=2652 node tests/e2e-smoke.mjs
HEIMDALL_PORT=2652 node tests/e2e-extended.mjs
HEIMDALL_PORT=2652 node tests/clone-test.mjs
HEIMDALL_PORT=2652 node tests/abort-test.mjs
HEIMDALL_PORT=2652 node tests/blocked-harness.mjs
HEIMDALL_PORT=2652 node tests/remaining-tests.mjs
HEIMDALL_PORT=2652 node tests/comprehensive-harness.mjs
HEIMDALL_PORT=2652 node tests/memory-test.mjs
HEIMDALL_PORT=2652 node tests/a40a41-final.mjs
# pipe-buffer-deadlock is self-contained but reuses the shared backend when
# HEIMDALL_PORT is set (see file header); no second backend instance is spawned.
HEIMDALL_PORT=2652 node tests/pipe-buffer-deadlock-test.mjs
HEIMDALL_PORT=2652 node tests/audit3-discard-test.mjs
HEIMDALL_PORT=2652 node tests/audit3-reset-test.mjs
HEIMDALL_PORT=2652 node tests/coverage-gap-test.mjs

echo "All verification suites passed."
