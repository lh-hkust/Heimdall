#!/usr/bin/env node
/**
 * 错误文案可理解性静态检查（R5 M4）。
 *
 * 目标：用户可见错误必须回答「发生了什么 + 用户可做什么」。
 * 检查 `frontend/src/i18n/zh-CN.js` 的 `errors.codes` 目录：
 *   1. 契约中的每个 code 都有文案；
 *   2. 文案包含至少一个动作词（请/重试/检查/...）；
 *   3. 文案不包含裸技术标记（fatal:/exit_code/stderr:/undefined/null）。
 *
 * 用法：node scripts/check-error-messages.mjs [--json]
 */
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
const CATALOG = path.join(ROOT, 'frontend', 'src', 'i18n', 'zh-CN.js')
const CONTRACT = path.join(ROOT, 'ci', 'error-message-contract.json')
const JSON_OUT = process.argv.includes('--json')

const contract = JSON.parse(fs.readFileSync(CONTRACT, 'utf8'))
const source = fs.readFileSync(CATALOG, 'utf8')

// Extract the `errors: { ... codes: { ... } }` block.
const codesStart = source.indexOf('codes:')
if (codesStart < 0) {
  console.error('[error-copy] FAIL: 未找到 errors.codes 目录')
  process.exit(1)
}
const blockStart = source.indexOf('{', codesStart)
let depth = 0
let blockEnd = -1
for (let i = blockStart; i < source.length; i++) {
  if (source[i] === '{') depth++
  else if (source[i] === '}') {
    depth--
    if (depth === 0) { blockEnd = i; break }
  }
}
if (blockEnd < 0) {
  console.error('[error-copy] FAIL: errors.codes 块不完整')
  process.exit(1)
}
const block = source.slice(blockStart + 1, blockEnd)
const entries = {}
for (const m of block.matchAll(/([A-Z][A-Z0-9_]+)\s*:\s*'([^']*)'/g)) {
  entries[m[1]] = m[2]
}

const problems = []
for (const code of contract.codes) {
  const msg = entries[code]
  if (!msg) {
    problems.push(`${code}: 目录缺少文案`)
    continue
  }
  if (msg.trim().length < 6) problems.push(`${code}: 文案过短（<6 字符）: "${msg}"`)
  if (!contract.actionWords.some((w) => msg.includes(w))) {
    problems.push(`${code}: 缺少动作词（用户不知道下一步做什么）: "${msg}"`)
  }
  for (const bad of contract.forbiddenSubstrings) {
    if (msg.includes(bad)) problems.push(`${code}: 含裸技术标记 "${bad}": "${msg}"`)
  }
  if (msg.trim() === code) problems.push(`${code}: 文案等于错误码`)
}

if (JSON_OUT) {
  console.log(JSON.stringify({ ok: problems.length === 0, problems, checked: contract.codes.length }, null, 2))
} else if (problems.length) {
  console.error(`[error-copy] FAIL（${problems.length} 项）`)
  for (const p of problems) console.error('  - ' + p)
  console.error('  → 修改 frontend/src/i18n/zh-CN.js 的 errors.codes（包含动作词）')
} else {
  console.log(`[error-copy] PASS（${contract.codes.length} 个错误码均含动作词）`)
}
process.exit(problems.length ? 1 : 0)