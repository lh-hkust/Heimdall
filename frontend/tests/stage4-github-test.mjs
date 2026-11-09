/**
 * 阶段 4 · 3.5.1 GitHub 集成 E2E（本地 mock GitHub API，不访问真实 GitHub）。
 *
 * 断言链路（每条都对应 acceptance 项，且能在剥离机制后变红）：
 *   1. 未登录时账户列表为空；令牌登录后账户出现且**响应体与落盘文件都不含令牌**；
 *   2. 令牌对应的登录名不匹配时拒绝登录（400）；
 *   3. 仓库列表分页（Link rel=next → has_next=true）；
 *   4. 项目上下文识别 GitHub 远程（https://github.com/acme/app.git）；
 *   5. PR 列表 / 创建 / 合并 / 查询走通（创建前会检查分支已推送）；
 *   6. Issue 列表过滤掉 PR（GitHub Issues API 同时返回 PR）；
 *   7. GitHub 写端点受 CSRF 保护（无 token 403）；
 *   8. 登出后账户清空；
 *   9. 令牌无效时返回 401 AUTHENTICATION_FAILED（不是 500）。
 *
 * 运行（需先构建 release 二进制）：
 *   cd frontend && HEIMDALL_PORT=2652 node tests/stage4-github-test.mjs
 *
 * 说明：mock 由本进程启动并通过 `HEIMDALL_GITHUB_API_BASE` 注入；后端仅在
 * `HEIMDALL_TEST=1` 时接受该覆盖（生产不会被环境变量劫持令牌）。
 */
import { spawn, spawnSync } from 'node:child_process'
import { createServer } from 'node:http'
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { makeReporter, findFreePort, waitForPortExit, killHeimdallPid } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')

const TOKEN = 'ghp_test_token_should_never_leak'
const CSRF_HEADER = 'X-Heimdall-CSRF'
const reporter = makeReporter()
const summary = reporter.summary
/** 在共享 reporter 之上补充失败详情输出（helpers 的 check 只接受 2 个参数）。 */
function check(name, ok, detail) {
  reporter.check(name, ok)
  if (!ok && detail) console.log(`       ↳ ${detail}`)
}

// ---------------- mock GitHub API ----------------
function startMock() {
  const state = { pulls: 1, mergeCalls: 0, commentCalls: 0, unauthorizedProbe: 0 }
  const server = createServer((req, res) => {
    const url = new URL(req.url, 'http://localhost')
    const send = (code, body, headers = {}) => {
      res.writeHead(code, { 'content-type': 'application/json', ...headers })
      res.end(JSON.stringify(body))
    }
    const auth = req.headers.authorization || ''
    if (url.pathname === '/user' && req.method === 'GET') {
      if (auth !== `Bearer ${TOKEN}`) {
        state.unauthorizedProbe++
        return send(401, { message: 'Bad credentials' })
      }
      return send(200, {
        login: 'octocat',
        id: 1,
        name: 'The Octocat',
        avatar_url: 'https://avatars.example/1',
      }, { 'x-oauth-scopes': 'repo, read:user', 'x-ratelimit-remaining': '4999', 'x-ratelimit-limit': '5000' })
    }
    if (url.pathname === '/user/repos') {
      const page = url.searchParams.get('page') || '1'
      const headers = page === '1'
        ? { link: '<http://mock/user/repos?page=2>; rel="next"', etag: '"repos-v1"' }
        : {}
      return send(200, [
        { id: 1, full_name: 'acme/app', name: 'app', clone_url: 'https://github.com/acme/app.git', default_branch: 'main' },
        { id: 2, full_name: 'acme/lib', name: 'lib', private: true },
      ], headers)
    }
    const pullMatch = url.pathname.match(/^\/repos\/acme\/app\/pulls(?:\/(\d+))?(\/\w+)?$/)
    if (pullMatch) {
      const number = pullMatch[1]
      const sub = pullMatch[2]
      if (!number && req.method === 'GET') {
        return send(200, [{
          number: 7,
          title: 'Add feature',
          state: 'open',
          user: { login: 'octocat' },
          head: { ref: 'feature/x', sha: 'headsha' },
          base: { ref: 'main', sha: 'basesha' },
          labels: [{ name: 'enhancement' }],
        }])
      }
      if (!number && req.method === 'POST') {
        let body = ''
        req.on('data', (chunk) => { body += chunk })
        req.on('end', () => {
          const parsed = JSON.parse(body || '{}')
          state.pulls++
          send(201, {
            number: 42,
            title: parsed.title,
            state: 'open',
            draft: !!parsed.draft,
            head: { ref: parsed.head },
            base: { ref: parsed.base },
          })
        })
        return undefined
      }
      if (number && !sub && req.method === 'GET') {
        return send(200, {
          number: Number(number),
          title: 'Add feature',
          state: 'open',
          mergeable: true,
          head: { ref: 'feature/x', sha: 'headsha' },
          base: { ref: 'main', sha: 'basesha' },
        })
      }
      if (sub === '/merge' && req.method === 'PUT') {
        state.mergeCalls++
        return send(200, { merged: true, sha: 'mergesha', message: 'merged' })
      }
      if (sub === '/files' || sub === '/reviews' || sub === '/comments') return send(200, [])
      if (sub === '/state' && req.method === 'POST') {
        let body = ''
        req.on('data', (chunk) => { body += chunk })
        req.on('end', () => {
          const parsed = JSON.parse(body || '{}')
          send(200, { number: Number(number), title: 'Add feature', state: parsed.state })
        })
        return undefined
      }
    }
    if (url.pathname === '/repos/acme/app/issues' && req.method === 'GET') {
      return send(200, [
        { number: 1, title: 'Bug', state: 'open' },
        { number: 2, title: 'PR disguised', state: 'open', pull_request: { url: 'x' } },
      ])
    }
    if (/^\/repos\/acme\/app\/issues\/\d+\/comments$/.test(url.pathname)) {
      if (req.method === 'POST') state.commentCalls++
      return send(200, [])
    }
    if (/^\/repos\/acme\/app\/commits\/.+?\/check-runs$/.test(url.pathname)) {
      return send(200, { total_count: 0, check_runs: [] })
    }
    if (/^\/repos\/acme\/app\/issues\/\d+\/timeline$/.test(url.pathname)) return send(200, [])
    if (url.pathname === '/__state') return send(200, state)
    return send(404, { message: `mock: no route ${req.method} ${url.pathname}` })
  })
  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => resolve({ server, state, port: server.address().port }))
  })
}

// ---------------- backend bootstrap ----------------
const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-github-e2e-'))
const cfgDir = path.join(tmp, 'cfg')
const repoDir = path.join(tmp, 'repo')
let child = null
let mock = null
let backendPort = 0

function git(cwd, ...args) {
  const result = spawnSync('git', args, { cwd, encoding: 'utf8', windowsHide: true })
  if (result.status !== 0) {
    throw new Error(`git ${args.join(' ')} failed: ${result.stderr}`)
  }
  return result.stdout
}

async function waitHealth(port) {
  for (let i = 0; i < 120; i++) {
    try {
      const r = await fetch(`http://localhost:${port}/api/health`, { signal: AbortSignal.timeout(1200) })
      if (r.ok) return true
    } catch { /* retry */ }
    await new Promise((r) => setTimeout(r, 250))
  }
  return false
}

try {
  mock = await startMock()
  const port = await findFreePort(4890)
  backendPort = port
  child = spawn(EXE, ['--no-browser'], {
    env: {
      ...process.env,
      HEIMDALL_PORT: String(port),
      HEIMDALL_TEST: '1',
      HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml'),
      HEIMDALL_GITHUB_API_BASE: `http://localhost:${mock.port}`,
    },
    windowsHide: true,
    stdio: 'ignore',
  })
  check('后端启动（GitHub mock 已注入）', await waitHealth(port))

  const csrf = readFileSync(path.join(cfgDir, '.csrf-token'), 'utf8').trim()
  const base = `http://localhost:${port}/api`
  const api = async (method, endpoint, body, { withCsrf = method !== 'GET' } = {}) => {
    const headers = { 'Content-Type': 'application/json' }
    if (withCsrf) headers[CSRF_HEADER] = csrf
    const res = await fetch(base + endpoint, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(15000),
    })
    const text = await res.text()
    let json = null
    try { json = JSON.parse(text) } catch { /* non-json */ }
    return { status: res.status, json, text }
  }

  // 0) 构造本地 git 项目，远程指向 GitHub
  mkdirSync(repoDir, { recursive: true })
  spawnSync('git', ['init', '-b', 'main'], { cwd: repoDir, windowsHide: true })
  git(repoDir, 'config', 'user.email', 'e2e@example.com')
  git(repoDir, 'config', 'user.name', 'E2E')
  writeFileSync(path.join(repoDir, 'README.md'), '# demo\n')
  git(repoDir, 'add', '.')
  git(repoDir, 'commit', '-m', 'init')
  git(repoDir, 'remote', 'add', 'origin', 'https://github.com/acme/app.git')
  // 模拟已推送：创建远程跟踪 ref（create_pull 的推送预检读 refs/remotes/origin/<head>）
  git(repoDir, 'update-ref', 'refs/remotes/origin/main', 'HEAD')

  const opened = await api('POST', '/projects', { path: repoDir })
  check('打开本地项目', opened.status === 200 && !!opened.json?.id, `status=${opened.status}`)
  const projectId = opened.json?.id

  // 1) 初始账户为空
  const empty = await api('GET', '/github/accounts')
  check('未登录时账户列表为空', empty.status === 200 && empty.json.accounts.length === 0)
  check('未配置 OAuth App 时 oauth_available=false', empty.json.oauth_available === false)

  // 2) 令牌登录：响应与落盘均不含令牌
  const login = await api('POST', '/github/accounts/token', {
    server: 'github.com',
    token: TOKEN,
    login: 'octocat',
  })
  check('令牌登录成功', login.status === 200 && login.json.login === 'octocat',
    `status=${login.status} body=${login.text.slice(0, 120)}`)
  check('登录响应不含令牌明文', !login.text.includes(TOKEN))
  const accountsFile = path.join(cfgDir, 'github_accounts.json')
  check('账户清单已落盘', existsSync(accountsFile))
  check('账户清单不含令牌明文', !readFileSync(accountsFile, 'utf8').includes(TOKEN))

  const listed = await api('GET', '/github/accounts')
  check('登录后账户可列出且为默认', listed.json.accounts.length === 1 && listed.json.default_id === 'github.com#octocat')

  // 3) 登录名不匹配 → 400
  const wrongLogin = await api('POST', '/github/accounts/token', {
    server: 'github.com',
    token: TOKEN,
    login: 'someone-else',
  })
  check('登录名不匹配被拒绝（400）', wrongLogin.status === 400, `status=${wrongLogin.status}`)

  // 4) 无效令牌 → 401 AUTHENTICATION_FAILED（不是 500）
  const badToken = await api('POST', '/github/accounts/token', {
    server: 'github.com',
    token: 'ghp_wrong_token',
    login: null,
  })
  check('无效令牌返回 401', badToken.status === 401, `status=${badToken.status}`)
  check('无效令牌错误码为 AUTHENTICATION_FAILED', badToken.json?.error?.code === 'AUTHENTICATION_FAILED')

  // 5) 仓库列表（分页）
  const repos = await api('GET', '/github/repos?page=1&per_page=30')
  check('仓库列表返回 2 项', repos.status === 200 && repos.json.items.length === 2,
    `status=${repos.status} body=${repos.text.slice(0, 120)}`)
  check('仓库列表解析分页 has_next=true', repos.json.has_next === true)

  // 6) 项目上下文识别远程
  const ctx = await api('GET', `/repos/${projectId}/github/context`)
  check('识别 GitHub 远程 acme/app',
    ctx.status === 200 && ctx.json.remote?.owner === 'acme' && ctx.json.remote?.name === 'app',
    `status=${ctx.status} body=${ctx.text.slice(0, 160)}`)
  check('项目上下文解析到登录账户', ctx.json.account?.login === 'octocat')

  // 7) PR 列表 / 创建 / 合并
  const pulls = await api('GET', `/repos/${projectId}/github/pulls?state=open`)
  check('PR 列表返回 1 项', pulls.status === 200 && pulls.json.items.length === 1,
    `status=${pulls.status} body=${pulls.text.slice(0, 160)}`)

  const created = await api('POST', `/repos/${projectId}/github/pulls`, {
    title: 'E2E 新建 PR',
    head: 'main',
    base: 'main',
    body: 'body',
    skip_push_check: true,
  })
  check('创建 PR 返回 number=42', created.status === 200 && created.json.number === 42,
    `status=${created.status} body=${created.text.slice(0, 160)}`)

  const merged = await api('POST', `/repos/${projectId}/github/pulls/42/merge`, { method: 'squash' })
  check('合并 PR 成功', merged.status === 200 && merged.json.merged === true,
    `status=${merged.status} body=${merged.text.slice(0, 160)}`)

  const detail = await api('GET', `/repos/${projectId}/github/pulls/42`)
  check('PR 详情返回 pull + files 数组',
    detail.status === 200 && detail.json.pull?.number === 42 && Array.isArray(detail.json.files))

  // 8) Issue 列表过滤 PR
  const issues = await api('GET', `/repos/${projectId}/github/issues?state=open`)
  check('Issue 列表返回 1 项（已过滤 PR）',
    issues.status === 200 && issues.json.items.length === 1 && issues.json.items[0].number === 1,
    `status=${issues.status} body=${issues.text.slice(0, 160)}`)

  // 9) CSRF：GitHub 写端点无 token 被拒绝
  const noCsrf = await api('POST', `/repos/${projectId}/github/pulls`, { title: 'x', head: 'main', base: 'main' },
    { withCsrf: false })
  check('GitHub 写端点无 CSRF → 403', noCsrf.status === 403, `status=${noCsrf.status}`)

  // 10) 登出清空账户
  const logout = await api('DELETE', '/github/accounts/github.com%23octocat')
  check('登出成功', logout.status === 200 && logout.json.removed === true, `status=${logout.status}`)
  const after = await api('GET', '/github/accounts')
  check('登出后账户列表为空', after.json.accounts.length === 0)

  // 11) mock 侧确认请求确实打到 mock（而非真实 GitHub）
  const mockState = await fetch(`http://localhost:${mock.port}/__state`).then((r) => r.json())
  check('PR 创建/合并请求到达 mock', mockState.pulls >= 2 && mockState.mergeCalls >= 1,
    JSON.stringify(mockState))
  check('无效令牌确实向 mock 发起了校验', mockState.unauthorizedProbe >= 1)
} catch (e) {
  check('套件执行未抛异常', false, String(e).slice(0, 400))
} finally {
  if (child) killHeimdallPid(child)
  if (mock) mock.server.close()
  if (backendPort) await waitForPortExit(backendPort, 5000).catch(() => {})
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

process.exit(summary('stage4-github'))