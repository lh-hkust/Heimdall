#!/usr/bin/env bash
# Heimdall 便携版清理脚本：删除便携版解压目录与程序数据。
# 用法：bash scripts/cleanup-portable.sh <便携版解压目录绝对路径>
#
# 安全提示：本脚本会删除 %USERPROFILE%\.heimdall\（最近项目列表、设置、视图状态）。
# 如需保留程序数据，仅删除便携版目录即可，勿运行本脚本。
set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "用法: bash scripts/cleanup-portable.sh <便携版解压目录绝对路径>" >&2
  echo "示例: bash scripts/cleanup-portable.sh \"C:\\Users\\me\\Downloads\\heimdall\"" >&2
  exit 1
fi

PORTABLE_DIR="$(cd "$1" && pwd)"
if [ ! -f "$PORTABLE_DIR/heimdall.exe" ]; then
  echo "error: $PORTABLE_DIR 内未找到 heimdall.exe，确认是便携版解压目录" >&2
  exit 1
fi
# 防误删：目录名必须含 heimdall（防止误传 $HOME、C:\ 等危险路径）
case "$(basename "$PORTABLE_DIR")" in
  *heimdall*) ;;
  *)
    echo "error: 目录名 $(basename "$PORTABLE_DIR") 不含 heimdall，拒绝执行（防误删）" >&2
    exit 1
    ;;
esac

DATA_DIR="${USERPROFILE:-$HOME}/.heimdall"

echo "将删除："
echo "  便携版目录：$PORTABLE_DIR"
echo "  程序数据：  $DATA_DIR"
read -r -p "确认删除以上内容？(y/N) " answer
case "$answer" in
  y|Y|yes|YES) ;;
  *) echo "已取消。"; exit 1 ;;
esac

rm -rf "$PORTABLE_DIR"
rm -rf "$DATA_DIR"
echo "完成：便携版目录与程序数据已删除。"
