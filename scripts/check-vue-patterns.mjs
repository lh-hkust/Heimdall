#!/usr/bin/env node
/**
 * Vue 同类缺陷模式静态守卫（R5 M12）。
 *
 * 规则：
 *  1. 同一元素同时出现 `v-if="..."` 与 `@open="..."`：懒挂载后 @open 可能不触发，
 *     R4 曾因此出现"项目选择器不初始化"的 P0；新代码必须拆开或用 @visible-change。
 *  2. `v-html` 必须紧邻 `eslint-disable-next-line vue/no-v-html`（显式转义说明）。
 *  3. 后端路由清单必须与 ci/api-routes.json 同步（见 gen-api-route-manifest.mjs）。
 */
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
const SRC = path.join(ROOT, 'frontend', 'src')
const EXC = path.join(ROOT, 'ci', 'vue-pattern-exceptions.json')
const EXCEPTIONS = fs.existsSync(EXC) ? (JSON.parse(fs.readFileSync(EXC, 'utf8')).exceptions || []) : []
const problems = []

function walk(dir, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name)
    if (e.isDirectory()) walk(p, out)
    else if (e.name.endsWith('.vue')) out.push(p)
  }
  return out
}

const isExcepted = (file, rule) =>
  EXCEPTIONS.some((x) => file.replace(/\\/g, '/').endsWith(x.file) && (x.rule === rule || x.rule === '*'))

for (const file of walk(SRC)) {
  const text = fs.readFileSync(file, 'utf8')
  const rel = path.relative(ROOT, file).replace(/\\/g, '/')

  // Rule 1: v-if + @open on the same element
  for (const m of text.matchAll(/<[a-zA-Z][^>]*>/gs)) {
    const tag = m[0]
    if (/\bv-if\s*=/.test(tag) && /\b@open\s*=/.test(tag) && !isExcepted(rel, 'lazy-open')) {
      const line = text.slice(0, m.index).split(/\r?\n/).length
      problems.push(`${rel}:${line}: 同一元素同时有 v-if 与 @open（懒挂载后 @open 可能不触发）`)
    }
  }

  // Rule 2: v-html without explicit eslint disable
  const lines = text.split(/\r?\n/)
  lines.forEach((line, idx) => {
    if (!/\bv-html\s*=/.test(line)) return
    const prev = (lines[idx - 1] || '').trim()
    const same = line.includes('eslint-disable-next-line vue/no-v-html')
    if (!same && !prev.includes('eslint-disable-next-line vue/no-v-html') && !isExcepted(rel, 'v-html')) {
      problems.push(`${rel}:${idx + 1}: v-html 未配 eslint-disable-next-line vue/no-v-html（需说明已转义）`)
    }
  })
}

// Rule 3: route manifest freshness
const gen = spawnSync(process.execPath, [path.join(ROOT, 'scripts', 'gen-api-route-manifest.mjs'), '--check'], {
  encoding: 'utf8', windowsHide: true,
})
if (gen.status !== 0) {
  problems.push('ci/api-routes.json 与 backend/src/api.rs 不一致（运行 gen-api-route-manifest.mjs --write）')
}

if (problems.length) {
  console.error(`[vue-patterns] FAIL（${problems.length} 项）`)
  for (const p of problems) console.error('  - ' + p)
  console.error('  → 修代码，或在 ci/vue-pattern-exceptions.json 登记有理由的例外')
  process.exit(1)
}
console.log('[vue-patterns] PASS（v-if+@open / v-html / 路由清单）')