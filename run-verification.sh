#!/usr/bin/env bash
# Heimdall Phase 1 verification runner: starts backend, runs E2E suites.
# Used by the Comet Runtime check plan.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$SCRIPT_DIR"

# Start the backend on a fixed test port.
HEIMDALL_PORT=2652 "$ROOT/backend/target/release/heimdall" > /tmp/heimdall-verify.log 2>&1 &
BACKEND_PID=$!
trap 'kill $BACKEND_PID 2>/dev/null || true' EXIT

# Wait for the backend to accept connections (max 15s).
for i in $(seq 1 30); do
  if curl -s -o /dev/null "http://127.0.0.1:2652/api/fs/drives" 2>/dev/null; then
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

echo "All verification suites passed."
