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
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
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
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 })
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
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 })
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
    rmSync(broken.dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 })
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
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 })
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

    // D6（审查 M-03）：amend 与 fixup 组合必须被后端拒绝（git 实测不报错而是静默按 fixup 提交）
    const combo = await commitWith({ amend: true, fixup: 'HEAD' }, 'feat: amend+fixup combo')
    check('D6 amend + fixup 组合 → 400（后端参数校验）', combo.status === 400,
      `status=${combo.status} body=${combo.body.slice(0, 200)}`)
    const headAfterCombo = gitIn(repo, 'log', '-1', '--format=%s')
    check('D6 amend+fixup 未产生提交', headAfterCombo === 'feat: default author', `head=${headAfterCombo}`)
  } finally {
    stopBackend(child)
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 })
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

  // 3.5.3 审查 M-02：Git Hook fixture（与 stage3-12-13 同款：写 .git/hooks/<name>，Windows 下由 git 自带 sh 执行）
  const hooksDir = path.join(repo, '.git', 'hooks')
  function writeHook(name, lines) {
    mkdirSync(hooksDir, { recursive: true })
    for (const f of readdirSync(hooksDir)) {
      if (f === name || f.startsWith(`${name}.`)) rmSync(path.join(hooksDir, f), { force: true })
    }
    writeFileSync(path.join(hooksDir, name), lines.join(String.fromCharCode(10)))
  }
  function clearHooks() {
    if (!existsSync(hooksDir)) return
    for (const f of readdirSync(hooksDir)) {
      if (/^(pre-commit|commit-msg|prepare-commit-msg)(\.|$)/.test(f)) rmSync(path.join(hooksDir, f), { force: true })
    }
  }

  try {
    await withBrowser(async (page) => {
      const errors = []
      page.on('pageerror', (e) => errors.push(String(e)))

      await page.goto(`${base}/#/repo/${project.id}`, { waitUntil: 'domcontentloaded' })
      await page.waitForSelector('.ide-frame', { timeout: 20000 })

      const NL = String.fromCharCode(10)

      async function blurFocus() {
        await page.evaluate(() => document.activeElement?.blur?.())
      }
      /**
       * 幂等勾选：已暂存文件在打开对话框时默认勾选，盲目 click 会反选导致提交按钮禁用。
       * 以 .mc-file-row.selected 为准，只在未选中时点击，并等待提交按钮恢复可用。
       */
      async function ensureSelected(path) {
        const row = page.locator(`[data-testid="modal-commit-files"] [data-path="${path}"]`)
        await row.waitFor({ state: 'visible', timeout: 8000 })
        const already = await row.evaluate((el) => el.classList.contains('selected'))
        if (!already) await row.click()
        await page.waitForFunction(
          () => !document.querySelector('[data-testid="modal-commit-submit"]')?.disabled,
          null, { timeout: 5000 },
        ).catch(() => {})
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
      await ensureSelected('mod.txt')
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

      // ---- E15a（M-11）：non-modal 工具窗已接线签名配置（不再显示"签名配置未知"）----
      await page.locator('.changes-panel [data-testid="commit-sign"]').click()
      await page.waitForSelector('.changes-panel [data-testid="commit-signing-key"]', { timeout: 5000 })
      await page.waitForTimeout(300)
      const twHint = await page.locator('.changes-panel [data-testid="commit-signing-hint"]').innerText().catch(() => '')
      check('E15a 非模态工具窗展示真实签名配置（M-11）',
        twHint.length > 0 && !twHint.includes('签名配置未知'),
        `hint=${twHint.slice(0, 160)}`)
      await page.locator('.changes-panel [data-testid="commit-sign"]').click()

      // ---- E15b（M-11）：工具窗 Hook 失败必须给出 stderr（此前只有一句 toast）----
      writeHook('pre-commit', ['#!/bin/sh', 'echo "TW-HOOK-BLOCKED" >&2', 'exit 1', ''])
      writeFileSync(path.join(repo, 'tw-hook.txt'), 'tw hook' + NL)
      await page.evaluate(async () => {
        await window.__pinia._s.get('repo').stage(['tw-hook.txt'])
      })
      await page.locator('.changes-panel input[data-testid="commit-message"]').fill('feat: tw hook blocked')
      await page.waitForFunction(
        () => !document.querySelector('.changes-panel [data-testid="commit-submit"]')?.disabled,
        null, { timeout: 8000 },
      ).catch(() => {})
      await page.locator('.changes-panel [data-testid="commit-submit"]').click()
      // 不直接 waitForSelector（缺陷形态下不会弹窗，会让整套件中断）；改为可失败断言
      const twAlertShown = await page
        .waitForSelector('.el-message-box', { state: 'visible', timeout: 15000 })
        .then(() => true)
        .catch(() => false)
      const twAlert = twAlertShown ? await page.locator('.el-message-box').innerText() : ''
      check('E15b 工具窗 Hook 失败弹出可读原因（M-11）',
        twAlertShown && twAlert.includes('TW-HOOK-BLOCKED'), `shown=${twAlertShown} alert=${twAlert.slice(0, 200)}`)
      if (twAlertShown) await page.locator('.el-message-box__btns .el-button--primary').click()
      await page.waitForTimeout(400)
      await page.locator('.changes-panel [data-testid="commit-hooks-panel"] .el-collapse-item__header')
        .first().click().catch(() => {})
      const twPanel = await page.locator('.changes-panel [data-testid="commit-hooks-panel"]').innerText().catch(() => '')
      check('E15b 工具窗展示 Hook stderr（M-11）', twPanel.includes('TW-HOOK-BLOCKED'), `panel=${twPanel.slice(0, 200)}`)
      clearHooks()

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

      // ================= 3.5.3 审查修复回归（M-01/M-03/M-05/M-06/M-09）=================

      // ---- E19（M-05）：设置搜索能定位「模态提交」开关 ----
      await blurFocus()
      await page.keyboard.press('Control+Alt+s')
      await page.waitForSelector('.settings-dialog', { timeout: 8000 })
      await page.locator('.settings-search-input').fill('modal')
      await page.waitForTimeout(300)
      const searchedPages = await page.locator('.settings-page:visible').allInnerTexts()
      check('E19 设置搜索 "modal" 能定位 VCS Settings（M-05）',
        searchedPages.join(' ').includes('VCS Settings'), `visible=${searchedPages.join('|')}`)
      await page.locator('.settings-search-input').fill('')
      await page.locator('.settings-close').click()
      await page.waitForSelector('.settings-dialog', { state: 'hidden', timeout: 5000 }).catch(() => {})

      // ---- E20（M-05）：快捷键帮助登记 Ctrl+K / Ctrl+Shift+K ----
      await blurFocus()
      await page.locator('.ide-menubar .ide-menu-item', { hasText: 'Help' }).first().click()
      await page.locator('.ide-menu-dropdown').first().waitFor({ state: 'visible', timeout: 5000 })
      await page.locator('.ide-menu-dropdown .ide-menu-action', { hasText: '键盘快捷键' }).first().click()
      await page.waitForSelector('.el-message-box', { state: 'visible', timeout: 8000 })
      const helpText = await page.locator('.el-message-box').innerText()
      check('E20 快捷键帮助包含 Ctrl+K 与 Ctrl+Shift+K（M-05）',
        helpText.includes('Ctrl+K') && helpText.includes('Ctrl+Shift+K'), `help=${helpText.slice(0, 160)}`)
      await page.locator('.el-message-box__btns .el-button--primary').click()
      await page.waitForTimeout(300)

      // ---- E21a（M-10）：打开即刷新状态 + 已暂存文件默认勾选（回归护栏）----
      const statusRefresh = page.waitForResponse(
        (r) => /\/api\/repos\/[^/]+\/status/.test(r.url()) && r.request().method() === 'GET',
        { timeout: 8000 },
      ).catch(() => null)
      await pressCommitShortcut()
      await dialog.waitFor({ state: 'visible', timeout: 8000 })
      const statusResp = await statusRefresh
      check('E21a 打开对话框触发一次 /status 刷新（M-10：v-if 懒挂载下 @open 不触发）',
        statusResp !== null && statusResp.status() === 200,
        `status=${statusResp ? statusResp.status() : 'no-request'}`)
      await page.locator('[data-testid="modal-commit-files"] [data-path]').first()
        .waitFor({ state: 'visible', timeout: 8000 })
      const autoSelectedOk = await page.waitForFunction(
        (path) => Array.from(
          document.querySelectorAll('[data-testid="modal-commit-files"] .mc-file-row.selected'),
        ).some((r) => r.dataset.path === path),
        'new.txt', { timeout: 5000 },
      ).then(() => true).catch(() => false)
      const autoSelectedPaths = await page
        .locator('[data-testid="modal-commit-files"] .mc-file-row.selected')
        .evaluateAll((rows) => rows.map((r) => r.dataset.path))
      check('E21a 已暂存文件在打开时默认勾选（M-10）',
        autoSelectedOk && autoSelectedPaths.includes('new.txt'),
        `selected=${JSON.stringify(autoSelectedPaths)}`)
      const submitEnabledByDefault = await page.waitForFunction(
        () => !document.querySelector('[data-testid="modal-commit-submit"]')?.disabled,
        null, { timeout: 5000 },
      ).then(() => true).catch(() => false)
      check('E21a 默认勾选后提交按钮可用（M-10）', submitEnabledByDefault)

      // ---- E21/E22（M-01）：模态签名配置提示 + signing_key 真实转发 ----
      await page.locator('[data-testid="modal-commit-sign"]').click()
      await page.waitForSelector('input[data-testid="modal-commit-signing-key"]', { timeout: 5000 })
      await page.waitForFunction(
        () => (document.querySelector('[data-testid="modal-commit-signing-hint"]')?.innerText || '').trim().length > 0,
        null, { timeout: 5000 },
      ).catch(() => {})
      const modalSigningHint = await page.locator('[data-testid="modal-commit-signing-hint"]').innerText().catch(() => '')
      check('E21 模态勾选签名后展示当前签名配置提示（M-01）',
        modalSigningHint.length > 0, `hint=${modalSigningHint.slice(0, 160)}`)
      await page.locator('input[data-testid="modal-commit-signing-key"]').fill('MODAL-SIGN-KEY')
      await page.locator('textarea[data-testid="modal-commit-message"]').fill('feat: modal signing payload')
      let commitPostData = null
      await page.route('**/api/repos/*/commit', async (route) => {
        commitPostData = route.request().postData()
        await route.abort()
      })
      await page.locator('[data-testid="modal-commit-submit"]').click()
      await page.waitForTimeout(900)
      await page.unroute('**/api/repos/*/commit').catch(() => {})
      check('E22 模态提交请求体转发 signing_key（M-01，拦截真实请求断言）',
        !!commitPostData && commitPostData.includes('"signing_key":"MODAL-SIGN-KEY"'),
        `body=${String(commitPostData).slice(0, 320)}`)
      await page.locator('[data-testid="modal-commit-cancel"]').click()
      await dialog.waitFor({ state: 'hidden', timeout: 5000 }).catch(() => {})

      // ---- E23（M-03）：模态内 amend / fixup 前端互斥 ----
      await pressCommitShortcut()
      await dialog.waitFor({ state: 'visible', timeout: 8000 })
      await page.locator('[data-testid="modal-commit-amend"]').click()
      await page.locator('[data-testid="modal-commit-fixup"]').click()
      check('E23 勾选 fixup 后 amend 自动取消（M-03）',
        (await page.locator('[data-testid="modal-commit-amend"] input').isChecked()) === false)
      await page.locator('[data-testid="modal-commit-fixup"]').click()
      await page.locator('[data-testid="modal-commit-amend"]').click()
      check('E23 勾选 amend 后 fixup 自动取消（M-03）',
        (await page.locator('[data-testid="modal-commit-fixup"] input').isChecked()) === false)
      await page.locator('[data-testid="modal-commit-cancel"]').click()
      await dialog.waitFor({ state: 'hidden', timeout: 5000 }).catch(() => {})

      // ---- E24（M-06）：真实 merge 进行中（冲突已解决、未提交）→ 提交禁用并提示 ----
      // 用真实仓库状态而不是注入 store：既避免依赖内部实现，也顺带验证后端 op_in_progress 语义。
      const baseBranch = gitIn(repo, 'rev-parse', '--abbrev-ref', 'HEAD')
      gitIn(repo, 'checkout', '-q', '-b', 'modal-merge-side')
      writeFileSync(path.join(repo, 'mod.txt'), 'side line' + String.fromCharCode(10))
      gitIn(repo, 'add', 'mod.txt')
      gitIn(repo, 'commit', '-q', '-m', 'side change')
      gitIn(repo, 'checkout', '-q', baseBranch)
      writeFileSync(path.join(repo, 'mod.txt'), 'main line' + String.fromCharCode(10))
      gitIn(repo, 'add', 'mod.txt')
      gitIn(repo, 'commit', '-q', '-m', 'main change')
      // 预期冲突：spawnSync 不抛错，退出码非 0 即进入 merge 状态
      spawnSync('git', ['merge', 'modal-merge-side'], { cwd: repo, encoding: 'utf8', windowsHide: true })
      writeFileSync(path.join(repo, 'mod.txt'), 'resolved line' + String.fromCharCode(10))
      gitIn(repo, 'add', 'mod.txt') // 解决冲突，但 merge 仍未提交
      await page.evaluate(async () => {
        await window.__pinia._s.get('repo').refreshStatus(true)
      })
      await pressCommitShortcut()
      await dialog.waitFor({ state: 'visible', timeout: 8000 })
      await page.locator('[data-testid="modal-commit-op-in-progress"]')
        .waitFor({ state: 'visible', timeout: 8000 }).catch(() => {})
      const opHint = await page.locator('[data-testid="modal-commit-op-in-progress"]').innerText().catch(() => '')
      check('E24 merge 进行中给出可见提示（M-06）', opHint.includes('merge'), `hint=${opHint}`)
      const disabledInMerge = await page.waitForFunction(
        () => !!document.querySelector('[data-testid="modal-commit-submit"]')?.disabled,
        null, { timeout: 5000 },
      ).then(() => true).catch(() => false)
      check('E24 merge 进行中提交按钮禁用（M-06）', disabledInMerge)
      await page.locator('[data-testid="modal-commit-cancel"]').click()
      await dialog.waitFor({ state: 'hidden', timeout: 5000 }).catch(() => {})
      // 清理：中止 merge 并删除临时分支，保证后续用例从干净状态开始
      spawnSync('git', ['merge', '--abort'], { cwd: repo, encoding: 'utf8', windowsHide: true })
      gitIn(repo, 'branch', '-D', 'modal-merge-side')
      await page.evaluate(async () => {
        await window.__pinia._s.get('repo').refreshStatus(true)
      })

      // ---- E25（M-09）：设置对话框打开时 Ctrl+K 不叠加模态 ----
      await blurFocus()
      await page.keyboard.press('Control+Alt+s')
      await page.waitForSelector('.settings-dialog', { timeout: 8000 })
      await blurFocus()
      await page.keyboard.press('Control+k')
      await page.waitForTimeout(400)
      check('E25 设置打开时 Ctrl+K 不叠加模态对话框（M-09）', (await dialog.count()) === 0)
      await page.locator('.settings-close').click()
      await page.waitForSelector('.settings-dialog', { state: 'hidden', timeout: 5000 }).catch(() => {})

      // ---- E26-E28（M-02）：Hook 成功 → 模态内展示输出并等待确认 ----
      writeHook('pre-commit', ['#!/bin/sh', 'echo "MODAL-HOOK-OK"', 'exit 0', ''])
      writeFileSync(path.join(repo, 'hook-file.txt'), 'hook success' + String.fromCharCode(10))
      await page.evaluate(async () => {
        await window.__pinia._s.get('repo').stage(['hook-file.txt'])
      })
      await pressCommitShortcut()
      await dialog.waitFor({ state: 'visible', timeout: 8000 })
      await ensureSelected('hook-file.txt')
      await page.locator('textarea[data-testid="modal-commit-message"]').fill('feat: modal hook output')
      await page.locator('[data-testid="modal-commit-submit"]').click()
      await page.waitForSelector('[data-testid="modal-commit-hooks"]', { state: 'visible', timeout: 15000 })
        .catch(() => {})
      await page.locator('[data-testid="modal-commit-hooks"] .el-collapse-item__header').first().click().catch(() => {})
      const hookPanelText = await page.locator('[data-testid="modal-commit-hooks"]').innerText().catch(() => '')
      check('E26 提交成功后模态展示 Hook 输出（M-02）',
        hookPanelText.includes('MODAL-HOOK-OK') && hookPanelText.includes('pre-commit'),
        `panel=${hookPanelText.slice(0, 240)}`)
      const doneVisible = (await page.locator('[data-testid="modal-commit-done"]').count()) > 0
      check('E27 有 Hook 输出时提交后对话框保持打开（M-02）', doneVisible)
      if (doneVisible) await page.locator('[data-testid="modal-commit-done"]').click()
      await dialog.waitFor({ state: 'hidden', timeout: 5000 }).catch(() => {})
      check('E28 点击完成关闭对话框（M-02）', (await dialog.count()) === 0)
      check('E28 Hook 成功的提交真实落库',
        gitIn(repo, 'log', '-1', '--format=%s') === 'feat: modal hook output',
        `head=${gitIn(repo, 'log', '-1', '--format=%s')}`)

      // ---- E29/E30（M-02）：Hook 失败 → 拒绝原因（stderr）可见，且不产生提交 ----
      writeHook('pre-commit', ['#!/bin/sh', 'echo "MODAL-HOOK-BLOCKED" >&2', 'exit 1', ''])
      writeFileSync(path.join(repo, 'hook-fail.txt'), 'hook fail' + String.fromCharCode(10))
      await page.evaluate(async () => {
        await window.__pinia._s.get('repo').stage(['hook-fail.txt'])
      })
      const headBeforeHookFail = gitIn(repo, 'rev-parse', 'HEAD')
      await pressCommitShortcut()
      await dialog.waitFor({ state: 'visible', timeout: 8000 })
      await ensureSelected('hook-fail.txt')
      await page.locator('textarea[data-testid="modal-commit-message"]').fill('feat: modal hook blocked')
      await page.locator('[data-testid="modal-commit-submit"]').click()
      await page.waitForSelector('.el-message-box', { state: 'visible', timeout: 15000 })
      const hookAlertText = await page.locator('.el-message-box').innerText()
      check('E29 Hook 失败弹出可读原因（含 stderr，M-02）',
        hookAlertText.includes('MODAL-HOOK-BLOCKED'), `alert=${hookAlertText.slice(0, 240)}`)
      await page.locator('.el-message-box__btns .el-button--primary').click()
      await page.waitForTimeout(400)
      await page.locator('[data-testid="modal-commit-hooks"] .el-collapse-item__header').first().click().catch(() => {})
      const failPanelText = await page.locator('[data-testid="modal-commit-hooks"]').innerText().catch(() => '')
      check('E30 Hook 失败后对话框内展示 stderr（M-02）',
        failPanelText.includes('MODAL-HOOK-BLOCKED'), `panel=${failPanelText.slice(0, 240)}`)
      check('E30 Hook 失败未产生提交',
        gitIn(repo, 'rev-parse', 'HEAD') === headBeforeHookFail)
      await page.locator('[data-testid="modal-commit-cancel"]').click()
      await dialog.waitFor({ state: 'hidden', timeout: 5000 }).catch(() => {})
      clearHooks()

      check('E18 浏览器无未捕获异常', errors.length === 0, `errors=${errors.slice(0, 3).join(' | ')}`)
    })
  } finally {
    stopBackend(child)
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 })
  }
}

stopAll()
const exitCode = reporter.summary('stage4-modal-commit')
process.exit(exitCode)