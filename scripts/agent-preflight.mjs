#!/usr/bin/env node
/**
 * Agent Preflight —— Coding Agent 提交前的唯一入口（R4 交付防线）。
 *
 * 设计目标（面向 Coding Agent）：
 * - **一条命令、明确的 PASS/FAIL、退出码即结论**（0 通过 / 1 阻断）；
 * - 每个失败都给出"下一步命令/文件位置"，避免 Agent 猜测；
 * - 默认 `--fast`（<60s，无需编译）；`--full` 追加 Rust 构建告警棘轮 + clippy。
 *
 * 检查项：
 *   1. 版本一致性（Cargo / package.json）
 *   2. cargo fmt --check
 *   3. ESLint（--max-warnings 0）
 *   4. i18n 静态守卫（frontend/tests/r2-i18n-check.mjs）
 *   5. 品牌/许可头（scripts/check-brand-headers.mjs）
 *   6. bundle 预算（dist 存在时）
 *   7. R5 机制守卫：错误文案（M4）、平台无关（M9）、Vue 同类模式/路由清单（M12）
 *   7. [--full] Rust 告警棘轮（ci/quality-baseline.json）
 *   8. [--full] clippy -D warnings
 *
 * 用法：
 *   node scripts/agent-preflight.mjs           # 快速（默认）
 *   node scripts/agent-preflight.mjs --full    # 完整（含编译，约 1-3 分钟）
 *   node scripts/agent-preflight.mjs --json    # 机器可读输出（供 Agent 解析）
 */
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
const WINDOWS = process.platform === 'win32'
const ARGS = new Set(process.argv.slice(2))
const FULL = ARGS.has('--full')
const JSON_OUT = ARGS.has('--json')

const results = []
function record(name, status, detail = '', hint = '') {
  results.push({ name, status, detail, hint })
  if (!JSON_OUT) {
    const icon = status === 'PASS' ? '✓' : status === 'FAIL' ? '✗' : '-'
    console.log(`${icon} ${name}${detail ? ' — ' + detail : ''}`)
    if (status === 'FAIL' && hint) console.log(`    → ${hint}`)
  }
}

function run(cmd, args, cwd = ROOT) {
  return spawnSync(cmd, args, {
    cwd,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
    windowsHide: true,
    env: { ...process.env, NO_COLOR: '1' },
  })
}

const npx = WINDOWS ? 'npx.cmd' : 'npx'

// ---- 1. 版本一致性 ----
try {
  const backend = fs.readFileSync(path.join(ROOT, 'backend', 'Cargo.toml'), 'utf8')
  const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, 'frontend', 'package.json'), 'utf8'))
  const m = backend.match(/^version\s*=\s*"([^"]+)"/m)
  const backendVersion = m ? m[1] : '(unknown)'
  if (backendVersion === pkg.version) record('版本一致性', 'PASS', `${pkg.version}`)
  else record('版本一致性', 'FAIL', `backend=${backendVersion} frontend=${pkg.version}`, '同步 backend/Cargo.toml 与 frontend/package.json 的 version')
} catch (e) {
  record('版本一致性', 'FAIL', String(e).slice(0, 120), '检查 Cargo.toml / package.json 是否存在')
}

// ---- 2. Rust 格式（仅本次变更的 .rs，避免全仓历史格式噪声）----
{
  const r = run(process.execPath, [path.join(ROOT, 'scripts', 'check-rust-fmt.mjs')])
  if (r.status === 0) record('rustfmt（变更文件）', 'PASS')
  else record('rustfmt（变更文件）', 'FAIL', (r.stderr || r.stdout || '').split(/\r?\n/).filter(Boolean).slice(-3).join(' | '), '对变更的 .rs 执行 rustfmt --edition 2021 <file>')
}

// ---- 3. ESLint ----
{
  const hasModules = fs.existsSync(path.join(ROOT, 'frontend', 'node_modules'))
  if (!hasModules) {
    record('ESLint', 'FAIL', 'frontend/node_modules 缺失', 'cd frontend && npm ci')
  } else {
    // 直接调用本地 eslint CLI（node + 入口 js），避免 Windows 上 npx.cmd
    // 需要 shell 才能 spawn 的坑（否则 spawn 失败会被误判成"存在 error"）。
    const eslintBin = path.join(ROOT, 'frontend', 'node_modules', 'eslint', 'bin', 'eslint.js')
    if (!fs.existsSync(eslintBin)) {
      record('ESLint', 'FAIL', 'eslint 未安装', 'cd frontend && npm ci')
    } else {
      const r = run(process.execPath, [eslintBin, '.', '--max-warnings', '0'], path.join(ROOT, 'frontend'))
      if (r.status === 0) record('ESLint', 'PASS')
      else {
        const firstLines = (r.stdout || '').split(/\r?\n/).filter((l) => /\s+error\s+/.test(l)).slice(0, 5).join(' | ')
        record('ESLint', 'FAIL', firstLines || (r.error ? r.error.message : '存在 error'), 'cd frontend && npm run lint:fix 后手工修复剩余问题')
      }
    }
  }
}

// ---- 4. i18n 静态守卫 ----
{
  const script = path.join(ROOT, 'frontend', 'tests', 'r2-i18n-check.mjs')
  const r = run(process.execPath, [script])
  if (r.status === 0) record('i18n 静态守卫', 'PASS')
  else {
    const last = (r.stdout || '').split(/\r?\n/).filter(Boolean).slice(-3).join(' | ')
    record('i18n 静态守卫', 'FAIL', last, '把新增中文文案迁入 frontend/src/i18n/zh-CN.js 并用 t() 引用')
  }
}

// ---- 4a. 错误文案可理解性（R5 M4）----
{
  const r = run(process.execPath, [path.join(ROOT, 'scripts', 'check-error-messages.mjs')])
  if (r.status === 0) record('错误文案可理解性（M4）', 'PASS')
  else record('错误文案可理解性（M4）', 'FAIL', (r.stderr || '').slice(0, 200), 'errors.codes 文案需含动作词（请/重试/检查...）且不含裸技术串')
}

// ---- 4b. 平台无关静态守卫（R5 M9）----
{
  const r = run(process.execPath, [path.join(ROOT, 'scripts', 'check-platform-guards.mjs')])
  if (r.status === 0) record('平台无关守卫（M9）', 'PASS')
  else record('平台无关守卫（M9）', 'FAIL', (r.stderr || '').slice(0, 200), '禁止裸 timeout / Windows 命令需平台守卫（scripts/check-platform-guards.mjs）')
}

// ---- 4c. Vue 同类模式 + 路由清单（R5 M12）----
{
  const r = run(process.execPath, [path.join(ROOT, 'scripts', 'check-vue-patterns.mjs')])
  if (r.status === 0) record('Vue 模式/路由清单（M12）', 'PASS')
  else record('Vue 模式/路由清单（M12）', 'FAIL', (r.stderr || '').slice(0, 200), '修 v-if+@open / v-html / 运行 gen-api-route-manifest.mjs --write')
}

// ---- 5. 品牌/许可 ----
{
  const r = run(process.execPath, [path.join(ROOT, 'scripts', 'check-brand-headers.mjs')])
  if (r.status === 0) record('品牌/许可头', 'PASS')
  else record('品牌/许可头', 'FAIL', (r.stderr || '').split(/\r?\n/).slice(0, 3).join(' | '), '替换残留版权头或登记 ci/brand-exceptions.json（需理由+到期）')
}

// ---- 6. bundle 预算 ----
{
  const dist = path.join(ROOT, 'frontend', 'dist', 'assets')
  if (!fs.existsSync(dist)) {
    record('bundle 预算', 'SKIP', 'frontend/dist 未构建', 'CI 在 build 之后运行；本地完整验证：cd frontend && npm run build')
  } else {
    const r = run(process.execPath, [path.join(ROOT, 'scripts', 'check-bundle-budget.mjs')])
    if (r.status === 0) record('bundle 预算', 'PASS')
    else record('bundle 预算', 'FAIL', (r.stderr || '').split(/\r?\n/).slice(0, 2).join(' | '), '拆包/按需加载；或经 PR 说明后 --update 基线')
  }
}

// ---- 7/8. Rust 告警 + clippy（--full） ----
if (FULL) {
  const args = [path.join(ROOT, 'scripts', 'check-rust-warnings.mjs'), '--clippy']
  const r = run(process.execPath, args)
  if (r.status === 0) record('Rust 告警棘轮 + clippy', 'PASS')
  else record('Rust 告警棘轮 + clippy', 'FAIL', (r.stderr || '').split(/\r?\n/).filter((l) => l.includes('FAIL')).slice(0, 3).join(' | '), '删除未使用代码/修复 clippy；见 ci/quality-baseline.json')
} else {
  record('Rust 告警棘轮 + clippy', 'SKIP', '使用 --full 执行', '完整验证（含编译）：node scripts/agent-preflight.mjs --full')
}

// ---- 汇总 ----
const failed = results.filter((r) => r.status === 'FAIL')
const summary = {
  ok: failed.length === 0,
  full: FULL,
  passed: results.filter((r) => r.status === 'PASS').length,
  failed: failed.length,
  skipped: results.filter((r) => r.status === 'SKIP').length,
  results,
}
if (JSON_OUT) {
  console.log(JSON.stringify(summary, null, 2))
} else {
  console.log(`\n[preflight] ${summary.ok ? 'PASS' : 'FAIL'}（passed=${summary.passed}, failed=${summary.failed}, skipped=${summary.skipped}）`)
  if (!summary.ok) {
    console.log('[preflight] 阻断项：' + failed.map((f) => f.name).join('、'))
    console.log('[preflight] 该门禁是提交前的强制步骤：修到全绿再提交（详见 docs/engineering/delivery-gates.md）')
  }
}
process.exit(summary.ok ? 0 : 1)