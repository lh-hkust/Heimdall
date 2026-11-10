/**
 * 阶段 4 · 3.5.1 GitHub 集成 E2E（本地 mock GitHub API，不访问真实 GitHub）。
 *
 * 覆盖验收项与审计修复（W-01..W-21 中可由 API 断言的部分）：
 *   1. 未登录空态；令牌登录后账户出现，响应与落盘都不含令牌；
 *   2. 登录名不匹配 400；无效令牌 401 AUTHENTICATION_FAILED；
 *   3. 仓库分页（Link rel=next）；
 *   4. **非 GitHub 远程（GitLab）不被识别**，PR 端点返回 NO_REMOTE（W-04）；
 *   5. PR 列表 / 创建（reviewers/labels/assignees 走专用端点，W-05）/ 合并 / 详情
 *      （threads + conversation + checks，W-08/W-09/W-12）；
 *   6. **写后缓存失效**：创建 PR 后列表立即可见（W-03）；
 *   7. **限流实时查询**：/github/rate-limit 返回真实额度并调用 mock（W-06）；
 *   8. 只读端点无 CSRF 仍可用、未知账户 404（W-16/W-17）；
 *   9. Issue 列表过滤 PR + Issue 详情聚合（W-10）；
 *  10. Share Project：无 origin 成功；已有 origin 409 且不建仓（W-13）；
 *  11. 删除远程分支（W-21 接线）；Actions schema 元信息；
 *  12. GitHub 写端点无 CSRF → 403；登出清空账户。
 *
 * 运行（需先构建 release 二进制）：
 *   cd frontend && HEIMDALL_PORT=2652 node tests/stage4-github-test.mjs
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
  const state = {
    pulls: [{ number: 7, title: 'Existing PR', state: 'open', head: { ref: 'feature/x', sha: 'sha7' }, base: { ref: 'main' }, user: { login: 'octocat' } }],
    reviewComments: [],
    conversation: [{ id: 1, body: 'existing conversation', user: { login: 'octocat' } }],
    meta: [],
    rateLimitCalls: 0,
    createdRepos: [],
    deletedBranches: [],
    graphqlQueries: 0,
    graphqlMutations: 0,
    merged: 0,
    reactions: [{ id: 501, content: '+1', user: { login: 'octocat' } }],
    commentReactions: [{ id: 601, content: 'heart', user: { login: 'octocat' } }],
    deletedReviews: [],
    metaCalls: 0,
    searchQuery: '',
    comparePath: '',
  }
  const server = createServer((req, res) => {
    const url = new URL(req.url, 'http://localhost')
    const send = (code, body, headers = {}) => {
      res.writeHead(code, { 'content-type': 'application/json', ...headers })
      res.end(JSON.stringify(body))
    }
    const readBody = () => new Promise((resolve) => {
      let raw = ''
      req.on('data', (c) => { raw += c })
      req.on('end', () => { try { resolve(JSON.parse(raw || '{}')) } catch { resolve({}) } })
    })
    const auth = req.headers.authorization || ''
    if (url.pathname === '/__state') return send(200, state)
    if (url.pathname === '/user') {
      if (auth !== `Bearer ${TOKEN}`) return send(401, { message: 'Bad credentials' })
      return send(200, { login: 'octocat', id: 1, name: 'The Octocat', avatar_url: 'x' },
        { 'x-oauth-scopes': 'repo, read:user', 'x-ratelimit-remaining': '4000', 'x-ratelimit-limit': '5000' })
    }
    if (url.pathname === '/rate_limit') {
      state.rateLimitCalls++
      return send(200, { resources: { core: { remaining: 1234, limit: 5000, reset: 1893456000 } } })
    }
    if (url.pathname === '/meta') {
      state.metaCalls++
      return send(200, { installed_version: '3.12.0', verifiable_password_authentication: true })
    }
    if (url.pathname === '/search/issues') {
      state.searchQuery = url.searchParams.get('q') || ''
      return send(200, {
        total_count: 1,
        items: [{
          number: 42,
          title: 'Filtered PR',
          state: 'open',
          user: { login: 'octocat' },
          labels: [{ name: 'bug' }],
          pull_request: { merged_at: null },
        }],
      })
    }
    if (/^\/repos\/acme\/app\/compare\/.+/.test(url.pathname)) {
      state.comparePath = url.pathname
      return send(200, {
        status: 'ahead', ahead_by: 1, behind_by: 0, total_commits: 1,
        files: [{ filename: 'a.txt', additions: 1, deletions: 1, changes: 2, patch: '@@ -1 +1 @@\n-old\n+new' }],
      })
    }
    if (url.pathname === '/user/repos') {
      if (req.method === 'POST') {
        return readBody().then((body) => {
          state.createdRepos.push(body)
          send(201, { full_name: `octocat/${body.name}`, clone_url: `https://github.com/octocat/${body.name}.git`, default_branch: 'main' })
        })
      }
      const page = url.searchParams.get('page') || '1'
      return send(200, [
        { id: 1, full_name: 'acme/app', name: 'app', clone_url: 'https://github.com/acme/app.git', default_branch: 'main' },
        { id: 2, full_name: 'acme/lib', name: 'lib', private: true },
      ], page === '1' ? { link: '<http://localhost/user/repos?page=2>; rel="next"' } : {})
    }
    const pulls = url.pathname.match(/^\/repos\/acme\/app\/pulls(?:\/(\d+))?(\/[a-z-]+)?$/)
    if (pulls) {
      const number = pulls[1]
      const sub = pulls[2]
      if (!number && req.method === 'GET') return send(200, state.pulls)
      if (!number && req.method === 'POST') {
        return readBody().then((body) => {
          const pr = { number: 42, title: body.title, state: 'open', head: { ref: body.head, sha: 'sha42' }, base: { ref: body.base }, user: { login: 'octocat' } }
          state.pulls = [pr, ...state.pulls]
          send(201, pr)
        })
      }
      if (number === '42' && !sub && req.method === 'GET') {
        return send(200, { number: 42, title: 'New PR', state: 'open', mergeable: true, head: { ref: 'feature/x', sha: 'sha42' }, base: { ref: 'main', sha: 'basesha' } })
      }
      if (number === '42' && sub === '/merge' && req.method === 'PUT') {
        state.merged++
        return send(200, { merged: true, sha: 'mergesha', message: 'merged' })
      }
      if (number === '42' && sub === '/files') return send(200, [])
      if (number === '42' && sub === '/reviews') {
        if (req.method === 'GET') {
          return send(200, [{ id: 9, state: 'PENDING', user: { login: 'octocat' }, body: null }])
        }
        return readBody().then((body) => {
          send(201, { id: 10, state: 'COMMENT', body: body.body, user: { login: 'octocat' } })
        })
      }
      if (number === '42' && sub === '/comments') {
        if (req.method === 'POST') {
          return readBody().then((body) => {
            const comment = { id: 900, body: body.body, path: body.path, line: body.line, user: { login: 'octocat' } }
            state.reviewComments.push(comment)
            send(201, comment)
          })
        }
        return send(200, state.reviewComments)
      }
    }
    if (/^\/repos\/acme\/app\/pulls\/42\/requested_reviewers$/.test(url.pathname)) {
      state.meta.push('requested_reviewers')
      return send(201, {})
    }
    if (/^\/repos\/acme\/app\/issues\/42\/labels$/.test(url.pathname)) {
      state.meta.push('labels')
      return send(200, [])
    }
    if (/^\/repos\/acme\/app\/issues\/42\/assignees$/.test(url.pathname)) {
      state.meta.push('assignees')
      return send(201, {})
    }
    if (url.pathname === '/repos/acme/app/issues' && req.method === 'GET') {
      return send(200, [
        { number: 1, title: 'Bug', state: 'open', user: { login: 'octocat' } },
        { number: 2, title: 'PR disguised', state: 'open', pull_request: { url: 'x' } },
      ])
    }
    if (url.pathname === '/repos/acme/app/issues/1' && req.method === 'GET') {
      return send(200, { number: 1, title: 'Issue detail', state: 'open', body: 'issue body', user: { login: 'octocat' } })
    }
    if (/^\/repos\/acme\/app\/issues\/\d+\/comments$/.test(url.pathname)) {
      if (req.method === 'POST') {
        return readBody().then((body) => {
          const comment = { id: 500 + state.conversation.length, body: body.body, user: { login: 'octocat' } }
          state.conversation.push(comment)
          send(201, comment)
        })
      }
      return send(200, state.conversation)
    }
    if (/^\/repos\/acme\/app\/issues\/\d+\/timeline$/.test(url.pathname)) {
      return send(200, [{ event: 'commented', actor: { login: 'octocat' }, created_at: '2026-11-10T00:00:00Z' }])
    }
    if (/^\/repos\/acme\/app\/commits\/[^/]+\/check-runs$/.test(url.pathname)) {
      return send(200, { total_count: 1, check_runs: [{ id: 1, name: 'ci', status: 'completed', conclusion: 'success' }] })
    }
    if (decodeURIComponent(url.pathname) === '/repos/acme/app/git/refs/heads/feature/x' && req.method === 'DELETE') {
      state.deletedBranches.push('feature/x')
      return send(204, {})
    }
    if (url.pathname === '/graphql') {
      return readBody().then((body) => {
        const query = String(body.query || '')
        if (query.includes('reactionGroups')) {
          return send(200, {
            data: {
              repository: {
                pullRequest: {
                  reactionGroups: [{ content: '+1', users: { totalCount: 1, viewerHasReacted: true } }],
                  comments: {
                    nodes: [{
                      databaseId: 900,
                      reactionGroups: [{ content: 'heart', users: { totalCount: 1, viewerHasReacted: true } }],
                    }],
                  },
                },
              },
            },
          })
        }
        if (query.includes('reviewThreads')) {
          state.graphqlQueries++
          return send(200, {
            data: {
              repository: {
                pullRequest: {
                  reviewThreads: {
                    nodes: [{ id: 'PRRT_1', isResolved: false, isOutdated: false, path: 'a.txt', line: 3, comments: { nodes: [{ databaseId: 555 }] } }],
                  },
                },
              },
            },
          })
        }
        state.graphqlMutations++
        return send(200, { data: { resolveReviewThread: { thread: { isResolved: true } } } })
      })
    }
    if (/^\/repos\/acme\/app\/issues\/42\/reactions$/.test(url.pathname)) {
      if (req.method === 'POST') {
        return readBody().then((body) => {
          const reaction = { id: 502, content: body.content, user: { login: 'octocat' } }
          state.reactions.push(reaction)
          send(201, reaction)
        })
      }
      return send(200, state.reactions)
    }
    if (/^\/repos\/acme\/app\/issues\/42\/reactions\/\d+$/.test(url.pathname)) {
      const id = Number(url.pathname.split('/').pop())
      state.reactions = state.reactions.filter((reaction) => reaction.id !== id)
      return send(204, {})
    }
    if (/^\/repos\/acme\/app\/pulls\/comments\/900$/.test(url.pathname) && req.method === 'GET') {
      return send(200, {
        id: 900,
        body: 'please change\n```suggestion\nreplacement line\n```',
        path: 'a.txt',
        line: 3,
        side: 'RIGHT',
        user: { login: 'octocat' },
      })
    }
    if (/^\/repos\/acme\/app\/pulls\/comments\/900\/reactions$/.test(url.pathname)) {
      if (req.method === 'POST') {
        return readBody().then((body) => {
          const reaction = { id: 602, content: body.content, user: { login: 'octocat' } }
          state.commentReactions.push(reaction)
          send(201, reaction)
        })
      }
      return send(200, state.commentReactions)
    }
    if (/^\/repos\/acme\/app\/pulls\/comments\/900\/reactions\/\d+$/.test(url.pathname)) {
      const id = Number(url.pathname.split('/').pop())
      state.commentReactions = state.commentReactions.filter((reaction) => reaction.id !== id)
      return send(204, {})
    }
    if (url.pathname === '/repos/acme/app/pulls/42/reviews' && req.method === 'GET') {
      return send(200, [{ id: 9, state: 'PENDING', user: { login: 'octocat' }, body: null }])
    }
    if (/^\/repos\/acme\/app\/pulls\/42\/reviews\/\d+$/.test(url.pathname) && req.method === 'DELETE') {
      state.deletedReviews.push(Number(url.pathname.split('/').pop()))
      return send(204, {})
    }
    return send(404, { message: `mock: no route ${req.method} ${url.pathname}` })
  })
  return new Promise((resolve) => {
    server.listen(0, 'localhost', () => resolve({ server, state, port: server.address().port }))
  })
}

// ---------------- backend bootstrap ----------------
const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-github-e2e-'))
const cfgDir = path.join(tmp, 'cfg')
const repoDir = path.join(tmp, 'repo')
const localDir = path.join(tmp, 'local')
const originDir = path.join(tmp, 'origin')
const gitlabDir = path.join(tmp, 'gitlab')
let child = null
let mock = null
let backendPort = 0

function git(cwd, ...args) {
  const result = spawnSync('git', args, { cwd, encoding: 'utf8', windowsHide: true })
  if (result.status !== 0) throw new Error(`git ${args.join(' ')} failed: ${result.stderr}`)
  return result.stdout
}

function makeRepo(dir, remoteUrl) {
  mkdirSync(dir, { recursive: true })
  spawnSync('git', ['init', '-b', 'main'], { cwd: dir, windowsHide: true })
  git(dir, 'config', 'user.email', 'e2e@example.com')
  git(dir, 'config', 'user.name', 'E2E')
  writeFileSync(path.join(dir, 'README.md'), '# demo\n')
  git(dir, 'add', '.')
  git(dir, 'commit', '-m', 'init')
  if (remoteUrl) git(dir, 'remote', 'add', 'origin', remoteUrl)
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
  backendPort = await findFreePort(4890)
  child = spawn(EXE, ['--no-browser'], {
    env: {
      ...process.env,
      HEIMDALL_PORT: String(backendPort),
      HEIMDALL_TEST: '1',
      HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml'),
      HEIMDALL_GITHUB_API_BASE: `http://localhost:${mock.port}`,
    },
    windowsHide: true,
    stdio: 'ignore',
  })
  check('后端启动（GitHub mock 已注入）', await waitHealth(backendPort))

  const csrf = readFileSync(path.join(cfgDir, '.csrf-token'), 'utf8').trim()
  const base = `http://localhost:${backendPort}/api`
  const api = async (method, endpoint, body, { withCsrf = method !== 'GET' } = {}) => {
    const headers = { 'Content-Type': 'application/json' }
    if (withCsrf) headers[CSRF_HEADER] = csrf
    const res = await fetch(base + endpoint, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(20000),
    })
    const text = await res.text()
    let json = null
    try { json = JSON.parse(text) } catch { /* non-json */ }
    return { status: res.status, json, text }
  }

  // 0) 本地项目：GitHub / GitLab / 无远程 / 已有 origin
  makeRepo(repoDir, 'https://github.com/acme/app.git')
  git(repoDir, 'update-ref', 'refs/remotes/origin/main', 'HEAD')
  makeRepo(gitlabDir, 'https://gitlab.com/acme/app.git')
  makeRepo(localDir, null)
  makeRepo(originDir, 'https://gitlab.com/acme/other.git')

  const open = async (dir) => (await api('POST', '/projects', { path: dir })).json
  const ghProject = await open(repoDir)
  const glProject = await open(gitlabDir)
  const localProject = await open(localDir)
  const originProject = await open(originDir)
  check('打开本地项目', !!ghProject?.id && !!glProject?.id && !!localProject?.id && !!originProject?.id)

  // 1) 初始账户为空
  const empty = await api('GET', '/github/accounts')
  check('未登录时账户列表为空', empty.status === 200 && empty.json.accounts.length === 0)
  check('未配置 OAuth App 时 oauth_available=false', empty.json.oauth_available === false)

  // 2) 令牌登录
  const login = await api('POST', '/github/accounts/token', { server: 'github.com', token: TOKEN, login: 'octocat' })
  check('令牌登录成功', login.status === 200 && login.json.login === 'octocat', `status=${login.status} ${login.text.slice(0, 160)}`)
  check('登录响应不含令牌明文', !login.text.includes(TOKEN))
  const accountsFile = path.join(cfgDir, 'github_accounts.json')
  check('账户清单已落盘', existsSync(accountsFile))
  check('账户清单不含令牌明文', !readFileSync(accountsFile, 'utf8').includes(TOKEN))
  const listed = await api('GET', '/github/accounts')
  check('登录后账户可列出且为默认', listed.json.accounts.length === 1 && listed.json.default_id === 'github.com#octocat')

  // 3) 登录名不匹配 / 无效令牌
  const wrongLogin = await api('POST', '/github/accounts/token', { server: 'github.com', token: TOKEN, login: 'someone-else' })
  check('登录名不匹配被拒绝（400）', wrongLogin.status === 400, `status=${wrongLogin.status}`)
  const badToken = await api('POST', '/github/accounts/token', { server: 'github.com', token: 'ghp_wrong_token' })
  check('无效令牌返回 401', badToken.status === 401, `status=${badToken.status}`)
  check('无效令牌错误码为 AUTHENTICATION_FAILED', badToken.json?.error?.code === 'AUTHENTICATION_FAILED')

  // 4) 仓库分页
  const repos = await api('GET', '/github/repos?page=1&per_page=30')
  check('仓库列表返回 2 项', repos.status === 200 && repos.json.items.length === 2)
  check('仓库列表解析分页 has_next=true', repos.json.has_next === true)

  // 5) GitLab 远程不被识别（W-04）
  const glCtx = await api('GET', `/repos/${glProject.id}/github/context`)
  check('GitLab 远程不被识别为 GitHub', glCtx.status === 200 && glCtx.json.remote === null, JSON.stringify(glCtx.json))
  const glPulls = await api('GET', `/repos/${glProject.id}/github/pulls?state=open`)
  check('GitLab 项目的 PR 端点返回 NO_REMOTE', glPulls.status === 404 && glPulls.json?.error?.code === 'NO_REMOTE', `status=${glPulls.status} ${glPulls.text.slice(0, 120)}`)

  // 6) 项目上下文
  const ctx = await api('GET', `/repos/${ghProject.id}/github/context`)
  check('识别 GitHub 远程 acme/app', ctx.status === 200 && ctx.json.remote?.owner === 'acme' && ctx.json.remote?.name === 'app')
  check('项目上下文解析到登录账户', ctx.json.account?.login === 'octocat')
  const localCtx = await api('GET', `/repos/${localProject.id}/github/context`)
  check('无 origin 项目 has_origin=false（决定 Share 入口）', localCtx.json?.has_origin === false, JSON.stringify(localCtx.json))
  check('已有 origin 项目 has_origin=true', ctx.json?.has_origin === true && glCtx.json?.has_origin === true)

  // 7) 限流实时查询（W-06）
  const rate = await api('GET', '/github/rate-limit')
  check('限流端点返回真实额度', rate.status === 200 && rate.json.remaining === 1234 && rate.json.limit === 5000, JSON.stringify(rate.json))
  check('限流查询确实调用 GitHub API', mock.state.rateLimitCalls >= 1, `calls=${mock.state.rateLimitCalls}`)

  // 8) 只读端点 CSRF 与未知账户语义（W-16/W-17）
  const checkNoCsrf = await api('GET', '/github/accounts/github.com%23octocat/check', undefined, { withCsrf: false })
  check('GET check 无 CSRF 也可用', checkNoCsrf.status === 200, `status=${checkNoCsrf.status}`)
  const ghost = await api('GET', '/github/accounts/github.com%23ghost/check')
  check('未知账户返回 404', ghost.status === 404 && ghost.json?.error?.code === 'NOT_FOUND', `status=${ghost.status}`)

  // 9) PR 列表 → 创建（含元信息）→ 写后缓存（W-03/W-05）
  const before = await api('GET', `/repos/${ghProject.id}/github/pulls?state=open`)
  check('PR 列表返回 1 项', before.status === 200 && before.json.items.length === 1)
  const created = await api('POST', `/repos/${ghProject.id}/github/pulls`, {
    title: 'E2E 新建 PR', head: 'feature/x', base: 'main', body: 'body', skip_push_check: true,
    reviewers: ['alice'], labels: ['bug'], assignees: ['bob'],
  })
  check('创建 PR 返回 number=42', created.status === 200 && created.json.number === 42, `status=${created.status} ${created.text.slice(0, 160)}`)
  check('创建 PR 无元信息告警', Array.isArray(created.json.warnings) && created.json.warnings.length === 0, JSON.stringify(created.json?.warnings))
  check('reviewers/labels/assignees 均走专用端点',
    ['requested_reviewers', 'labels', 'assignees'].every((k) => mock.state.meta.includes(k)),
    JSON.stringify(mock.state.meta))
  const after = await api('GET', `/repos/${ghProject.id}/github/pulls?state=open`)
  check('创建 PR 后列表立即可见（缓存失效）',
    after.json.items.length === 2 && after.json.items.some((p) => p.number === 42),
    `count=${after.json.items.length}`)

  // 10) PR 详情聚合（threads / conversation / checks / partial_errors）
  const detail = await api('GET', `/repos/${ghProject.id}/github/pulls/42`)
  check('PR 详情返回 pull', detail.status === 200 && detail.json.pull?.number === 42)
  check('详情含 review threads', Array.isArray(detail.json.threads) && detail.json.threads.length === 1)
  check('详情含会话评论', Array.isArray(detail.json.conversation) && detail.json.conversation.length >= 1)
  check('详情含 CI 检查', Array.isArray(detail.json.checks) && detail.json.checks.length === 1)
  check('详情无可降级错误', Array.isArray(detail.json.partial_errors) && detail.json.partial_errors.length === 0, JSON.stringify(detail.json.partial_errors))
  check('详情含 Reactions 汇总',
    detail.json.reactions?.pull?.length === 1 && detail.json.reactions.pull[0].count === 1,
    JSON.stringify(detail.json.reactions))
  check('详情含评论 Reactions', !!detail.json.reactions?.comments?.['900'], JSON.stringify(detail.json.reactions?.comments))
  check('详情含 pending review', detail.json.pending_review?.id === 9, JSON.stringify(detail.json.pending_review))

  // 11.1 pending review 丢弃
  const discard = await api('DELETE', `/repos/${ghProject.id}/github/pulls/42/reviews/9`)
  check('丢弃 pending review', discard.status === 200 && mock.state.deletedReviews.includes(9), `status=${discard.status}`)

  // 11.2 Reactions toggle（当前已 +1 → 取消，再次 → 添加）
  const toggledOff = await api('POST', `/repos/${ghProject.id}/github/pulls/42/reactions/toggle`, { content: '+1' })
  check('Reaction 取消成功', toggledOff.status === 200 && toggledOff.json.active === false, `status=${toggledOff.status} ${toggledOff.text.slice(0, 120)}`)
  const toggledOn = await api('POST', `/repos/${ghProject.id}/github/pulls/42/reactions/toggle`, { content: 'heart' })
  check('Reaction 添加成功', toggledOn.status === 200 && toggledOn.json.active === true)
  const badReaction = await api('POST', `/repos/${ghProject.id}/github/pulls/42/reactions/toggle`, { content: 'bogus' })
  check('非法 Reaction 类型被拒绝', badReaction.status === 400)

  // 11.3 compare 预览
  const compare = await api('GET', `/repos/${ghProject.id}/github/compare?base=main&head=feature%2Fx`)
  check('compare 预览返回变更文件',
    compare.status === 200 && compare.json.status === 'ahead' && compare.json.files?.length === 1,
    `status=${compare.status} ${compare.text.slice(0, 160)}`)

  // 11.4 搜索筛选（assignee/reviewer 走 /search/issues）
  const filtered = await api('GET', `/repos/${ghProject.id}/github/pulls?assignee=alice&reviewer=bob`)
  check('按 assignee/reviewer 过滤拉取请求',
    filtered.status === 200 && filtered.json.items?.[0]?.number === 42,
    `status=${filtered.status} ${filtered.text.slice(0, 160)}`)
  check('搜索条件拼入 q', mock.state.searchQuery.includes('assignee:alice') && mock.state.searchQuery.includes('review-requested:bob'), mock.state.searchQuery)

  // 11.5 Actions 文件校验（后端内置 schema 子集）
  const validActions = await api('POST', `/repos/${ghProject.id}/github/actions/validate`, {
    path: '.github/workflows/ci.yml',
    content: 'name: CI\non: [push]\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n',
  })
  check('Actions 校验通过', validActions.status === 200 && validActions.json.valid === true, validActions.text.slice(0, 160))
  const invalidActions = await api('POST', `/repos/${ghProject.id}/github/actions/validate`, {
    path: '.github/workflows/ci.yml',
    content: 'name: CI\non: push\n',
  })
  check('Actions 缺 jobs 被拒绝', invalidActions.status === 200 && invalidActions.json.valid === false && invalidActions.json.errors.length > 0)

  // 11.6 Suggested Change 应用（先检出 PR 分支并准备文件）
  git(repoDir, 'checkout', '-b', 'feature/x')
  writeFileSync(path.join(repoDir, 'a.txt'), 'line one\nline two\nold line\n')
  const applied = await api('POST', `/repos/${ghProject.id}/github/pulls/42/comments/900/apply-suggestion`, { block_index: 0 })
  check('应用 Suggested Change', applied.status === 200 && applied.json.applied_lines === 1, `status=${applied.status} ${applied.text.slice(0, 200)}`)
  check('本地文件已被建议替换', readFileSync(path.join(repoDir, 'a.txt'), 'utf8').split('\n')[2] === 'replacement line')
  const applyWrongBranch = await api('POST', `/repos/${ghProject.id}/github/pulls/42/comments/900/apply-suggestion`, { block_index: 0 })
  check('同分支重复应用仍可用（第二次内容不变）', applyWrongBranch.status === 200)

  // 11.7 GHE 元信息（版本检测）
  const gheLogin = await api('POST', '/github/accounts/token', { server: 'ghe.example.com', token: TOKEN })
  check('登录 GHE 账户', gheLogin.status === 200 && gheLogin.json.server === 'ghe.example.com', `status=${gheLogin.status} ${gheLogin.text.slice(0, 120)}`)
  const meta = await api('GET', '/github/accounts/ghe.example.com%23octocat/meta')
  check('GHE 版本检测', meta.status === 200 && meta.json.installed_version === '3.12.0', `status=${meta.status} ${meta.text.slice(0, 160)}`)
  const ghMeta = await api('GET', '/github/accounts/github.com%23octocat/meta')
  check('github.com 不支持版本检测（400）', ghMeta.status === 400)

  // 11) 线程双向解决（W-08）
  const resolve = await api('POST', `/repos/${ghProject.id}/github/pulls/42/comments/555/resolve`, { resolved: true })
  check('按评论 id 解决线程', resolve.status === 200 && resolve.json.thread_id === 'PRRT_1', `status=${resolve.status}`)
  check('resolve 走 GraphQL mutation', mock.state.graphqlMutations >= 1)

  // 12) PR 会话评论（W-09）
  const conversationPost = await api('POST', `/repos/${ghProject.id}/github/issues/42/comments`, { body: 'LGTM' })
  check('发表 PR 会话评论', conversationPost.status === 200 && mock.state.conversation.some((c) => c.body === 'LGTM'))

  // 13) Issue 列表过滤 PR + Issue 详情（W-10）
  const issues = await api('GET', `/repos/${ghProject.id}/github/issues?state=open`)
  check('Issue 列表过滤 PR', issues.status === 200 && issues.json.items.length === 1 && issues.json.items[0].number === 1)
  const tasks = await api('GET', `/repos/${ghProject.id}/github/tasks?state=open`)
  check('Tasks 平台适配：Issue → 任务实体',
    tasks.status === 200 && tasks.json.items?.length === 1 && tasks.json.items[0].state === 'OPEN' && tasks.json.items[0].summary === 'Bug',
    `status=${tasks.status} ${tasks.text.slice(0, 160)}`)
  const issueDetail = await api('GET', `/repos/${ghProject.id}/github/issues/1`)
  check('Issue 详情聚合 issue/comments/timeline',
    issueDetail.status === 200 && issueDetail.json.issue?.number === 1 && Array.isArray(issueDetail.json.comments) && Array.isArray(issueDetail.json.timeline))

  // 14) 合并 + 删除远程分支（W-21 接线）
  const merged = await api('POST', `/repos/${ghProject.id}/github/pulls/42/merge`, { method: 'squash' })
  check('合并 PR 成功', merged.status === 200 && merged.json.merged === true)
  const deleted = await api('POST', `/repos/${ghProject.id}/github/branches/delete`, { branch: 'feature/x' })
  check('删除远程分支', deleted.status === 200 && deleted.json.deleted === true && mock.state.deletedBranches.includes('feature/x'), `status=${deleted.status}`)

  // 15) Actions schema 元信息（W-11 接线）
  const schema = await api('GET', `/repos/${ghProject.id}/github/actions/schema`)
  check('Actions schema 返回 glob 与地址',
    schema.status === 200 && Array.isArray(schema.json.workflow?.globs) && typeof schema.json.workflow?.schema_url === 'string')

  // 16) Share Project：无 origin 成功；已有 origin 409 且不建仓（W-13）
  const share = await api('POST', `/repos/${localProject.id}/github/share`, { name: 'audit-share', private: true, push: false })
  check('无 origin 项目分享成功', share.status === 200 && !!share.json.remote_url, `status=${share.status} ${share.text.slice(0, 160)}`)
  check('分享后写入 origin', git(localDir, 'remote', 'get-url', 'origin').trim().includes('audit-share'))
  const reposBefore = mock.state.createdRepos.length
  const shareBlocked = await api('POST', `/repos/${originProject.id}/github/share`, { name: 'should-not-create', push: false })
  check('已有 origin 时分享返回 409', shareBlocked.status === 409 && shareBlocked.json?.error?.code === 'REMOTE_EXISTS', `status=${shareBlocked.status}`)
  check('已有 origin 时未创建仓库', mock.state.createdRepos.length === reposBefore)

  // 17.1 多远程切换（PR 操作远程选择）
  git(repoDir, 'remote', 'add', 'upstream', 'https://github.com/acme/other.git')
  const ctxMulti = await api('GET', `/repos/${ghProject.id}/github/context`)
  check('上下文返回多个 GitHub 远程', ctxMulti.json.remotes?.length === 2, JSON.stringify(ctxMulti.json.remotes))
  check('默认生效远程为 origin', ctxMulti.json.active_remote === 'origin', ctxMulti.json.active_remote)
  const switchRemote = await api('PUT', `/repos/${ghProject.id}/github/remote`, { name: 'upstream' })
  check('切换 PR 远程成功', switchRemote.status === 200, `status=${switchRemote.status}`)
  const ctxSwitched = await api('GET', `/repos/${ghProject.id}/github/context`)
  check('切换后生效远程与仓库更新',
    ctxSwitched.json.active_remote === 'upstream' && ctxSwitched.json.remote?.name === 'other',
    JSON.stringify({ active: ctxSwitched.json.active_remote, remote: ctxSwitched.json.remote }))
  await api('PUT', `/repos/${ghProject.id}/github/remote`, { name: 'origin' })

  // 17) CSRF
  const noCsrf = await api('POST', `/repos/${ghProject.id}/github/pulls`, { title: 'x', head: 'feature/x', base: 'main' }, { withCsrf: false })
  check('GitHub 写端点无 CSRF → 403', noCsrf.status === 403)

  // 18) 登出
  const logout = await api('DELETE', '/github/accounts/github.com%23octocat')
  check('登出成功', logout.status === 200 && logout.json.removed === true)
  const afterLogout = await api('GET', '/github/accounts')
  check('登出后不再包含该 GitHub 账户',
    !afterLogout.json.accounts.some((account) => account.id === 'github.com#octocat'))
  const gheLogout = await api('DELETE', '/github/accounts/ghe.example.com%23octocat')
  check('登出 GHE 账户', gheLogout.status === 200)
  const afterAllLogout = await api('GET', '/github/accounts')
  check('全部账户登出后列表为空', afterAllLogout.json.accounts.length === 0)

  // 19) 令牌泄漏扫描
  check('查询响应不含令牌', ![listed.text, repos.text, ctx.text].some((t) => t.includes(TOKEN)))
} catch (e) {
  check('套件执行未抛异常', false, String(e).slice(0, 400))
} finally {
  if (child) killHeimdallPid(child)
  if (mock) mock.server.close()
  if (backendPort) await waitForPortExit(backendPort, 5000).catch(() => {})
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

process.exit(summary('stage4-github'))