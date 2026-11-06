#!/usr/bin/env bash
# Agent Preflight（Bash 包装）——提交前的唯一入口。
# 用法：bash scripts/preflight.sh [--full] [--json]
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec node "$HERE/agent-preflight.mjs" "$@"