#!/usr/bin/env bash
# check-testing-guidelines.sh: 检查测试规范违规（弹窗/浏览器/代理/进程）
# 依据：docs/how-to/testing-guidelines.md 第 1 层禁止项清单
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
# 计数辅助：从 awk 输出（每个违规 2 行：✗ 行 + 匹配行）统计违规数并回传主 shell。
# 用临时文件避免子 shell 变量丢失。
count_awk_violations() {
  local awk_output="$1"
  local cnt
  cnt=$(printf '%s\n' "$awk_output" | grep -c '匹配:' || true)
  printf '%s' "$cnt"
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
  # P1-3 修复：改为多行窗口检查——spawnSync/spawn 调用后 10 行内是否有 windowsHide。
  # 原按行检查漏报跨行调用（spawnSync 在一行，windowsHide: true 在后续行）。
  # 两遍 awk：第一遍把所有行存入 lines[]，第二遍（END）扫描违规并支持 lookahead。
  if [[ "$file" == *.mjs ]]; then
    awk_output=$(awk -v FNAME="$file" '
      function is_comment(line) {
        trimmed = line; sub(/^[[:space:]]*/, "", trimmed);
        return (trimmed ~ /^\/\// || trimmed ~ /^\/\*/ || trimmed ~ /^\*/);
      }
      function is_import_or_funcdef(line) {
        return (line ~ /(^|[[:space:]])(import|function[[:space:]])/);
      }
      { lines[NR] = $0; n = NR }
      END {
        for (i = 1; i <= n; i++) {
          line = lines[i];
          if (line ~ /(spawnSync|spawn)\(/ && line !~ /windowsHide/) {
            if (is_comment(line) || is_import_or_funcdef(line)) continue;
            found = 0;
            for (j = 0; j <= 10; j++) {
              if (i + j > n) break;
              if (lines[i + j] ~ /windowsHide/) { found = 1; break; }
            }
            if (!found) {
              print FNAME ":" i ": spawnSync/spawn 无 windowsHide";
              print "  匹配: spawnSync/spawn 调用后 10 行内无 windowsHide";
            }
          }
        }
      }
    ' "$file" 2>/dev/null)
    if [ -n "$awk_output" ]; then
      printf '%s\n' "$awk_output"
      VIOLATIONS=$((VIOLATIONS + $(count_awk_violations "$awk_output")))
    fi
  fi

  # 检查 2: Command::new 缺 CREATE_NO_WINDOW（.rs）
  # P1-3 修复：改为多行窗口检查——Command::new 后 10 行内是否有 CREATE_NO_WINDOW。
  # 原按行检查误报 api.rs:3407 ssh-add（CREATE_NO_WINDOW 在 :3414 #[cfg] 块内）。
  # R3 修复：排除 #[cfg(not(target_os = "windows"))] 块内的 Command::new（非 Windows 平台不需要 CREATE_NO_WINDOW）。
  # R6 修复（N6）：改为匹配 creation_flags(CREATE_NO_WINDOW) 调用（非注释字样），
  # 避免注释中的 "CREATE_NO_WINDOW N/A" 字样绕过检查。
  if [[ "$file" == *.rs ]]; then
    awk_output=$(awk -v FNAME="$file" '
      { lines[NR] = $0; n = NR }
      END {
        for (i = 1; i <= n; i++) {
          if (lines[i] ~ /Command::new/) {
            # 检查前 5 行是否有非 Windows cfg 块标记（macOS/Linux 不需要 Windows 控制台抑制）
            skip = 0;
            for (k = 5; k >= 0; k--) {
              if (i - k >= 1 && (lines[i - k] ~ /cfg\(not\(target_os = "windows"\)\)/ ||
                                 lines[i - k] ~ /cfg\(target_os = "macos"\)/ ||
                                 lines[i - k] ~ /cfg\(target_os = "linux"\)/)) {
                skip = 1; break;
              }
            }
            if (skip) continue;
            found = 0;
            for (j = 0; j <= 30; j++) {
              if (i + j > n) break;
              # R6 修复：只匹配 creation_flags(CREATE_NO_WINDOW) 调用（非注释字样）
              if (lines[i + j] ~ /creation_flags\(CREATE_NO_WINDOW\)/) { found = 1; break; }
            }
            if (!found) {
              print FNAME ":" i ": Command::new 无 creation_flags(CREATE_NO_WINDOW) 调用";
              print "  匹配: Command::new 调用后 30 行内无 creation_flags(CREATE_NO_WINDOW)";
            }
          }
        }
      }
    ' "$file" 2>/dev/null)
    if [ -n "$awk_output" ]; then
      printf '%s\n' "$awk_output"
      VIOLATIONS=$((VIOLATIONS + $(count_awk_violations "$awk_output")))
    fi
  fi

  # 检查 3: chromium.launch 缺 headless（.mjs）
  # P1-3 修复：改为多行窗口检查——chromium.launch 后 5 行内是否有 headless。
  if [[ "$file" == *.mjs ]]; then
    awk_output=$(awk -v FNAME="$file" '
      function is_comment(line) {
        trimmed = line; sub(/^[[:space:]]*/, "", trimmed);
        return (trimmed ~ /^\/\// || trimmed ~ /^\/\*/ || trimmed ~ /^\*/);
      }
      { lines[NR] = $0; n = NR }
      END {
        for (i = 1; i <= n; i++) {
          line = lines[i];
          if (line ~ /chromium\.launch/ && line !~ /headless/) {
            if (is_comment(line)) continue;
            found = 0;
            for (j = 0; j <= 5; j++) {
              if (i + j > n) break;
              if (lines[i + j] ~ /headless/) { found = 1; break; }
            }
            if (!found) {
              print FNAME ":" i ": chromium.launch 无 headless";
              print "  匹配: chromium.launch 调用后 5 行内无 headless";
            }
          }
        }
      }
    ' "$file" 2>/dev/null)
    if [ -n "$awk_output" ]; then
      printf '%s\n' "$awk_output"
      VIOLATIONS=$((VIOLATIONS + $(count_awk_violations "$awk_output")))
    fi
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
        echo "✗ $file:$lineno  禁止访问本地服务用 127.0.0.1（必须用 localhost，见 §3）"
        echo "  匹配: http://127.0.0.1"
        VIOLATIONS=$((VIOLATIONS + 1))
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
          echo "✗ $file:$lineno  禁止 taskkill //IM（必须按 PID/端口杀，见 §5）"
          echo "  匹配: taskkill //IM"
          VIOLATIONS=$((VIOLATIONS + 1))
        fi
      done < <(grep -nE 'taskkill.*(/IM|//IM)' "$file" 2>/dev/null || true)
      ;;
  esac

done

if [ "$VIOLATIONS" -gt 0 ]; then
  echo ""
  echo "✗ 发现 $VIOLATIONS 处测试规范违规（见 docs/how-to/testing-guidelines.md）"
  exit 1
else
  echo "✓ 测试规范检查通过"
  exit 0
fi
