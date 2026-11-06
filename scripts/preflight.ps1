# Agent Preflight（PowerShell 包装）——提交前的唯一入口。
# 用法：powershell -ExecutionPolicy Bypass -File scripts/preflight.ps1 [-Full] [-Json]
param(
    [switch]$Full,
    [switch]$Json
)
$ErrorActionPreference = 'Stop'
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$args = @()
if ($Full) { $args += '--full' }
if ($Json) { $args += '--json' }
& node (Join-Path $ScriptDir 'agent-preflight.mjs') @args
exit $LASTEXITCODE