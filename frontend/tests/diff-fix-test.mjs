/**
 * Phase 3 Diff 缺陷修复回归测试：
 *   B1  conflict_versions 返回 blocks 行级三路对齐
 *   B2  resolve_conflict 支持逐块 choices（per-block ours/theirs）
 *   B3  冲突块对齐：context 块三侧一致，conflict 块三侧各异
 */
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1'
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1'

import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { makeReporter, TEST_PORT } from './helpers.mjs'

const BASE = `http://localhost:${TEST_PORT}`
const { check, summary } = makeReporter()

function setupRepo(prefix) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), `heimdall-diffix-${prefix}-`))
  const repoPath = path.join(tmp, 'repo')
  fs.mkdirSync(repoPath, { recursive: true })
  const git = (...args) => {
    const r = spawnSync('git', ['-c', 'core.autocrlf=false', ...args], { cwd: repoPath, encoding: 'utf8', windowsHide: true })
    if (r.status !== 0) throw new Error(`git ${args.join(' ')}: ${(r.stderr || '').slice(0, 200)}`)
    return r.stdout.trim()
  }
  git('init', '-b', 'main')
  git('config', 'user.email', 't@t.com')
  git('config', 'user.name', 'T')
  return { repoPath, git, tmp }
}

async function api(method, ep, body) {
  const headers = { 'Content-Type': 'application/json' }
  if (body && method !== 'GET' && csrfToken) {
    headers['X-Heimdall-CSRF'] = csrfToken
  }
  const r = await fetch(`${BASE}/api/${ep}`, {
    method,
    headers,
    body: body ? JSON.stringify(body) : undefined,
  })
  let data = null
  try { data = await r.json() } catch { data = null }
  return { status: r.status, body: data }
}

// Fetch CSRF token from the index page meta tag (POST endpoints require it).
let csrfToken = ''
{
  const r = await fetch(`${BASE}/`)
  const html = await r.text()
  const m = html.match(/<meta name="heimdall-csrf" content="([^"]+)"/)
  if (m) csrfToken = m[1]
}

// B1/B2/B3: conflict blocks + per-block resolve
{
  const { repoPath, git, tmp } = setupRepo('b1')
  // main: file with 5 lines
  git('config', 'core.hooksPath', '/dev/null')
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'line1\nline2\nline3\nline4\nline5\n')
  git('add', '.')
  git('commit', '-m', 'init 5 lines')
  // feature branch: modify line2 + line4
  git('checkout', '-b', 'feature')
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'line1\nline2-feat\nline3\nline4-feat\nline5\n')
  git('commit', '-am', 'feature changes')
  // main: modify line2 + line4 differently → conflict
  git('checkout', 'main')
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'line1\nline2-main\nline3\nline4-main\nline5\n')
  git('commit', '-am', 'main changes')
  // merge feature → conflict on line2 and line4
  const merge = spawnSync('git', ['-c', 'core.autocrlf=false', 'merge', 'feature'], { cwd: repoPath, encoding: 'utf8', windowsHide: true })
  check('B1 merge produces conflict', merge.status !== 0)

  // Open repo
  const opened = await api('POST', 'projects', { path: repoPath })
  check('B1 open repo', opened.status === 200 && !!opened.body?.id)
  const id = opened.body.id

  // B1: conflict_versions returns blocks
  const cv = await api('GET', `repos/${id}/conflict?path=f.txt`)
  check('B1 conflict 200', cv.status === 200)
  check('B1 has blocks field', Array.isArray(cv.body?.blocks))
  if (Array.isArray(cv.body?.blocks)) {
    const blocks = cv.body.blocks
    check('B1 blocks non-empty', blocks.length > 0)
    // context blocks: all three sides equal
    const contextBlocks = blocks.filter(b => b.type === 'context')
    const conflictBlocks = blocks.filter(b => b.type === 'conflict')
    check('B1 has context blocks', contextBlocks.length > 0)
    check('B1 has conflict blocks', conflictBlocks.length > 0)
    // B3: context block alignment — all three sides equal
    const allContextAligned = contextBlocks.every(b =>
      JSON.stringify(b.ours) === JSON.stringify(b.theirs) &&
      JSON.stringify(b.theirs) === JSON.stringify(b.base)
    )
    check('B3 context blocks aligned (ours=theirs=base)', allContextAligned)
    // B3: conflict block — at least one side differs
    const conflictHasDiff = conflictBlocks.some(b =>
      JSON.stringify(b.ours) !== JSON.stringify(b.theirs)
    )
    check('B3 conflict blocks have diverging sides', conflictHasDiff)
    // B2: per-block resolve — accept theirs on all conflict blocks
    const choices = blocks
      .map((b, i) => b.type === 'conflict' ? { block: i, choice: 'theirs' } : null)
      .filter(Boolean)
    check('B2 built per-block choices', choices.length > 0)
    const resolve = await api('POST', `repos/${id}/conflict/resolve?path=f.txt`, { choices })
    check('B2 per-block resolve 200', resolve.status === 200 && resolve.body?.resolved === true)
    // Verify file content matches feature (theirs) on conflict lines
    const content = fs.readFileSync(path.join(repoPath, 'f.txt'), 'utf8')
    check('B2 file matches theirs (feature)', content.includes('line2-feat') && content.includes('line4-feat'))
    check('B2 no conflict markers left', !content.includes('<<<<<<<') && !content.includes('======='))
  }

  fs.rmSync(tmp, { recursive: true, force: true })
}

const exitCode = summary('DIFF-FIX')
process.exit(exitCode)
