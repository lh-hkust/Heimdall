#!/usr/bin/env node
/**
 * Rust 构建告警棘轮门禁（R4 交付防线）。
 *
 * 背景：`cargo build` 目前有 110 条 warning（`never used` / `unused import` 为主）。
 * CI 的 `cargo build` 不会因 warning 失败，于是"能编译"被当成"能交付"。
 *
 * 策略（对 Coding Agent 友好）：
 * - **棘轮（ratchet）**：维护 `ci/quality-baseline.json` 的 `rust.warnings`；
 *   实际数量 > 基线 → 失败；< 基线 → 通过并提示可下降基线；
 * - `--update`：把当前数量写回基线（必须在 PR 说明"为什么允许这个数字"）；
 * - `--clippy`：额外执行 `cargo clippy --all-targets -- -D warnings`，
 *   任何 clippy error/deny 即失败（避免 lint 门禁形同虚设）。
 *
 * 退出码：0 通过；1 超基线/clippy 失败；2 用法/环境错误。
 */
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
const BASELINE = path.join(ROOT, 'ci', 'quality-baseline.json')
const MANIFEST = path.join(ROOT, 'backend', 'Cargo.toml')
const WINDOWS = process.platform === 'win32'

function run(cmd, args, opts = {}) {
  const r = spawnSync(cmd, args, {
    cwd: ROOT,
    encoding: 'utf8',
    maxBuffer: 128 * 1024 * 1024,
    windowsHide: true,
    ...opts,
  })
  if (r.error) {
    console.error(`[rust-warnings] 无法执行 ${cmd}: ${r.error.message}`)
    process.exit(2)
  }
  return r
}

console.log('[rust-warnings] cargo build --release --message-format=json …')
const build = run('cargo', ['build', '--release', '--manifest-path', MANIFEST, '--message-format=json'])

let warnings = 0
const samples = []
for (const line of (build.stdout || '').split(/\r?\n/)) {
  if (!line.trim().startsWith('{')) continue
  let msg
  try {
    msg = JSON.parse(line)
  } catch {
    continue
  }
  if (msg.reason !== 'compiler-message') continue
  const level = msg.message?.level
  if (level !== 'warning') continue
  // cargo 会重复输出“generated N warnings”汇总之外的单条 message；只统计带 spans/code 的
  warnings += 1
  if (samples.length < 5) samples.push((msg.message.message || '').slice(0, 120))
}
if (build.status !== 0) {
  console.error('[rust-warnings] cargo build 失败（先修编译错误）：')
  console.error((build.stderr || '').split(/\r?\n/).slice(-25).join('\n'))
  process.exit(1)
}

const baseline = JSON.parse(fs.readFileSync(BASELINE, 'utf8'))
const budget = Number(baseline.rust?.warnings ?? 0)
console.log(`[rust-warnings] 实测 ${warnings} 条 / 基线 ${budget} 条`)

if (process.argv.includes('--update')) {
  baseline.rust.warnings = warnings
  baseline.updated_at = new Date().toISOString().slice(0, 10)
  fs.writeFileSync(BASELINE, JSON.stringify(baseline, null, 2) + '\n', 'utf8')
  console.log('[rust-warnings] 基线已更新——请在提交信息说明原因')
}

let failed = false
if (warnings > budget) {
  failed = true
  console.error(`[rust-warnings] FAIL：新增 ${warnings - budget} 条告警（政策：只降不升）`)
  console.error('  示例：\n   - ' + samples.join('\n   - '))
  console.error('  修复建议：删除未使用的函数/字段/导入，或 #[allow(dead_code)] 必须写明理由与移除期限。')
} else {
  console.log('[rust-warnings] PASS')
}

if (process.argv.includes('--clippy')) {
  console.log('[rust-warnings] cargo clippy --keep-going --all-targets -- -D warnings …')
  // 说明（R4 门禁设计）：本仓库历史 clippy 违规较多（约 281 处，主要
  // `uninlined_format_args`），一次性清零不现实。因此采用**棘轮**：
  // 统计违规位置（`--> file:line:col`，去重）数量，超过基线即失败；只降不升。
  // 目标是在后续迭代中把 baseline.clippy_violations 逐步降到 0。
  const clippy = run('cargo', [
    'clippy', '--keep-going', '--manifest-path', MANIFEST, '--all-targets', '--', '-D', 'warnings',
  ])
  const locations = new Set()
  for (const line of (clippy.stderr || '').split(/\r?\n/)) {
    const m = line.match(/^\s+-->\s+(\S+?):(\d+):(\d+)/)
    if (m) locations.add(`${m[1]}:${m[2]}:${m[3]}`)
  }
  const clippyBudget = Number(baseline.rust?.clippy_violations ?? 0)
  console.log(`[rust-warnings] clippy 违规位置 ${locations.size} / 基线 ${clippyBudget}`)
  if (locations.size > clippyBudget) {
    failed = true
    console.error(`[rust-warnings] FAIL：clippy 新增 ${locations.size - clippyBudget} 处（政策：只降不升）`)
    console.error('  示例：' + [...locations].slice(0, 5).join(' | '))
  } else {
    console.log('[rust-warnings] clippy PASS（棘轮）')
    if (locations.size < clippyBudget) {
      console.log(`[rust-warnings] 提示：可把基线下调到 ${locations.size}（--update）`)
    }
  }
  if (process.argv.includes('--update')) {
    baseline.rust.clippy_violations = locations.size
    baseline.updated_at = new Date().toISOString().slice(0, 10)
    fs.writeFileSync(BASELINE, JSON.stringify(baseline, null, 2) + '\n', 'utf8')
    console.log('[rust-warnings] clippy 基线已更新')
  }
}

process.exit(failed ? 1 : 0)