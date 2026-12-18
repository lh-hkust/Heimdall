<#
.SYNOPSIS
    Heimdall 全量验证脚本（PowerShell 版）：启动后端并运行全部 E2E 测试套件。
    Windows 环境下无需 Git Bash，可直接在 PowerShell 中执行。

.DESCRIPTION
    镜像脚本：本文件与 run-verification.sh 互为镜像，改动必须同步；
    frontend/tests/build-dist-test.mjs 静态断言两脚本等价（P2-3 双脚本漂移防护）。

    警告：脚本会 taskkill 所有 heimdall.exe 进程（含用户正在使用的桌面实例），
    因测试端口与默认端口同为 2652（AGENTS.md 单实例后端约束）——
    运行前请先手动退出 Heimdall 桌面实例（托盘「退出」）以免数据丢失。

    对标 run-verification.sh 的 PowerShell 实现：
      1. 版本一致性校验（backend/Cargo.toml 与 frontend/package.json）
      2. 清理残留 heimdall.exe 进程与 2652 端口占用
      3. 在 HEIMDALL_PORT=2652 启动 release 后端（日志到 backend/target/verify.log）
      4. 依次运行 frontend/tests/ 下全部 Playwright E2E 套件
      5. 运行 port-fallback / tray-smoke（后台模式独立子进程套件）
      6. 全部通过后输出 "All verification suites passed."

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/run-verification.ps1

.NOTES
    需先完成两端构建（scripts/build-dist.ps1 或 bash scripts/build-dist.sh）。
    测试端口固定 2652（HEIMDALL_PORT），与 AGENTS.md 约定一致。
    每个套件用超时保护（Start-Process + Wait-Process -Timeout，超时判失败）。
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

# ---- 路径（脚本位于 scripts/，ROOT 为仓库根）----
$SCRIPT_DIR = Split-Path -Parent $MyInvocation.MyCommand.Path
$ROOT = Split-Path -Parent $SCRIPT_DIR

function Write-Step($msg) { Write-Host "==> $msg" -ForegroundColor Cyan }
# Write-Fail：前置硬性检查（版本不一致/二进制超限/后端未就绪）仍立即退出
function Write-Fail($msg) { Write-Host "FAIL: $msg" -ForegroundColor Red; exit 1 }

# ---- 套件失败汇总（R3 修复，对齐 run-verification.sh）----
# R2 审计 §8.2 P1：原 Invoke-Suite 失败即 Write-Fail → exit 1，首个失败套件
# （e2e-smoke 的 `text=打开项目` 断言超时）会中止整个脚本，vcslog-framework
# 等靠后套件永不执行。现改为「记录失败但继续跑完，末尾汇总退出码」。
$script:FailedSuites = @()
function Write-SuiteFail($msg) {
    Write-Host "FAIL: $msg（失败或超时，继续执行后续套件）" -ForegroundColor Red
    $script:FailedSuites += $msg
}

# 原生命令忽略退出码执行（taskkill 找不到进程等场景退出码非零是正常情况，
# 但 $ErrorActionPreference='Stop' 下 2>$null 重定向会把 NativeCommandError
# 当作终止错误——这里统一用 ErrorActionPreference='Continue' + 捕获忽略）。
function Invoke-Native {
    param([string[]]$Args)
    $prevEAP = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        if ($Args.Length -eq 1) {
            & $Args[0] 2>$null | Out-Null
        } else {
            $exe = $Args[0]
            $params = $Args[1..($Args.Length - 1)]
            & $exe @params 2>$null | Out-Null
        }
    } catch {
        # 原生命令错误忽略（进程未找到等）
    }
    $ErrorActionPreference = $prevEAP
}

# ---- 版本一致性校验（单一版本源）----
Write-Step '版本一致性校验'
$CARGO_TOML = Join-Path $ROOT 'backend\Cargo.toml'
$PKG_JSON = Join-Path $ROOT 'frontend\package.json'
$cargoContent = Get-Content -Raw -Path $CARGO_TOML
$pkgContent = Get-Content -Raw -Path $PKG_JSON
$backendVersion = [regex]::Match($cargoContent, '^version\s*=\s*"([^"]+)"', 'Multiline').Groups[1].Value
$frontendVersion = [regex]::Match($pkgContent, '"version"\s*:\s*"([^"]+)"').Groups[1].Value
if (-not $backendVersion -or -not $frontendVersion) {
    Write-Fail "cannot read version fields (backend='$backendVersion', frontend='$frontendVersion')"
}
if ($backendVersion -ne $frontendVersion) {
    Write-Fail "version mismatch: backend=$backendVersion frontend=$frontendVersion"
}
Write-Host "version consistency OK ($backendVersion)"

# ---- 二进制体积断言（N1 配套：catch_unwind 需默认 unwind，移除 panic=abort）----
# 体积上限 12MB（R3 P2 统一：与 run-verification.sh / spec A8.1 / E2E 一致）。
# 用户明确「二进制上限可放宽 12MB 甚至 40MB 内均可，内存消耗极低才是核心目标」；
# 当前实测约 6.99MB，8MB 阈值余量仅 12.6% 偏紧，12MB 保留合理增长空间。
# 若超限说明 profile 或依赖失控。
Write-Step '二进制体积断言（limit 12MB）'
# V-2 修复（R5 / R4 审计 §4）：测试构建必须用 `VITE_E2E=1 npm run build`——
# `frontend/src/main.js:16` 仅在 `DEV || VITE_E2E==='1'` 下暴露 `window.__pinia`，
# VL-17 的 3 条 store 鉴别力断言依赖 `__pinia`（`waitForFunction(pinia._s.has('vcsLog'))`）。
# 不带 VITE_E2E 的 dist 会让 VL-17 永远超时（R3/R4 多轮 39/1 或 40/0 的真因之一）。
# 发行构建（build-dist.*）**不**设 VITE_E2E——生产 dist 不应暴露内部引用。
$BIN_PATH = Join-Path $ROOT 'backend\target\release\heimdall.exe'
$BIN_SIZE_LIMIT = 12 * 1024 * 1024
if (Test-Path $BIN_PATH) {
    $binSize = (Get-Item $BIN_PATH).Length
    if ($binSize -gt $BIN_SIZE_LIMIT) {
        Write-Fail "release binary size ${binSize}B exceeds limit ${BIN_SIZE_LIMIT}B (12MB)"
    }
    Write-Host "release binary size OK ($([math]::Round($binSize / 1KB))KB, limit 12MB)"
    # V-2 预检：dist 必须含 __pinia hook（VITE_E2E=1 构建标志）
    $distJs = Get-ChildItem -Path (Join-Path $ROOT 'frontend\dist\assets') -Filter '*.js' -ErrorAction SilentlyContinue
    $hasPiniaHook = $false
    foreach ($f in $distJs) {
        if (Select-String -Path $f.FullName -Pattern '__pinia' -Quiet) { $hasPiniaHook = $true; break }
    }
    if (-not $hasPiniaHook) {
        Write-Fail "dist 缺 __pinia hook——测试构建必须用 VITE_E2E=1 npm run build（见 AGENTS.md 验证执行规范）"
    } else {
        Write-Host "dist contains __pinia hook (VITE_E2E=1 build) OK"
    }
} else {
    Write-Host "WARN: release binary not found (跳过体积断言，需先构建)" -ForegroundColor Yellow
}


# 只终止监听指定端口的 heimdall（替代全量 taskkill /IM heimdall.exe：
# 后者会杀掉其它并发会话的后端）。
function Stop-HeimdallOnPort {
    param([int]$Port)
    $prevEAP = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $conns = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue
        foreach ($c in $conns) {
            $proc = Get-Process -Id $c.OwningProcess -ErrorAction SilentlyContinue
            if ($proc -and $proc.ProcessName -eq 'heimdall') {
                Invoke-Native @("taskkill", "/F", "/PID", "$($proc.Id)")
            }
        }
    } catch { }
    $ErrorActionPreference = $prevEAP
}

# ---- 清理残留后端进程（多实例竞争 2652 端口导致 flaky）----
Write-Step '清理占用 2652 的残留后端进程（仅按端口，不杀其它会话）'
Stop-HeimdallOnPort 2652
Start-Sleep -Seconds 1

# L1.4 修复（test-infra-ui-coverage）：清理无窗口 headless chrome 子进程。
# Playwright 启动的 chromium 是 node 的孙进程，套件超时被 Stop-Job 杀掉 node 后，
# chromium 可能残留累积导致主机内存压力 + 端口占用。本函数精确匹配测试用 chrome
# （MainWindowHandle=0 且命令行含 headless），不杀用户正在使用的 Chrome 窗口。
function Clear-HeadlessChromium {
    $prevEAP = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $procs = Get-CimInstance Win32_Process -Filter "name='chrome.exe'" -ErrorAction SilentlyContinue
        foreach ($p in $procs) {
            # 命令行含 headless（测试用 chrome），且无主窗口（非用户 Chrome）
            if ($p.CommandLine -match 'headless' -or $p.CommandLine -match '--user-data-dir.*test') {
                $proc = Get-Process -Id $p.ProcessId -ErrorAction SilentlyContinue
                if ($proc -and $proc.MainWindowHandle -eq 0) {
                    Invoke-Native @("taskkill", "/F", "/PID", "$($p.ProcessId)")
                }
            }
        }
    } catch { }
    $ErrorActionPreference = $prevEAP
}

# ---- 启动后端（测试端口 2652，日志到 backend/target/verify.log）----
# 注：Start-Process 的 RedirectStandardOutput 与 RedirectStandardError 不能
# 指向同一文件（PowerShell 限制，与 bash 的 2>&1 不同），因此用两个文件。
Write-Step '启动后端 (HEIMDALL_PORT=2652)'
$LOG_OUT = Join-Path $ROOT 'backend\target\verify.out.log'
$LOG_ERR = Join-Path $ROOT 'backend\target\verify.err.log'
if (Test-Path $LOG_OUT) { Remove-Item -Force $LOG_OUT }
if (Test-Path $LOG_ERR) { Remove-Item -Force $LOG_ERR }
# HEIMDALL_TEST=1 标记测试模式（跳过托盘 + 跳过自动打开浏览器），
# 与 HEIMDALL_PORT 解耦——HEIMDALL_PORT 仅控制端口，不影响桌面/测试行为。
# 详见 backend/src/main.rs 注释 + docs/explanation/design-principles.md D2/D3。
$env:HEIMDALL_PORT = '2652'
$env:HEIMDALL_TEST = '1'
$backend = Start-Process -FilePath (Join-Path $ROOT 'backend\target\release\heimdall.exe') `
    -WorkingDirectory $ROOT `
    -RedirectStandardOutput $LOG_OUT -RedirectStandardError $LOG_ERR `
    -PassThru -WindowStyle Hidden

# 等待后端可接受连接（最多 15s）
$ready = $false
for ($i = 0; $i -lt 30; $i++) {
    try {
        $resp = Invoke-WebRequest -Uri 'http://localhost:2652/api/fs/drives' -UseBasicParsing -TimeoutSec 2 -ErrorAction Stop
        if ($resp.StatusCode -eq 200) { $ready = $true; break }
    } catch {
        Start-Sleep -Milliseconds 500
    }
}
if (-not $ready) {
    Write-Fail '后端未在 15s 内就绪'
    Invoke-Native @("taskkill", "/F", "/PID", "$backend.Id")
}

# ---- 运行 E2E 套件 ----
function Invoke-SuiteWithEnv {
    param(
        [string]$TestFile,
        [int]$TimeoutSec = 120,
        [hashtable]$Env = @{}
    )
    $saved = @{}
    foreach ($k in $Env.Keys) {
        $saved[$k] = [Environment]::GetEnvironmentVariable($k)
        Set-Item -Path "env:$k" -Value $Env[$k]
    }
    try { Invoke-Suite -TestFile $TestFile -TimeoutSec $TimeoutSec }
    finally {
        foreach ($k in $Env.Keys) {
            if ($null -eq $saved[$k]) { Remove-Item -Path "env:$k" -ErrorAction SilentlyContinue }
            else { Set-Item -Path "env:$k" -Value $saved[$k] }
        }
    }
}

function Invoke-Suite {
    param(
        [string]$TestFile,
        [int]$TimeoutSec = 120,
        [switch]$NoProxy
    )
    $testPath = Join-Path $ROOT "frontend\tests\$TestFile"
    if (-not (Test-Path $testPath)) {
        Write-Host "WARN: 套件不存在，跳过 $TestFile" -ForegroundColor Yellow
        return
    }
    Write-Host "==> 运行 $TestFile (timeout ${TimeoutSec}s)"
    if ($NoProxy) {
        $env:NO_PROXY = 'localhost,127.0.0.1'
        $env:no_proxy = 'localhost,127.0.0.1'
        $env:HEIMDALL_PORT = '2652'
        $env:HEIMDALL_TEST = '1'
    }
    # 用 Start-Job 运行套件：job 在独立进程运行 node，输出由 job 捕获。
    # 不用 Start-Process -RedirectStandardOutput（实测重定向 stdout 到文件会
    # 破坏 Playwright Chromium 环境，导致 "Target page, context or browser
    # has been closed"——Chromium 与终端/句柄交互异常）。
    $jobRoot = $ROOT
    $job = Start-Job -ScriptBlock {
        param($root, $file)
        Set-Location (Join-Path $root 'frontend')
        & node "tests/$file" 2>&1
        exit $LASTEXITCODE
    } -ArgumentList $jobRoot, $TestFile

    if (-not (Wait-Job $job -Timeout $TimeoutSec)) {
        # 超时——kill job，记录失败但不中止后续套件
        Stop-Job $job -ErrorAction SilentlyContinue
        Remove-Job $job -Force -ErrorAction SilentlyContinue
        Remove-Item Env:NO_PROXY -ErrorAction SilentlyContinue
        Remove-Item Env:no_proxy -ErrorAction SilentlyContinue
        Remove-Item Env:HEIMDALL_PORT -ErrorAction SilentlyContinue
        Remove-Item Env:HEIMDALL_TEST -ErrorAction SilentlyContinue
        # L1.4 修复（test-infra-ui-coverage）：超时后清理无窗口 headless chrome
        # 子进程。Playwright 启动的 chromium 是 node 的孙进程，Stop-Job 只杀 node
        # 直接子进程，chromium 可能残留累积导致主机内存压力。
        Clear-HeadlessChromium
        Write-SuiteFail "$TestFile 超时（${TimeoutSec}s）"
        return
    }
    $out = Receive-Job $job
    $jobState = $job.State
    Remove-Job $job -Force -ErrorAction SilentlyContinue
    Remove-Item Env:NO_PROXY -ErrorAction SilentlyContinue
    Remove-Item Env:no_proxy -ErrorAction SilentlyContinue
    Remove-Item Env:HEIMDALL_PORT -ErrorAction SilentlyContinue
    Remove-Item Env:HEIMDALL_TEST -ErrorAction SilentlyContinue

    # 输出末行汇总（测试文件末尾打印 "N passed, M failed"）
    $out | Select-Object -Last 10 | ForEach-Object { Write-Host "  $_" }
    $summary = $out | Select-Object -Last 1
    if ($summary -match '(\d+)\s+failed' -and [int]$Matches[1] -gt 0) {
        Write-SuiteFail "$TestFile 有失败断言: $summary"
        return
    }
    # 零断言执行（0 passed, 0 failed）同样判失败——虚假通过的机制性根因
    if ($summary -match '^\s*0\s+passed' -or $summary -match '通过:\s*0\b') {
        Write-SuiteFail "$TestFile 零断言执行（0 passed）：$($jobState)"
        return
    }
    # 汇总行兼容英文（"N passed, M failed"）与中文（"通过: N, 失败: M" /
    # "全部通过 ✓"）两种格式——file-indexing-test.mjs 用中文汇总。
    if ($summary -notmatch 'passed' -and $summary -notmatch '通过') {
        Write-SuiteFail "$TestFile 无汇总行（可能运行异常）：$($jobState)"
    }
}

# ---- 已知 UI 文案漂移预检（R2 审计 §8.2 P1，对齐 run-verification.sh）----
# WelcomeTab 入口按钮文案已改为 `Open Project`（WelcomeTab.vue:43）；仍断言
# 旧文案「打开项目」的套件会超时失败。这里显式打印归因，避免误判为功能回归。
$staleFiles = Get-ChildItem -Path (Join-Path $ROOT 'frontend\tests') -Filter '*.mjs' -Recurse -ErrorAction SilentlyContinue |
    Where-Object { (Get-Content -Raw -Path $_.FullName -ErrorAction SilentlyContinue) -match 'text=打开项目' }
if ($staleFiles) {
    Write-Host 'WARN: 以下套件仍断言旧入口文案「打开项目」，实际 UI 为「Open Project」：' -ForegroundColor Yellow
    foreach ($f in $staleFiles) { Write-Host "  - $($f.Name)" -ForegroundColor Yellow }
    Write-Host 'WARN: 这些套件预期失败，归因=UI 文案漂移（非功能回归）' -ForegroundColor Yellow
}

# Phase 1 + Phase 2 套件（共享后端实例，HEIMDALL_PORT=2652）
# R4-8: 4 个新 crate 单测接入 runner（此前仅靠人工跑，CI/runner 均不执行）
Write-Step '4 crate unit tests'
& cargo test --release -p git-remote -p git-worktree -p git-discovery -p git-repo 2>&1 | ForEach-Object { Write-Host $_ }
if ($LASTEXITCODE -ne 0) { Write-Fail 'crate unit tests failed' }
Invoke-Suite 'e2e-smoke.mjs' 120
Invoke-Suite 'e2e-extended.mjs' 120
Invoke-Suite 'clone-test.mjs' 120
Invoke-Suite 'abort-test.mjs' 120
Invoke-Suite 'remaining-tests.mjs' 120
Invoke-Suite 'comprehensive-harness.mjs' 300
Invoke-Suite 'memory-test.mjs' 180
Invoke-Suite 'a40a41-final.mjs' 120
Invoke-Suite 'pipe-buffer-deadlock-test.mjs' 120
# process-exec-test.mjs：V1-V10 ProcessExecutor/GitExecutor 验收（执行/超时/环境清理/
#   run_utf8/并发限制/事件检测/输出解析/无弹窗/管道不死锁/行为保持）；依赖共享后端。
#   L3.4 修复：此前为孤儿套件（sh/ps1 均未纳入），接入 runner 避免 CI 永不执行。
Invoke-Suite 'process-exec-test.mjs' 180 -NoProxy
Invoke-Suite 'audit3-discard-test.mjs' 120
Invoke-Suite 'audit3-reset-test.mjs' 120
Invoke-Suite 'coverage-gap-test.mjs' 180
# 3.3.1 git-repo-model：GitRepository 抽象 + /api/repositories/* REST API（180s timeout）
# F-9 修复：原 ps1 未接入 git-repo-model.mjs，Windows 用户走 ps1 时本 change 的 E2E 从不执行。
# 与 run-verification.sh:101 对称（NO_PROXY + HEIMDALL_TEST + HEIMDALL_PORT 三件套）。
Invoke-Suite 'git-repo-model.mjs' 180 -NoProxy

# Phase 2 套件（NO_PROXY 环境变量防代理拦截 localhost）
Invoke-Suite 'phase2-line-staging-test.mjs' 60 -NoProxy
Invoke-Suite 'phase2-conflict-graph-test.mjs' 180 -NoProxy
Invoke-Suite 'phase2-stash-tag-blame-reset-history-branch-test.mjs' 120 -NoProxy
Invoke-Suite 'phase2-ui-test.mjs' 180 -NoProxy

# ---- Phase 3 套件（cherry-pick/rebase/worktree/submodule/remote/revert/gitignore/search）----
# phase3-e2e-test.mjs：69 项 API 验收（operation-state + 8 功能核心场景）
Invoke-Suite 'phase3-e2e-test.mjs' 300 -NoProxy
# phase3-ui-smoke-test.mjs：Playwright DOM 断言（仓库管理下拉/交互式 Rebase 入口/
# 管理远程/搜索框右键菜单/WorktreeDialog/冲突横幅 op_in_progress）
Invoke-Suite 'phase3-ui-smoke-test.mjs' 150 -NoProxy

# ---- project-model 专项套件（T0: 3.1.2 项目模型：ProjectInfo/文件树/路径穿越防护）----
Invoke-Suite 'project-model-test.mjs' 120 -NoProxy

# ---- 项目树文件操作专项套件（/projects/:id/file 的 create/delete/rename）----
# A25-A28：创建/删除/重命名 + 越界拒绝 + 关键目录保护 + CSRF + 404
Invoke-Suite 'project-file-ops-test.mjs' 120 -NoProxy

# ---- file-indexing 专项套件（3.2.3 文件索引：索引禁用/启用/VFS/搜索/设置 + UTF-8 panic 回归）----
Invoke-Suite 'file-indexing-test.mjs' 120 -NoProxy

# ---- editor-framework 专项套件（3.2.2 编辑器框架：A1-A7 验收 + 分屏/标签页/高亮/大文件占位）----
Invoke-Suite 'editor-framework-test.mjs' 300 -NoProxy

# ---- 后台运行 + 托盘套件（独立子进程，需先关闭共享后端释放 2652）----
Write-Step '关闭共享后端，释放 2652 端口（port-fallback/tray-smoke 需独立进程）'
Invoke-Native @("taskkill", "/F", "/PID", "$backend.Id")
Start-Sleep -Seconds 1
Stop-HeimdallOnPort 2652
Start-Sleep -Seconds 1

# port-fallback-test.mjs：A1c 默认端口启动、A2a/A2b 回退、A2c 显式冲突退出
Invoke-Suite 'port-fallback-test.mjs' 60
# tray-smoke-test.mjs：A4a 托盘进程、A4b 内存、A4c shutdown API、A11a 超时兜底
Invoke-Suite 'tray-smoke-test.mjs' 60
# config-bootstrap-test.mjs：A1 health phase、A3 SHUTDOWN_FILE、A4-A7 配置加载端到端、A9 about
# （独立 spawn 后端，临时 HEIMDALL_CONFIG_PATH + SHUTDOWN_FILE，需先关闭共享后端释放端口；
#   Node fetch 走代理会拦截 localhost，故用 -NoProxy）
Invoke-Suite 'config-bootstrap-test.mjs' 180 -NoProxy
# vfs-test.mjs：V1-V7 VFS 端到端验收（独立 spawn 后端，临时项目目录；V3 文件变更监听
#   250ms~2s 窗口断言 + V5 去抖动 coalesce + V6 TTL 命中/失效 + V7 路径遍历 400/404）
Invoke-Suite 'vfs-test.mjs' 180 -NoProxy
# vcslog-framework-test.mjs：VL-01~VL-17 VcsLog 框架验收（VcsLog API 端点/commits/refs/
# commit/changes/containing-branches/cache-invalidate/空仓库/detached HEAD/CSRF/分页/
# filter/多次打开/响应格式 + VL-17 UI 级 DOM 断言（Alt+G + store 数据链鉴别力）；
# 与 run-verification.sh 中同名套件镜像对齐）
Invoke-Suite 'vcslog-framework-test.mjs' 180 -NoProxy
# vcslog-store-test.mjs：vcsLog store 响应式回归（R2 P0-6）——PermanentGraph 必须用
#   shallowRef + 每次创建新 Map 实例替换（D6 不可变更新契约）；纯 Node ESM 导入 store
#   源码，不依赖后端/浏览器，秒级完成（与 run-verification.sh 镜像对齐）
Invoke-Suite 'vcslog-store-test.mjs' 60
# ---- git4idea-cmd-framework 专项套件（3.4.1 + 3.4.2 Git4Idea 命令框架 + Git Log 集成）----
# git4idea-cmd-test.mjs：A1~A10 全部验收（GitCommandExecutor 包装器/写操作后 refresh_state/
#   /api/repositories/:repo_id/log + /head 路由/GitLogProvider 生产实现/流式读取不阻塞 reactor/
#   head handler 统一抽象/detached HEAD/跨平台 CRLF/性能）
# R1 对齐：此前 ps1 缺此套件（sh 已有），Windows 用户走 ps1 时 A1-A10 从不执行（孤儿套件）。
# A10 用 200 个真实 git commit 做性能夹具（Windows 上约 90-150s），180s 会稳定超时。
Invoke-Suite 'git4idea-cmd-test.mjs' 360 -NoProxy
# ---- git-change-track 专项套件（3.3.2 Git 变更跟踪：porcelain 解析/XY 分类/Gutter/StageTracker/Refresh）----
# git-change-track-test.mjs：A1-A10 验收（修改自动显示/porcelain 解析/XY 分类/Editor Gutter/三方状态/
#   ChangeListManager/Refresh 触发/crate 接入/跨平台/性能）
# R1 对齐：此前 ps1 缺此套件（sh 已有），Windows 用户走 ps1 时 A1-A10 从不执行（孤儿套件）。
Invoke-Suite 'git-change-track-test.mjs' 180 -NoProxy

# ---- 阶段 3 剩余提案（3.4.3~3.4.11）新增能力 ----
Invoke-Suite 'stage3-remaining-test.mjs' 240 -NoProxy
# 3.4.19 / 3.4.20：Store Dir ignore + 全局 ignore + check-ignore 原因 + 分支管理对话框/缓存/--track
Invoke-Suite 'stage3-19-20-test.mjs' 240 -NoProxy
# 3.4.12 / 3.4.13：签名提交 + Hook 矩阵 + HTTP 认证挑战 + Push 预检/Fetch 分类
Invoke-Suite 'stage3-12-13-test.mjs' 420 -NoProxy
# 3.4.14 / 3.4.15：普通 rebase/预览/多选 cherry-pick + 冲突三栏/元数据/Continue 门禁
Invoke-Suite 'stage3-14-15-test.mjs' 420 -NoProxy
# 3.4.16 / 3.4.17：Annotate Gutter + Revision 四态内容 + 子模块 Diff
Invoke-Suite 'stage3-16-17-test.mjs' 420 -NoProxy
# 3.4.18：持久化 Log 索引 / 100k 首屏 / A14 刷新预算（含独立后端重启）
Invoke-Suite 'stage3-18-test.mjs' 600 -NoProxy
# R3 审计回归：工具窗提交/fixup/冲突三栏/VcsLog 右键 + 错误文案/tag/时间/push
Invoke-Suite 'stage3-r3-regressions-test.mjs' 240 -NoProxy
# R4 发行形态：桌面生命周期/项目选择器/CSRF 跨重启/离线横幅/安装器静态
Invoke-Suite 'stage4-release-runtime-test.mjs' 180 -NoProxy
# R5 产品可用性：U2/U3/U4/U6/U7/U8/U9
Invoke-Suite 'stage4-product-ux-test.mjs' 300 -NoProxy
# ---- 阶段 4 · 3.5.1 GitHub 集成 ----
# 本地 mock GitHub API：令牌不外泄、仓库分页、远程识别、PR 全链路、Issue 过滤 PR、CSRF、登出。
# 测试自带后端实例（动态端口 + 临时配置 + HEIMDALL_GITHUB_API_BASE），不依赖共享实例。
Invoke-Suite 'stage4-github-test.mjs' 300 -NoProxy
# ---- 阶段 4 · 3.5.1 GitHub UI 接线（浏览器）----
Invoke-Suite 'github-ui-wiring-test.mjs' 180 -NoProxy
# ---- 阶段 4 · 3.5.3 Modal Commit ----
# 默认模态开关 + 首次启动一次性同步 + 运行时切换持久化 + Author 覆盖真实生效 +
# UI：Ctrl+K 弹对话框（vs 非模态聚焦工具窗）/消息历史/ESC/Ctrl+Shift+K 推送预检。
Invoke-Suite 'stage4-modal-commit-test.mjs' 300 -NoProxy
# credential-store-test.mjs：A3/A4 ASKPASS 两阶段流程、A7 API CRUD、A8 向后兼容、
# A9 多账号隔离、A10 多平台隔离、A11 认证失败检测
# （独立 spawn 后端，临时 HEIMDALL_CONFIG_PATH + 专用端口 2960）
Invoke-Suite 'credential-store-test.mjs' 180 -NoProxy
# settings-general-test.mjs：3.2.4 配置中心化 Settings API 往返 + CSRF + 持久化 +
# 注销清理端到端（close→?path→delete）+ 路径白名单 + 幂等 + A3/A24 文件系统断言
# （独立 spawn 后端，临时 HEIMDALL_CONFIG_PATH + 专用端口 4652-4654）
Invoke-Suite 'settings-general-test.mjs' 180 -NoProxy
# diff-framework.mjs：3.3.3 Diff 框架（A12/A13/A20 缓存真实命中观测 + A14 Playwright UI 渲染
# + A15 chain + A16 413 阈值 + A21/A29 CSRF/路径穿越 + A22/A23/A24 静态配置 + A30 404 + A31 上限）
Invoke-Suite 'diff-framework.mjs' 180 -NoProxy
# diff-fix-test.mjs：冲突解决回归（B1 blocks 三路对齐 / B2 逐块 choices / B3 context 一致性）
# R2 审计 P1：此前为孤儿套件；P0-A 数据丢失正需此套件覆盖。
Invoke-Suite 'diff-fix-test.mjs' 150 -NoProxy

# ---- L3.3 对齐：ps1 补齐 sh 独有的 3 个套件（audit-sweep/ui-framework-test/ui-framework-a33-check）----
# 此前 ps1 缺这 3 个套件，导致 Windows 用户走 ps1 时这些验收从不执行（孤儿套件）。
# audit-sweep-test.mjs：AS-A12traversal（indexing=false traversal 分支）+ AS-UI-flow（RepoView 搜索 DOM 渲染）
#   + AS-port-leak（update_settings 后端口未泄漏）+ AS-B-err（update_settings save 失败 500 对照基线）
Invoke-Suite 'audit-sweep-test.mjs' 120 -NoProxy
# ---- ui-framework 专项套件（3.2.1 UI 框架：三栏布局/工具窗口/项目树/主题图标/设置UI/Welcome屏）----
# ui-framework-test.mjs：A1-A17 全部验收（IDE 布局/工具窗口/项目树/主题切换/设置/Welcome/Git 功能可达 + 文件操作 API + 路径穿越防护）
Invoke-Suite 'ui-framework-test.mjs' 120 -NoProxy
# ui-framework-a33-check.mjs：A33 静态检查（拖放实现 + 品牌显示源码存在性 + emit 接线验证）
Invoke-Suite 'ui-framework-a33-check.mjs' 30 -NoProxy

# ---- R2 修复轮（2026-11-04-R2 复审）专项 ----
Invoke-Suite 'r2-i18n-check.mjs' 60
Invoke-Suite 'r2-ui-fix-test.mjs' 300
Invoke-Suite 'picker-load-test.mjs' 180
Invoke-Suite 'csrf-restart-test.mjs' 200
Invoke-SuiteWithEnv 'desktop-soak-test.mjs' 320 @{ HEIMDALL_SOAK_SECONDS = '200' }
Invoke-Suite 'api-contract-test.mjs' 90
Invoke-Suite 'diff-quality-test.mjs' 240
& node (Join-Path $Root 'scripts/ux-metrics.mjs') --record (Join-Path $Root 'frontend/test-results/ux-metrics.json') 2>$null
Invoke-Suite 'e2e-chain-test.mjs' 200
Invoke-Suite 'ux-error-copy-test.mjs' 150

# ---- 2026-11-04 审计修复专项套件（UI/主题/工具窗/Action + i18n/错误体系/编辑器设置）----
Invoke-Suite 'audit-ui-fix-test.mjs' 240
Invoke-Suite 'audit-i18n-fix-test.mjs' 240 -NoProxy

# ---- ui-coverage 专项套件（test-infra-ui-coverage change，L2.1-L2.3）----
# ui-coverage-test.mjs：3 个 UI 覆盖缺口场景（git 子目录识别 / close-reopen / watcher 清理）
#   每个 scenario ≥ 3 条断言；接入 runner 避免「孤儿套件」（对齐 experience_new-e2e-not-wired-into-run-verification）
Invoke-Suite 'ui-coverage-test.mjs' 180 -NoProxy

# ---- blocked-harness（置于所有依赖共享后端的套件之后）----
# fixture 在 Windows 上创建 50000 个文件并 git add，600s 内无法完成；timeout
# 终止进程组时会连带杀掉共享后端。若与其他需要后端的套件混排，其后所有套件
# 会 ECONNREFUSED 假失败。此处放在最后一个依赖共享后端的套件之后；其后的
# collapse-unit / port-fallback / tray-smoke / config-bootstrap /
# credential-store / settings-general 均不依赖共享后端，不受影响。
Invoke-Suite 'blocked-harness.mjs' 600
# collapse-unit.mjs：A21 折叠纯函数单测（无需后端/浏览器）
Invoke-Suite 'collapse-unit.mjs' 60 -NoProxy


# 注：build-dist-test.mjs（A1a/A1b 端口文档、A5c/A6b 真实 /S 安装/卸载）由
# CI windows runner 单独执行（.github/workflows/ci.yml build-dist job），
# 不纳入本脚本避免本地+CI 重复 makensis 编译。

# ---- 收尾 + 汇总（R3：不再首失败即中止；所有套件跑完后统一报告）----
Stop-HeimdallOnPort 2652
Remove-Item Env:HEIMDALL_PORT -ErrorAction SilentlyContinue
Remove-Item Env:HEIMDALL_TEST -ErrorAction SilentlyContinue
if ($script:FailedSuites.Count -gt 0) {
    Write-Host ''
    Write-Host "FAILED suites ($($script:FailedSuites.Count)):" -ForegroundColor Red
    foreach ($s in $script:FailedSuites) { Write-Host "  - $s" -ForegroundColor Red }
    Write-Host 'Verification FAILED.' -ForegroundColor Red
    exit 1
}
Write-Host 'All verification suites passed.' -ForegroundColor Green
exit 0
