#!/usr/bin/env node
/**
 * Rust 格式门禁（**只检查本次变更的 .rs 文件**，R4 交付防线）。
 *
 * 背景：仓库历史代码在当前 rustfmt 版本下并非全量 clean（全量 `cargo fmt --check`
 * 会要求重排 50+ 个文件，产生与本次改动无关的噪声）。因此本门禁采用"变更集棘轮"：
 * - 只对 base...HEAD + 工作区未提交的 `.rs` 文件跑 `rustfmt --check`；
 * - 新增/修改的文件必须格式正确；历史文件不在本次范围内；
 * - 想要全量清理可单独提一个 `style:` 提交（不阻塞功能 PR）。
 *
 * 用法：
 *   node scripts/check-rust-fmt.mjs
 *   HEIMDALL_FMT_BASE=origin/main node scripts/check-rust-fmt.mjs   # 指定比较基线
 *
 * 退出码：0 通过（或没有变更）；1 有未格式化文件；2 环境错误。
 */
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')

function git(args) {
  return spawnSync('git', args, { cwd: ROOT, encoding: 'utf8', windowsHide: true })
}

function resolveBase() {
  if (process.env.HEIMDALL_FMT_BASE) return process.env.HEIMDALL_FMT_BASE
  // CI PR：与目标分支比较；CI push / 本地：与上一提交比较（变更集很小，避免
  // 把 feature 分支相对 main 的大量历史文件纳入，产生与本次改动无关的噪声）。
  if (process.env.GITHUB_BASE_REF) {
    const prBase = `origin/${process.env.GITHUB_BASE_REF}`
    if (git(['rev-parse', '--verify', '--quiet', prBase]).status === 0) return prBase
  }
  // CI push：与上一提交比较；本地（尚未提交）：HEAD + 工作区变更。
  const candidates = process.env.GITHUB_ACTIONS ? ['HEAD~1'] : ['HEAD', 'HEAD~1']
  for (const candidate of candidates) {
    const r = git(['rev-parse', '--verify', '--quiet', candidate])
    if (r.status === 0) return candidate
  }
  return null
}

const base = resolveBase()
const changed = new Set()

if (base) {
  const diff = git(['diff', '--name-only', `${base}...HEAD`, '--', '*.rs'])
  for (const f of (diff.stdout || '').split(/\r?\n/)) if (f.trim()) changed.add(f.trim())
  const mergeBase = git(['merge-base', base, 'HEAD'])
  if (mergeBase.status === 0 && mergeBase.stdout.trim()) {
    // 工作区（未提交）与暂存区的变更
    for (const args of [['diff', '--name-only', '--', '*.rs'], ['diff', '--cached', '--name-only', '--', '*.rs']]) {
      const r = git(args)
      for (const f of (r.stdout || '').split(/\r?\n/)) if (f.trim()) changed.add(f.trim())
    }
  }
} else {
  console.log('[rust-fmt] 无法确定比较基线（无 origin/main 与 HEAD~1），跳过')
  process.exit(0)
}

const files = [...changed].filter((f) => fs.existsSync(path.join(ROOT, f)))
if (files.length === 0) {
  console.log(`[rust-fmt] PASS（base=${base}，无 Rust 变更）`)
  process.exit(0)
}

const rustfmtVersion = spawnSync('rustfmt', ['--version'], { cwd: ROOT, encoding: 'utf8', windowsHide: true })
if (rustfmtVersion.status !== 0) {
  console.error('[rust-fmt] 未找到 rustfmt（安装：rustup component add rustfmt）')
  process.exit(2)
}

console.log(`[rust-fmt] base=${base}，检查 ${files.length} 个变更文件`)
const bad = []
for (const f of files) {
  const r = spawnSync('rustfmt', ['--check', '--edition', '2021', '--config', 'skip_children=true', f], { cwd: ROOT, encoding: 'utf8', windowsHide: true })
  if (r.status !== 0) bad.push(f)
}

if (bad.length) {
  console.error(`[rust-fmt] FAIL：${bad.length} 个新增/修改文件未格式化`)
  for (const f of bad.slice(0, 10)) console.error('  - ' + f)
  console.error('  修复：rustfmt --edition 2021 --config skip_children=true <file>（只格式化本次变更的文件）')
  process.exit(1)
}
console.log('[rust-fmt] PASS（变更文件均格式正确）')