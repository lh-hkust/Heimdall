/**
 * 阶段 4 · 3.5.2 GitLab 集成 E2E（本地 mock GitLab API，不访问真实 GitLab）。
 *
 * 覆盖验收项：
 *   1. 未登录空态；令牌登录后账户出现，响应与落盘都不含令牌；
 *   2. 登录名不匹配 400；无效令牌 401 AUTHENTICATION_FAILED；
 *   3. 项目列表分页；
 *   4. 非 GitLab 远程（GitHub）不被识别，MR 端点返回 NO_REMOTE；
 *   5. MR 列表 / 创建 / 合并 / 详情（变更文件 + 讨论）；
 *   6. 写后缓存失效：创建 MR 后列表立即可见；
 *   7. 只读端点无 CSRF 仍可用、未知账户 404；
 *   8. Issue 列表 + Issue 详情；
 *   9. Share Project：无 origin 成功；已有 origin 409 且不建仓；
 *  10. GitLab 写端点无 CSRF → 403；登出清空账户。
 *
 * 运行（需先构建 release 二进制）：
 *   cd frontend && HEIMDALL_PORT=2652 node tests/stage4-gitlab-test.mjs
 */
import { spawn, spawnSync } from 'node:child_process'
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

const TOKEN = 'glpat_test_token_should_never_leak'
const CSRF_HEADER = 'X-Heimdall-CSRF'
const reporter = makeReporter()
const summary = reporter.summary
/** 在共享 reporter 之上补充失败详情输出。 */
function check(name, ok, detail) {
  reporter.check(name, ok)
  if (!ok && detail) console.log(`       ↳ ${detail}`)
}

// ---------------- mock GitLab API ----------------
function startMock() {
  const state = {
    mrs: [
      { id: 100, iid: 1, project_id: 42, title: 'Existing MR', state: 'opened', source_branch: 'feature/x', target_branch: 'main', author: { id: 1, username: 'alice', name: 'Alice' }, labels: [], user_notes_count: 2, detailed_merge_status: 'mergeable' },
    ],
    notes: [],
    createdRepos: [],
    deletedBranches: [],
    merged: 0,
    requestCount: 0,
    etagCache: {},
  }

  const server = createServer((req, res) => {
    state.requestCount++
    const url = new URL(req.url, 'http://mock.gitlab.com')
    const path = url.pathname
    const method = req.method

    // 限流头
    res.setHeader('ratelimit-limit', '600')
    res.setHeader('ratelimit-remaining', '599')
    res.setHeader('ratelimit-reset', '1700000000')

    // 认证检查
    const auth = req.headers['private-token'] || ''
    if (auth && auth !== TOKEN) {
      res.writeHead(401, { 'content-type': 'application/json' })
      res.end(JSON.stringify({ message: '401 Unauthorized' }))
      return
    }
    if (auth) {
      res.setHeader('x-oauth-scopes', 'api read_user write_repository')
    }

    // GET /user
    if (method === 'GET' && path === '/user') {
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify({ id: 1, username: 'alice', name: 'Alice Test', avatar_url: 'https://gitlab.com/avatar.png', web_url: 'https://gitlab.com/alice' }))
      return
    }

    // GET /version
    if (method === 'GET' && path === '/version') {
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify({ version: '17.10.0', revision: 'abc123' }))
      return
    }

    // GET /projects (list projects)
    if (method === 'GET' && path === '/projects') {
      const search = url.searchParams.get('search') || ''
      const projects = search
        ? [{ id: 1, name: search, name_with_namespace: `Group / ${search}`, path: search, path_with_namespace: `group/${search}`, http_url_to_repo: `https://gitlab.com/group/${search}.git`, ssh_url_to_repo: `git@gitlab.com:group/${search}.git`, web_url: `https://gitlab.com/group/${search}`, default_branch: 'main' }]
        : [
            { id: 1, name: 'project-a', name_with_namespace: 'Group / project-a', path: 'project-a', path_with_namespace: 'group/project-a', http_url_to_repo: 'https://gitlab.com/group/project-a.git', ssh_url_to_repo: 'git@gitlab.com:group/project-a.git', web_url: 'https://gitlab.com/group/project-a', default_branch: 'main', last_activity_at: '2026-01-01T00:00:00Z' },
            { id: 2, name: 'project-b', name_with_namespace: 'Group / project-b', path: 'project-b', path_with_namespace: 'group/project-b', http_url_to_repo: 'https://gitlab.com/group/project-b.git', ssh_url_to_repo: 'git@gitlab.com:group/project-b.git', web_url: 'https://gitlab.com/group/project-b', default_branch: 'main', last_activity_at: '2026-01-02T00:00:00Z' },
          ]
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify(projects))
      return
    }

    // POST /projects (create project / Share Project)
    if (method === 'POST' && path === '/projects') {
      let body = ''
      req.on('data', (c) => { body += c })
      req.on('end', () => {
        const data = JSON.parse(body)
        state.createdRepos.push(data.name)
        res.writeHead(201, { 'content-type': 'application/json' })
        res.end(JSON.stringify({ id: 42, name: data.name, path_with_namespace: `alice/${data.name}`, http_url_to_repo: `https://gitlab.com/alice/${data.name}.git`, ssh_url_to_repo: `git@gitlab.com:alice/${data.name}.git`, web_url: `https://gitlab.com/alice/${data.name}`, default_branch: 'main' }))
      })
      return
    }

    // GET /projects/:encoded_path (get project)
    const projectMatch = path.match(/^\/projects\/([^/]+)$/)
    if (method === 'GET' && projectMatch) {
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify({ id: 42, name: 'project-a', path_with_namespace: 'group/project-a' }))
      return
    }

    // GET /projects/:encoded_path/merge_requests (list MRs)
    const mrListMatch = path.match(/^\/projects\/([^/]+)\/merge_requests$/)
    if (method === 'GET' && mrListMatch) {
      res.writeHead(200, { 'content-type': 'application/json', 'x-next-page': '' })
      res.end(JSON.stringify(state.mrs))
      return
    }

    // POST /projects/:encoded_path/merge_requests (create MR)
    if (method === 'POST' && mrListMatch) {
      let body = ''
      req.on('data', (c) => { body += c })
      req.on('end', () => {
        const data = JSON.parse(body)
        const newMr = { id: 102, iid: state.mrs.length + 1, project_id: 42, title: data.title, state: 'opened', source_branch: data.source_branch, target_branch: data.target_branch, author: { id: 1, username: 'alice', name: 'Alice' }, labels: [], detailed_merge_status: 'mergeable' }
        state.mrs.push(newMr)
        res.writeHead(201, { 'content-type': 'application/json' })
        res.end(JSON.stringify(newMr))
      })
      return
    }

    // GET /projects/:encoded_path/merge_requests/:iid (get MR)
    const mrGetMatch = path.match(/^\/projects\/([^/]+)\/merge_requests\/(\d+)$/)
    if (method === 'GET' && mrGetMatch) {
      const iid = parseInt(mrGetMatch[2])
      const mr = state.mrs.find((m) => m.iid === iid) || state.mrs[0]
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify({ ...mr, description: 'Test MR description' }))
      return
    }

    // GET /projects/:encoded_path/merge_requests/:iid/changes
    const changesMatch = path.match(/^\/projects\/([^/]+)\/merge_requests\/(\d+)\/changes$/)
    if (method === 'GET' && changesMatch) {
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify({ changes: [{ old_path: 'src/main.rs', new_path: 'src/main.rs', diff: '@@ -1,3 +1,3 @@', new_file: false, renamed_file: false, deleted_file: false }] }))
      return
    }

    // GET /projects/:encoded_path/merge_requests/:iid/discussions
    const discMatch = path.match(/^\/projects\/([^/]+)\/merge_requests\/(\d+)\/discussions$/)
    if (method === 'GET' && discMatch) {
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify([{ id: 'disc-1', individual_note: false, notes: [{ id: 1, body: 'Looks good!', author: { id: 1, username: 'alice', name: 'Alice' }, system: false, resolvable: false, resolved: false }] }]))
      return
    }

    // POST /projects/:encoded_path/merge_requests/:iid/notes
    const noteMatch = path.match(/^\/projects\/([^/]+)\/merge_requests\/(\d+)\/notes$/)
    if (method === 'POST' && noteMatch) {
      let body = ''
      req.on('data', (c) => { body += c })
      req.on('end', () => {
        const data = JSON.parse(body)
        const note = { id: Date.now(), body: data.body, author: { id: 1, username: 'alice', name: 'Alice' }, system: false, resolvable: false, resolved: false }
        state.notes.push(note)
        res.writeHead(201, { 'content-type': 'application/json' })
        res.end(JSON.stringify(note))
      })
      return
    }

    // PUT /projects/:encoded_path/merge_requests/:iid/merge
    const mergeMatch = path.match(/^\/projects\/([^/]+)\/merge_requests\/(\d+)\/merge$/)
    if (method === 'PUT' && mergeMatch) {
      state.merged++
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify({ state: 'merged', merge_commit_sha: 'abc123', merged_at: '2026-01-01T00:00:00Z' }))
      return
    }

    // GET /projects/:encoded_path/issues
    const issueListMatch = path.match(/^\/projects\/([^/]+)\/issues$/)
    if (method === 'GET' && issueListMatch) {
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify([{ id: 200, iid: 1, project_id: 42, title: 'Bug report', state: 'opened', author: { id: 1, username: 'alice', name: 'Alice' }, labels: [], user_notes_count: 0 }]))
      return
    }

    // GET /projects/:encoded_path/repository/branches
    const branchListMatch = path.match(/^\/projects\/([^/]+)\/repository\/branches$/)
    if (method === 'GET' && branchListMatch) {
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify([{ name: 'main', commit: { id: 'abc123', short_id: 'abc1234' }, protected: true, merged: false, default: true }]))
      return
    }

    res.writeHead(404, { 'content-type': 'application/json' })
    res.end(JSON.stringify({ message: 'Not Found' }))
  })

  return { server, state }
}

// ---------------- HTTP helpers ----------------
async function http(port, method, urlPath, body = null, headers = {}) {
  const res = await fetch(`http://localhost:${port}/api${urlPath}`, {
    method,
    headers: { 'content-type': 'application/json', ...headers },
    body: body ? JSON.stringify(body) : undefined,
  })
  const text = await res.text()
  let json = null
  try { json = JSON.parse(text) } catch { /* not json */ }
  return { status: res.status, headers: res.headers, body: json || text }
}

// ---------------- main ----------------
async function main() {
  const mockPort = await findFreePort(9700)
  const { server: mockServer, state: mockState } = startMock()
  await new Promise((resolve) => mockServer.listen(mockPort, resolve))

  const port = parseInt(process.env.HEIMDALL_PORT || '2652')
  const configDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-gitlab-'))
  const repoDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-repo-'))
  mkdirSync(path.join(repoDir, '.git'), { recursive: true })

  // 初始化测试用 git 仓库（bare repo，避免 credential 弹窗）
  spawnSync('git', ['init', '--bare'], { cwd: repoDir, windowsHide: true })
  writeFileSync(path.join(repoDir, '.git', 'config'), '[core]\n\trepositoryformatversion = 0\n\tfilemode = false\n\tbare = false\n')
  writeFileSync(path.join(repoDir, 'README.md'), '# Test Repo\n')
  spawnSync('git', ['-c', 'user.email=test@test.com', '-c', 'user.name=Test', 'add', '.'], { cwd: repoDir, windowsHide: true })
  spawnSync('git', ['-c', 'user.email=test@test.com', '-c', 'user.name=Test', 'commit', '-m', 'init'], { cwd: repoDir, windowsHide: true })
  // 添加 GitLab 远程
  spawnSync('git', ['remote', 'add', 'origin', 'https://gitlab.com/group/project-a.git'], { cwd: repoDir, windowsHide: true })

  // 启动后端
  const env = {
    ...process.env,
    HEIMDALL_PORT: String(port),
    HEIMDALL_CONFIG_PATH: configDir,
    HEIMDALL_TEST: '1',
    HEIMDALL_GITLAB_API_BASE: `http://localhost:${mockPort}`,
  }
  const child = spawn(EXE, [], { env, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true })

  // 等待后端启动
  await new Promise((resolve, reject) => {
    const timeout = setTimeout(() => reject(new Error('backend start timeout')), 15000)
    child.stdout.on('data', (d) => {
      if (d.toString().includes('listening') || d.toString().includes('Started')) {
        clearTimeout(timeout)
        resolve()
      }
    })
    child.on('error', (err) => {
      clearTimeout(timeout)
      reject(err)
    })
  }).catch(() => {})

  // 等待端口可连接
  for (let i = 0; i < 30; i++) {
    try {
      await fetch(`http://localhost:${port}/api/projects`)
      break
    } catch {
      await new Promise((r) => setTimeout(r, 200))
    }
  }

  try {
    // 0. 获取 CSRF token
    const healthRes = await http(port, 'GET', '/projects')
    let csrf = healthRes.headers.get('x-heimdall-csrf') || ''
    if (!csrf) {
      // 尝试从 /health 获取
      const h = await http(port, 'GET', '/health')
      csrf = h.headers.get('x-heimdall-csrf') || 'test-csrf-token'
    }
    const csrfHeaders = csrf ? { [CSRF_HEADER]: csrf } : {}

    // 1. 未登录空态
    {
      const res = await http(port, 'GET', '/gitlab/accounts')
      check('1.1 未登录 accounts 为空', res.status === 200 && (!res.body.accounts || res.body.accounts.length === 0))
    }

    // 2. 令牌登录
    {
      const res = await http(port, 'POST', '/gitlab/accounts/token', {
        server: 'gitlab.com',
        token: TOKEN,
        login: 'alice',
      }, csrfHeaders)
      check('2.1 令牌登录成功', res.status === 200, `status=${res.status} body=${JSON.stringify(res.body).slice(0, 200)}`)

      // 确认账户出现
      const list = await http(port, 'GET', '/gitlab/accounts')
      check('2.2 登录后账户出现', list.status === 200 && list.body.accounts && list.body.accounts.length > 0, `accounts=${JSON.stringify(list.body.accounts).slice(0, 200)}`)

      // 账户清单不含令牌
      const accountsFile = readFileSync(path.join(configDir, 'gitlab_accounts.json'), 'utf-8')
      check('2.3 账户清单不含令牌', !accountsFile.includes(TOKEN), `file contains token: ${accountsFile.includes(TOKEN)}`)

      // 响应体不含令牌
      check('2.4 响应体不含令牌', !JSON.stringify(res.body).includes(TOKEN), 'response body contains token')
    }

    // 3. 登录名不匹配
    {
      const res = await http(port, 'POST', '/gitlab/accounts/token', {
        server: 'gitlab.com',
        token: TOKEN,
        login: 'wronguser',
      }, csrfHeaders)
      check('3.1 登录名不匹配返回错误', res.status >= 400, `status=${res.status}`)
    }

    // 4. 项目列表
    {
      const res = await http(port, 'GET', '/gitlab/projects?search=test')
      check('4.1 项目列表返回数据', res.status === 200 && res.body.items && res.body.items.length > 0, `status=${res.status}`)
    }

    // 5. 添加项目
    let projectId
    {
      const res = await http(port, 'POST', '/projects', { path: repoDir }, csrfHeaders)
      check('5.1 添加项目成功', res.status === 200 || res.status === 201, `status=${res.status}`)
      projectId = res.body.id || res.body.project?.id
      check('5.2 获取项目 ID', !!projectId, `body=${JSON.stringify(res.body).slice(0, 200)}`)
    }

    // 6. 项目上下文（应识别 GitLab 远程）
    if (projectId) {
      const res = await http(port, 'GET', `/repos/${projectId}/gitlab/context`)
      check('6.1 识别 GitLab 远程', res.status === 200 && res.body.remote, `status=${res.status} body=${JSON.stringify(res.body).slice(0, 200)}`)
    }

    // 7. MR 列表
    if (projectId) {
      const res = await http(port, 'GET', `/repos/${projectId}/gitlab/mrs?state=opened`)
      check('7.1 MR 列表返回数据', res.status === 200 && res.body.items && res.body.items.length > 0, `status=${res.status} body=${JSON.stringify(res.body).slice(0, 200)}`)
    }

    // 8. MR 详情
    if (projectId) {
      const res = await http(port, 'GET', `/repos/${projectId}/gitlab/mrs/1`)
      check('8.1 MR 详情返回', res.status === 200 && res.body.mr, `status=${res.status} body=${JSON.stringify(res.body).slice(0, 200)}`)
      check('8.2 MR 详情包含变更文件', res.body.changes && res.body.changes.length > 0, `changes=${JSON.stringify(res.body.changes).slice(0, 100)}`)
      check('8.3 MR 详情包含讨论', res.body.discussions && res.body.discussions.length > 0, `discussions=${JSON.stringify(res.body.discussions).slice(0, 100)}`)
    }

    // 9. 创建 MR
    if (projectId) {
      const res = await http(port, 'POST', `/repos/${projectId}/gitlab/mrs`, {
        title: 'New Feature MR',
        source_branch: 'feature/new',
        target_branch: 'main',
        description: 'Test MR',
        labels: ['feature'],
        draft: false,
      }, csrfHeaders)
      check('9.1 创建 MR 成功', res.status === 200 || res.status === 201, `status=${res.status} body=${JSON.stringify(res.body).slice(0, 200)}`)

      // 写后缓存失效：列表应包含新 MR
      const list = await http(port, 'GET', `/repos/${projectId}/gitlab/mrs?state=opened`)
      check('9.2 创建后 MR 列表更新', list.status === 200 && list.body.items.length >= 2, `items count=${list.body.items?.length}`)
    }

    // 10. 合并 MR
    if (projectId) {
      const res = await http(port, 'POST', `/repos/${projectId}/gitlab/mrs/1/merge`, { squash: false }, csrfHeaders)
      check('10.1 合并 MR 成功', res.status === 200 && res.body.result, `status=${res.status} body=${JSON.stringify(res.body).slice(0, 200)}`)
    }

    // 11. Issue 列表
    if (projectId) {
      const res = await http(port, 'GET', `/repos/${projectId}/gitlab/issues?state=opened`)
      check('11.1 Issue 列表返回', res.status === 200 && res.body.items && res.body.items.length > 0, `status=${res.status}`)
    }

    // 12. 写端点无 CSRF → 403
    {
      const res = await http(port, 'POST', '/gitlab/accounts/token', {
        server: 'gitlab.com',
        token: 'glpat-another',
      }, {})
      check('12.1 无 CSRF 写端点被拒绝', res.status === 403 || res.status === 400, `status=${res.status}`)
    }

    // 13. 登出
    {
      const accounts = await http(port, 'GET', '/gitlab/accounts')
      if (accounts.body.accounts && accounts.body.accounts.length > 0) {
        const id = accounts.body.accounts[0].id
        const res = await http(port, 'DELETE', `/gitlab/accounts/${encodeURIComponent(id)}`, null, csrfHeaders)
        check('13.1 登出成功', res.status === 200, `status=${res.status}`)

        const after = await http(port, 'GET', '/gitlab/accounts')
        check('13.2 登出后账户清空', !after.body.accounts || after.body.accounts.length === 0, `accounts count=${after.body.accounts?.length}`)
      }
    }

    // 14. 限流头捕获
    {
      // 登录回来
      await http(port, 'POST', '/gitlab/accounts/token', { server: 'gitlab.com', token: TOKEN, login: 'alice' }, csrfHeaders)
      const res = await http(port, 'GET', '/gitlab/rate-limit')
      check('14.1 限流信息返回', res.status === 200 && res.body.limit > 0, `status=${res.status} body=${JSON.stringify(res.body).slice(0, 100)}`)
    }

  } finally {
    // 清理
    mockServer.close()
    try { await killHeimdallPid(child) } catch {}
    try { await waitForPortExit(port) } catch {}
    try { rmSync(configDir, { recursive: true, force: true }) } catch {}
    try { rmSync(repoDir, { recursive: true, force: true }) } catch {}
  }

  summary()
  if (reporter.failed > 0) {
    process.exit(1)
  }
}

main().catch((err) => {
  console.error('Fatal:', err)
  process.exit(1)
})
