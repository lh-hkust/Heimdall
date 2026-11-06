/**
 * R5 产品问题回归套件（U2/U3/U4/U6/U7/U9）。
 *
 * 覆盖：
 *  - U4 超大文件：413 降级摘要 + 「仅显示变更行」changes-only Diff（不再裸 DIFF_TOO_BIG）
 *  - U2 未跟踪文件：VFS 内容 → 全新增只读 Diff（含行号）
 *  - U3 每文件 +/- 统计：/diff/stat + ChangeFileList 徽标
 *  - U7 错误文案：action 字段 + 前端展示动作
 *  - U6 冲突定位：100 行 3 处冲突，「下一处」逐块定位
 *  - U9 刷新时序：外部写入后 Changes 列表 ≤1.5s 出现
 *
 * 运行：cd frontend && HEIMDALL_PORT=2652 node tests/stage4-product-ux-test.mjs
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
const CSRF = html.match(/name="heimdall-csrf" content="([^"]+)"/)?.[1]
if (!CSRF) {
  console.error('无法获取 CSRF token')
  process.exit(1)
}

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-r5-ux-'))
const repo = path.join(tmpRoot, 'repo')
fs.mkdirSync(repo, { recursive: true })
const git = (...args) => gitIn(repo, ...args)
const write = (rel, text) => fs.writeFileSync(path.join(repo, rel), text)
let projectId = ''
let project2 = ''

const HUGE_LINES = 50001
const hugeContent = Array.from({ length: HUGE_LINES }, (_, i) => `line-${i + 1}`)
const hugeChangedLine = HUGE_LINES - 10
try {
  git('init', '-b', 'main')
  git('config', 'user.email', 'r5a@example.com')
  git('config', 'user.name', 'R5 Product')
  write('a.txt', `one${NL}two${NL}three${NL}`)
  write('untracked.txt', `untracked line 1${NL}untracked line 2${NL}`)
  fs.writeFileSync(path.join(repo, 'huge.txt'), hugeContent.join(NL) + NL)
  write('conflict.txt', Array.from({ length: 100 }, (_, i) => `base-${i + 1}`).join(NL) + NL)
  git('add', 'a.txt', 'huge.txt', 'conflict.txt')
  git('commit', '-m', 'base')
  // 未跟踪文件不 add；修改 a.txt（unstaged）；huge.txt 只改一行（行数超阈值）
  write('a.txt', `one changed${NL}two${NL}three${NL}`)
  hugeContent[hugeChangedLine] = 'line changed for huge file'
  fs.writeFileSync(path.join(repo, 'huge.txt'), hugeContent.join(NL) + NL)

  const open = await nodeApi(BASE, 'POST', 'projects', { path: repo }, CSRF)
  projectId = open.body?.id || ''
  check('Setup：打开产品问题夹具', !!projectId, JSON.stringify(open.body))
  const api = (method, ep, body) => nodeApi(BASE, method, `repos/${projectId}/${ep}`, body, CSRF)

  // ---------------- U3 /diff/stat ----------------
  const stat = await api('GET', 'diff/stat')
  const statA = stat.body?.files?.['a.txt']
  const statU = stat.body?.files?.['untracked.txt']
  check('R5-U3 /diff/stat 返回每文件 +/- 与大小（修改 + 未跟踪）',
    stat.status === 200
      && statA?.additions === 1 && statA?.deletions === 1 && statA?.size > 0
      && statU?.additions === 2 && statU?.deletions === 0,
    JSON.stringify({ a: statA, u: statU }))

  // ---------------- U4 后端 changes-only ----------------
  const bigNormal = await api('GET', 'diff?path=huge.txt&highlight=by_word')
  const bigErr = bigNormal.body?.error || {}
  check('R5-U4 超大文件普通 Diff 返回 413 PAYLOAD_TOO_LARGE + action',
    bigNormal.status === 413 && bigErr.code === 'PAYLOAD_TOO_LARGE'
      && String(bigErr.message).includes('DIFF_TOO_BIG')
      && typeof bigErr.action === 'string' && /请|点击|重试/.test(bigErr.action),
    JSON.stringify(bigErr).slice(0, 220))
  const tBig = Date.now()
  const bigCo = await api('GET', 'diff?path=huge.txt&highlight=by_word&mode=changes-only')
  const bigCoMs = Date.now() - tBig
  const coLines = (bigCo.body?.right_lines || []).map((l) => l.text)
  check('R5-U4 changes-only 只返回变更行（无整文件内容）',
    bigCo.status === 200 && coLines.length < 20
      && coLines.some((t) => String(t).includes('changed for huge file')),
    JSON.stringify({ n: coLines.length, ms: bigCoMs }))

  // ---------------- U2 未跟踪文件预览 API 基础 ----------------
  const raw = await nodeApi(BASE, 'GET', `vfs/${projectId}/file?path=untracked.txt`, undefined, CSRF)
  check('R5-U2 VFS 可读未跟踪文件内容', raw.status === 200 && String(raw.body?.content).includes('untracked line 1'))

  await withBrowser(async (page) => {
    const pid = await openRepo(page, BASE, repo)
    check('UI 打开夹具仓库', !!pid, pid)
    await page.locator('.repo-view .sidebar .el-tabs__item', { hasText: '变更' }).first().click()
    await page.waitForSelector('.repo-view .sidebar [data-testid="file-stat"]', { state: 'attached', timeout: 10000 })

    // U7：前端 normalizeError 保留 action 并用于展示
    const errInfo = await page.evaluate(() => {
      const e = window.__heimdallApi?.normalizeError?.({
        response: { status: 413, data: { error: { code: 'PAYLOAD_TOO_LARGE', message: '文件过大', action: '点击仅显示变更行后重试' } } },
      })
      return e ? { action: e.action, message: e.message } : null
    })
    check('R5-U7 前端错误归一化保留 action（可展示下一步动作）',
      errInfo?.action === '点击仅显示变更行后重试', JSON.stringify(errInfo))

    // U3 列表徽标
    const statTexts = await page.locator('.repo-view .sidebar [data-testid="file-stat"]').allInnerTexts()
    check('R5-U3 变更列表展示 +N/-M 徽标',
      statTexts.some((t) => t.includes('+1') && t.includes('-1'))
        && statTexts.some((t) => t.includes('+2')),
      statTexts.join(' | '))

    // U2 未跟踪文件打开 → 全文新增
    const untrackedRow = page.locator('.repo-view .sidebar .file-row', { hasText: 'untracked.txt' }).first()
    await untrackedRow.click()
    await page.waitForTimeout(600)
    const uRows = await page.locator('.diff-row').count()
    const uText = await page.locator('.diff-body').innerText().catch(() => '')
    check('R5-U2 未跟踪文件可预览全文（行号 + 全为新增）',
      uRows >= 2 && uText.includes('untracked line 1') && uText.includes('untracked line 2'),
      `rows=${uRows} text=${uText.slice(0, 80)}`)

    // U4 超大文件降级视图
    const hugeRow = page.locator('.repo-view .sidebar .file-row', { hasText: 'huge.txt' }).first()
    await hugeRow.click()
    await page.waitForSelector('[data-testid="huge-diff-panel"]', { timeout: 10000 })
    const hugeText = await page.locator('[data-testid="huge-diff-panel"]').innerText()
    const rawTooBigToast = await page.locator('.el-message').allInnerTexts()
      .then((arr) => arr.some((t) => t.includes('DIFF_TOO_BIG')))
      .catch(() => false)
    check('R5-U4 UI 显示降级摘要且不弹裸 DIFF_TOO_BIG',
      hugeText.includes('变更统计') && hugeText.includes('文件大小') && !rawTooBigToast,
      hugeText.slice(0, 120))
    await page.locator('[data-testid="huge-diff-load"]').click()
    await page.waitForTimeout(1200)
    const hugeChanged = await page.locator('.diff-body').innerText().catch(() => '')
    const hugeRows = await page.locator('.diff-row').count()
    check('R5-U4 点击「仅显示变更行」后可见变更行',
      hugeRows > 0 && hugeChanged.includes('changed for huge file'),
      `rows=${hugeRows}`)

    // U9 外部写入 → Changes 列表出现（≤1.5s；SSE/轮询）
    const probe = 'r5-refresh-probe.txt'
    const t0 = Date.now()
    fs.writeFileSync(path.join(repo, probe), 'probe' + NL)
    let appeared = false
    for (let i = 0; i < 30; i++) {
      if (await page.locator('.repo-view .sidebar .file-row', { hasText: probe }).count()) { appeared = true; break }
      await page.waitForTimeout(100)
    }
    const elapsed = Date.now() - t0
    console.log(`  [perf] U9 外部写入 → Changes 列表: ${elapsed}ms`)
    check('R5-U9 外部写入后 Changes 列表 ≤1.5s 出现该文件',
      appeared && elapsed <= 1500, `${elapsed}ms appeared=${appeared}`)
  })

  // ---------------- U6 冲突定位（100 行 3 处） ----------------
  git('checkout', '-q', '-b', 'other')
  const linesOther = Array.from({ length: 100 }, (_, i) => `base-${i + 1}`)
  for (const idx of [10, 40, 70]) linesOther[idx] = `other-${idx + 1}`
  write('conflict.txt', linesOther.join(NL) + NL)
  git('add', 'conflict.txt')
  git('commit', '-m', 'other changes')
  git('checkout', '-q', 'main')
  const linesMain = Array.from({ length: 100 }, (_, i) => `base-${i + 1}`)
  for (const idx of [10, 40, 70]) linesMain[idx] = `main-${idx + 1}`
  write('conflict.txt', linesMain.join(NL) + NL)
  git('add', 'conflict.txt')
  git('commit', '-m', 'main changes')
  const merge = await api('POST', 'merge', { branch: 'other', mode: 'no_ff' })
  check('Setup：制造 3 处冲突', merge.status === 409)

  await withBrowser(async (page) => {
    await openRepo(page, BASE, repo)
    await page.locator('.repo-view .sidebar .el-tabs__item', { hasText: '变更' }).first().click()
    await page.waitForSelector('.repo-view .sidebar [data-testid="conflict-file-row"]', { timeout: 10000 })
    await page.locator('.repo-view .sidebar [data-testid="conflict-file-row"]').first().click()
    await page.waitForSelector('.repo-view .conflict-viewer', { timeout: 10000 })
    await page.waitForSelector('[data-testid="conflict-three-pane"]', { timeout: 10000 })
    const positions = []
    for (let i = 0; i < 3; i++) {
      await page.locator('[data-testid="conflict-next-marker"]').click()
      await page.waitForTimeout(200)
      const pos = await page.locator('[data-testid="conflict-merged-editor"]').evaluate((el) => el.selectionStart)
      positions.push(pos)
    }
    check('R5-U6 点击「下一处」3 次覆盖 3 个冲突块（位置递增且不重复）',
      positions.every((p) => p > 0)
        && new Set(positions).size === 3
        && positions[0] < positions[1] && positions[1] < positions[2],
      JSON.stringify(positions))
  })
  await api('POST', 'merge/abort')

  // ---------------- U8 大仓 Log 搜索定位（10k 提交） ----------------
  const repo2 = path.join(tmpRoot, 'repo10k')
  fs.mkdirSync(repo2, { recursive: true })
  const git2 = (...args) => gitIn(repo2, ...args)
  git2('init', '-b', 'main')
  git2('config', 'user.email', 'r5b@example.com')
  git2('config', 'user.name', 'R5 Log')
  const lines = ['blob', 'mark :1', 'data 1', 'x']
  for (let i = 0; i < 10000; i++) {
    const mark = i + 2
    const msg = `bulk-commit-${i + 1}`
    const ts = 1700000000 + i
    lines.push('commit refs/heads/main', `mark :${mark}`,
      `author R5 Log <r5b@example.com> ${ts} +0800`,
      `committer R5 Log <r5b@example.com> ${ts} +0800`,
      `data ${msg.length}`, msg)
    if (i === 0) lines.push('M 100644 :1 f.txt')
    else lines.push(`from :${mark - 1}`)
    lines.push('')
  }
  const imp = spawnSync('git', ['fast-import', '--quiet'], {
    cwd: repo2, input: lines.join(NL) + NL, encoding: 'utf8', windowsHide: true, maxBuffer: 64 * 1024 * 1024,
  })
  check('Setup：10k 提交夹具', imp.status === 0, String(imp.stderr || '').slice(0, 120))
  const open2 = await nodeApi(BASE, 'POST', 'projects', { path: repo2 }, CSRF)
  project2 = open2.body?.id || ''
  // 等后台 10k 索引构建完成再计时（U8 目标是“索引/首屏可用后的搜索定位”，
  // 避免把首次索引构建的 CPU 竞争算进搜索耗时）。
  for (let i = 0; i < 200; i++) {
    const st = await nodeApi(BASE, 'GET', `vcslog/${project2}/index-status`, undefined, CSRF)
    if (st.body?.status === 'ready' || st.body?.status === 'error') break
    await new Promise((r) => setTimeout(r, 200))
  }
  const filter = encodeURIComponent(JSON.stringify({ text: { pattern: 'bulk-commit-7777', regex: false, case_sensitive: true } }))
  // 首次查询包含 git 历史扫描 + metadata 冷启动；验收按“稳定定位”取第二次查询，
  // 同时记录 cold 便于观察回归（目标：首个匹配可见 <1s）。
  const tCold = Date.now()
  const cold = await nodeApi(BASE, 'GET', `vcslog/${project2}/commits?page=1&per_page=10&filter=${filter}`, undefined, CSRF)
  const coldMs = Date.now() - tCold
  const tLog = Date.now()
  const hit = await nodeApi(BASE, 'GET', `vcslog/${project2}/commits?page=1&per_page=10&filter=${filter}`, undefined, CSRF)
  const logMs = Date.now() - tLog
  console.log(`  [perf] U8 10k Log 搜索: cold=${coldMs}ms warm=${logMs}ms status=${hit.status} n=${(hit.body?.commits || []).length}`)
  check('R5-U8 10k 提交文本搜索（稳定）<1s 且只命中 1 条',
    cold.status === 200 && hit.status === 200
      && (hit.body?.commits || []).length === 1 && logMs < 1000,
    `warm=${logMs}ms cold=${coldMs}ms n=${(hit.body?.commits || []).length}`)
} finally {
  for (const pid of [projectId, project2].filter(Boolean)) {
    await nodeApi(BASE, 'DELETE', `projects/${pid}`, { keep_recent: 0 }, CSRF).catch(() => {})
  }
  if (projectId || project2) await new Promise((r) => setTimeout(r, 1000))
  try { fs.rmSync(tmpRoot, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }) } catch (e) { console.warn(e.message) }
}

process.exit(summary('R5 product UX'))