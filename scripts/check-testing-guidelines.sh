#!/usr/bin/env bash
# check-testing-guidelines.sh: 检查测试规范违规（弹窗/浏览器/代理/进程）
# 依据：docs/testing-guidelines.md 第 1 层禁止项清单
# 用法：
#   bash scripts/check-testing-guidelines.sh           # 检查全仓
#   bash scripts/check-testing-guidelines.sh <file>    # 检查指定文件
#   echo "<file>" | bash scripts/check-testing-guidelines.sh  # 从 stdin 读文件列表
# 退出码：0=通过，1=发现违规
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$ROOT"

# 收集待检查文件：参数 > stdin > 全仓默认
if [ "$#" -gt 0 ]; then
  FILES=("$@")
else
  # 从 stdin 读（pre-commit 传暂存文件列表）
  if [ ! -t 0 ]; then
    FILES=()
    while IFS= read -r line; do
      [ -n "$line" ] && FILES+=("$line")
    done
  else
    # 全仓默认：frontend/tests/*.mjs + backend/src/**/*.rs
    FILES=()
    while IFS= read -r line; do
      FILES+=("$line")
    done < <(find frontend/tests -name '*.mjs' 2>/dev/null; find backend/src -name '*.rs' 2>/dev/null)
  fi
fi

VIOLATIONS=0
report_violation() {
  local file="$1" line="$2" pattern="$3" desc="$4"
  echo "✗ $file:$line  $desc"
  echo "  匹配: $pattern"
  VIOLATIONS=$((VIOLATIONS + 1))
}

for file in "${FILES[@]}"; do
  [ -z "$file" ] && continue
  [ ! -f "$file" ] && continue

  # 仅检查 .mjs 和 .rs 文件
  case "$file" in
    *.mjs) ;;
    *.rs)  ;;
    *) continue ;;
  esac

  # 检查 1: spawnSync/spawn 缺 windowsHide（.mjs）
  # 匹配 spawnSync/spawn 调用但同行无 windowsHide
  if [[ "$file" == *.mjs ]]; then
    while IFS=: read -r lineno content; do
      # 匹配 spawnSync( 或 spawn( 但不含 windowsHide
      if echo "$content" | grep -qE '(spawnSync|spawn)\(' && ! echo "$content" | grep -q 'windowsHide'; then
        # 排除注释行
        trimmed=$(echo "$content" | sed 's/^[[:space:]]*//')
        case "$trimmed" in
          '//'\*|'#'\*) continue ;;
        esac
        # 排除 import 行和函数定义
        if echo "$content" | grep -qE '(import|function\s)'; then continue; fi
        report_violation "$file" "$lineno" "spawnSync/spawn 无 windowsHide" "禁止 spawnSync/spawn 不设 windowsHide: true（见 §1）"
      fi
    done < <(grep -nE '(spawnSync|spawn)\(' "$file" 2>/dev/null || true)
  fi

  # 检查 2: Command::new 缺 CREATE_NO_WINDOW（.rs）
  if [[ "$file" == *.rs ]]; then
    while IFS=: read -r lineno content; do
      if echo "$content" | grep -q 'Command::new' && ! echo "$content" | grep -q 'CREATE_NO_WINDOW'; then
        report_violation "$file" "$lineno" "Command::new 无 CREATE_NO_WINDOW" "禁止 Command::new 不加 CREATE_NO_WINDOW（见 §1）"
      fi
    done < <(grep -n 'Command::new' "$file" 2>/dev/null || true)
  fi

  # 检查 3: chromium.launch 缺 headless（.mjs）
  if [[ "$file" == *.mjs ]]; then
    while IFS=: read -r lineno content; do
      if echo "$content" | grep -q 'chromium.launch' && ! echo "$content" | grep -q 'headless'; then
        # 排除注释和 withBrowser 内部
        trimmed=$(echo "$content" | sed 's/^[[:space:]]*//')
        case "$trimmed" in
          '//'\*|'*'\*) continue ;;
        esac
        report_violation "$file" "$lineno" "chromium.launch 无 headless" "禁止 chromium.launch 不设 headless: true（见 §2）"
      fi
    done < <(grep -n 'chromium.launch' "$file" 2>/dev/null || true)
  fi

  # 检查 4: 127.0.0.1 用于本地服务（.mjs）
  if [[ "$file" == *.mjs ]]; then
    while IFS=: read -r lineno content; do
      # 匹配 http://127.0.0.1 但排除 NO_PROXY= 注释行和纯注释行
      if echo "$content" | grep -q 'http://127.0.0.1'; then
        # 排除注释行（以 // 或 * 开头）
        trimmed=$(echo "$content" | sed 's/^[[:space:]]*//')
        case "$trimmed" in
          '//'\*|'*'\*) continue ;;
        esac
        # 排除 NO_PROXY/no_proxy 环境变量设置行
        if echo "$content" | grep -qE '(NO_PROXY|no_proxy)'; then continue; fi
        report_violation "$file" "$lineno" "http://127.0.0.1" "禁止访问本地服务用 127.0.0.1（必须用 localhost，见 §3）"
      fi
    done < <(grep -n '127.0.0.1' "$file" 2>/dev/null || true)
  fi

  # 检查 5: taskkill //IM（.mjs + .sh）
  case "$file" in
    *.mjs|*.sh)
      while IFS=: read -r lineno content; do
        # 匹配 taskkill + /IM 但排除注释和 helpers.mjs 的 killHeimdallByPort（按 PID 杀）
        if echo "$content" | grep -qE 'taskkill.*(/IM|//IM)' && ! echo "$content" | grep -qE '(//|/\*).*taskkill'; then
          # 排除 helpers.mjs 的注释说明
          if echo "$content" | grep -qE '(killHeimdallByPort|按 PID|按端口|Why not)'; then continue; fi
          report_violation "$file" "$lineno" "taskkill //IM" "禁止 taskkill //IM（必须按 PID/端口杀，见 §5）"
        fi
      done < <(grep -nE 'taskkill.*(/IM|//IM)' "$file" 2>/dev/null || true)
      ;;
  esac

done

if [ "$VIOLATIONS" -gt 0 ]; then
  echo ""
  echo "✗ 发现 $VIOLATIONS 处测试规范违规（见 docs/testing-guidelines.md）"
  exit 1
else
  echo "✓ 测试规范检查通过"
  exit 0
fi
