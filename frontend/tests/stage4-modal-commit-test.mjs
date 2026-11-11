/**
 * 阶段 4 · 3.5.3 Modal Commit E2E（API + UI）。
 *
 * 覆盖提案 `phase-4-third-party/03-modal-commit.md` 的验收项：
 *   5.1 模式切换：`git_non_modal_commit` 默认 false（模态）、PUT 立即生效、持久化到 config.toml
 *   5.2 首次启动同步：执行一次、落标记、后续启动不覆盖；显式配置不被覆盖；坏配置不被洗掉
 *   5.3 模态提交流：Ctrl+K 弹对话框、变更列表、消息历史、Commit Options/Amend/Author、
 *       提交后关闭并通知、Ctrl+Shift+K 打开推送预检
 *   5.4 非模态提交流：Ctrl+K 聚焦 Changes 工具窗口的提交消息（不弹对话框）
 *   5.5 配置项文案：设置页 Version Control 下存在开关，Apply 触发 PUT
 *   5.6 checkin handler：Author 覆盖真实写入提交对象；非法作者 400；无 author 回落 git 配置
 *
 * 运行（需先构建 release 二进制 + VITE_E2E 前端）：
 *   cd frontend && node tests/stage4-modal-commit-test.mjs
 */
import { spawn, spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { findFreePort, killHeimdallPid, makeReporter, withBrowser } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')
const CSRF_HEADER = 'X-Heimdall-CSRF'

const reporter = makeReporter()
/** 在共享 reporter 之上补充失败详情输出（helpers 的 check 只接受 2 个参数）。 */
function check(name, ok, detail) {
  reporter.check(name, ok)
  if (!ok && detail) console.log(`       ↳ ${detail}`)
}

if (!existsSync(EXE)) {
  console.error(`SKIP: release 二进制不存在: ${EXE}`)
  console.error('请先构建：cd frontend && VITE_E2E=1 npm run build && cargo build --release')
  process.exit(2)
}

// ---------------- 通用助手 ----------------

/** 执行 git 命令（不弹窗、不继承 stdin）。 */
function gitIn(cwd, ...args) {
  const r = spawnSync('git', args, { cwd, encoding: 'utf8', windowsHide: true, timeout: 30000 })
  if (r.status !== 0) throw new Error(`git ${args.join(' ')} 失败: ${r.stderr || r.stdout}`)
  return (r.stdout || '').trim()
}

function httpJson(method, url, body = null, headers = {}, timeoutMs = 8000) {
  return fetch(url, {
    method,
    headers: body ? { 'Content-Type': 'application/json', ...headers } : headers,
    body: body ? JSON.stringify(body) : undefined,
    signal: AbortSignal.timeout(timeoutMs),
  }).then(async (res) => ({
    status: res.status,
    body: await res.text(),
  }))
}

async function waitForHealth(base, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    try {
      const r = await fetch(`${base}/api/health`, { signal: AbortSignal.timeout(1500) })
      if (r.ok) return true
    } catch { /* retry */ }
    await new Promise((r) => setTimeout(r, 250))
  }
  return false
}

function readCsrf(cfgDir) {
  const tokenPath = path.join(cfgDir, '.csrf-token')
  return existsSync(tokenPath) ? readFileSync(tokenPath, 'utf8').trim() : ''
}

const spawned = []
async function startBackend({ cfgDir, port }) {
  const child = spawn(EXE, ['--no-browser'], {
    env: {
      ...process.env,
      HEIMDALL_PORT: String(port),
      HEIMDALL_TEST: '1',
      HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml'),
    },
    windowsHide: true,
    stdio: 'ignore',
  })
  spawned.push(child)
  const base = `http://localhost:${port}`
  const ok = await waitForHealth(base)
  if (!ok) throw new Error(`后端未在 ${base} 就绪`)
  return { child, base, port, csrf: readCsrf(cfgDir) }
}

function stopBackend(child) {
  if (!child) return
  killHeimdallPid(child)
  spawned.splice(spawned.indexOf(child), 1)
}

function stopAll() {
  for (const c of spawned.splice(0)) killHeimdallPid(c)
}

function tmpRoot(tag) {
  const dir = mkdtempSync(path.join(os.tmpdir(), `heimdall-${tag}-`))
  const cfgDir = path.join(dir, 'cfg')
  mkdirSync(cfgDir, { recursive: true })
  return { dir, cfgDir, cfgPath: path.join(cfgDir, 'config.toml') }
}

// =====================================================================
// A. 默认值 + 首次启动同步（config.toml 不存在）
// =====================================================================
{
  console.log('\n[A] 默认值 + 首次启动同步')
  const { dir, cfgDir, cfgPath } = tmpRoot('modal-default')
  const port = await findFreePort(4760)
  const { child, base } = await startBackend({ cfgDir, port })
  try {
    const res = await httpJson('GET', `${base}/api/settings/general`)
    let settings = null
    try { settings = JSON.parse(res.body) } catch { /* */ }
    check('A1 GET /settings/general 返回 200', res.status === 200, `status=${res.status}`)
    check(
      'A1 git_non_modal_commit 默认 false（模态提交，对齐 Rebased）',
      settings?.git_non_modal_commit === false,
      `body=${res.body.slice(0, 200)}`,
    )
    const cfg = existsSync(cfgPath) ? readFileSync(cfgPath, 'utf8') : ''
    check('A2 首次启动同步已落盘 config.toml', cfg.length > 0, `config=${cfg.slice(0, 200)}`)
    check(
      'A2 config.toml 写入 git_non_modal_commit = false',
      /^git_non_modal_commit = false$/m.test(cfg),
      `config=${cfg.slice(0, 300)}`,
    )
    check(
      'A2 config.toml 写入一次性标记 modal_commit_first_run_done = true',
      /^modal_commit_first_run_done = true$/m.test(cfg),
      `config=${cfg.slice(0, 300)}`,
    )
  } finally {
    stopBackend(child)
    rmSync(dir, { recursive: true, force: true })
  }
}

// =====================================================================
// B. 一次性标记 / 显式配置尊重 / 坏配置不被覆盖
// =====================================================================
{
  console.log('\n[B] 一次性标记与显式配置')
  const { dir, cfgDir, cfgPath } = tmpRoot('modal-once')
  writeFileSync(cfgPath, 'git_non_modal_commit = true\nmodal_commit_first_run_done = true\n')
  const port = await findFreePort(4765)
  const { child, base } = await startBackend({ cfgDir, port })
  try {
    const res = await httpJson('GET', `${base}/api/settings/general`)
    let settings = null
    try { settings = JSON.parse(res.body) } catch { /* */ }
    check(
      'B1 一次性标记已存在时不再执行同步（显式 true 不被覆盖为 false）',
      settings?.git_non_modal_commit === true,
      `body=${res.body.slice(0, 200)}`,
    )
  } finally {
    stopBackend(child)
    rmSync(dir, { recursive: true, force: true })
  }

  // B2：config.toml 解析失败 → 不同步也不回写（避免把用户待修复内容洗成默认值）
  const broken = tmpRoot('modal-broken')
  const brokenRaw = 'port = "not-a-port"\ngit_non_modal_commit = fals\n'
  writeFileSync(broken.cfgPath, brokenRaw)
  const brokenPort = await findFreePort(4770)
  const b = await startBackend({ cfgDir: broken.cfgDir, port: brokenPort })
  try {
    const res = await httpJson('GET', `${b.base}/api/settings/general`)
    check('B2 坏配置仍能启动（降级默认值）', res.status === 200, `status=${res.status}`)
    const after = readFileSync(broken.cfgPath, 'utf8')
    check(
      'B2 坏配置不被启动期同步覆盖（用户文件原样保留）',
      after === brokenRaw,
      `after=${after.slice(0, 120)}`,
    )
  } finally {
    stopBackend(b.child)
    rmSync(broken.dir, { recursive: true, force: true })
  }
}

// =====================================================================
// C. 运行时切换 + 持久化 + CSRF + 部分更新语义
// =====================================================================
{
  console.log('\n[C] 运行时切换与持久化')
  const { dir, cfgDir, cfgPath } = tmpRoot('modal-switch')
  let port = await findFreePort(4775)
  let srv = await startBackend({ cfgDir, port })
  try {
    const noCsrf = await httpJson('PUT', `${srv.base}/api/settings/general`, { git_non_modal_commit: true })
    check('C1 PUT 无 CSRF → 403', noCsrf.status === 403, `status=${noCsrf.status}`)

    const put = await httpJson(
      'PUT', `${srv.base}/api/settings/general`,
      { git_non_modal_commit: true },
      { [CSRF_HEADER]: srv.csrf },
    )
    let putBody = null
    try { putBody = JSON.parse(put.body) } catch { /* */ }
    check('C2 PUT 切换为 true 返回 200', put.status === 200, `status=${put.status} body=${put.body.slice(0, 160)}`)
    check('C2 响应回显 git_non_modal_commit=true', putBody?.git_non_modal_commit === true)

    const cfgAfter = readFileSync(cfgPath, 'utf8')
    check(
      'C3 切换结果持久化到 config.toml',
      /^git_non_modal_commit = true$/m.test(cfgAfter),
      `config=${cfgAfter.slice(0, 300)}`,
    )

    // C4：部分更新语义——只传 indexing 不得重置 git_non_modal_commit
    await httpJson('PUT', `${srv.base}/api/settings/general`, { indexing: false }, { [CSRF_HEADER]: srv.csrf })
    const afterPartial = await httpJson('GET', `${srv.base}/api/settings/general`)
    let partialBody = null
    try { partialBody = JSON.parse(afterPartial.body) } catch { /* */ }
    check(
      'C4 PUT 仅传 indexing 不影响 git_non_modal_commit（部分更新语义）',
      partialBody?.git_non_modal_commit === true && partialBody?.indexing === false,
      `body=${afterPartial.body.slice(0, 200)}`,
    )

    // C5：重启后保持（config.toml 是唯一持久化来源）
    stopBackend(srv.child)
    port = await findFreePort(4780)
    srv = await startBackend({ cfgDir, port })
    const afterRestart = await httpJson('GET', `${srv.base}/api/settings/general`)
    let restartBody = null
    try { restartBody = JSON.parse(afterRestart.body) } catch { /* */ }
    check(
      'C5 重启后 git_non_modal_commit 仍为 true（无重启丢失）',
      restartBody?.git_non_modal_commit === true,
      `body=${afterRestart.body.slice(0, 200)}`,
    )
  } finally {
    stopBackend(srv.child)
    rmSync(dir, { recursive: true, force: true })
  }
}

// =====================================================================
// D. Author 覆盖（API）：真实写入提交对象 / 非法值 400 / 缺省回落 git 配置
// =====================================================================
{
  console.log('\n[D] Commit Author 覆盖')
  const { dir, cfgDir } = tmpRoot('modal-author')
  const repo = path.join(dir, 'repo')
  mkdirSync(repo, { recursive: true })
  gitIn(repo, 'init', '-q')
  gitIn(repo, 'config', 'user.name', 'Default Committer')
  gitIn(repo, 'config', 'user.email', 'default@example.com')
  writeFileSync(path.join(repo, 'a.txt'), 'line1\n')
  gitIn(repo, 'add', '.')
  gitIn(repo, 'commit', '-q', '-m', 'init')

  const port = await findFreePort(4785)
  const { child, base, csrf } = await startBackend({ cfgDir, port })
  try {
    const opened = await httpJson('POST', `${base}/api/projects`, { path: repo }, { [CSRF_HEADER]: csrf })
    const project = JSON.parse(opened.body)
    check('D1 项目注册成功', !!project.id, `body=${opened.body.slice(0, 160)}`)

    async function commitWith(extra, message) {
      writeFileSync(path.join(repo, 'a.txt'), `${message}\n`)
      await httpJson('POST', `${base}/api/repos/${project.id}/stage`, { files: ['a.txt'] }, { [CSRF_HEADER]: csrf })
      return httpJson(
        'POST', `${base}/api/repos/${project.id}/commit`,
        { message, ...extra },
        { [CSRF_HEADER]: csrf },
      )
    }

    const override = await commitWith({ author: 'Modal Tester <modal@example.com>' }, 'feat: author override')
    check('D2 带 author 提交返回 200', override.status === 200, `status=${override.status} body=${override.body.slice(0, 200)}`)
    const who = gitIn(repo, 'log', '-1', '--format=%an <%ae>')
    check(
      'D2 Author 覆盖真实写入提交对象（git log 断言，不是响应自证）',
      who === 'Modal Tester <modal@example.com>',
      `who=${who}`,
    )

    const fallback = await commitWith({}, 'feat: default author')
    check('D3 无 author 提交返回 200', fallback.status === 200, `status=${fallback.status}`)
    const whoDefault = gitIn(repo, 'log', '-1', '--format=%an <%ae>')
    check(
      'D3 缺省回落 git 配置作者',
      whoDefault === 'Default Committer <default@example.com>',
      `who=${whoDefault}`,
    )

    const bad = await commitWith({ author: 'No Angle Brackets' }, 'feat: invalid author')
    check('D4 非法作者（缺 <邮箱>）→ 400', bad.status === 400, `status=${bad.status} body=${bad.body.slice(0, 200)}`)
    const headAfterBad = gitIn(repo, 'log', '-1', '--format=%s')
    check('D4 非法作者未产生提交', headAfterBad === 'feat: default author', `head=${headAfterBad}`)

    const injection = await commitWith({ author: 'A <a@b.c>\n--no-verify' }, 'feat: injection')
    check('D5 作者含换行（参数注入）→ 400', injection.status === 400, `status=${injection.status}`)
  } finally {
    stopBackend(child)
    rmSync(dir, { recursive: true, force: true })
  }
}

// =====================================================================
// E. UI：模态提交流 + 模式切换 + 非模态焦点 + 推送快捷键
// =====================================================================
{
  console.log('\n[E] 模态提交 UI')
  const { dir, cfgDir } = tmpRoot('modal-ui')
  const repo = path.join(dir, 'repo')
  const bare = path.join(dir, 'origin.git')
  mkdirSync(repo, { recursive: true })
  spawnSync('git', ['init', '-q', '--bare', bare], { encoding: 'utf8', windowsHide: true })
  gitIn(repo, 'init', '-q')
  gitIn(repo, 'config', 'user.name', 'Default Committer')
  gitIn(repo, 'config', 'user.email', 'default@example.com')
  writeFileSync(path.join(repo, 'mod.txt'), 'line1\nline2\n')
  gitIn(repo, 'add', '.')
  gitIn(repo, 'commit', '-q', '-m', 'init')
  gitIn(repo, 'remote', 'add', 'origin', bare)
  writeFileSync(path.join(repo, 'mod.txt'), 'line1\nline2\nline3\n')
  writeFileSync(path.join(repo, 'new.txt'), 'untracked\n')

  const port = await findFreePort(4790)
  const { child, base, csrf } = await startBackend({ cfgDir, port })
  const opened = await httpJson('POST', `${base}/api/projects`, { path: repo }, { [CSRF_HEADER]: csrf })
  const project = JSON.parse(opened.body)
  check('E1 项目注册成功（UI 前置）', !!project.id, `body=${opened.body.slice(0, 160)}`)

  try {
    await withBrowser(async (page) => {
      const errors = []
      page.on('pageerror', (e) => errors.push(String(e)))

      await page.goto(`${base}/#/repo/${project.id}`, { waitUntil: 'domcontentloaded' })
      await page.waitForSelector('.ide-frame', { timeout: 20000 })

      async function blurFocus() {
        await page.evaluate(() => document.activeElement?.blur?.())
      }
      async function pressCommitShortcut() {
        await blurFocus()
        await page.keyboard.press('Control+k')
      }
      const dialog = page.locator('[data-testid="modal-commit-body"]')

      // ---- E2: 默认模式 Ctrl+K 弹模态对话框 ----
      await pressCommitShortcut()
      const dialogVisible = await dialog
        .waitFor({ state: 'visible', timeout: 8000 })
        .then(() => true)
        .catch(() => false)
      check('E2 默认模式 Ctrl+K 弹出模态提交对话框', dialogVisible)

      // onOpen 内会强制刷新仓库状态（避免展示陈旧快照）：等文件行真正出现再断言，
      // 否则 E3/E5 会在“列表还没加载”的空窗期恒真。
      const rowsReady = await page
        .locator('[data-testid="modal-commit-files"] [data-path="mod.txt"]')
        .waitFor({ state: 'visible', timeout: 8000 })
        .then(() => true)
        .catch(() => false)
      const filesText = await page
        .locator('[data-testid="modal-commit-files"]')
        .evaluate((el) => el.textContent || '')
        .catch(() => '')
      check('E3 变更列表加载完成（存在文件行）', rowsReady, `files=${filesText.slice(0, 200)}`)
      check(
        'E3 对话框展示变更列表（已修改 + 未跟踪）',
        filesText.includes('mod.txt') && filesText.includes('new.txt'),
        `files=${filesText.slice(0, 200)}`,
      )
      const amended = await page.locator('[data-testid="modal-commit-amend"]').count()
      check('E4 Commit Options 含 Amend 选项', amended > 0)
      const authorBox = await page.locator('input[data-testid="modal-commit-author"]').count()
      check('E4 Commit Options 含 Author 输入', authorBox > 0)
      const submitDisabled = await page.locator('[data-testid="modal-commit-submit"]').isDisabled()
      check('E5 未勾选任何文件时提交按钮禁用（列表已加载后）', rowsReady && submitDisabled)

      // ---- E6: 勾选文件 → 填消息/作者 → 提交 ----
      await page.locator('[data-testid="modal-commit-files"] [data-path="mod.txt"]').first().click()
      await page.waitForTimeout(150)
      const submitEnabled = !(await page.locator('[data-testid="modal-commit-submit"]').isDisabled())
      check('E6 勾选文件后提交按钮可用', submitEnabled)

      const subject = 'feat: modal commit via dialog'
      await page.locator('textarea[data-testid="modal-commit-message"]').fill(subject)
      await page.locator('input[data-testid="modal-commit-author"]').fill('Dialog Tester <dialog@example.com>')
      await page.locator('[data-testid="modal-commit-submit"]').click()

      await dialog.waitFor({ state: 'hidden', timeout: 15000 }).catch(() => {})
      const dialogGone = (await dialog.count()) === 0
      check('E7 提交成功后对话框关闭', dialogGone)

      const logLine = gitIn(repo, 'log', '-1', '--format=%s|%an <%ae>')
      check('E8 提交真实写入仓库（git log 断言）', logLine.split('|')[0] === subject, `log=${logLine}`)
      check(
        'E8 Author 覆盖写入提交对象',
        logLine.split('|')[1] === 'Dialog Tester <dialog@example.com>',
        `log=${logLine}`,
      )
      const newFileStillUntracked = gitIn(repo, 'status', '--porcelain').includes('?? new.txt')
      check('E9 未勾选的未跟踪文件未被提交', newFileStillUntracked)
      const notify = await page.locator('.el-notification').first().innerText({ timeout: 4000 }).catch(() => '')
      check('E9 提交后出现通知（含推送提示）', notify.includes(subject) && notify.includes('Ctrl+Shift+K'), `notify="${notify.slice(0, 120)}"`)

      // ---- E10: 历史消息（重开对话框 → 历史下拉含刚提交的消息）----
      await pressCommitShortcut()
      await dialog.waitFor({ state: 'visible', timeout: 8000 }).catch(() => {})
      await page.locator('[data-testid="modal-commit-history-btn"]').click()
      const historyText = await page.locator('[data-testid="modal-commit-history"]').innerText().catch(() => '')
      check('E10 提交消息历史包含上次提交的消息', historyText.includes(subject), `history=${historyText.slice(0, 200)}`)
      await page.keyboard.press('Escape')
      await dialog.waitFor({ state: 'hidden', timeout: 5000 }).catch(() => {})
      check('E11 ESC 关闭模态对话框', (await dialog.count()) === 0)

      // ---- E12: 设置页开关 → 切换为「非模态」立即生效 ----
      await page.keyboard.press('Control+Alt+s')
      await page.waitForSelector('.settings-dialog', { timeout: 8000 })
      await page.locator('.settings-page', { hasText: 'VCS Settings' }).first().click()
      const toggle = page.locator('[data-testid="settings-modal-commit"]')
      check('E12 设置页存在「Use modal commit interface for Git」开关', (await toggle.count()) > 0)
      check('E12 开关初值为勾选（模态，默认）', await toggle.isChecked())

      // 只等「携带 git_non_modal_commit 字段」的那次 PUT（onApply 另有一次配置中心化 PUT）
      const putPromise = page.waitForResponse(
        (r) => r.url().includes('/api/settings/general')
          && r.request().method() === 'PUT'
          && String(r.request().postData() || '').includes('git_non_modal_commit'),
        { timeout: 10000 },
      ).catch(() => null)
      await toggle.uncheck()
      await page.locator('.settings-btn-ok', { hasText: 'Apply' }).first().click()
      const putResp = await putPromise
      let putPayload = ''
      try { putPayload = putResp?.request()?.postData() || '' } catch { /* */ }
      check(
        'E13 取消勾选后 Apply → PUT git_non_modal_commit=true',
        putResp?.status() === 200 && putPayload.includes('"git_non_modal_commit":true'),
        `status=${putResp?.status()} payload=${putPayload}`,
      )
      await page.locator('.settings-close').click()
      await page.waitForSelector('.settings-dialog', { state: 'hidden', timeout: 5000 }).catch(() => {})

      // ---- E14: 非模态模式 Ctrl+K 聚焦 Changes 工具窗口（不弹对话框）----
      await pressCommitShortcut()
      check('E14 非模态模式 Ctrl+K 不弹模态对话框', (await dialog.count()) === 0)
      const changesVisible = await page
        .locator('.ide-tw-content [data-test="changes-toolwindow"]')
        .waitFor({ state: 'visible', timeout: 8000 })
        .then(() => true)
        .catch(() => false)
      check('E14 非模态模式 Ctrl+K 打开 Changes 工具窗口', changesVisible)

      // 真实用户流：先有可提交的变更，再 Ctrl+K。CommitEditor 在暂存区为空时禁用
      // 消息输入框（3.4.3 既有行为），因此先暂存 new.txt 再断言焦点。
      // 通过 repo store 的 stage()（而不是裸 API）驱动：它会同步 refreshStatus，
      // 与用户点“暂存选中”走同一条数据路径。
      const staged = await page.evaluate(async (id) => {
        try {
          const repoStore = window.__pinia?._s.get('repo')
          if (repoStore) {
            await repoStore.stage(['new.txt'])
            return 'pinia'
          }
          const tok = document.querySelector('meta[name="heimdall-csrf"]')?.getAttribute('content')
          const res = await fetch(`/api/repos/${id}/stage`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': tok },
            body: JSON.stringify({ files: ['new.txt'] }),
          })
          return `api:${res.status}`
        } catch (e) {
          return `error:${e?.message || e}`
        }
      }, project.id)
      check('E15 前置：暂存一个文件成功', staged === 'pinia' || staged === 'api:200', `result=${staged}`)

      // 注意：页面上有 2 个 CommitEditor（编辑器区 + Changes 工具窗），必须限定在工具窗内，
      // 否则会命中编辑器区那个实例（断言对象错位）。
      const inputEnabled = await page
        .waitForFunction(() => {
          const el = document.querySelector('.ide-tw-content [data-testid="commit-message"]')
          return !!el && !el.disabled
        }, { timeout: 8000 })
        .then(() => true)
        .catch(() => false)
      check('E15 前置：工具窗提交消息输入框可用（暂存非空）', inputEnabled)

      await pressCommitShortcut()
      const focusedInCommit = await page
        .waitForFunction(() => {
          const el = document.activeElement
          const toolwindowInput = document.querySelector(
            '.ide-tw-content [data-testid="commit-message"]',
          )
          return !!(el && toolwindowInput && el === toolwindowInput)
        }, { timeout: 5000 })
        .then(() => true)
        .catch(() => false)
      check('E15 非模态模式 Ctrl+K 后焦点进入提交消息输入框', focusedInCommit)

      // ---- E16: 切回模态 → Ctrl+K 立即恢复弹窗（无需重启）----
      // 焦点刚在提交消息输入框内：Ctrl+Alt+S 在文本输入框内按约定让行给输入，
      // 先失焦再开设置（与用户点击别处再按快捷键一致）。
      await blurFocus()
      await page.keyboard.press('Control+Alt+s')
      await page.waitForSelector('.settings-dialog', { timeout: 8000 })
      await page.locator('.settings-page', { hasText: 'VCS Settings' }).first().click()
      await toggle.check()
      const putBack = page.waitForResponse(
        (r) => r.url().includes('/api/settings/general')
          && r.request().method() === 'PUT'
          && String(r.request().postData() || '').includes('"git_non_modal_commit":false'),
        { timeout: 10000 },
      ).catch(() => null)
      await page.locator('.settings-btn-ok', { hasText: 'Apply' }).first().click()
      await putBack
      await page.locator('.settings-close').click()
      await page.waitForSelector('.settings-dialog', { state: 'hidden', timeout: 5000 }).catch(() => {})

      await pressCommitShortcut()
      const backToModal = await dialog
        .waitFor({ state: 'visible', timeout: 8000 })
        .then(() => true)
        .catch(() => false)
      check('E16 切回模态后 Ctrl+K 立即弹窗（无需重启）', backToModal)
      await page.keyboard.press('Escape')
      await dialog.waitFor({ state: 'hidden', timeout: 5000 }).catch(() => {})

      // ---- E17: Ctrl+Shift+K 打开推送预检（快捷键真实接线）----
      const previewPromise = page.waitForResponse(
        (r) => r.url().includes('/push/preview'),
        { timeout: 10000 },
      ).catch(() => null)
      await blurFocus()
      await page.keyboard.press('Control+Shift+k')
      const previewResp = await previewPromise
      check(
        'E17 提交后 Ctrl+Shift+K 触发推送预检（真实请求）',
        previewResp !== null && previewResp.status() === 200,
        `status=${previewResp ? previewResp.status() : 'no-request'}`,
      )
      await page.keyboard.press('Escape')

      check('E18 浏览器无未捕获异常', errors.length === 0, `errors=${errors.slice(0, 3).join(' | ')}`)
    })
  } finally {
    stopBackend(child)
    rmSync(dir, { recursive: true, force: true })
  }
}

stopAll()
const exitCode = reporter.summary('stage4-modal-commit')
process.exit(exitCode)