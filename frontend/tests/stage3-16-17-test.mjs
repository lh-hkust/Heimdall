/**
 * 阶段 3 补充批次 3.4.16 / 3.4.17 验收套件。
 *
 * 覆盖：
 *  - 3.4.16 Annotate Gutter：blame summary、连续块合并、作者+时间、悬停 title、
 *           点击打开 commit Diff、开关/持久化、Not Committed Yet、二进制/大文件降级、
 *           缓存开关耗时
 *  - 3.4.17 Revision 四态内容（WorkingTree/Index/Head/Commit）、二进制/Missing、
 *           内容缓存命中（X-Revision-Cache）与写后新内容、子模块 Diff（gitlink 旧/新、
 *           未初始化提示、非 gitlink 判定）、UI 子模块 Diff 横幅与提交列表
 *
 * 依赖共享后端（HEIMDALL_PORT，默认 2652）。
 * 运行：cd frontend && HEIMDALL_PORT=2652 node tests/stage3-16-17-test.mjs
 */
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1'
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1'

import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { withBrowser, makeReporter, gitIn, nodeApi, openRepo, TEST_PORT } from './helpers.mjs'

const BASE = `http://localhost:${TEST_PORT}`
const { check, summary } = makeReporter()
const NL = String.fromCharCode(10)

const html = await (await fetch(BASE + '/')).text()
const csrfMatch = html.match(/name="heimdall-csrf" content="([^"]+)"/)
if (!csrfMatch) {
  console.error('无法获取 CSRF token')
  process.exit(1)
}
const CSRF = csrfMatch[1]

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-s3-1617-'))
const repo = path.join(tmpRoot, 'repo')
fs.mkdirSync(repo, { recursive: true })
const git = (...args) => gitIn(repo, ...args)
const child = path.join(tmpRoot, 'child')
fs.mkdirSync(child, { recursive: true })
const cgit = (...args) => gitIn(child, ...args)
let projectId = ''

async function rawRevision(rel, revision) {
  const res = await fetch(
    `${BASE}/api/repos/${projectId}/revision-content?path=${encodeURIComponent(rel)}&revision=${encodeURIComponent(revision)}`,
  )
  return { status: res.status, cache: res.headers.get('x-revision-cache'), body: await res.json() }
}

try {
  // ---------------------------------------------------------------- fixtures
  git('init', '-b', 'main')
  git('config', 'user.email', 'stage316@example.com')
  git('config', 'user.name', 'Stage316 Bot')
  fs.writeFileSync(path.join(repo, 'annotate.txt'), `line-one${NL}`)
  git('add', '.')
  git('commit', '-m', 'commit-1')
  const c1 = git('rev-parse', 'HEAD')
  fs.writeFileSync(path.join(repo, 'annotate.txt'), `line-one${NL}line-two${NL}line-three${NL}`)
  git('add', '.')
  git('commit', '-m', 'commit-2')
  const c2 = git('rev-parse', 'HEAD')
  fs.writeFileSync(path.join(repo, 'annotate.txt'), `line-one${NL}line-two${NL}line-three${NL}line-four${NL}`)
  git('add', '.')
  git('commit', '-m', 'commit-3')
  fs.writeFileSync(path.join(repo, 'rev.txt'), `base-content${NL}`)
  fs.writeFileSync(path.join(repo, 'bin.png'), Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0]))
  fs.writeFileSync(path.join(repo, 'big.txt'), 'x'.repeat(2 * 1024 * 1024 + 1024))
  git('add', '.')
  git('commit', '-m', 'commit-4')
  const headSha = git('rev-parse', 'HEAD')

  // 子模块：child c1/c2，父仓库在 child c1 处添加子模块
  cgit('init', '-b', 'main')
  cgit('config', 'user.email', 'child@example.com')
  cgit('config', 'user.name', 'Child Bot')
  fs.writeFileSync(path.join(child, 'child.txt'), `child-1${NL}`)
  cgit('add', '.')
  cgit('commit', '-m', 'child-1')
  const childC1 = cgit('rev-parse', 'HEAD')
  fs.writeFileSync(path.join(child, 'child.txt'), `child-2${NL}`)
  cgit('add', '.')
  cgit('commit', '-m', 'child-2')
  const childC2 = cgit('rev-parse', 'HEAD')
  const subAdd = spawnSync('git', ['-c', 'protocol.file.allow=always', 'submodule', 'add', child, 'libs/sub'], {
    cwd: repo, encoding: 'utf8', windowsHide: true,
  })
  check('3.4.17 夹具：添加子模块', subAdd.status === 0, String(subAdd.stderr || '').slice(0, 200))
  // submodule add 会按源仓库默认分支 HEAD（c2）检出；先把父仓内子模块切到 c1 并提交，
  // 再前移到 c2，制造「父仓 gitlink 未暂存变更」old=c1 → new=c2。
  spawnSync('git', ['checkout', '-q', childC1], { cwd: path.join(repo, 'libs', 'sub'), encoding: 'utf8', windowsHide: true })
  git('add', 'libs/sub')
  git('commit', '-m', 'add submodule')
  spawnSync('git', ['checkout', '-q', childC2], { cwd: path.join(repo, 'libs', 'sub'), encoding: 'utf8', windowsHide: true })
  const subStatus = git('status', '--porcelain')
  check('3.4.17 夹具：gitlink 未暂存变更', subStatus.includes('libs/sub'), subStatus)

  const open = await nodeApi(BASE, 'POST', 'projects', { path: repo }, CSRF)
  projectId = open.body?.id || ''
  check('Setup：打开测试仓库', !!projectId, JSON.stringify(open.body))
  const api = (method, ep, body) => nodeApi(BASE, method, `repos/${projectId}/${ep}`, body, CSRF)

  // ---------------------------------------------------------------- 3.4.17 四态
  console.log('[3.4.17] Revision 四态内容与缓存')
  fs.writeFileSync(path.join(repo, 'rev.txt'), `staged-content${NL}`)
  git('add', 'rev.txt')
  fs.writeFileSync(path.join(repo, 'rev.txt'), `worktree-content${NL}`)

  const headRev = await rawRevision('rev.txt', 'head')
  const indexRev = await rawRevision('rev.txt', 'index')
  const workRev = await rawRevision('rev.txt', 'worktree')
  check('3.4.17 Head/Index/WorkingTree 四态内容各自正确',
    headRev.body?.kind === 'text' && headRev.body?.content === `base-content${NL}`
      && indexRev.body?.content === `staged-content${NL}`
      && workRev.body?.content === `worktree-content${NL}`,
    JSON.stringify([headRev.body?.content, indexRev.body?.content, workRev.body?.content]))
  const commitRev = await rawRevision('rev.txt', `commit:${headSha}`)
  check('3.4.17 commit:<sha> revision 正确',
    commitRev.status === 200 && commitRev.body?.content === `base-content${NL}`)
  check('3.4.17 WorkTree eol 字段（lf）', workRev.body?.eol === 'lf', JSON.stringify(workRev.body))

  const binRev = await rawRevision('bin.png', 'head')
  check('3.4.17 二进制 revision 返回 Binary（不输出乱码）',
    binRev.status === 200 && binRev.body?.kind === 'binary'
      && binRev.body?.size >= 6 && typeof binRev.body?.hash === 'string'
      && binRev.body.hash.length === 64,
    JSON.stringify(binRev.body))
  const missingRev = await rawRevision('nope.txt', 'worktree')
  if (missingRev.body?.kind !== 'missing') console.log('  [debug] missing:', missingRev.status, JSON.stringify(missingRev.body))
  check('3.4.17 Missing revision 明确语义',
    missingRev.status === 200 && missingRev.body?.kind === 'missing',
    JSON.stringify(missingRev.body))

  // 取两次缓存命中最小值（首次可能赶上后端 60s 刷新/其他请求的调度抖动）
  const t0 = Date.now()
  const headHit = await rawRevision('rev.txt', 'head')
  const hit1 = Date.now() - t0
  const t1 = Date.now()
  const headHit2 = await rawRevision('rev.txt', 'head')
  const hit2 = Date.now() - t1
  const hitMs = Math.min(hit1, hit2)
  console.log(`  [perf] revision-content 缓存命中: ${hit1}/${hit2}ms`)
  check('3.4.17 缓存命中（X-Revision-Cache: hit 且 <100ms，取两次最小值）',
    headHit.cache === 'hit' && headHit2.cache === 'hit' && hitMs < 100,
    `${headHit.cache}/${headHit2.cache} ${hit1}/${hit2}ms`)
  fs.writeFileSync(path.join(repo, 'rev.txt'), `worktree-content-v2${NL}`)
  const workV2 = await rawRevision('rev.txt', 'worktree')
  check('3.4.17 写操作后立即看到新内容（内容寻址缓存不陈旧）',
    workV2.body?.content === `worktree-content-v2${NL}` && workV2.cache === 'miss',
    `${workV2.cache} ${workV2.body?.content}`)

  // ---------------------------------------------------------------- 子模块 Diff
  console.log('[3.4.17] 子模块 Diff')
  const subDiff = await api('GET', `submodule-diff?path=libs/sub`)
  if (!(subDiff.body?.old_commit === childC1 && subDiff.body?.new_commit === childC2)) {
    console.log('  [debug] subdiff:', JSON.stringify(subDiff.body))
  }
  check('3.4.17 子模块 gitlink 旧/新 commit + commit 列表',
    subDiff.status === 200 && subDiff.body?.is_gitlink === true
      && subDiff.body?.initialized === true
      && subDiff.body?.old_commit === childC1
      && subDiff.body?.new_commit === childC2
      && (subDiff.body?.commits || []).some((c) => c.subject === 'child-2'),
    JSON.stringify(subDiff.body))
  const notSub = await api('GET', `submodule-diff?path=annotate.txt`)
  check('3.4.17 非 gitlink 路径 is_gitlink=false', notSub.body?.is_gitlink === false,
    JSON.stringify(notSub.body))
  const deinit = spawnSync('git', ['submodule', 'deinit', '-f', 'libs/sub'], {
    cwd: repo, encoding: 'utf8', windowsHide: true,
  })
  const subUninit = await api('GET', `submodule-diff?path=libs/sub`)
  check('3.4.17 子模块未初始化明确提示（不 500）',
    deinit.status === 0 && subUninit.status === 200
      && subUninit.body?.initialized === false && subUninit.body?.can_diff === false
      && String(subUninit.body?.message || '').includes('未初始化'),
    JSON.stringify(subUninit.body))
  spawnSync('git', ['-c', 'protocol.file.allow=always', 'submodule', 'update', '--init', 'libs/sub'], {
    cwd: repo, encoding: 'utf8', windowsHide: true,
  })
  // re-init 会按 gitlink（c1）检出子模块；重新前移到 c2 以恢复未暂存 gitlink 变更
  spawnSync('git', ['checkout', '-q', childC2], {
    cwd: path.join(repo, 'libs', 'sub'), encoding: 'utf8', windowsHide: true,
  })
  const subHeadCheck = spawnSync('git', ['rev-parse', 'HEAD'], {
    cwd: path.join(repo, 'libs', 'sub'), encoding: 'utf8', windowsHide: true,
  }).stdout.trim()
  void subHeadCheck

  // ---------------------------------------------------------------- 3.4.16 blame
  console.log('[3.4.16] Blame / Annotate Gutter')
  const blame = await api('GET', 'blame?path=annotate.txt')
  const blameLines = blame.body || []
  const blocks = []
  let prev = ''
  for (const l of blameLines) {
    if (l.hash !== prev) {
      blocks.push(l.hash)
      prev = l.hash
    }
  }
  check('3.4.16 blame 返回 summary（悬停 commit subject）',
    blame.status === 200 && blameLines.length === 4
      && blameLines.every((l) => typeof l.summary === 'string' && l.summary.length > 0),
    JSON.stringify(blameLines.map((l) => l.summary)))
  check('3.4.16 连续相同 commit 的行可合并为块（4 行 / 3 块）',
    blocks.length === 3 && new Set(blocks).size === 3, JSON.stringify(blocks))
  check('3.4.16 blame 作者/相对时间字段非空',
    blameLines.every((l) => l.author === 'Stage316 Bot' && l.relative_date.length > 0))

  // 未提交行（UI 打开前追加，blame 应显示 Not Committed Yet）
  fs.appendFileSync(path.join(repo, 'annotate.txt'), `uncommitted-line${NL}`)
  const blameDirty = await api('GET', 'blame?path=annotate.txt')
  check('3.4.16 未提交行 author=Not Committed Yet / hash=0',
    (blameDirty.body || []).some((l) => l.author === 'Not Committed Yet' && /^0+$/.test(l.hash)),
    JSON.stringify((blameDirty.body || []).slice(-1)))

  // ---------------------------------------------------------------- UI
  console.log('[UI] Annotate Gutter / 子模块 Diff')
  await withBrowser(async (page) => {
    const pid = await openRepo(page, BASE, repo)
    check('UI 打开仓库', !!pid, pid)
    // 打开 annotate.txt
    await page.evaluate(async ({ id }) => {
      const ed = window.__pinia._s.get('editor')
      await ed.openFile(id, 'annotate.txt')
    }, { id: pid })
    await page.waitForSelector('[data-testid="editor-annotate-toggle"]', { timeout: 15000 })
    await page.locator('[data-testid="editor-annotate-toggle"]').click()
    await page.waitForSelector('.cm-annotate-gutter', { timeout: 15000 })
    await page.waitForTimeout(500)
    const firstMarks = await page.locator('.cm-annotate-mark[data-annotate-first="1"]:not([data-annotate-spacer])').count()
    const allMarks = await page.locator('.cm-annotate-mark:not([data-annotate-spacer])').count()
    check('UI Annotate Gutter 显示并按 commit 合并块（块数 < 行数）',
      firstMarks >= 3 && allMarks > firstMarks,
      `first=${firstMarks} all=${allMarks}`)
    const markText = await page.locator('.cm-annotate-mark[data-annotate-first="1"]:not([data-annotate-spacer])').first().innerText()
    check('UI gutter 文本含作者与相对时间',
      markText.includes('Stage316 Bot') && /\d+|ago|秒|分钟|小时|天/.test(markText), markText)
    const title = await page.locator('.cm-annotate-mark[data-annotate-first="1"]:not([data-annotate-spacer])').first().getAttribute('title')
    check('UI gutter 悬停 title 含 commit hash/subject/author',
      !!title && /[0-9a-f]{7}/.test(title) && title.includes('commit-') && title.includes('Stage316 Bot'),
      String(title).slice(0, 120))
    check('UI 未提交行显示 Not Committed Yet',
      (await page.locator('.cm-annotate-mark:not([data-annotate-spacer])').allInnerTexts()).some((t) => t.includes('Not Committed Yet')))

    // 点击 gutter → commit 详情
    await page.locator('.cm-annotate-mark[data-annotate-first="1"]:not([data-annotate-spacer])').first().click()
    await page.waitForTimeout(1200)
    const drawerText = await page.locator('.el-drawer').first().innerText().catch(() => '')
    check('UI 点击 Annotate gutter 打开对应 commit 详情/Diff',
      /[0-9a-f]{7}/.test(drawerText) && (drawerText.includes('commit-') || drawerText.includes('Stage316 Bot')),
      drawerText.slice(0, 160))
    // 关闭 commit 详情抽屉，避免遮罩拦截后续 Annotate 开关点击
    await page.keyboard.press('Escape')
    await page.waitForTimeout(600)

    // 关闭 Annotate → gutter 消失、行号恢复
    await page.locator('[data-testid="editor-annotate-toggle"]').click()
    await page.waitForTimeout(400)
    check('UI 关闭 Annotate 后 annotate gutter 消失且行号 gutter 保留',
      (await page.locator('.cm-annotate-gutter').count()) === 0
        && (await page.locator('.cm-lineNumbers').count()) > 0)
    // 重开（缓存）性能
    const tToggle = Date.now()
    await page.locator('[data-testid="editor-annotate-toggle"]').click()
    await page.waitForSelector('.cm-annotate-gutter', { timeout: 5000 })
    const toggleMs = Date.now() - tToggle
    console.log(`  [perf] 关闭/重开 Annotate（缓存）: ${toggleMs}ms`)
    check('UI 关闭/重开 Annotate 走缓存（<500ms）', toggleMs < 500, `${toggleMs}ms`)

    // 持久化：关闭 tab 后重开，Annotate 自动恢复
    await page.evaluate(async ({ id }) => {
      const ed = window.__pinia._s.get('editor')
      ed.closeTab('annotate.txt')
      await ed.openFile(id, 'annotate.txt')
    }, { id: pid })
    await page.waitForSelector('.cm-annotate-gutter', { timeout: 15000 })
    check('UI 重新打开同文件保持 Annotate 状态（持久化）', true)

    // 二进制文件：无 Annotate 开关
    await page.evaluate(async ({ id }) => {
      const ed = window.__pinia._s.get('editor')
      await ed.openFile(id, 'bin.png')
    }, { id: pid })
    await page.waitForTimeout(800)
    check('UI 二进制文件不提供 Annotate 开关（明确降级）',
      (await page.locator('[data-testid="editor-annotate-toggle"]').count()) === 0)
    // 大文件：占位 + 无开关
    await page.evaluate(async ({ id }) => {
      const ed = window.__pinia._s.get('editor')
      await ed.openFile(id, 'big.txt')
    }, { id: pid })
    await page.waitForTimeout(1200)
    const largeText = await page.locator('.editor-placeholder').first().innerText().catch(() => '')
    check('UI 大文件默认不自动 Annotate（占位提示，无开关）',
      (await page.locator('[data-testid="editor-annotate-toggle"]').count()) === 0
        && largeText.length > 0,
      largeText.slice(0, 100))

    // 子模块 Diff 横幅：变更页选择 libs/sub
    await page.locator('[data-testid="repo-refresh"]').click()
    await page.waitForTimeout(1200)
    await page.locator('.el-tabs__item', { hasText: '变更' }).first().click()
    const subRow = page.locator('.file-row', { hasText: 'libs/sub' }).first()
    await subRow.waitFor({ state: 'visible', timeout: 8000 })
    await subRow.click()
    await page.waitForSelector('[data-testid="submodule-diff-banner"]', { timeout: 10000 })
    const bannerText = await page.locator('[data-testid="submodule-diff-banner"]').innerText()
    check('UI Diff 显示子模块旧/新 commit 横幅',
      bannerText.includes(childC1.slice(0, 7)) || bannerText.includes(childC1.slice(0, 12)),
      bannerText.slice(0, 200))
    await page.locator('[data-testid="submodule-diff-open"]').click()
    await page.waitForSelector('[data-testid="submodule-diff-dialog"]', { state: 'visible', timeout: 8000 })
    await page.waitForSelector('[data-testid="submodule-commits"]', { timeout: 8000 })
    // 表格数据由 @opened 异步加载，轮询等待 child-2 渲染
    await page.waitForFunction(() =>
      (document.querySelector('[data-testid="submodule-commits"]')?.innerText || '').includes('child-2'),
    null, { timeout: 10000 }).catch(() => {})
    const subTable = await page.locator('[data-testid="submodule-commits"]').innerText()
    check('UI 子模块 Diff 详情列出 commit（child-2）', subTable.includes('child-2'), subTable.slice(0, 160))
  })
} finally {
  if (projectId) {
    await nodeApi(BASE, 'DELETE', `projects/${projectId}`, { keep_recent: 0 }, CSRF).catch(() => {})
    await new Promise((r) => setTimeout(r, 1200))
  }
  try {
    fs.rmSync(tmpRoot, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 })
  } catch (e) {
    console.warn('清理临时目录失败：', e.message)
  }
}

process.exit(summary('3.4.16 + 3.4.17'))
