<#
.SYNOPSIS
    Heimdall 发行构建脚本（PowerShell 版）：一键产出便携版 zip 与 NSIS 安装包。
    Windows 环境下无需 Git Bash，可直接在 PowerShell 中执行。

.DESCRIPTION
    镜像脚本：本文件与 scripts/build-dist.sh 互为镜像，改动必须同步；
    frontend/tests/build-dist-test.mjs 静态断言两脚本等价（P2-3 双脚本漂移防护）。

    对标 scripts/build-dist.sh 的 PowerShell 实现：
      1. 版本一致性校验（backend/Cargo.toml 与 frontend/package.json 必须一致）
      2. 前置依赖检测（cargo / npm / makensis）
      3. 前端构建（npm ci + npm run build）并内嵌到后端（rust-embed）
      4. 打包便携版 zip（目录结构包，含 heimdall.exe + ico + README + PORTABLE.txt）
      5. 编译 NSIS 安装包（makensis，产物 heimdall-setup-<version>-win-x64.exe）
      6. 生成 sha256 校验和

    产物输出到 release/（gitignore）：
      release/heimdall-<version>-win-x64.zip        便携版
      release/heimdall-setup-<version>-win-x64.exe  安装包
      release/<产物>.sha256                         校验和

.PARAMETER SkipFrontend
    跳过前端构建与后端重编译（复用已有 backend/target/release/heimdall.exe）

.PARAMETER SkipNsis
    跳过 NSIS 安装包构建（仅产出便携版）

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/build-dist.ps1

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/build-dist.ps1 -SkipFrontend -SkipNsis

.NOTES
    需要：Rust 工具链（cargo）、Node.js 20+（npm）、NSIS 3.x（makensis，可选）。
    NSIS 检测：PATH 优先，其次探测 tauri 随附位置与 Program Files。
#>
[CmdletBinding()]
param(
    [switch]$SkipFrontend,
    [switch]$SkipNsis
)

$ErrorActionPreference = 'Stop'

# ---- 路径（脚本位于 scripts/，ROOT 为仓库根）----
$SCRIPT_DIR = Split-Path -Parent $MyInvocation.MyCommand.Path
$ROOT = Split-Path -Parent $SCRIPT_DIR
$RELEASE_DIR = Join-Path $ROOT 'release'

function Write-Step($msg) { Write-Host "==> $msg" -ForegroundColor Cyan }
function Write-Err($msg) { Write-Host "error: $msg" -ForegroundColor Red; exit 1 }

# =====================================================================
# 版本号单一源：backend/Cargo.toml 与 frontend/package.json
# =====================================================================
Write-Step '版本一致性校验'
$CARGO_TOML = Join-Path $ROOT 'backend\Cargo.toml'
$PKG_JSON = Join-Path $ROOT 'frontend\package.json'
if (-not (Test-Path $CARGO_TOML)) { Write-Err "找不到 $CARGO_TOML" }
if (-not (Test-Path $PKG_JSON)) { Write-Err "找不到 $PKG_JSON" }

$cargoContent = Get-Content -Raw -Path $CARGO_TOML
$pkgContent = Get-Content -Raw -Path $PKG_JSON
$backendVersion = [regex]::Match($cargoContent, '^version\s*=\s*"([^"]+)"', 'Multiline').Groups[1].Value
$frontendVersion = [regex]::Match($pkgContent, '"version"\s*:\s*"([^"]+)"').Groups[1].Value
if (-not $backendVersion -or -not $frontendVersion) {
    Write-Err "无法读取版本字段 (backend='$backendVersion' frontend='$frontendVersion')"
}
if ($backendVersion -ne $frontendVersion) {
    Write-Err "版本不一致：backend=$backendVersion frontend=$frontendVersion。请对齐两个文件的 version（见 docs/how-to/releasing.md）"
}
$VERSION = $backendVersion
Write-Host "==> 版本一致性 OK ($VERSION)"

# =====================================================================
# 前置依赖检测
# =====================================================================
Write-Step '前置依赖检测'
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Err '未检测到 Rust 工具链（cargo）。请安装 Rust：https://rustup.rs'
}
if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
    Write-Err '未检测到 Node.js（npm）。请安装 Node.js 20+：https://nodejs.org'
}

# NSIS 检测：PATH 优先，其次探测常见安装位置（tauri/Program Files）
$MAKENSIS = ''
if (-not $SkipNsis) {
    $makensisCmd = Get-Command makensis -ErrorAction SilentlyContinue
    if ($makensisCmd) {
        $MAKENSIS = $makensisCmd.Source
    } else {
        $candidates = @(
            "$env:LOCALAPPDATA\tauri\NSIS\Bin\makensis.exe",
            "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe",
            "$env:ProgramFiles\NSIS\makensis.exe",
            "${env:ProgramFiles(x86)}\NSIS\makensis.exe"
        )
        foreach ($cand in $candidates) {
            if ($cand -and (Test-Path $cand)) { $MAKENSIS = $cand; break }
        }
    }
    if (-not $MAKENSIS) {
        Write-Err '未检测到 NSIS（makensis）。请从 https://nsis.sourceforge.io/Download 下载 NSIS 3.x 并加入 PATH'
    }
    Write-Step "使用 NSIS: $MAKENSIS"
}

# =====================================================================
# 构建前端并内嵌（rust-embed 编译时读取 frontend/dist/）
# =====================================================================
$EXE = Join-Path $ROOT 'backend\target\release\heimdall.exe'
if (-not $SkipFrontend) {
    Write-Step '构建前端 (npm ci + npm run build)'
    Push-Location (Join-Path $ROOT 'frontend')
    try {
        npm ci
        if ($LASTEXITCODE -ne 0) { Write-Err 'npm ci 失败' }
        npm run build
        if ($LASTEXITCODE -ne 0) { Write-Err 'npm run build 失败' }
    } finally {
        Pop-Location
    }
    if (-not (Test-Path (Join-Path $ROOT 'frontend\dist\index.html'))) {
        Write-Err '前端构建失败：frontend/dist/index.html 未生成'
    }

    Write-Step '构建后端 release（内嵌前端）'
    # 审计 P1-4：touch src/main.rs 强制 rust-embed 重新嵌入前端 bundle
    # 用户记忆 experience_rust-embed-incremental-cache-stale-frontend.md：
    # cargo 增量编译可能跳过 rust-embed 嵌入（0.51s 跳过 vs 58s 全量），
    # 导致修改前端后跑 build-dist 仍嵌入旧前端 bundle
    (Get-Item (Join-Path $ROOT 'backend\src\main.rs')).LastWriteTime = Get-Date
    # D-20261218-01：rustc-LLVM OOM 防护——release profile 是 opt-level=z + thin-LTO +
    # codegen-units=1（内存峰值高），本机低空闲内存（<6GB）时链接期可能
    # memory allocation failed + STATUS_STACK_BUFFER_OVERRUN。构建前检查可用内存，
    # 并用 -j 限制并行 codegen 单元数压峰值（实测 -j2 稳定、体积不变 11.5MB）。
    $os = Get-CimInstance Win32_OperatingSystem
    $freeGB = [math]::round($os.FreePhysicalMemory / 1MB, 1)
    if ($freeGB -lt 4) {
        Write-Err "可用内存不足 ${freeGB}GB（需 >=4GB 空闲；LTO 链接期峰值高，建议关闭大型 IDE/浏览器后重试）"
    }
    Write-Host "    可用内存 ${freeGB}GB（>=4GB 前置检查通过）"
    $jobCount = [math]::Max(1, [math]::Min(2, $env:NUMBER_OF_PROCESSORS))
    Push-Location (Join-Path $ROOT 'backend')
    try {
        cargo build --release -j $jobCount
        if ($LASTEXITCODE -ne 0) { Write-Err 'cargo build --release 失败' }
    } finally {
        Pop-Location
    }
} else {
    Write-Step '跳过前端构建，复用现有二进制'
}
if (-not (Test-Path $EXE)) {
    Write-Err "后端二进制不存在：$EXE（请先完整构建，或去掉 -SkipFrontend）"
}

# =====================================================================
# 打包便携版 zip（目录结构包）
# =====================================================================
Write-Step '打包便携版 zip'
New-Item -ItemType Directory -Force -Path $RELEASE_DIR | Out-Null
$PORTABLE_DIR = Join-Path $RELEASE_DIR 'portable\heimdall'
if (Test-Path (Join-Path $RELEASE_DIR 'portable')) {
    Remove-Item -Recurse -Force (Join-Path $RELEASE_DIR 'portable')
}
New-Item -ItemType Directory -Force -Path $PORTABLE_DIR | Out-Null
Copy-Item $EXE (Join-Path $PORTABLE_DIR 'heimdall.exe')
Copy-Item (Join-Path $ROOT 'assets\heimdall.ico') (Join-Path $PORTABLE_DIR 'heimdall.ico')
Copy-Item (Join-Path $ROOT 'scripts\cleanup-portable.sh') (Join-Path $PORTABLE_DIR 'cleanup-portable.sh')

# README.txt：使用与配置说明
@'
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
'@ | Set-Content -Path (Join-Path $PORTABLE_DIR 'README.txt') -Encoding UTF8

# PORTABLE.txt：数据位置提示（明示完全移除方法）
@'
Heimdall 便携版数据位置说明
============================

本便携版免安装运行，不写入注册表与系统目录。

程序数据存储于：%USERPROFILE%\.heimdall\
（含最近项目列表、视图状态、设置等）

完全移除步骤：
  1. 删除本便携版目录（heimdall/）
  2. 删除 %USERPROFILE%\.heimdall\ 目录（如不再需要数据）

可用本目录内清理脚本一键完成：cleanup-portable.sh <本目录绝对路径>
'@ | Set-Content -Path (Join-Path $PORTABLE_DIR 'PORTABLE.txt') -Encoding UTF8

# 打包 zip（Compress-Archive 是 PowerShell 原生命令，无第三方依赖）
$PORTABLE_ZIP = Join-Path $RELEASE_DIR "heimdall-$VERSION-win-x64.zip"
if (Test-Path $PORTABLE_ZIP) { Remove-Item -Force $PORTABLE_ZIP }
$portableRoot = Split-Path -Parent $PORTABLE_DIR  # release/portable
Compress-Archive -Path $PORTABLE_DIR -DestinationPath $PORTABLE_ZIP -Force
if (-not (Test-Path $PORTABLE_ZIP)) {
    Write-Err "便携版 zip 打包失败：$PORTABLE_ZIP 未生成"
}
Write-Step "便携版产出：$PORTABLE_ZIP"

# =====================================================================
# 用 NSIS 编译安装包
# =====================================================================
$INSTALLER_OUT = Join-Path $RELEASE_DIR "heimdall-setup-$VERSION-win-x64.exe"
if (-not $SkipNsis) {
    if (Test-Path $INSTALLER_OUT) { Remove-Item -Force $INSTALLER_OUT }
    Write-Step '编译 NSIS 安装包'

    # 生成安装版 README.txt 供安装段释放（与 build-dist.sh 对齐）
    @'
Heimdall（海姆达尔）
===================

极低内存 Web 架构可视化 Git 管理工具。

运行：双击 heimdall.exe（安装版从开始菜单/桌面快捷方式启动）。
端口：默认 2652（Heimdall 守护 Bifröst），冲突时递增探测 2653..2699（48 个端口全占用才回退随机）；可用 HEIMDALL_PORT 环境变量指定固定端口。
后台运行：Windows 下无 CMD 窗口，系统托盘出现图标（右键：打开页面/退出）；--show-console 可显示控制台调试。
开机自启：安装向导「开机自动启动 Heimdall」选项（默认勾选），通过注册表 Run 键实现。
数据位置：%USERPROFILE%\.heimdall\
'@ | Set-Content -Path (Join-Path $RELEASE_DIR 'portable\README.txt') -Encoding UTF8
    $APP_README_TMP = Join-Path $RELEASE_DIR 'portable\README.txt'

    # NSIS 是 Windows 程序，PowerShell 下路径天然是 Windows 格式（无需转换）。
    # INSTALLOPTIONS_EXTRACT 的 File 相对路径相对 makensis 工作目录解析，
    # 因此需在 installer/ 目录内调用 makensis（shortcuts.ini/uninstall_data.ini 才能找到）。
    Push-Location (Join-Path $ROOT 'installer')
    try {
        & $MAKENSIS -V3 `
            "-DAPP_VERSION=$VERSION" `
            "-DAPP_EXE=$EXE" `
            "-DAPP_ICON=$ROOT\assets\heimdall.ico" `
            "-DAPP_LICENSE=$ROOT\LICENSE" `
            "-DAPP_README=$APP_README_TMP" `
            "-DAPP_HEADER_BMP=$ROOT\assets\headerlogo.bmp" `
            "-DAPP_LOGO_BMP=$ROOT\assets\logo.bmp" `
            "-DOUT_DIR=$RELEASE_DIR" `
            "-DOUT_FILE=heimdall-setup-$VERSION-win-x64" `
            'heimdall.nsi'
        if ($LASTEXITCODE -ne 0) {
            Write-Err 'NSIS 编译失败（makensis 返回非零），请检查上方 makensis 输出'
        }
    } finally {
        Pop-Location
    }
    if (-not (Test-Path $INSTALLER_OUT)) {
        Write-Err "NSIS 编译失败：$INSTALLER_OUT 未生成"
    }
    Write-Step "安装包产出：$INSTALLER_OUT"
}

# =====================================================================
# sha256 校验和
# =====================================================================
# 注：不用 Get-FileHash cmdlet（某些精简/加固 PowerShell 环境移除了该
# cmdlet），改用 .NET SHA256 直接计算，兼容 PowerShell 5.1。
function Get-Sha256 {
    param([string]$Path)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $stream = [System.IO.File]::OpenRead($Path)
        try {
            $bytes = $sha.ComputeHash($stream)
            return ([System.BitConverter]::ToString($bytes)).Replace('-', '').ToLower()
        } finally {
            $stream.Dispose()
        }
    } finally {
        $sha.Dispose()
    }
}

# D-20261221-02：sidecar 直写（Set-Content）遇瞬态持锁（杀软/索引器扫描新产物）
# 会抛「流不可读」，且 Set-Content 已先截断目标 → 0 字节残留 + 无重试 exit 1。
# D-20261221-03：PowerShell 5.1 Set-Content 以 CRLF 行尾写入，GNU sha256sum -c
# 将文件名尾部的 \r 视为文件名一部分必然假红（build-dist.sh 侧为 LF）。
# 修复：[IO.File]::WriteAllText 写 LF 内容到 .tmp → 回读校验 → Move-Item -Force
# 原子替换最终文件；失败重试（最多 3 次、间隔 1s），重试均失败才 exit 1。
# 产物与 build-dist.sh 字节一致（LF 行尾，sha256sum -c 可用）。
$SHA_SIDECAR_MAX_RETRIES = 3
function Write-Sha256Sidecar {
    param([string]$SidecarPath, [string]$Hash, [string]$Name)
    # LF 行尾 + 末尾换行（sha256sum 标准格式："hash␠␠name\n"）；内容全为
    # hex + ASCII 文件名，ASCII 编码无 BOM 无损。
    $content = "$Hash  $Name`n"
    $tmpPath = "$SidecarPath.tmp"
    # 首写 + 最多 $SHA_SIDECAR_MAX_RETRIES 次重试（间隔 1s）
    for ($attempt = 0; $attempt -le $SHA_SIDECAR_MAX_RETRIES; $attempt++) {
        try {
            # -Recurse：tmp 残留若为目录（病态残留，如杀软/索引器产物）也能清理，
            # 否则 Remove-Item 对目录会硬失败中断构建
            if (Test-Path -LiteralPath $tmpPath) { Remove-Item -Recurse -Force -LiteralPath $tmpPath }
            [System.IO.File]::WriteAllText($tmpPath, $content, [System.Text.Encoding]::ASCII)
            # 回读校验（防半写/截断落盘），通过后再原子替换最终文件
            $readBack = [System.IO.File]::ReadAllText($tmpPath)
            if ($readBack -ne $content) { throw "sidecar 回读内容不一致（长度 $($readBack.Length) != $($content.Length)）" }
            Move-Item -Force -LiteralPath $tmpPath -Destination $SidecarPath
            return
        } catch {
            # 清理 .tmp 残留；最终文件在 Move-Item 成功前不被触碰（原子性）
            Remove-Item -Recurse -Force -LiteralPath $tmpPath -ErrorAction SilentlyContinue
            if ($attempt -lt $SHA_SIDECAR_MAX_RETRIES) {
                Write-Host "    warn: sidecar 写入失败（第 $($attempt + 1) 次尝试），1s 后重试: $Name.sha256 — $($_.Exception.Message)" -ForegroundColor Yellow
                Start-Sleep -Seconds 1
            } else {
                Write-Err "sha256 sidecar 写入失败（首写 + 重试 $($SHA_SIDECAR_MAX_RETRIES) 次均失败）: $Name.sha256 — $($_.Exception.Message)"
            }
        }
    }
}

Write-Step '生成 sha256 校验和'
Get-ChildItem -Path $RELEASE_DIR -Filter 'heimdall-*.zip' | ForEach-Object {
    $hash = Get-Sha256 -Path $_.FullName
    Write-Sha256Sidecar -SidecarPath "$($_.FullName).sha256" -Hash $hash -Name $_.Name
    Write-Host "  $($_.Name).sha256"
}
if (-not $SkipNsis) {
    Get-ChildItem -Path $RELEASE_DIR -Filter 'heimdall-setup-*.exe' | ForEach-Object {
        $hash = Get-Sha256 -Path $_.FullName
        Write-Sha256Sidecar -SidecarPath "$($_.FullName).sha256" -Hash $hash -Name $_.Name
        Write-Host "  $($_.Name).sha256"
    }
}

# =====================================================================
# 汇总
# =====================================================================
Write-Step '构建完成'
Write-Host "    便携版：$PORTABLE_ZIP"
if (-not $SkipNsis) { Write-Host "    安装包：$INSTALLER_OUT" }
Write-Host "    产物目录：$RELEASE_DIR"
exit 0
