#!/usr/bin/env node
/**
 * 发行就绪校验（R4 交付防线 S7）。
 *
 * 校验 `ci/release-checklist.json` 的结构与"证据完整性"：
 * - 版本与 backend/Cargo.toml、frontend/package.json 一致；
 * - id 唯一、required/verify 字段合法；
 * - `--strict`：所有 required 项必须有 evidence（命令输出/日志路径/测试结果）。
 *
 * 用法：
 *   node scripts/check-release-readiness.mjs            # 结构校验
 *   node scripts/check-release-readiness.mjs --strict   # 发版前（要求 evidence 齐全）
 */
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
const LIST = path.join(ROOT, 'ci', 'release-checklist.json')
const STRICT = process.argv.includes('--strict')

if (!fs.existsSync(LIST)) {
  console.error('[release] 缺少 ci/release-checklist.json')
  process.exit(1)
}

let checklist
try {
  checklist = JSON.parse(fs.readFileSync(LIST, 'utf8'))
} catch (e) {
  console.error('[release] checklist JSON 解析失败：' + e.message)
  process.exit(1)
}

const backendVersion = (fs.readFileSync(path.join(ROOT, 'backend', 'Cargo.toml'), 'utf8').match(/^version\s*=\s*"([^"]+)"/m) || [])[1]
const pkgVersion = JSON.parse(fs.readFileSync(path.join(ROOT, 'frontend', 'package.json'), 'utf8')).version

const problems = []
if (checklist.version !== backendVersion) problems.push(`checklist.version=${checklist.version} ≠ backend=${backendVersion}`)
if (checklist.version !== pkgVersion) problems.push(`checklist.version=${checklist.version} ≠ frontend=${pkgVersion}`)

const items = Array.isArray(checklist.items) ? checklist.items : []
if (items.length === 0) problems.push('items 为空')
const seen = new Set()
for (const it of items) {
  if (!it.id || typeof it.id !== 'string') problems.push('存在缺少 id 的条目')
  else if (seen.has(it.id)) problems.push(`重复 id: ${it.id}`)
  else seen.add(it.id)
  if (!it.title) problems.push(`${it.id}: 缺少 title`)
  if (typeof it.required !== 'boolean') problems.push(`${it.id}: required 必须是 boolean`)
  if (!it.verify) problems.push(`${it.id}: 缺少 verify（如何验证）`)
  if (STRICT && it.required && !String(it.evidence || '').trim()) problems.push(`${it.id}: required 但缺少 evidence`)
}

if (problems.length) {
  console.error('[release] FAIL：')
  for (const p of problems) console.error('  - ' + p)
  process.exit(1)
}

const required = items.filter((i) => i.required).length
console.log(`[release] PASS（${items.length} 项，required=${required}，strict=${STRICT}）`)