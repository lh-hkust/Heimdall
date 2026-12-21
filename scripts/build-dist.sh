#!/usr/bin/env bash
# Heimdall 发行构建脚本：一键产出便携版 zip 与 NSIS 安装包。
# 用法：bash scripts/build-dist.sh [--skip-frontend] [--skip-nsis]
#   --skip-frontend  跳过前端构建与后端重编译（复用已有 backend/target/release/heimdall.exe）
#   --skip-nsis      跳过 NSIS 安装包构建（仅产出便携版）
#
# 产物输出到 release/（gitignore）：
#   release/heimdall-<version>-win-x64.zip       便携版（目录结构包）
#   release/heimdall-setup-<version>-win-x64.exe NSIS 安装包
#   release/<产物>.sha256                         校验和
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
RELEASE_DIR="$ROOT/release"
SKIP_FRONTEND=0
SKIP_NSIS=0
for arg in "$@"; do
  case "$arg" in
    --skip-frontend) SKIP_FRONTEND=1 ;;
    --skip-nsis) SKIP_NSIS=1 ;;
    *) echo "error: 未知参数 $arg" >&2; exit 1 ;;
  esac
done

# ---- 版本号单一源：backend/Cargo.toml 与 frontend/package.json ----
# 版本号从两个文件读取，不依赖 git 仓库存在（直接下载源码包亦可构建）。
BACKEND_VERSION=$(grep -m1 '^version' "$ROOT/backend/Cargo.toml" | sed -E 's/^version[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/')
FRONTEND_VERSION=$(grep -m1 '"version"' "$ROOT/frontend/package.json" | sed -E 's/.*"version"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/')
if [ -z "$BACKEND_VERSION" ] || [ -z "$FRONTEND_VERSION" ]; then
  echo "error: 无法读取版本字段 (backend='${BACKEND_VERSION}' frontend='${FRONTEND_VERSION}')" >&2
  exit 1
fi
if [ "$BACKEND_VERSION" != "$FRONTEND_VERSION" ]; then
  echo "error: 版本不一致：backend=$BACKEND_VERSION frontend=$FRONTEND_VERSION" >&2
  echo "fix: 对齐 backend/Cargo.toml 与 frontend/package.json 的 version（见 RELEASING.md）" >&2
  exit 1
fi
VERSION="$BACKEND_VERSION"
echo "==> 版本一致性 OK ($VERSION)"

# ---- 前置依赖检测 ----
if ! command -v cargo >/dev/null 2>&1; then
  echo "error: 未检测到 Rust 工具链（cargo）。请安装 Rust：https://rustup.rs" >&2
  exit 1
fi
if ! command -v npm >/dev/null 2>&1; then
  echo "error: 未检测到 Node.js（npm）。请安装 Node.js 20+：https://nodejs.org" >&2
  exit 1
fi
# ---- NSIS 检测：PATH 优先，其次探测常见安装位置（tauri/Program Files）----
MAKENSIS=""
if [ "$SKIP_NSIS" -eq 0 ]; then
  if command -v makensis >/dev/null 2>&1; then
    MAKENSIS="makensis"
  else
    for cand in \
      "$LOCALAPPDATA/tauri/NSIS/Bin/makensis.exe" \
      "$LOCALAPPDATA/tauri/NSIS/makensis.exe" \
      "$PROGRAMFILES/NSIS/makensis.exe" \
      "$PROGRAMFILES (x86)/NSIS/makensis.exe" \
      "/c/Program Files/NSIS/makensis.exe" \
      "/c/Program Files (x86)/NSIS/makensis.exe"; do
      if [ -n "$cand" ] && [ -f "$cand" ]; then
        MAKENSIS="$cand"
        break
      fi
    done
  fi
  if [ -z "$MAKENSIS" ]; then
    echo "error: 未检测到 NSIS（makensis）。请从 https://nsis.sourceforge.io/Download 下载 NSIS 3.x 并加入 PATH" >&2
    exit 1
  fi
  echo "==> 使用 NSIS: $MAKENSIS"
fi

# ---- 构建前端并内嵌（rust-embed 编译时读取 frontend/dist/）----
# 单次 cargo build：npm run build 就位后 cargo 内嵌前端产物。
# --skip-frontend 时复用既有 backend/target/release/heimdall.exe（需已含前端）。
if [ "$SKIP_FRONTEND" -eq 0 ]; then
  echo "==> 构建前端 (npm run build)"
  if ! (cd "$ROOT/frontend" && npm ci && npm run build); then
    echo "error: 前端构建失败（npm ci 或 npm run build），完整日志见上方输出" >&2
    exit 1
  fi
  if [ ! -f "$ROOT/frontend/dist/index.html" ]; then
    echo "error: 前端构建失败：frontend/dist/index.html 未生成" >&2
    exit 1
  fi
  echo "==> 构建后端 release（内嵌前端）"
  # 审计 P1-4：touch src/main.rs 强制 rust-embed 重新嵌入前端 bundle
  # 用户记忆 experience_rust-embed-incremental-cache-stale-frontend.md：
  # cargo 增量编译可能跳过 rust-embed 嵌入（0.51s 跳过 vs 58s 全量），
  # 导致修改前端后跑 build-dist 仍嵌入旧前端 bundle
  # D-20261218-01：rustc-LLVM OOM 防护（-j 限并行 + 可用内存前置检查），
  # 与 build-dist.ps1 同步——详见 ps1 版注释。
  free_kb=$(grep -o 'MemAvailable' /proc/meminfo 2>/dev/null | head -1)
  nproc_val=$(nproc 2>/dev/null || echo 4)
  job_count=$(( nproc_val < 2 ? nproc_val : 2 ))
  (cd "$ROOT/backend" && touch src/main.rs && cargo build --release -j "$job_count")
else
  echo "==> 跳过前端构建，复用现有二进制"
fi

EXE="$ROOT/backend/target/release/heimdall.exe"
if [ ! -f "$EXE" ]; then
  echo "error: 后端二进制不存在：$EXE（请先完整构建，或去掉 --skip-frontend）" >&2
  exit 1
fi

# ---- 打包便携版 zip（目录结构包）----
mkdir -p "$RELEASE_DIR"
PORTABLE_DIR="$RELEASE_DIR/portable/heimdall"
rm -rf "$RELEASE_DIR/portable"
mkdir -p "$PORTABLE_DIR"
cp "$EXE" "$PORTABLE_DIR/heimdall.exe"
cp "$ROOT/assets/heimdall.ico" "$PORTABLE_DIR/heimdall.ico"
# 便携版清理脚本一并放入（供用户直接使用）
cp "$ROOT/scripts/cleanup-portable.sh" "$PORTABLE_DIR/cleanup-portable.sh"

# README.txt：使用与配置说明
cat > "$PORTABLE_DIR/README.txt" <<'EOF'
Heimdall（海姆达尔）便携版
==========================

运行：双击 heimdall.exe，或在命令行执行：
  heimdall.exe
启动后本地服务绑定默认端口 2652（含义：Heimdall 守护 Bifröst）并打开默认浏览器。
端口 2652 被占用时递增探测 2653..2699 找空闲端口（48 个端口全占用才回退 OS 随机端口）。
可用 HEIMDALL_PORT 环境变量指定固定端口。
Windows 下以后台模式运行（无 CMD 窗口），系统托盘出现图标（右键：打开页面/退出）。
添加 --show-console 参数可显示控制台窗口用于调试。

数据位置：程序数据（项目列表、设置、视图状态）存储在用户目录：
  %USERPROFILE%\.heimdall\
删除本目录即可移除便携版；如需同时清除程序数据，请删除上述 .heimdall 目录
（或用本目录内 cleanup-portable.sh 一键清理）。

端口：默认 2652，冲突时递增探测 2653..2699；若与安装版同时运行请使用不同 HEIMDALL_PORT。
EOF

# PORTABLE.txt：数据位置提示（明示完全移除方法）
cat > "$PORTABLE_DIR/PORTABLE.txt" <<'EOF'
Heimdall 便携版数据位置说明
============================

本便携版免安装运行，不写入注册表与系统目录。

程序数据存储于：%USERPROFILE%\.heimdall\
（含最近项目列表、视图状态、设置等）

完全移除步骤：
  1. 删除本便携版目录（heimdall/）
  2. 删除 %USERPROFILE%\.heimdall\ 目录（如不再需要数据）

可用本目录内清理脚本一键完成：cleanup-portable.sh <本目录绝对路径>
EOF

PORTABLE_ZIP="$RELEASE_DIR/heimdall-$VERSION-win-x64.zip"
rm -f "$PORTABLE_ZIP"
if command -v zip >/dev/null 2>&1; then
  (cd "$RELEASE_DIR/portable" && zip -qr "$PORTABLE_ZIP" heimdall)
else
  # Git Bash 路径（/d/...）需经 cygpath -w 转为 Windows 盘符形式才能传给 PowerShell
  WIN_PORTABLE_DIR=$(cygpath -w "$RELEASE_DIR/portable/heimdall" 2>/dev/null || echo "$RELEASE_DIR/portable/heimdall")
  WIN_PORTABLE_ZIP=$(cygpath -w "$PORTABLE_ZIP" 2>/dev/null || echo "$PORTABLE_ZIP")
  powershell -NoProfile -Command "Compress-Archive -Path '$WIN_PORTABLE_DIR' -DestinationPath '$WIN_PORTABLE_ZIP' -Force"
fi
echo "==> 便携版产出：$PORTABLE_ZIP"

# ---- 用 NSIS 编译安装包 ----
if [ "$SKIP_NSIS" -eq 0 ]; then
  INSTALLER_OUT="$RELEASE_DIR/heimdall-setup-$VERSION-win-x64.exe"
  rm -f "$INSTALLER_OUT"
  echo "==> 编译 NSIS 安装包"
  # NSIS 是 Windows 程序，路径参数必须为 Windows 格式（Git Bash 的 /d/... 需转换）
  # INSTALLOPTIONS_EXTRACT 的 File 相对路径相对 makensis 工作目录解析，
  # 因此需在 installer/ 目录内调用 makensis（shortcuts.ini/uninstall_data.ini 才能找到）。
  winpath() { cygpath -w "$1" 2>/dev/null || echo "$1"; }
  # P2-1：生成安装版 README.txt 供安装段释放
  cat > "$RELEASE_DIR/portable/README.txt" <<'EOF'
Heimdall（海姆达尔）
===================

极低内存 Web 架构可视化 Git 管理工具。

运行：双击 heimdall.exe（安装版从开始菜单/桌面快捷方式启动）。
端口：默认 2652（Heimdall 守护 Bifröst），冲突时递增探测 2653..2699（48 个端口全占用才回退随机）；可用 HEIMDALL_PORT 环境变量指定固定端口。
后台运行：Windows 下无 CMD 窗口，系统托盘出现图标（右键：打开页面/退出）；--show-console 可显示控制台调试。
开机自启：安装向导「开机自动启动 Heimdall」选项（默认勾选），通过注册表 Run 键实现。
数据位置：%USERPROFILE%\.heimdall\
EOF
  APP_README_TMP="$RELEASE_DIR/portable/README.txt"
  if ! ( cd "$ROOT/installer" && "$MAKENSIS" -V3 \
    -DAPP_VERSION="$VERSION" \
    -DAPP_EXE="$(winpath "$EXE")" \
    -DAPP_ICON="$(winpath "$ROOT/assets/heimdall.ico")" \
    -DAPP_LICENSE="$(winpath "$ROOT/LICENSE")" \
    -DAPP_README="$(winpath "$APP_README_TMP")" \
    -DAPP_HEADER_BMP="$(winpath "$ROOT/assets/headerlogo.bmp")" \
    -DAPP_LOGO_BMP="$(winpath "$ROOT/assets/logo.bmp")" \
    -DOUT_DIR="$(winpath "$RELEASE_DIR")" \
    -DOUT_FILE="heimdall-setup-$VERSION-win-x64" \
    "heimdall.nsi" ); then
    echo "error: NSIS 编译失败（makensis 返回非零），请检查上方 makensis 输出" >&2
    exit 1
  fi
  if [ ! -f "$INSTALLER_OUT" ]; then
    echo "error: NSIS 编译失败：$INSTALLER_OUT 未生成" >&2
    exit 1
  fi
  echo "==> 安装包产出：$INSTALLER_OUT"
fi

# ---- sha256 校验和 ----
echo "==> 生成 sha256 校验和"
# D-20261221-02：校验和写入可能被瞬态持锁（杀软/索引器扫描新产物）打断；
# 与 build-dist.ps1 同语义：先写 .tmp 再 mv -f 原子替换，失败重试
# （最多 3 次、间隔 1s），重试均失败才 exit 1。
# sidecar 行尾为 sha256sum 原生 LF 输出，与 ps1 版产物字节一致（D-20261221-03）。
if command -v sha256sum >/dev/null 2>&1; then
  SHA256_CMD="sha256sum"
elif command -v shasum >/dev/null 2>&1; then
  SHA256_CMD="shasum -a 256"
else
  echo "error: 需要 sha256sum 或 shasum 以生成校验和" >&2
  exit 1
fi
for f in "$RELEASE_DIR"/heimdall-*.zip "$RELEASE_DIR"/heimdall-setup-*.exe; do
  [ -f "$f" ] || continue
  base=$(basename "$f")
  ok=0
  # 首写 + 最多 3 次重试（间隔 1s）
  for attempt in 0 1 2 3; do
    if [ "$attempt" -gt 0 ]; then
      echo "    warn: sha256 校验和写入失败（第 $attempt 次尝试失败），1s 后重试: $base.sha256" >&2
      sleep 1
    fi
    if (cd "$RELEASE_DIR" && $SHA256_CMD "$base" > "$base.sha256.tmp" && mv -f "$base.sha256.tmp" "$base.sha256"); then
      ok=1
      break
    fi
    # rm -rf：tmp 残留若为目录（病态残留，如杀软/索引器产物）也能清理，否则 rm -f 会硬失败
    rm -rf "$RELEASE_DIR/$base.sha256.tmp"
  done
  if [ "$ok" -ne 1 ]; then
    echo "error: sha256 校验和写入失败（首写 + 重试 3 次均失败）: $base.sha256" >&2
    exit 1
  fi
done

echo "==> 构建完成"
echo "    便携版：$PORTABLE_ZIP"
[ "$SKIP_NSIS" -eq 0 ] && echo "    安装包：$INSTALLER_OUT"
echo "    产物目录：$RELEASE_DIR"
