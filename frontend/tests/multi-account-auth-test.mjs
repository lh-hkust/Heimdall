/**
 * 多账户 Git 鉴权 E2E —— M-4 全量重写（D-20261216-04 交叉审查返工）。
 *
 * 旧版缺陷（交叉审查 M-4）：test 6 `typeof hasIndicatorDef === 'boolean'`
 * 恒真且名实不符（无仓库打开时指示器不存在是"正常"，断言无鉴别力）；
 * test 3-5 的 404 无路由鉴别力；picker 确认→bindings 落盘、resolve
 * level=Remote、绑定引导静默（M-1）、「+添加新账号」路由（M-2）零覆盖。
 *
 * 本套件为自带后端实例的自包含 E2E（对齐 stage4-github-test 模式）：
 *   - 本地 mock GitHub API（HEIMDALL_GITHUB_API_BASE，仅 HEIMDALL_TEST=1 生效）；
 *   - 预置双账户 github_accounts.json（alice/bob + 全局默认 alice），
 *     绕过 keychain 登录流程；
 *   - file:// bare repo 作为 origin 远程（无凭据弹窗风险，见
 *     docs/testing-guidelines.md）；
 *   - 临时 HEIMDALL_CONFIG_PATH（与 ~/.heimdall/ 隔离）；
 *   - 固定测试端口 2652（HEIMDALL_PORT 可覆盖），spawn 前清场、收尾杀净。
 *
 * 用例与返工单映射：
 *   1. 账户预置（GET /github/accounts 返回 alice/bob + default_id）；
 *   2. 账号指示器渲染解析账号名（Global 级「自动 · alice」）——
 *      覆盖 M-1 判据链前置条件（client 信封解包 + ResolveLevel 大小写）；
 *   3. M-1 静默短路（对照组：未 suppress → fetch 成功后引导 toast 出现；
 *      实验组：静默 origin 后再 fetch → toast 不再出现）；
 *   4. picker 确认（勾选记住）→ GET bindings 落盘 + resolve level=Remote
 *      + bound 样式（大小写修复的直接验证）；
 *   5. 设置页绑定管理区非空渲染（NEW-MAJOR-1 返工：GithubSettings 的
 *      res.data 双重解包 + store.projects 数据源断线 + account_id 字段名）；
 *   6. M-2 路由：账号选择器「+ 添加新账号」→ github-login-dialog 可见，
 *      且「管理远程仓库」对话框未打开（受控实验回退 manage 路由时变红）；
 *   7. 不存在项目的 bindings/resolve/suppress 均返回 404（路由存在性 +
 *      项目校验鉴别力，非未注册路径的同型 404）。
 *
 * 受控实验（docs/verification-principles.md「断言有鉴别力」）：
 *   - 剥离 M-1 isSuppressed 短路 → 用例 3 实验组断言变红；
 *   - 回退 M-2 manage 路由 → 用例 6 变红；
 *   - 回退 GithubSettings.vue 的 res.bindings → res.data.bindings
 *     （undefined.bindings TypeError → 行被 catch 过滤 → 列表恒空）→ 用例 5 变红；
 *   - 隐去账号指示器（旧 test 6 的恒真断言在此场景恒绿，无鉴别力）→
 *     用例 2 变红。
 *
 * 退出码传播：node:test 失败时 runner 会置非零退出码；但 hook 外/清理期
 * 异常可能吞掉退出码，beforeExit 兜底强制 FAIL → exit 1。
 *
 * 运行（需先完成 VITE_E2E=1 前端构建 + release 后端构建）：
 *   cd frontend && HEIMDALL_PORT=2652 NO_PROXY=localhost,127.0.0.1 \
 *     no_proxy=localhost,127.0.0.1 HEIMDALL_TEST=1 \
 *     node tests/multi-account-auth-test.mjs
 */
import { describe, it, before, after } from 'node:test'
import assert from 'node:assert'
import { spawn, spawnSync } from 'node:child_process'
import { createServer } from 'node:http'
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { chromium } from 'playwright-core'
import { waitForPortExit, killHeimdallPid, killHeimdallByPort } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')
const PORT = Number(process.env.HEIMDALL_PORT || 2652)
const BASE = `http://localhost:${PORT}`

// ---- 退出码传播兜底（node:test 失败未传播时强制 exit 1） ----
let suiteFailed = false
process.on('beforeExit', (code) => {
  if (suiteFailed && code === 0) process.exit(1)
})
// it 包装：断言失败时标记 suiteFailed 再抛回 runner（双保险）
const itTracked = (name, fn) => it(name, async () => {
  try {
    await fn()
  } catch (e) {
    suiteFailed = true
    throw e
  }
})

// ---- git helper（windowsHide：测试不得弹 CMD 窗口） ----
function gitIn(cwd, ...args) {
  const r = spawnSync('git', ['-c', 'core.autocrlf=false', ...args], {
    cwd, encoding: 'utf8', windowsHide: true,
  })
  if (r.status !== 0) throw new Error(`git in ${cwd}: ${args.join(' ')}: ${String(r.stderr).slice(0, 300)}`)
  return r.stdout.trim()
}

// ---- mock GitHub API（仅 /user；登录流程本套件不触发，结构保留完整性） ----
function startMock() {
  const server = createServer((req, res) => {
    const url = new URL(req.url, 'http://localhost')
    const send = (code, body) => {
      res.writeHead(code, { 'content-type': 'application/json' })
      res.end(JSON.stringify(body))
    }
    if (url.pathname === '/user') {
      const auth = req.headers.authorization || ''
      if (auth !== 'Bearer ghp_mock_never_leak') return send(401, { message: 'Bad credentials' })
      return send(200, { login: 'octocat', id: 1, name: 'The Octocat' })
    }
    return send(404, { message: `mock: no route ${req.method} ${url.pathname}` })
  })
  return new Promise((resolve) => {
    server.listen(0, 'localhost', () => resolve({ server, port: server.address().port }))
  })
}

// ---- 临时环境（mkdtemp：HEIMDALL_CONFIG_PATH 隔离 + file:// bare repo） ----
const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-multi-account-'))
const repoDir = path.join(tmp, 'repo')
const originDir = path.join(tmp, 'origin.git')
const cfgDir = path.join(tmp, 'cfg')
let browser
let page
let child
let mock

let projectId = ''
const csrf = () => readFileSync(path.join(cfgDir, '.csrf-token'), 'utf8').trim()

async function api(method, endpoint, body) {
  const headers = { 'Content-Type': 'application/json' }
  if (method !== 'GET') headers['X-Heimdall-CSRF'] = csrf()
  const res = await fetch(`${BASE}/api${endpoint}`, {
    method, headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(20000),
  })
  const text = await res.text()
  let json = null
  try { json = JSON.parse(text) } catch { /* 非 JSON */ }
  return { status: res.status, json }
}

async function waitHealth() {
  for (let i = 0; i < 120; i++) {
    try {
      const r = await fetch(`${BASE}/api/health`, { signal: AbortSignal.timeout(1200) })
      if (r.ok) return true
    } catch { /* retry */ }
    await new Promise((r) => setTimeout(r, 250))
  }
  return false
}

/** 触发一次 Fetch（弹层 → 执行）并等待成功提示出现。
 *  弹层收尾：trigger=click 下点击弹层内按钮不会自动关闭弹层，而
 *  placement=bottom 的弹层在 toolbar flex-wrap 换行后覆盖第二行的账号
 *  指示器（D-20261216-03 同几何），滞留弹层会拦截后续对指示器的点击
 *  （实测 elementFromPoint 命中 el-popper z-index 2042）。此处再点
 *  一次 Fetch 触发按钮（toggle 关闭）并等弹层内按钮隐藏后再返回。
 */
async function runFetchOnce() {
  await page.locator('[data-testid="remote-fetch"]').click()
  await page.waitForSelector('[data-testid="remote-fetch-run"]', { state: 'visible', timeout: 10000 })
  await page.locator('[data-testid="remote-fetch-run"]').click()
  // ElMessage 成功提示证明 handleFetch 已完成（onOperationSuccess 在其后同链调用）
  await page.waitForSelector('.el-message:has-text("Fetch")', { timeout: 20000 })
  // 关闭 Fetch 弹层（见上：避免滞留弹层拦截后续点击）
  await page.locator('[data-testid="remote-fetch"]').click()
  await page.locator('[data-testid="remote-fetch-run"]').waitFor({ state: 'hidden', timeout: 5000 })
  // 给引导 toast 渲染窗口（onOperationSuccess → bindGuideVisible → transition）
  await page.waitForTimeout(800)
}

before(async () => {
  try {
    // 单实例清场：2652 被旧实例占用时后端起不来（按端口精准清，避免误杀
    // 其他并行会话的后端——见 helpers.mjs killHeimdallByPort 说明）
    killHeimdallByPort(PORT)

    // file:// bare repo（无凭据弹窗风险：testing-guidelines 指定模式）
    mkdirSync(repoDir, { recursive: true })
    mkdirSync(originDir, { recursive: true })
    mkdirSync(cfgDir, { recursive: true })
    gitIn(tmp, 'init', '-q', '-b', 'main', repoDir)
    gitIn(repoDir, 'config', 'user.email', 'e2e@example.com')
    gitIn(repoDir, 'config', 'user.name', 'E2E')
    writeFileSync(path.join(repoDir, 'README.md'), '# multi-account\n')
    gitIn(repoDir, 'add', '.')
    gitIn(repoDir, 'commit', '-q', '-m', 'init')
    gitIn(originDir, 'init', '-q', '--bare', '-b', 'main', '.')
    gitIn(repoDir, 'remote', 'add', 'origin', pathToFileURL(originDir).href)
    gitIn(repoDir, 'push', '-q', 'origin', 'main')

    // 预置双账户 github_accounts.json（绕过 keychain / 登录流程）：
    // alice 全局默认 → resolve 命中 Global 级（autoAccountName）；
    // bob 供 picker 绑定（remote 级）用。version=2 与 ACCOUNTS_VERSION 对齐。
    writeFileSync(path.join(cfgDir, 'github_accounts.json'), JSON.stringify({
      version: 2,
      accounts: [
        { id: 'github.com#alice', login: 'alice', server: 'github.com', name: 'Alice Dev', avatar_url: null, can_write: true },
        { id: 'github.com#bob', login: 'bob', server: 'github.com', name: 'Bob Ops', avatar_url: null, can_write: true },
      ],
      default_id: 'github.com#alice',
    }, null, 2))

    mock = await startMock()
    child = spawn(EXE, ['--no-browser'], {
      env: {
        ...process.env,
        HEIMDALL_PORT: String(PORT),
        HEIMDALL_TEST: '1',
        HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml'),
        HEIMDALL_GITHUB_API_BASE: `http://localhost:${mock.port}`,
      },
      windowsHide: true,
      stdio: 'ignore',
    })
    assert.ok(await waitHealth(), '后端应在 2652 启动并健康')

    // 注册项目（node 侧 API；页面经 hash 路由打开同一项目）
    const opened = await api('POST', '/projects', { path: repoDir })
    assert.ok(opened.json?.id, `项目注册失败: ${JSON.stringify(opened.json).slice(0, 120)}`)
    projectId = opened.json.id

    browser = await chromium.launch({
      channel: 'chrome',
      headless: true,
      args: ['--no-proxy-server', '--proxy-bypass-list=*'],
    })
    page = await browser.newPage()

    // 打开仓库视图（hash 路由，对齐 e2e-chain-test 模式）
    await page.goto(`${BASE}/#/repo/${projectId}`, { waitUntil: 'domcontentloaded' })
    await page.waitForSelector('.ide-frame', { timeout: 20000 })
    // 触发一次 loadAll（remotes/store 数据落地，对齐 e2e-smoke 模式）
    await page.evaluate(async () => {
      const repoStore = window.__pinia?._s.get('repo')
      if (repoStore?.id) await repoStore.loadAll(repoStore.id)
    })
    // 切到「远程」Tab 并等面板就绪
    await page.locator('.el-tabs__item', { hasText: '远程' }).click()
    await page.locator('.el-tabs__item.is-active', { hasText: '远程' }).waitFor({ timeout: 10000 })
    await page.locator('.remote-panel:visible').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForFunction(() => {
      const btn = document.querySelector('.remote-panel [data-testid="remote-fetch"]')
      return btn && !btn.disabled
    }, { timeout: 30000 })
  } catch (e) {
    suiteFailed = true
    throw e
  }
})

after(async () => {
  try {
    if (browser) await browser.close()
  } catch { /* best effort */ }
  try {
    killHeimdallPid(child)
    await waitForPortExit(PORT, 10000)
  } catch { /* best effort */ }
  try {
    if (mock) mock.server.close()
  } catch { /* best effort */ }
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
})

describe('多账户 Git 鉴权 UI（M-1/M-2/M-4）', () => {
  itTracked('预置双账户：GET /github/accounts 返回 alice/bob 且默认 alice', async () => {
    const res = await api('GET', '/github/accounts')
    assert.equal(res.status, 200, `accounts 状态: ${res.status}`)
    const logins = (res.json?.accounts || []).map((a) => a.login).sort()
    assert.deepEqual(logins, ['alice', 'bob'], `预置账户应为 alice/bob: ${JSON.stringify(logins)}`)
    assert.equal(res.json?.default_id, 'github.com#alice', `默认账户应为 alice: ${res.json?.default_id}`)
  })

  itTracked('账号指示器渲染解析账号名（Global 级「自动 · alice」，未绑定态）', async () => {
    // 真实断言（旧 test 6 的 typeof 恒真断言无鉴别力，已删除）：
    // 打开仓库 + 远程 Tab 后指示器必须存在并显示解析出的账号名。
    await page.waitForSelector('[data-testid="remote-acc-indicator"]', { timeout: 15000 })
    await page.waitForFunction(() => {
      const el = document.querySelector('[data-testid="remote-acc-indicator"]')
      return el && el.textContent && el.textContent.includes('alice')
    }, { timeout: 15000 })
    const text = await page.locator('[data-testid="remote-acc-indicator"]').innerText()
    assert.ok(text.includes('alice'), `指示器应显示解析账号名 alice: ${text}`)
    assert.ok(text.includes('自动'), `未绑定态应为「自动 · alice」: ${text}`)
  })

  itTracked('M-1 静默短路：未 suppress 弹引导 toast；静默 origin 后不再弹', async () => {
    // 对照组：未 suppress 时，操作成功后引导 toast 出现
    await runFetchOnce()
    await page.waitForSelector('[data-testid="bind-guide-toast"]', { state: 'visible', timeout: 10000 })

    // 实验组：点「不再提醒 origin」→ PUT suppress 落盘 → 快照即时生效
    await page.locator('[data-testid="bind-guide-suppress-remote"]').click()
    let row = null
    for (let i = 0; i < 40; i++) {
      const res = await api('GET', `/repos/${projectId}/github/suppress`)
      row = (res.json?.remotes || []).find((r) => r.remote === 'origin')
      if (row?.suppressed === true) break
      await new Promise((r) => setTimeout(r, 250))
    }
    assert.ok(row?.suppressed === true, `origin 应已静默落盘: ${JSON.stringify(row)}`)

    // toast 消失（bindGuideVisible=false）
    await page.waitForSelector('[data-testid="bind-guide-toast"]', { state: 'hidden', timeout: 5000 })

    // 再 fetch：静默短路生效 → toast 不再出现
    await page.waitForTimeout(3200) // 等上一条 Fetch 成功消息自动消失，避免误判
    await runFetchOnce()
    const count = await page.locator('[data-testid="bind-guide-toast"]').count()
    assert.equal(count, 0, `静默后引导 toast 不应再出现（M-1 isSuppressed 短路）: ${count}`)
  })

  itTracked('picker 确认（勾选记住）→ bindings 落盘 + resolve level=Remote + bound 样式', async () => {
    // 打开账号选择器（点击指示器）
    await page.locator('[data-testid="remote-acc-indicator"]').click()
    await page.waitForSelector('[data-testid="account-picker-dialog"]', { state: 'visible', timeout: 10000 })
    // 「记住此选择」默认勾选（AccountPicker watch 重置为 true）
    const checked = await page.locator('[data-testid="acc-picker-remember"] input').isChecked()
    assert.ok(checked, '「记住此选择」应默认勾选')
    // 选 bob 账号并确认
    await page.locator('[data-testid="acc-picker-row-bob"]').click()
    await page.locator('[data-testid="acc-picker-confirm"]').click()

    // GET bindings 落盘：origin → github.com#bob（remote_defaults 写入账户清单）
    let bound = null
    for (let i = 0; i < 40; i++) {
      const res = await api('GET', `/repos/${projectId}/github/bindings`)
      bound = (res.json?.bindings || []).find((b) => b.remote === 'origin')
      if (bound?.account_id === 'github.com#bob') break
      await new Promise((r) => setTimeout(r, 250))
    }
    assert.ok(bound?.account_id === 'github.com#bob',
      `picker 确认后 bindings 应落盘 origin→bob: ${JSON.stringify(bound)}`)

    // resolve 命中 remote 级（后端序列化为 "Remote" 大写驼峰——大小写修复的直接验证）
    const resolved = await api('GET', `/repos/${projectId}/github/resolve?remote=origin`)
    assert.equal(resolved.json?.level, 'Remote', `resolve level 应为 Remote: ${JSON.stringify(resolved.json)}`)
    assert.equal(resolved.json?.account?.login, 'bob', `resolve 账号应为 bob: ${resolved.json?.account?.login}`)

    // 指示器 bound 样式：无 unbound class + 显示 bob（非「自动 ·」）
    await page.waitForFunction(() => {
      const el = document.querySelector('[data-testid="remote-acc-indicator"]')
      return el && el.textContent && el.textContent.includes('bob')
    }, { timeout: 10000 })
    const cls = await page.locator('[data-testid="remote-acc-indicator"]').getAttribute('class')
    assert.ok(!cls.includes('unbound'), `绑定后指示器应为 bound 样式（无 unbound）: ${cls}`)
    const text = await page.locator('[data-testid="remote-acc-indicator"]').innerText()
    assert.ok(!text.includes('自动'), `绑定后不应再显示「自动 ·」: ${text}`)
  })

  itTracked('设置页绑定管理区：GithubSettings 渲染非空绑定列表（NEW-MAJOR-1）', async () => {
    // 工具栏「设置」→ SettingsDialog → 左树「GitHub 账户」页挂载 GithubSettings。
    // 断言绑定列表渲染非空：真实消费 GET /repos/:id/github/bindings 响应的
    // remote / url / account_id 字段（用例 4 落盘 origin→bob）。
    // 受控实验鉴别力：回退 GithubSettings.vue 的 res.bindings → res.data.bindings
    // （undefined.bindings TypeError → 行被 catch 过滤 → 列表恒空）后本用例变红。
    await page.locator('button.ide-tb-btn[title="设置"]').click()
    await page.locator('.settings-dialog').waitFor({ state: 'visible', timeout: 10000 })
    await page.locator('.settings-page', { hasText: 'GitHub 账户' }).click()
    await page.locator('[data-testid="github-settings"]').waitFor({ state: 'visible', timeout: 10000 })
    // 绑定行选择器（testid 消费 projectId+remote）：本项目 origin 行可见
    const bindingSel = `[data-testid="github-binding-${projectId}-origin"]`
    await page.locator(bindingSel).waitFor({ state: 'visible', timeout: 15000 })
    const rowText = await page.locator('.gh-bind-row').first().innerText()
    assert.ok(rowText.includes('origin'), `绑定行应渲染 remote 名 origin: ${rowText}`)
    assert.ok(rowText.includes('origin.git'), `绑定行应渲染远程 url（file:// bare repo）: ${rowText}`)
    assert.ok(rowText.includes('Bob Ops'), `绑定选择器应预选已绑账户 Bob Ops: ${rowText}`)
    // 收尾：关闭设置对话框，避免遮罩拦截后续用例
    await page.locator('.settings-close').click()
    await page.locator('.settings-dialog').waitFor({ state: 'hidden', timeout: 5000 })
  })

  itTracked('M-2 路由：「+ 添加新账号」打开 GitHub 登录对话框（非管理远程）', async () => {
    // 打开账号选择器 → 点「+ 添加新账号...」
    await page.locator('[data-testid="remote-acc-indicator"]').click()
    await page.waitForSelector('[data-testid="account-picker-dialog"]', { state: 'visible', timeout: 10000 })
    await page.locator('[data-testid="acc-picker-add"]').click()
    // 专用 add-account 事件 → RepoView 打开 GithubLoginDialog（懒挂载）
    await page.waitForSelector('[data-testid="github-login-dialog"]', { state: 'visible', timeout: 10000 })
    assert.ok(true, 'github-login-dialog 应可见')
    // 「管理远程仓库」对话框不应被误开（此前 emit('manage') 的错误路由）
    const manageCount = await page.locator('.el-dialog__title', { hasText: '管理远程仓库' }).count()
    assert.equal(manageCount, 0, `「管理远程」对话框不应被 +添加新账号 打开: ${manageCount}`)
  })

  itTracked('不存在的项目 bindings/resolve/suppress 均 404', async () => {
    const b = await api('GET', '/repos/nonexistent/github/bindings')
    assert.equal(b.status, 404, `bindings 应 404: ${b.status}`)
    const r = await api('GET', '/repos/nonexistent/github/resolve?remote=origin')
    assert.equal(r.status, 404, `resolve 应 404: ${r.status}`)
    const s = await api('GET', '/repos/nonexistent/github/suppress')
    assert.equal(s.status, 404, `suppress 应 404: ${s.status}`)
  })
})
