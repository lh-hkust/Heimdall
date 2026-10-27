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

// Windows 上临时目录可能被进程短暂占用导致 EPERM，清理失败不应让测试失败。
function safeRmSync(dir) {
  try {
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 3, retryDelay: 100 })
  } catch (e) {
    console.warn(`[warn] 清理临时目录失败（忽略）: ${dir}: ${e.code || e.message}`)
  }
}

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
    // B3: context block 语义（P0-A 后修正）——三侧相等，或声明了单侧生效的
    // resolution_side（仅一侧修改也算 context，但必须能标识哪一侧改了）。
    const allContextValid = contextBlocks.every(b => {
      const triEqual = JSON.stringify(b.ours) === JSON.stringify(b.theirs) &&
        JSON.stringify(b.theirs) === JSON.stringify(b.base)
      return triEqual || b.resolution_side != null
    })
    check('B3 context blocks tri-equal or declare resolution_side', allContextValid)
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

  safeRmSync(tmp)
}

// P0-A：context 块「仅一侧修改」的数据不得丢失。
// 场景：base 5 行；feature 改 l2+l4；main 改 l4 → merge 后仅 l4 冲突。
// l2 属于 context 块但只有 theirs(feature) 改了，解析全部 conflict 选 ours 后
// 落盘文件必须同时保留 THEIRS2（l2）与 OURS4（l4）。
{
  const { repoPath, git, tmp } = setupRepo('p0a')
  git('config', 'core.hooksPath', '/dev/null')
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'l1\nl2\nl3\nl4\nl5\n')
  git('add', '.')
  git('commit', '-m', 'init 5 lines')
  // feature: 改 l2 与 l4
  git('checkout', '-b', 'feature')
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'l1\nTHEIRS2\nl3\nTHEIRS4\nl5\n')
  git('commit', '-am', 'feature changes l2+l4')
  // main: 只改 l4
  git('checkout', 'main')
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'l1\nl2\nl3\nOURS4\nl5\n')
  git('commit', '-am', 'main changes l4')
  // merge feature → 仅 l4 冲突
  const merge = spawnSync('git', ['-c', 'core.autocrlf=false', 'merge', 'feature'], { cwd: repoPath, encoding: 'utf8', windowsHide: true })
  check('P0A merge produces conflict', merge.status !== 0)
  // 确认 git 侧只有 l4 冲突（l2 应被自动合并为 THEIRS2）
  const conflicted = git('diff', '--name-only', '--diff-filter=U')
  check('P0A only f.txt conflicted', conflicted.trim() === 'f.txt')

  const opened = await api('POST', 'projects', { path: repoPath })
  check('P0A open repo', opened.status === 200 && !!opened.body?.id)
  const id = opened.body.id

  const cv = await api('GET', `repos/${id}/conflict?path=f.txt`)
  check('P0A conflict 200', cv.status === 200)
  const blocks = Array.isArray(cv.body?.blocks) ? cv.body.blocks : []
  check('P0A has blocks', blocks.length > 0)

  // 关键断言：存在 resolution_side === 'theirs' 的 context 块（承载 l2 的 THEIRS2）
  const theirsContext = blocks.filter(b => b.type === 'context' && b.resolution_side === 'theirs')
  check('P0A has context block with resolution_side=theirs', theirsContext.length === 1)
  check('P0A theirs context block contains THEIRS2',
    theirsContext.some(b => (b.theirs || []).includes('THEIRS2')))
  check('P0A theirs context block ours keeps base l2',
    theirsContext.some(b => (b.ours || []).includes('l2')))
  // context 块不允许出现「ours != theirs 却没有 resolution_side」的静默丢数据形态
  const badContext = blocks.filter(b =>
    b.type === 'context' &&
    JSON.stringify(b.ours) !== JSON.stringify(b.theirs) &&
    b.resolution_side == null
  )
  check('P0A no context block with differing sides and no resolution_side', badContext.length === 0)
  // conflict 块必须无 resolution_side
  const conflictBlocks = blocks.filter(b => b.type === 'conflict')
  check('P0A conflict blocks have no resolution_side', conflictBlocks.every(b => b.resolution_side == null))
  check('P0A exactly one conflict block (l4)', conflictBlocks.length === 1)

  // 全部 conflict 选 ours → 落盘
  const choices = blocks
    .map((b, i) => (b.type === 'conflict' ? { block: i, choice: 'ours' } : null))
    .filter(Boolean)
  const resolve = await api('POST', `repos/${id}/conflict/resolve?path=f.txt`, { choices })
  check('P0A resolve 200', resolve.status === 200 && resolve.body?.resolved === true)

  const content = fs.readFileSync(path.join(repoPath, 'f.txt'), 'utf8')
  const lines = content.split('\n').filter(l => l !== '')
  console.log('[P0A] 落盘文件内容:\n' + content)
  check('P0A THEIRS2 not lost (context theirs side kept)', content.includes('THEIRS2'))
  check('P0A OURS4 applied (conflict chose ours)', content.includes('OURS4'))
  check('P0A THEIRS4 not applied (conflict chose ours)', !content.includes('THEIRS4'))
  check('P0A file is l1/THEIRS2/l3/OURS4/l5',
    JSON.stringify(lines) === JSON.stringify(['l1', 'THEIRS2', 'l3', 'OURS4', 'l5']))
  check('P0A no conflict markers left', !content.includes('<<<<<<<') && !content.includes('======='))

  safeRmSync(tmp)
}

const exitCode = summary('DIFF-FIX')
process.exit(exitCode)
