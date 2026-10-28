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
// E2E 稳定性：删除临时仓库前先 close_project 注销 GitRepository，
// 否则目录消失后刷新循环持续报错，可能压垮后端（3 连跑 ECONNRESET 根因）。
async function closeAndRemove(id, dir) {
  if (id) { try { await api('DELETE', `projects/${id}`) } catch (_) {} }
  safeRmSync(dir)
}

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

  await closeAndRemove(id, tmp)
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

  await closeAndRemove(id, tmp)
}

// ---- R3 审计 D-2/D-3/D-4：冲突解决健壮性 ----
{
  const { repoPath, git, tmp } = setupRepo('r3')
  const write = (rel, content) => fs.writeFileSync(path.join(repoPath, rel), content)
  write('m.txt', 'l1\nl2\nl3\n')
  write('d.txt', 'keep-a\nkeep-b\n')
  write('u.txt', 'only-ours\n')
  git('add', '-A')
  git('commit', '-m', 'base')
  git('checkout', '-b', 'feature')
  write('m.txt', 'l1\nFEATURE2\nl3\n')
  write('d.txt', 'feature-version\n')
  try { git('rm', '-q', 'u.txt') } catch { fs.unlinkSync(path.join(repoPath, 'u.txt')) }
  git('add', '-A')
  git('commit', '-m', 'feature changes')
  git('checkout', 'main')
  write('m.txt', 'l1\nMAIN2\nl3\n')
  write('d.txt', 'main-version\n')
  write('u.txt', 'only-ours-changed\n')
  git('add', '-A')
  git('commit', '-m', 'main changes')
  // merge feature → m.txt 冲突（both modified），u.txt 为 UD（theirs 删除）
  spawnSync('git', ['-c', 'core.autocrlf=false', 'merge', 'feature'], { cwd: repoPath, windowsHide: true })

  const r0 = await api('POST', 'projects', { path: repoPath })
  const id = r0.body?.id
  check('R3 repo opened', !!id)

  const cv = await api('GET', `repos/${id}/conflict?path=m.txt`)
  check('R3 conflict blocks present',
    cv.status === 200 && Array.isArray(cv.body?.blocks) && cv.body.blocks.length > 0,
    JSON.stringify(cv.body).slice(0, 150))

  // --- D-2：malformed resolve 不得泄漏互斥锁 ---
  const bad = await api('POST', `repos/${id}/conflict/resolve?path=m.txt`, {})
  check('D-2 malformed resolve rejected (400)', bad.status === 400, `status=${bad.status}`)
  const okAfter = await api('POST', `repos/${id}/conflict/resolve?path=m.txt`, {
    content: 'l1\nRESOLVED\nl3\n',
  })
  check('D-2 repo still writable after malformed request', okAfter.status === 200,
    `status=${okAfter.status} body=${JSON.stringify(okAfter.body).slice(0, 120)}`)

  // --- D-3：重复 resolve 不得清空文件 ---
  const before = fs.readFileSync(path.join(repoPath, 'm.txt'), 'utf8')
  const again = await api('POST', `repos/${id}/conflict/resolve?path=m.txt`, {
    content: 'SHOULD-NOT-BE-WRITTEN\n',
  })
  check('D-3 repeat resolve rejected (409/400)', again.status === 409 || again.status === 400,
    `status=${again.status}`)
  const after = fs.readFileSync(path.join(repoPath, 'm.txt'), 'utf8')
  check('D-3 file not cleared by repeat resolve', after === before && after.length > 0,
    `before=${JSON.stringify(before)} after=${JSON.stringify(after)}`)

  // --- D-4：UD 接受删除应为删除而非 0 字节文件 ---
  const st = await api('GET', `repos/${id}/status`)
  const statusText = JSON.stringify(st.body)
  check('D-4 u.txt is unmerged', statusText.includes('u.txt'), statusText.slice(0, 200))
  const del = await api('POST', `repos/${id}/conflict/resolve?path=u.txt`, {
    choices: [{ choice: 'theirs' }],
  })
  const exists = fs.existsSync(path.join(repoPath, 'u.txt'))
  const size = exists ? fs.statSync(path.join(repoPath, 'u.txt')).size : -1
  check('D-4 accept-delete resolved 200', del.status === 200, `status=${del.status} body=${JSON.stringify(del.body).slice(0, 200)}`)
  check('D-4 file removed (not 0-byte)', !exists,
    `exists=${exists} size=${size}`)

  await closeAndRemove(id, tmp)
}

// ---- R4 审计 D-4b：UU 空文件不被误删 ----
// 构造 UU 冲突（双方保留文件，theirs 内容为空）→ 选 theirs → 应落盘 0 字节文件而非删除
{
  const { repoPath, git, tmp } = setupRepo('r4b')
  const write = (rel, content) => fs.writeFileSync(path.join(repoPath, rel), content)
  write('f.txt', 'content\n')
  git('add', '-A'); git('commit', '-m', 'base')
  git('checkout', '-b', 'feature')
  write('f.txt', '')  // feature 分支清空文件
  git('add', '-A'); git('commit', '-m', 'empty file')
  git('checkout', 'main')
  write('f.txt', 'main-content\n')
  git('add', '-A'); git('commit', '-m', 'main changes')
  spawnSync('git', ['-c', 'core.autocrlf=false', 'merge', 'feature'], { cwd: repoPath, windowsHide: true })

  const r0 = await api('POST', 'projects', { path: repoPath })
  const id = r0.body?.id
  const cv = await api('GET', `repos/${id}/conflict?path=f.txt`)
  check('D-4b conflict present', cv.status === 200 && Array.isArray(cv.body?.blocks) && cv.body.blocks.length > 0,
    JSON.stringify(cv.body).slice(0, 200))

  // 选 theirs（空文件版本）→ 应落盘 0 字节文件，而非删除
  const blocks = cv.body?.blocks || []
  const choices = blocks.map((b, i) => (b.type === 'conflict' ? { block: i, choice: 'theirs' } : null)).filter(Boolean)
  const resolve = await api('POST', `repos/${id}/conflict/resolve?path=f.txt`, { choices })
  check('D-4b resolve theirs 200', resolve.status === 200, `status=${resolve.status}`)

  const exists = fs.existsSync(path.join(repoPath, 'f.txt'))
  const size = exists ? fs.statSync(path.join(repoPath, 'f.txt')).size : -1
  check('D-4b file exists (not deleted)', exists, `exists=${exists} size=${size}`)
  check('D-4b file is 0-byte (empty, not deleted)', exists && size === 0,
    `exists=${exists} size=${size}`)

  await closeAndRemove(id, tmp)
}

// ---- R4 审计 D-1：rebase 冲突块方向 E2E ----
// 构造 rebase 冲突 → 验证 block 的 ours/theirs 与顶栏一致换向
{
  const { repoPath, git, tmp } = setupRepo('r4rebase')
  const write = (rel, content) => fs.writeFileSync(path.join(repoPath, rel), content)
  write('f.txt', 'l1\nl2\nl3\n')
  git('add', '-A'); git('commit', '-m', 'base')
  git('checkout', '-b', 'feature')
  write('f.txt', 'l1\nFEATURE2\nl3\n')
  git('add', '-A'); git('commit', '-m', 'feature change')
  git('checkout', 'main')
  write('f.txt', 'l1\nMAIN2\nl3\n')
  git('add', '-A'); git('commit', '-m', 'main change')
  // rebase main onto feature → 冲突
  spawnSync('git', ['-c', 'core.autocrlf=false', 'rebase', 'feature'], { cwd: repoPath, windowsHide: true })

  const r0 = await api('POST', 'projects', { path: repoPath })
  const id = r0.body?.id
  const cv = await api('GET', `repos/${id}/conflict?path=f.txt`)
  check('D-1 rebase conflict present',
    cv.status === 200 && Array.isArray(cv.body?.blocks) && cv.body.blocks.length > 0,
    JSON.stringify(cv.body).slice(0, 200))

  // rebase 场景：ours = 被变基分支（main，HEAD），theirs = 上游（feature）
  // apply_rebase_orientation 把 ours/theirs 换向 → ours=main、theirs=feature
  // 验证顶栏与 block 都按同一方向换向（D-1 核心修复）
  const topOurs = cv.body?.ours || ''
  const topTheirs = cv.body?.theirs || ''
  check('D-1 rebase top ours has MAIN2', topOurs.includes('MAIN2'),
    `ours=${topOurs.slice(0, 80)}`)
  check('D-1 rebase top theirs has FEATURE2', topTheirs.includes('FEATURE2'),
    `theirs=${topTheirs.slice(0, 80)}`)

  // 验证 block 的 ours/theirs 与顶栏一致（都按 rebase 方向换向）
  const conflictBlocks = (cv.body?.blocks || []).filter(b => b.type === 'conflict')
  if (conflictBlocks.length > 0) {
    const b = conflictBlocks[0]
    check('D-1 rebase block ours has MAIN2', b.ours.join('').includes('MAIN2'),
      `block.ours=${JSON.stringify(b.ours).slice(0, 80)}`)
    check('D-1 rebase block theirs has FEATURE2', b.theirs.join('').includes('FEATURE2'),
      `block.theirs=${JSON.stringify(b.theirs).slice(0, 80)}`)
  } else {
    check('D-1 rebase has conflict block', false, 'no conflict block found')
  }

  // 选 ours（被变基分支 = main）→ 落盘应含 MAIN2 不含 FEATURE2
  const choices = (cv.body?.blocks || []).map((b, i) =>
    b.type === 'conflict' ? { block: i, choice: 'ours' } : null
  ).filter(Boolean)
  const resolve = await api('POST', `repos/${id}/conflict/resolve?path=f.txt`, { choices })
  check('D-1 rebase resolve ours 200', resolve.status === 200, `status=${resolve.status}`)
  if (resolve.status === 200) {
    const content = fs.readFileSync(path.join(repoPath, 'f.txt'), 'utf8')
    check('D-1 rebase resolve ours has MAIN2', content.includes('MAIN2'),
      `content=${JSON.stringify(content).slice(0, 80)}`)
    check('D-1 rebase resolve ours NOT has FEATURE2', !content.includes('FEATURE2'),
      `content=${JSON.stringify(content).slice(0, 80)}`)
  }

  await closeAndRemove(id, tmp)
}

const exitCode = summary('DIFF-FIX')
process.exit(exitCode)
