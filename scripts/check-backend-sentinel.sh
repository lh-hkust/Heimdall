#!/usr/bin/env bash
# G4 哨兵断言：全量末尾对共享后端做「死目录泄漏」回归断言（修复前必红、修复后必绿）。
#
# 背景（2026-12-16/17 两轮全量取证 + 受控复现）：套件删夹具不 close_project，
# PollWatcher 对死目录永续 500ms walkdir 轮询 + WARN 落盘（单套件实测 20s 静置
# +1,442 条 WARN、71 用例后 +51 线程），打穿长序列后期套件的内部实时断言。
#
# 断言两项（任一红 → exit 1）——均为「修复前红、修复后绿」的强鉴别信号：
#   1. 后端日志 walkdir WARN == 0：死目录轮询的落盘签名（修复前两轮全量各
#      13.5 万/6.4 万条、77MB/38MB 日志；e1 自注销消灭根因 + e2 EnvFilter
#      兜底降噪后整轮恒为 0）。若未来出现新的轮询型 WARN 源，此项仍会红。
#   2. 自注销 INFO ≥ 1：vfs/mod.rs 的「项目根目录已不存在，自动注销 VFS 监听器」
#      ——e1 生死信号。全量必含删根不 close 的套件（phase3-e2e 单独跑 14-16 条、
#      整轮累计实测 34 条），e1 失效则恒为 0。若重写该日志文案需同步更新 grep。
#
# RSS/线程数仅作信息输出、不作断言：§5-3 豁免的历史套件（phase2 系等 open 不
# close）在项目存活期间合法持有 watcher（本轮实测 ~66 个、端态 138 线程），且
# close-all 收尾受最近项目列表 20 条淘汰上限约束、无法经 API 枚举全部——端点级
# RSS/线程绝对预算既不可达也不鉴别（泄漏已被上面两条覆盖）。
#
# 用法：check-backend-sentinel.sh <pid> <config_dir>
#   <pid>        共享后端进程 PID（必须存活；bash 调用方直接传 `$!`——MSYS 模拟
#                pid 即可，脚本经 /proc/<pid>/winpid 自行解析 Windows pid）
#   <config_dir> HEIMDALL_CONFIG_PATH 所指 config.toml 的父目录（tracing 日志在 <dir>/logs/）
set -uo pipefail

PID="${1:?usage: check-backend-sentinel.sh <pid> <config_dir>}"
CONFIG_DIR="${2:?usage: check-backend-sentinel.sh <pid> <config_dir>}"

# MSYS2（Git Bash）下 runner 传入的 `$!` 是 MSYS 模拟 pid，Windows 分支的
# PowerShell Get-Process 只认 Windows pid（实测 Get-Process -Id <msys_pid> 落空）。
# 非 MSYS 平台无 /proc/<pid>/winpid，回落原值（Linux/macOS 分支本就不用 winpid）。
WINPID="$(cat "/proc/$PID/winpid" 2>/dev/null || printf '%s' "$PID")"

# 读取 RSS（字节）与线程数——仅信息输出，按平台分支；读不到不判红（见头注）。
os="$(uname -s)"
RSS_BYTES=""
THREADS=""
if [ "$os" = "Linux" ]; then
  if [ -r "/proc/$PID/status" ]; then
    RSS_BYTES=$(( $(awk '/^VmRSS:/{print $2}' "/proc/$PID/status") * 1024 ))
    THREADS=$(awk '/^Threads:/{print $2}' "/proc/$PID/status")
  fi
elif [ "$os" = "Darwin" ]; then
  RSS_BYTES=$(( $(ps -o rss= -p "$PID" | tr -d '[:space:]') * 1024 ))
  THREADS=$(ps -M -p "$PID" 2>/dev/null | tail -n +2 | wc -l | tr -d '[:space:]')
else
  # Windows（Git Bash）：PowerShell 读 WorkingSet64 与 OS 线程数（用 winpid，见上）。
  out="$(powershell.exe -NoProfile -Command \
    "Get-Process -Id $WINPID | ForEach-Object { '{0}:{1}' -f \$_.WorkingSet64, \$_.Threads.Count }" \
    2>/dev/null | tr -d '\r')"
  RSS_BYTES="$(printf '%s' "$out" | cut -d: -f1 | tr -d '[:space:]')"
  THREADS="$(printf '%s' "$out" | cut -d: -f2 | tr -d '[:space:]')"
fi
if ! [[ "$RSS_BYTES" =~ ^[0-9]+$ ]] || ! [[ "$THREADS" =~ ^[0-9]+$ ]]; then
  echo "  sentinel WARN: 无法读取后端 RSS/线程数（pid=$PID winpid=$WINPID 存活？平台=$os）——仅信息项缺失，不判红" >&2
  RSS_BYTES="-"; THREADS="-"
fi

RED=0

# 断言 1：walkdir WARN == 0（死目录轮询的落盘签名）。
WARN_COUNT=0
if ls "$CONFIG_DIR"/logs/heimdall.log.* >/dev/null 2>&1; then
  WARN_COUNT=$(grep -h "walkdir error scanning" \
    "$CONFIG_DIR"/logs/heimdall.log.* 2>/dev/null | wc -l | tr -d '[:space:]')
fi
if [ "${WARN_COUNT:-0}" -ne 0 ]; then
  echo "SENTINEL FAIL: 后端日志 walkdir WARN ${WARN_COUNT} 条（死目录轮询残留）" >&2
  RED=1
fi

# 断言 2：死目录自注销 INFO ≥ 1（e1 生死信号，见头注）。
SELF_UNREG=0
if ls "$CONFIG_DIR"/logs/heimdall.log.* >/dev/null 2>&1; then
  SELF_UNREG=$(grep -h "项目根目录已不存在，自动注销" \
    "$CONFIG_DIR"/logs/heimdall.log.* 2>/dev/null | wc -l | tr -d '[:space:]')
fi
if [ "${SELF_UNREG:-0}" -lt 1 ]; then
  echo "SENTINEL FAIL: 后端日志无任何「项目根已删除→自注销」INFO（e1 自注销未触发——删根套件应产生≥1 条）" >&2
  RED=1
fi

if [ "$RED" -eq 0 ]; then
  echo "sentinel OK: walkdir-warn=${WARN_COUNT}(==0) self-unreg-info=${SELF_UNREG}(>=1) [info] rss=${RSS_BYTES}B threads=${THREADS}"
fi
exit "$RED"
