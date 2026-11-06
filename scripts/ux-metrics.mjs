#!/usr/bin/env node
/**
 * UX 品质指标：基线校验 / 趋势记录（R5 M6）。
 *
 * 指标来源：frontend/tests/diff-quality-test.mjs 产出的 `frontend/test-results/ux-metrics.json`。
 * 设计：
 *  - `docs/engineering/ux-baseline.json` 入库，固定"好用"阈值；
 *  - 趋势写入 `frontend/test-results/ux-trend.jsonl`（不入库，保留最近 50 条）；
 *  - 默认不阻断：指标越界只 WARN（先观察 3 个版本），发版时可 `--check` 作为 checklist 证据。
 *
 * 用法：
 *   node scripts/ux-metrics.mjs --check [metrics.json]
 *   node scripts/ux-metrics.mjs --record <metrics.json>
 *   node scripts/ux-metrics.mjs --update <metrics.json>   # 人工更新基线（需评审）
 */
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
const BASELINE = path.join(ROOT, 'docs', 'engineering', 'ux-baseline.json')
const TREND = path.join(ROOT, 'frontend', 'test-results', 'ux-trend.jsonl')
const DEFAULT_METRICS = path.join(ROOT, 'frontend', 'test-results', 'ux-metrics.json')

const args = process.argv.slice(2)
const mode = args.includes('--record') ? 'record' : args.includes('--update') ? 'update' : args.includes('--check') ? 'check' : ''
const target = args.find((a) => !a.startsWith('--')) || DEFAULT_METRICS

function readJson(p) {
  return JSON.parse(fs.readFileSync(p, 'utf8'))
}

if (!fs.existsSync(BASELINE)) {
  console.error('[ux] FAIL: docs/engineering/ux-baseline.json 不存在')
  process.exit(1)
}
const baseline = readJson(BASELINE)
const problems = []
if (!baseline.metrics || typeof baseline.metrics !== 'object') problems.push('baseline.metrics 缺失')
for (const [key, rule] of Object.entries(baseline.metrics || {})) {
  if (rule && typeof rule === 'object') {
    if (rule.max !== undefined && rule.min !== undefined && rule.max < rule.min) {
      problems.push(`${key}: max < min`)
    }
  }
}

if (mode === 'update') {
  if (!fs.existsSync(target)) {
    console.error(`[ux] FAIL: 指标文件不存在: ${target}`)
    process.exit(1)
  }
  const m = readJson(target)
  baseline.updatedAt = new Date().toISOString().slice(0, 10)
  baseline.metrics = baseline.metrics || {}
  baseline.lastRun = {
    diff: m.diff || {},
    platform: m.platform || process.platform,
    generatedAt: m.generatedAt,
  }
  fs.writeFileSync(BASELINE, JSON.stringify(baseline, null, 2) + '\n')
  console.log('[ux] 已更新 docs/engineering/ux-baseline.json（请人工评审 diff）')
  process.exit(0)
}

if (mode === 'record') {
  if (!fs.existsSync(target)) {
    console.warn(`[ux] 跳过：指标文件不存在（先运行 diff-quality-test）: ${target}`)
    process.exit(0)
  }
  const m = readJson(target)
  fs.mkdirSync(path.dirname(TREND), { recursive: true })
  const rec = {
    at: new Date().toISOString(),
    platform: m.platform || process.platform,
    diff: m.diff || {},
  }
  let lines = []
  if (fs.existsSync(TREND)) {
    lines = fs.readFileSync(TREND, 'utf8').split(/\r?\n/).filter(Boolean).slice(-49)
  }
  lines.push(JSON.stringify(rec))
  fs.writeFileSync(TREND, lines.join('\n') + '\n')
  // 越界只 WARN，不阻断
  for (const [key, rule] of Object.entries(baseline.metrics || {})) {
    const value = lookup(m, key)
    if (value === undefined || value === null) continue
    if (rule.max !== undefined && value > rule.max) console.warn(`[ux] WARN ${key}=${value} > max=${rule.max}`)
    if (rule.min !== undefined && value < rule.min) console.warn(`[ux] WARN ${key}=${value} < min=${rule.min}`)
  }
  console.log(`[ux] 已记录趋势（${TREND}）`)
  process.exit(0)
}

// --check (schema + optional current values)
if (fs.existsSync(target)) {
  const m = readJson(target)
  for (const [key, rule] of Object.entries(baseline.metrics || {})) {
    const value = lookup(m, key)
    if (value === undefined || value === null) continue
    if (rule.max !== undefined && value > rule.max) problems.push(`${key}=${value} 超过 max=${rule.max}`)
    if (rule.min !== undefined && value < rule.min) problems.push(`${key}=${value} 低于 min=${rule.min}`)
  }
}

if (problems.length) {
  console.error(`[ux] FAIL（${problems.length} 项）`)
  for (const p of problems) console.error('  - ' + p)
  process.exit(1)
}
console.log(`[ux] PASS（baseline ${Object.keys(baseline.metrics || {}).length} 项）`)

function lookup(obj, dotted) {
  return dotted.split('.').reduce((acc, k) => (acc && typeof acc === 'object' ? acc[k] : undefined), obj)
}