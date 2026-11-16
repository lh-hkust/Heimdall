#!/usr/bin/env node
/**
 * Generate / verify the backend API route manifest (R5 M8).
 *
 * Why: contract tests only covered one write endpoint; a newly added route could
 * silently skip CSRF / JSON-error coverage. This script parses `backend/src/api.rs`
 * `.route(...)` declarations (path + HTTP methods) into `ci/api-routes.json`.
 *
 * Usage:
 *   node scripts/gen-api-route-manifest.mjs --write   # regenerate manifest
 *   node scripts/gen-api-route-manifest.mjs --check   # fail if manifest is stale
 */
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
// 路由分布在多个源文件：主 api.rs + 按领域拆分的子路由（3.5.1 起）。
// 3.5.x 审查：原为手工维护（api.rs + github_api.rs），新增 gitlab_api / trainer_api
// 时漏登记，导致 M8「前端写端点均在路由清单中」变红。改为自动枚举 backend/src/*_api.rs。
const SOURCES = [
  path.join(ROOT, 'backend', 'src', 'api.rs'),
  ...fs.readdirSync(path.join(ROOT, 'backend', 'src'))
    .filter((f) => f.endsWith('_api.rs'))
    .sort()
    .map((f) => path.join(ROOT, 'backend', 'src', f)),
]
const OUT = path.join(ROOT, 'ci', 'api-routes.json')
const METHODS = ['get', 'post', 'put', 'delete', 'patch']

export function parseRoutes(source) {
  const chunks = source.split('.route(')
  const byPath = new Map()
  for (const chunk of chunks.slice(1)) {
    // The path is the first string literal inside this .route(...) call.
    const m = chunk.match(/"([^"]+)"/)
    if (!m) continue
    const routePath = m[1]
    if (!routePath.startsWith('/')) continue
    const methods = METHODS.filter((verb) =>
      new RegExp('\\b' + verb + '\\s*\\(').test(chunk.slice(0, 600)),
    )
    if (methods.length === 0) continue
    const full = '/api' + routePath
    const prev = byPath.get(full) || new Set()
    for (const v of methods) prev.add(v.toUpperCase())
    byPath.set(full, prev)
  }
  return [...byPath.entries()]
    .map(([p, set]) => ({ path: p, methods: [...set].sort() }))
    .sort((a, b) => a.path.localeCompare(b.path))
}

const sources = SOURCES.filter((file) => fs.existsSync(file))
const byPath = new Map()
for (const file of sources) {
  const parsed = parseRoutes(fs.readFileSync(file, 'utf8'))
  for (const route of parsed) {
    const prev = byPath.get(route.path) || new Set()
    for (const method of route.methods) prev.add(method)
    byPath.set(route.path, prev)
  }
}
const routes = [...byPath.entries()]
  .map(([p, set]) => ({ path: p, methods: [...set].sort() }))
  .sort((a, b) => a.path.localeCompare(b.path))
const manifest = {
  generatedFrom: sources.map((file) => path.relative(ROOT, file).replace(/\\/g, '/')),
  note: '由 scripts/gen-api-route-manifest.mjs 生成；新增/变更路由必须重新 --write 并让契约测试覆盖。',
  routes,
}
const serialized = JSON.stringify(manifest, null, 2) + '\n'

const CHECK = process.argv.includes('--check')
const WRITE = process.argv.includes('--write')
if (!CHECK && !WRITE) {
  console.error('用法: node scripts/gen-api-route-manifest.mjs --write|--check')
  process.exit(2)
}

if (WRITE) {
  fs.mkdirSync(path.dirname(OUT), { recursive: true })
  fs.writeFileSync(OUT, serialized)
  console.log(`[api-routes] 已写入 ${routes.length} 条路由 → ci/api-routes.json`)
  process.exit(0)
}

// --check
if (!fs.existsSync(OUT)) {
  console.error('[api-routes] FAIL: ci/api-routes.json 不存在，请运行 --write')
  process.exit(1)
}
const current = fs.readFileSync(OUT, 'utf8')
if (current !== serialized) {
  console.error('[api-routes] FAIL: ci/api-routes.json 与路由源文件不一致')
  const oldRoutes = new Set((JSON.parse(current).routes || []).map((r) => r.path))
  const newRoutes = new Set(routes.map((r) => r.path))
  for (const p of newRoutes) if (!oldRoutes.has(p)) console.error('  + 新路由未登记: ' + p)
  for (const p of oldRoutes) if (!newRoutes.has(p)) console.error('  - 已删除路由仍登记: ' + p)
  console.error('  修复: node scripts/gen-api-route-manifest.mjs --write')
  process.exit(1)
}
console.log(`[api-routes] PASS（${routes.length} 条路由，与源码一致）`)