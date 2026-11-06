/**
 * Diff 可读性度量（R5 交付防线：从"可用"到"好用"）。
 *
 * 背景：用户反馈「100 行文件只改 1 行，却看到上面 100 行删除、下面 100 行新增」，
 * 根本找不到改了什么。单点测试只断言"diff 接口有响应"完全拦不住这种**信息质量**问题。
 *
 * 本套件把"好用"变成可断言指标：
 *   - noiseRatio = 变更行数 / 语义变更行数（越接近 1 越好；EOL-only 应为 0）
 *   - contextWindow：单行修改的 diff 总行数不应超过 1 del + 1 add + 上下文（-U20 → ≤42）
 *   - inner_fragments：word/char 级高亮必须存在（否则用户只能看到整行）
 *   - merge 冲突：100 行文件仅 2 处不同 → 只应产生 1 个 conflict block，而不是整文件三栏
 *
 * 运行：cd frontend && node tests/diff-quality-test.mjs
 */
import { spawn } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawnSync } from 'node:child_process'
import { makeReporter, findFreePort, waitForPortExit, killHeimdallPid, gitIn, withBrowser } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')

const { check, summary } = makeReporter()
const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-diff-quality-'))
const cfgDir = path.join(tmp, 'cfg')
const port = await findFreePort(4800)
let child = null

function makeRepo(name) {
  const dir = path.join(tmp, name)
  gitIn(tmp, 'init', '-q', dir)
  gitIn(dir, 'config', 'user.email', 't@t')
  gitIn(dir, 'config', 'user.name', 't')
  return dir
}

const body = (eol, changedLine) => Array.from({ length: 100 }, (_, i) => {
  let t = `line ${i + 1}: alpha beta gamma delta ${i + 1}`
  if (i === changedLine) t = t.replace('beta', 'BETA')
  return t
}).join(eol) + eol

const counts = (arr) => (arr || []).reduce((m, l) => ((m[l.kind] = (m[l.kind] || 0) + 1), m), {})
const changedLines = (d) => {
  const k = counts(d.left_lines)
  const r = counts(d.right_lines)
  return (k['-'] || 0) + (r['+'] || 0)
}

try {
  child = spawn(EXE, ['--no-browser'], {
    env: { ...process.env, HEIMDALL_PORT: String(port), HEIMDALL_TEST: '1', HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml') },
    windowsHide: true, stdio: 'ignore',
  })
  let up = false
  for (let i = 0; i < 100; i++) {
    try { if ((await fetch(`http://localhost:${port}/api/health`, { signal: AbortSignal.timeout(1200) })).ok) { up = true; break } } catch { /* */ }
    await new Promise((r) => setTimeout(r, 250))
  }
  check('后端启动', up)
  const fs = await import('node:fs')
  const token = fs.readFileSync(path.join(cfgDir, '.csrf-token'), 'utf8').trim()
  const post = async (ep, body) => {
    const r = await fetch(`http://localhost:${port}${ep}`, {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': token }, body: JSON.stringify(body),
    })
    return { status: r.status, json: await r.json().catch(() => null) }
  }
  const open = async (dir) => {
    const r = await post('/api/projects', { path: dir })
    return r.json?.id
  }

  // 场景 A：LF 仓库，1 行真实修改 → 只应有 1 del / 1 add，且必须有行内片段
  let plainRepoId = null
  let plainApiRows = 0
  let plainApiChanged = 0
  {
    const dir = makeRepo('plain')
    fs.writeFileSync(path.join(dir, 'a.txt'), body('\n', -1))
    gitIn(dir, 'add', '.'); gitIn(dir, 'commit', '-q', '-m', 'init')
    fs.writeFileSync(path.join(dir, 'a.txt'), body('\n', 49))
    const id = await open(dir)
    plainRepoId = id
    const d = await (await fetch(`http://localhost:${port}/api/repos/${id}/diff?path=a.txt&highlight=by_word`)).json()
    const changed = changedLines(d)
    plainApiChanged = changed
    plainApiRows = Math.max((d.left_lines || []).length, (d.right_lines || []).length)
    check('A: 100 行改 1 行 → 变更行数 = 2（1 del + 1 add）', changed === 2, `changed=${changed}`)
    // 对齐后的可视行数 ≈ max(左, 右)；左右各自都含上下文，不能用两列相加
    const totalRows = Math.max((d.left_lines || []).length, (d.right_lines || []).length)
    check('A: diff 可视行数 ≤ 42（-U20 上下文）', totalRows <= 42, `rows=${totalRows}`)
    const fragments = [...(d.left_lines || []), ...(d.right_lines || [])].filter((l) => (l.inner_fragments || []).length).length
    check('A: 存在 word 级行内高亮片段', fragments >= 2, `fragments=${fragments}`)
  }

  // 场景 B：EOL-only（LF 仓库 → CRLF 工作区）→ 不应产生任何变更行
  {
    const dir = makeRepo('eol-only')
    fs.writeFileSync(path.join(dir, 'b.txt'), body('\n', -1))
    gitIn(dir, 'add', '.'); gitIn(dir, 'commit', '-q', '-m', 'init')
    fs.writeFileSync(path.join(dir, 'b.txt'), body('\r\n', -1))
    const id = await open(dir)
    const d = await (await fetch(`http://localhost:${port}/api/repos/${id}/diff?path=b.txt`)).json()
    check('B: 纯换行符差异 → 0 变更行（不产生 100/100 噪声）', changedLines(d) === 0, `changed=${changedLines(d)}`)
  }

  // 场景 C：CRLF 仓库 + 1 行真实修改（Windows 常见）→ 1 del / 1 add
  {
    const dir = makeRepo('crlf-change')
    fs.writeFileSync(path.join(dir, 'c.txt'), body('\r\n', -1))
    gitIn(dir, 'add', '.'); gitIn(dir, 'commit', '-q', '-m', 'init')
    fs.writeFileSync(path.join(dir, 'c.txt'), body('\r\n', 49))
    const id = await open(dir)
    const d = await (await fetch(`http://localhost:${port}/api/repos/${id}/diff?path=c.txt`)).json()
    check('C: CRLF 文件改 1 行 → 变更行数 = 2', changedLines(d) === 2, `changed=${changedLines(d)}`)
  }

  // 场景 D：merge 冲突可读性——100 行仅 2 处不同，应只出 1 个 conflict block
  {
    const dir = makeRepo('conflict')
    const base = Array.from({ length: 100 }, (_, i) => `m ${i + 1}`)
    fs.writeFileSync(path.join(dir, 'm.txt'), base.join('\n') + '\n')
    gitIn(dir, 'add', '.'); gitIn(dir, 'commit', '-q', '-m', 'base')
    gitIn(dir, 'checkout', '-q', '-b', 'a')
    const av = [...base]; av[49] = 'A-side-line50'
    fs.writeFileSync(path.join(dir, 'm.txt'), av.join('\n') + '\n'); gitIn(dir, 'commit', '-qam', 'a')
    gitIn(dir, 'checkout', '-q', '-')
    gitIn(dir, 'checkout', '-q', '-b', 'b')
    const bv = [...base]; bv[49] = 'B-side-line50'
    fs.writeFileSync(path.join(dir, 'm.txt'), bv.join('\n') + '\n'); gitIn(dir, 'commit', '-qam', 'b')
    // merge 预期失败（冲突），helper 默认对非 0 抛错 → 直接 spawn
    spawnSync('git', ['-c', 'core.autocrlf=false', 'merge', 'a'], { cwd: dir, encoding: 'utf8', windowsHide: true })
    const id = await open(dir)
    const c = await (await fetch(`http://localhost:${port}/api/repos/${id}/conflict?path=m.txt`)).json()
    const blocks = c.blocks || []
    const conflicts = blocks.filter((b) => b.type === 'conflict')
    check('D: 冲突视图返回 3-way blocks', blocks.length > 0, `blocks=${blocks.length}`)
    check('D: 仅 1 个冲突块（不是整文件三栏）', conflicts.length === 1, `conflicts=${conflicts.length}`)
    const conflictLines = conflicts.reduce((n, b) => n + (b.ours || []).length + (b.theirs || []).length, 0)
    check('D: 冲突块行数远小于文件行数（≤10）', conflictLines <= 10, `conflictLines=${conflictLines}`)
  }

  // ---------------------------------------------------------------------
  // M1：UI 层 Diff 可读性（API 正确 ≠ 渲染正确）
  // 断言 DOM：总行数（虚拟滚动 spacer 反推）、折叠行、行内高亮、首个变更行在首屏。
  // ---------------------------------------------------------------------
  if (plainRepoId) {
    await withBrowser(async (page) => {
      await page.setViewportSize({ width: 1400, height: 1000 })
      await page.goto(`http://localhost:${port}/#/repo/${plainRepoId}`, { waitUntil: 'domcontentloaded' })
      await page.waitForSelector('.ide-frame', { timeout: 20000 })
      await page.waitForSelector('[data-test="change-file"]', { timeout: 20000 })
      await page.locator('[data-test="change-file"]').first().click()
      await page.waitForSelector('.diff-viewer .diff-row', { timeout: 20000 })
      await page.waitForTimeout(900)

      const dom = await page.evaluate(() => {
        const rows = [...document.querySelectorAll('.diff-viewer .diff-row')]
        const spacer = document.querySelector('.diff-viewer .diff-spacer')
        const ROW_H = 22
        const cs = spacer ? getComputedStyle(spacer) : null
        const padTop = cs ? parseFloat(cs.paddingTop) || 0 : 0
        const padBottom = cs ? parseFloat(cs.paddingBottom) || 0 : 0
        const totalRows = rows.length + Math.round((padTop + padBottom) / ROW_H)
        const collapsed = document.querySelectorAll('.diff-viewer .collapsed-row').length
        const minus = document.querySelectorAll('.diff-viewer .word-frag.minus').length
        const plus = document.querySelectorAll('.diff-viewer .word-frag.plus').length
        const firstChange = document.querySelector('.diff-viewer .word-frag')
        const row = firstChange ? firstChange.closest('.diff-row') : null
        const rect = row ? row.getBoundingClientRect() : null
        return {
          totalRows,
          collapsed,
          minus,
          plus,
          firstChangeTop: rect ? Math.round(rect.top) : -1,
          viewport: window.innerHeight,
          hasSpacer: !!spacer,
        }
      })

      check('M1: 渲染总行数与 API 对齐后行数一致（≤42，虚拟滚动反推）',
        dom.totalRows > 0 && dom.totalRows <= Math.max(plainApiRows, 2),
        `domRows=${dom.totalRows} apiRows=${plainApiRows}`)
      check('M1: 未变更长段被折叠（.collapsed-row ≥ 1）', dom.collapsed >= 1, `collapsed=${dom.collapsed}`)
      check('M1: 行内高亮已渲染（.word-frag minus/plus ≥ 2）',
        dom.minus + dom.plus >= 2, `minus=${dom.minus} plus=${dom.plus}`)
      check('M1: 首个变更行在首屏可见（top < viewport）',
        dom.firstChangeTop >= 0 && dom.firstChangeTop < dom.viewport,
        `top=${dom.firstChangeTop} viewport=${dom.viewport}`)

      // M6：把品质指标落盘（供 scripts/ux-metrics.mjs --record 汇总），不入库
      try {
        const outDir = path.join(HERE, '..', 'test-results')
        mkdirSync(outDir, { recursive: true })
        writeFileSync(path.join(outDir, 'ux-metrics.json'), JSON.stringify({
          generatedAt: new Date().toISOString(),
          platform: process.platform,
          diff: {
            plainChangedLines: plainApiChanged,
            plainContextRows: plainApiRows,
            uiTotalRows: dom.totalRows,
            collapsedRows: dom.collapsed,
            wordFragments: dom.minus + dom.plus,
          },
        }, null, 2))
      } catch { /* 指标落盘失败不阻断测试 */ }
    })
  }

} catch (e) {
  console.error('[debug]', String(e).slice(0, 400))
  check('套件执行未抛异常', false, String(e).slice(0, 200))
} finally {
  killHeimdallPid(child)
  await waitForPortExit(port, 10000)
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

process.exit(summary('diff-quality'))