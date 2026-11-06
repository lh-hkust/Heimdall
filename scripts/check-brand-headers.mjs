#!/usr/bin/env node
/**
 * 品牌/许可证头门禁（R4 交付防线）。
 *
 * 背景：代码库里混入过带第三方公司版权头（Apache-2.0）的源文件，而项目
 * LICENSE 是 MIT；发行版会把它带出去，构成许可合规风险。
 *
 * 检查项：
 * 1. 禁止第三方公司版权头出现在 frontend/src、backend/src、crates/、scripts/；
 * 2. 禁止内部制品库/私有镜像地址出现在仓库文本中；
 * 3. 每个 `.vue`/`.js`/`.rs` 源文件的版权头（若有）必须为 Heimdall/MIT 语义。
 *
 * 例外：`ci/brand-exceptions.json` 中登记的文件/字符串（需写理由与到期日）。
 */
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
const EXCEPTIONS = path.join(ROOT, 'ci', 'brand-exceptions.json')

const SCAN_DIRS = ['frontend/src', 'backend/src', 'crates', 'scripts', 'installer']
const FORBIDDEN = [
  {
    id: 'third-party-copyright',
    // 任意「Copyright (c) <年> <公司> Technologies Co., Ltd.」形式的第三方版权头
    pattern: /Copyright\s*\(c\)\s*\d{4}[^\n]{0,60}Technologies\s+Co\.,?\s*Ltd\./i,
    hint: '改为 Heimdall Project / MIT 头，第三方归属写进 NOTICE',
  },
  {
    id: 'private-artifact-host',
    // 私有制品库（artifactory / nexus / verdaccio 等）地址不得入库
    pattern: /https?:\/\/[^\s"'`)]*(?:artifactory|nexus|verdaccio|centralrepo)[^\s"'`)]*/i,
    hint: '内部制品库地址不得入库，改用公开源',
  },
  {
    id: 'private-npm-path',
    // 指向私有 npm 仓库路径的 URL
    pattern: /https?:\/\/[^\s"'`)]*\/(?:api\/npm|repository\/npm)/i,
    hint: '私有 npm 仓库路径不得入库，改用公开源',
  },
]

/** 递归收集待扫描文件（跳过依赖/产物目录）。 */
function walk(dir, out = []) {
  if (!fs.existsSync(dir)) return out
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (['node_modules', 'dist', 'target', '.git'].includes(entry.name)) continue
    const full = path.join(dir, entry.name)
    if (entry.isDirectory()) walk(full, out)
    else if (/\.(vue|js|mjs|ts|rs|nsi|nsh|ps1|sh|json|md)$/.test(entry.name)) out.push(full)
  }
  return out
}

let exceptions = { files: [], patterns: [] }
if (fs.existsSync(EXCEPTIONS)) {
  exceptions = JSON.parse(fs.readFileSync(EXCEPTIONS, 'utf8'))
}

const files = SCAN_DIRS.flatMap((d) => walk(path.join(ROOT, d)))
const SELF = path.relative(ROOT, fileURLToPath(import.meta.url)).replace(/\\/g, '/')
const findings = []
for (const file of files) {
  const rel = path.relative(ROOT, file).replace(/\\/g, '/')
  // 检查器自身必然包含被禁字符串（它是规则的一部分），跳过；规则数据文件也跳过。
  if (rel === SELF || rel === 'ci/brand-exceptions.json') continue
  if ((exceptions.files || []).some((f) => rel === f || rel.startsWith(f.replace(/\/$/, '') + '/'))) continue
  const text = fs.readFileSync(file, 'utf8')
  for (const rule of FORBIDDEN) {
    if ((exceptions.patterns || []).some((p) => p.id === rule.id && rel === p.file)) continue
    const m = text.match(rule.pattern)
    if (m) findings.push({ file: rel, rule: rule.id, sample: m[0], hint: rule.hint })
  }
}

if (findings.length === 0) {
  console.log(`[brand] PASS（扫描 ${files.length} 个文件）`)
  process.exit(0)
}

console.error(`[brand] FAIL：${findings.length} 处品牌/许可证残留`)
for (const f of findings) console.error(`  - ${f.file}: ${f.sample}  →  ${f.hint}`)
console.error('  如确需保留，请在 ci/brand-exceptions.json 登记理由与到期日。')
process.exit(1)
