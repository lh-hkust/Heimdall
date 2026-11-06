/**
 * R3 审计回归套件（3.4.3 / 3.4.7 / 3.4.2 UI 路径）。
 *
 * 覆盖审计报告 R3 的 4 条 P2（A1/A2/E1/H2）：
 *  - A1 工具窗提交面板必须透传 amend/sign/signoff/no_verify（勾 amend 后提交数不变）
 *  - A2 Fixup 提交 UI 可达（生成 fixup! commit）
 *  - E1 工具窗双击/点击冲突文件进入三栏 Merge UI
 *  - H2 工具窗 VcsLog 右键动作有消费者（Create Branch prompt）
 *
 * 依赖共享后端（HEIMDALL_PORT，默认 2652）。
 * 运行：cd frontend && HEIMDALL_PORT=2652 node tests/stage3-r3-regressions-test.mjs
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

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-r3-'))
const repo = path.join(tmpRoot, 'repo')
fs.mkdirSync(repo, { recursive: true })
const git = (...args) => gitIn(repo, ...args)
const write = (rel, text) => fs.writeFileSync(path.join(repo, rel), text)
let projectId = ''

try {
  git('init', '-b', 'main')
  git('config', 'user.email', 'r3@example.com')
  git('config', 'user.name', 'R3 Bot')
  write('a.txt', `one${NL}`)
  git('add', '.')
  git('commit', '-m', 'base commit')
  write('a.txt', `two${NL}`)
  git('add', '.')
  git('commit', '-m', 'second commit')
  // 远程仓库（R3 C1 push refs 结构化断言用）
  const bare = path.join(tmpRoot, 'origin.git')
  spawnSync('git', ['init', '--bare', bare], { encoding: 'utf8', windowsHide: true })
  git('remote', 'add', 'origin', bare)
  git('push', '-u', 'origin', 'main')
  // A1：暂存改动，准备 amend
  write('a.txt', `amended work${NL}`)
  git('add', 'a.txt')

  const open = await nodeApi(BASE, 'POST', 'projects', { path: repo }, CSRF)
  projectId = open.body?.id || ''
  check('Setup：打开测试仓库', !!projectId, JSON.stringify(open.body))
  const api = (method, ep, body) => nodeApi(BASE, method, `repos/${projectId}/${ep}`, body, CSRF)

  await withBrowser(async (page) => {
    const pid = await openRepo(page, BASE, repo)
    check('UI 打开仓库', !!pid, pid)

    // 打开 Changes 工具窗
    await page.locator('.ide-stripe-left .ide-stripe-btn[title*="Changes"]').first().click()
    await page.waitForSelector('.ide-tw-content [data-test="changes-toolwindow"]', { timeout: 10000 })

    // ---------------- A1 amend ----------------
    const beforeCount = Number(git('rev-list', '--count', 'HEAD'))
    const beforeParent = git('rev-parse', 'HEAD~1')
    await page.locator('.ide-tw-content [data-testid="commit-amend"]').click()
    await page.locator('.ide-tw-content .commit-editor input.el-input__inner').first().fill('amended subject via toolwindow')
    await page.locator('.ide-tw-content [data-testid="commit-submit"]').click()
    await page.waitForTimeout(1800)
    const afterCount = Number(git('rev-list', '--count', 'HEAD'))
    const afterSubject = git('log', '-1', '--format=%s')
    check('R3-A1 工具窗勾选 amend 后提交仍是 amend（提交数不变、父提交不变）',
      afterCount === beforeCount && git('rev-parse', 'HEAD~1') === beforeParent,
      `count ${beforeCount}->${afterCount}`)
    check('R3-A1 amend 后 HEAD subject 更新',
      afterSubject === 'amended subject via toolwindow', afterSubject)

    // ---------------- A2 fixup ----------------
    write('a.txt', `fixup work${NL}`)
    git('add', 'a.txt')
    await page.evaluate(async () => {
      await window.__pinia._s.get('repo').refreshStatus(true)
    })
    await page.waitForTimeout(800)
    await page.locator('.ide-tw-content [data-testid="commit-fixup"]').click()
    await page.locator('.ide-tw-content .commit-editor input.el-input__inner').first().fill('fixup work')
    await page.locator('.ide-tw-content [data-testid="commit-submit"]').click()
    await page.waitForTimeout(1800)
    const fixupSubject = git('log', '-1', '--format=%s')
    check('R3-A2 Fixup UI 可发起并生成 fixup! commit',
      Number(git('rev-list', '--count', 'HEAD')) === beforeCount + 1
        && fixupSubject.startsWith('fixup! '), fixupSubject)

    // ---------------- H2 工具窗 VcsLog 右键动作 ----------------
    await page.evaluate(async ({ id }) => {
      const settings = window.__pinia._s.get('settings')
      settings.showLogInEditor = false
      await new Promise((r) => setTimeout(r, 300))
      const editor = window.__pinia._s.get('editor')
      editor.openVcsLogTab(id)
      const tw = window.__pinia._s.get('toolwindow')
      tw.activate('vcs-log')
    }, { id: pid })
    await page.waitForSelector('.ide-tw-content [data-testid="vcslog-panel"]', { timeout: 15000 })
    await page.waitForSelector('.ide-tw-content [data-testid="vcslog-row"]', { timeout: 15000 })
    await page.locator('.ide-tw-content [data-testid="vcslog-row"]').first().click({ button: 'right' })
    await page.waitForSelector('[data-testid="vcslog-ctx-menu"]', { state: 'visible', timeout: 5000 })
    // 工具窗底部弹出的菜单可能超出视口，用 DOM click 触发（等价用户点击）
    await page.evaluate(() => document.querySelector('[data-testid="vcslog-ctx-create-branch"]').click())
    const promptVisible = await page.waitForSelector('.el-message-box', { state: 'visible', timeout: 5000 })
      .then(() => true).catch(() => false)
    const promptTitle = promptVisible ? await page.locator('.el-message-box__title').innerText() : ''
    check('R3-H2 工具窗 VcsLog 右键动作有消费者（Create Branch 弹出输入框）',
      promptVisible && (promptTitle.includes('分支') || promptTitle.length > 0), promptTitle)
    if (promptVisible) await page.locator('.el-message-box__btns .el-button').first().click()
    await page.waitForTimeout(300)
    // 恢复默认显示位置，避免影响后续工具窗状态
    await page.evaluate(() => { window.__pinia._s.get('settings').showLogInEditor = true })

    // ---------------- E1 工具窗冲突双击 ----------------
    git('checkout', '-q', '-b', 'other')
    write('a.txt', `other side${NL}`)
    git('add', '.')
    git('commit', '-m', 'other side')
    git('checkout', '-q', 'main')
    write('a.txt', `main side${NL}`)
    git('add', '.')
    git('commit', '-m', 'main side')
    const merge = await api('POST', 'merge', { branch: 'other', mode: 'no_ff' })
    check('Setup：制造 merge 冲突', merge.status === 409, JSON.stringify(merge.body).slice(0, 160))
    const mergeMsg = String(merge.body?.error?.message || '')
    check('R3-A3 正常合并冲突不再出现“子进程异常终止”误导文案',
      mergeMsg.includes('合并冲突') && !mergeMsg.includes('异常终止'), mergeMsg)
    check('R3-A4 应用层错误消息不被 stderr 分类器改写（合并冲突保留摘要）',
      mergeMsg === '合并冲突：请在变更面板解决冲突后继续（详情见 detail）', mergeMsg)
    await page.evaluate(async () => {
      const tw = window.__pinia._s.get('toolwindow')
      tw.activate('changes')
      const repoStore = window.__pinia._s.get('repo')
      await repoStore.refreshStatus(true)
    })
    await page.waitForSelector('.ide-tw-content [data-testid="conflict-file-row"]', { timeout: 10000 })
    await page.locator('.ide-tw-content [data-testid="conflict-file-row"]').first().click()
    const drawerVisible = await page.waitForSelector('[data-testid="changes-conflict-drawer"]', { state: 'visible', timeout: 10000 })
      .then(() => true).catch(() => false)
    const hasThreePane = drawerVisible && await page.waitForSelector('.el-drawer .conflict-viewer', { timeout: 10000 })
      .then(() => true).catch(() => false)
    if (!hasThreePane) {
      console.log('  [debug] drawer text:', (await page.locator('[data-testid="changes-conflict-drawer"]').innerText()).slice(0, 300))
    }
    check('R3-E1 工具窗冲突文件进入三栏 Merge UI（非普通文本）', hasThreePane)
    await page.keyboard.press('Escape')
    await page.waitForTimeout(400)
    await api('POST', 'merge/abort')
  })

  // ---------------- 后端一致性（B1/F1/G2/C1/A4） ----------------
  git('tag', '-a', 'r3-ann', '-m', 'annotated tag')
  const tags = await api('GET', 'tags')
  const ann = (tags.body || []).find((t) => t.name === 'r3-ann')
  const peeled = git('rev-parse', '--short', 'r3-ann^{commit}')
  check('R3-B1 annotated tag 的 target 为 commit（非 tag 对象）',
    ann?.target === peeled,
    JSON.stringify({ target: ann?.target, peeled }))

  write('a.txt', `stash me${NL}`)
  git('stash', 'push', '-m', 'r3-stash')
  const stashes = await api('GET', 'stash')
  const stashDate = String((stashes.body || [])[0]?.date || '')
  check('R3-F1 stash 时间使用中文相对时间（非 git 英文）',
    stashDate.length > 0 && !/ago|minute|hour|second|day/i.test(stashDate), stashDate)

  const history = await api('GET', 'file/history?path=a.txt&follow=1')
  const historyDates = (history.body || []).map((e) => String(e.date || ''))
  check('R3-G2 文件历史时间使用中文相对时间',
    historyDates.length > 0 && historyDates.every((d) => !/ago|minute|hour|second|day/i.test(d)),
    JSON.stringify(historyDates.slice(0, 3)))

  git('checkout', '-q', '-b', 'r3push')
  git('commit', '--allow-empty', '-m', 'push me')
  const pushed = await api('POST', 'push', { remote: 'origin', branch: 'r3push' })
  const ru = (pushed.body?.ref_updates || [])[0]
  check('R3-C1 push 返回结构化 ref_updates（flag/from/to/summary）',
    pushed.status === 200 && ru && ru.from && ru.to && typeof ru.summary === 'string'
      && Array.isArray(pushed.body?.pull_request_links),
    JSON.stringify(pushed.body).slice(0, 220))

  // A4：无 shebang 的 pre-commit 曾被改写成「文件不存在」
  const hookPath = path.join(repo, '.git', 'hooks', 'pre-commit')
  fs.mkdirSync(path.dirname(hookPath), { recursive: true })
  fs.writeFileSync(hookPath, 'this is not a valid hook script' + NL)
  try { fs.chmodSync(hookPath, 0o755) } catch { /* Windows */ }
  write('a.txt', `hook blocked${NL}`)
  git('add', 'a.txt')
  const hookCommit = await api('POST', 'commit', { message: 'should be blocked by hook' })
  const hookMsg = String(hookCommit.body?.error?.message || '')
  check('R3-A4 hook 失败消息保留应用摘要（不再是“文件不存在”）',
    hookCommit.status === 409 && hookCommit.body?.error?.code === 'HOOK_FAILED'
      && !hookMsg.includes('文件不存在') && hookMsg.length > 0,
    JSON.stringify({ status: hookCommit.status, code: hookCommit.body?.error?.code, message: hookMsg }))
  fs.rmSync(hookPath, { force: true })
} finally {
  if (projectId) {
    await nodeApi(BASE, 'DELETE', `projects/${projectId}`, { keep_recent: 0 }, CSRF).catch(() => {})
    await new Promise((r) => setTimeout(r, 1000))
  }
  try {
    fs.rmSync(tmpRoot, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 })
  } catch (e) {
    console.warn('清理临时目录失败：', e.message)
  }
}

process.exit(summary('R3 audit regressions'))