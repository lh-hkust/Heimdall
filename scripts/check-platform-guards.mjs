#!/usr/bin/env node
/**
 * 平台无关静态守卫（R5 M9）。
 *
 * 规则：
 *  A. scripts/*.sh 中禁止裸 `timeout `（macOS 无 GNU timeout；必须走 run_with_timeout）。
 *  B. scripts/ 与 frontend/tests/ 中出现 Windows 专属命令（taskkill/powershell/wmic/choco/reg add）
 *     时，文件必须含平台守卫（process.platform / uname / MSYS / OSTYPE / WINDIR）。
 *     .ps1 脚本本身即 Windows-only，跳过规则 B。
 *
 * 例外：ci/platform-guard-exceptions.json（{file, rule, reason}），仅允许有理由的例外。
 */
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
const EXC = path.join(ROOT, 'ci', 'platform-guard-exceptions.json')
const EXCEPTIONS = fs.existsSync(EXC) ? (JSON.parse(fs.readFileSync(EXC, 'utf8')).exceptions || []) : []
const WIN_TOKENS = /\b(taskkill|powershell|wmic|choco|reg\s+add|cmd\s+\/\/?c)\b/i
const GUARDS = /\b(process\.platform|uname|MSYS|OSTYPE|WINDIR|IsWindows)\b/

function walk(dir, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    if (e.name === 'node_modules' || e.name === '.git') continue
    const p = path.join(dir, e.name)
    if (e.isDirectory()) walk(p, out)
    else if (/\.(mjs|sh|ps1)$/.test(e.name)) out.push(p)
  }
  return out
}

const files = [
  ...walk(path.join(ROOT, 'scripts')),
  ...walk(path.join(ROOT, 'frontend', 'tests')),
]
const problems = []
const isExcepted = (file, rule) =>
  EXCEPTIONS.some((x) => file.replace(/\\/g, '/').endsWith(x.file) && (x.rule === rule || x.rule === '*'))

// Rule A: bare `timeout` in shell scripts
for (const file of files.filter((f) => f.endsWith('.sh'))) {
  const lines = fs.readFileSync(file, 'utf8').split(/\r?\n/)
  // Locate the run_with_timeout wrapper body (allowed to call timeout itself).
  let wrapperStart = -1
  let wrapperEnd = -1
  for (let i = 0; i < lines.length; i++) {
    if (/^\s*run_with_timeout\s*\(\)\s*\{/.test(lines[i])) {
      wrapperStart = i
      let depth = 0
      for (let j = i; j < lines.length; j++) {
        depth += (lines[j].match(/\{/g) || []).length
        depth -= (lines[j].match(/\}/g) || []).length
        if (depth <= 0 && j > i) { wrapperEnd = j; break }
      }
      break
    }
  }
  lines.forEach((line, idx) => {
    const trimmed = line.trim()
    if (!trimmed || trimmed.startsWith('#')) return
    if (!/(^|[^_A-Za-z])timeout\s+/.test(line)) return
    if (line.includes('run_with_timeout')) return
    if (wrapperStart >= 0 && idx >= wrapperStart && idx <= wrapperEnd) return
    const rel = path.relative(ROOT, file).replace(/\\/g, '/')
    if (isExcepted(rel, 'bare-timeout')) return
    problems.push(`${rel}:${idx + 1}: 裸 timeout（macOS 无 GNU timeout，请用 run_with_timeout）`)
  })
}

// Rule B: Windows-only commands need a platform guard
for (const file of files.filter((f) => !f.endsWith('.ps1'))) {
  const text = fs.readFileSync(file, 'utf8')
  // Count only "executable" lines: comments / grep patterns are not commands.
  const offending = text.split(/\r?\n/).filter((line) => {
    const t = line.trim()
    if (!t || t.startsWith('#') || t.startsWith('//') || t.startsWith('*')) return false
    if (file.endsWith('.sh') && /\b(grep|echo|printf)\b/.test(line)) return false
    return WIN_TOKENS.test(line)
  })
  if (offending.length === 0) continue
  if (GUARDS.test(text)) continue
  const rel = path.relative(ROOT, file).replace(/\\/g, '/')
  if (isExcepted(rel, 'win-command-unGuarded')) continue
  problems.push(`${rel}: 使用 Windows 专属命令但缺少平台守卫（process.platform/uname/OSTYPE 等）`)
}

if (problems.length) {
  console.error(`[platform-guard] FAIL（${problems.length} 项）`)
  for (const p of problems) console.error('  - ' + p)
  console.error('  → 修代码，或在 ci/platform-guard-exceptions.json 登记有理由的例外')
  process.exit(1)
}
console.log(`[platform-guard] PASS（${files.length} 个文件）`)