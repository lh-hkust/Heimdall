#!/usr/bin/env node
/**
 * 前端 bundle 体积预算门禁（R4 交付防线）。
 *
 * 为什么需要：`vite build` 只给“>500kB”的提示，不会失败；本次审计时
 * index 已达 1.21MB、element 932KB，且无人察觉。预算门禁把“体积增长”
 * 变成 CI 必红，避免发行包持续膨胀。
 *
 * 用法：
 *   node scripts/check-bundle-budget.mjs            # 校验 dist 产物
 *   node scripts/check-bundle-budget.mjs --update   # 更新基线（需在 PR 说明）
 *
 * 退出码：0 通过；1 超预算或缺少产物；2 用法错误。
 */
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
const DIST = path.join(ROOT, 'frontend', 'dist', 'assets')
const BASELINE = path.join(ROOT, 'ci', 'quality-baseline.json')

function fail(msg) {
  console.error(`[bundle-budget] FAIL: ${msg}`)
  process.exit(1)
}

if (!fs.existsSync(DIST)) fail(`未找到 ${DIST}（先运行 frontend/npm run build）`)

const baseline = JSON.parse(fs.readFileSync(BASELINE, 'utf8'))
const budgets = baseline.frontend?.bundle_bytes || {}

/** 从文件名（index-XXXX.js / element-XXXX.js / index-XXXX.css）推断逻辑分组。 */
function groupOf(name) {
  // Vite 产物形如 `index-D2jJqFw_.js` / `vue-CYISDd-b.js`（hash 中可能含 `-`），
  // 因此按**第一个** `-` 切 base，并按扩展名分组：`index.js` / `index.css`。
  const ext = name.endsWith('.css') ? 'css' : 'js'
  const base = name.split('-')[0]
  return `${base}.${ext}`
}

const files = fs.readdirSync(DIST).filter((f) => /\.(js|css)$/.test(f))
if (files.length === 0) fail('dist/assets 为空')

const measured = {}
for (const f of files) {
  const g = groupOf(f)
  const size = fs.statSync(path.join(DIST, f)).size
  measured[g] = Math.max(measured[g] || 0, size)
}

let failed = false
const rows = []
for (const [group, budget] of Object.entries(budgets)) {
  const actual = measured[group]
  if (actual === undefined) {
    rows.push({ group, actual: '-', budget, verdict: 'MISSING' })
    console.warn(`[bundle-budget] 警告：基线中的分组 "${group}" 未在 dist 中出现（可能已改名/拆分）`)
    continue
  }
  const ok = actual <= budget
  rows.push({ group, actual, budget, verdict: ok ? 'OK' : 'OVER' })
  if (!ok) failed = true
}
// 未登记的分组：允许但提示（新增 chunk 需显式登记，防止"拆包绕过预算"）
for (const group of Object.keys(measured)) {
  if (!(group in budgets)) console.warn(`[bundle-budget] 警告：未登记的新分组 "${group}"（${measured[group]} 字节），请在 ci/quality-baseline.json 登记预算`)
}

console.table(rows.map((r) => ({
  分组: r.group,
  实际: r.actual,
  预算: r.budget,
  判定: r.verdict,
})))

// G2 修复（2026-12-21）：--update 必须在 failed exit(1) 之前可达——此前 OVER 态下
// exit(1) 挡在 --update 分支前，「说明理由后 --update」指引永不可执行，
// 曾三次被迫等值手工登记（见 quality-baseline.json _comment）。语义：
// - 无 --update：行为不变（OVER exit 1 / PASS exit 0）
// - 有 --update：OVER 态先按实测写基线再 exit 0（登记后重跑即 PASS）
const updateRequested = process.argv.includes('--update')

if (failed && !updateRequested) {
  console.error('[bundle-budget] 超预算。请拆包/按需加载（dynamic import）或说明原因后 --update 基线。')
  process.exit(1)
}

if (updateRequested) {
  baseline.frontend.bundle_bytes = measured
  baseline.updated_at = new Date().toISOString().slice(0, 10)
  fs.writeFileSync(BASELINE, JSON.stringify(baseline, null, 2) + '\n', 'utf8')
  console.log(failed
    ? '[bundle-budget] OVER 项已按实测登记基线（请在提交信息说明理由）'
    : '[bundle-budget] 基线已更新（请在提交信息说明理由）')
  process.exit(0)
}
console.log('[bundle-budget] PASS')