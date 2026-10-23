/**
 * 文件索引 E2E 测试（3.2.3）
 *
 * 覆盖 Scenario：
 *   - FI-01 索引禁用模式——跳过扫描 + VFS 刷新仍执行
 *   - FI-02 索引禁用时 VFS REST 端点可用
 *   - FI-05 VFS REST 端点路径遍历防护
 *   - FI-06 文件名搜索始终可用
 *   - FI-07 设置 UI——索引开关
 *
 * 运行：node tests/file-indexing-test.mjs
 * 需先启动后端：HEIMDALL_PORT=2652 ./backend/target/release/heimdall
 */

import { spawnSync } from 'child_process'
import { writeFileSync, mkdirSync, rmSync, existsSync } from 'fs'

const BASE = 'http://localhost:2652'
const CSRF_HEADER = 'x-heimdall-csrf'

let csrfToken = ''
let passed = 0
let failed = 0
const failures = []

function check(name, cond, detail = '') {
  if (cond) {
    passed++
  } else {
    failed++
    failures.push(`${name}${detail ? ': ' + detail : ''}`)
  }
}

async function httpGet(url, timeoutMs = 5000) {
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), timeoutMs)
  try {
    const res = await fetch(url, {
      headers: { [CSRF_HEADER]: csrfToken },
      signal: controller.signal,
    })
    const body = await res.text()
    clearTimeout(timer)
    return { status: res.status, body }
  } catch (e) {
    clearTimeout(timer)
    return { status: 0, body: String(e) }
  }
}

async function httpPut(url, data, timeoutMs = 5000) {
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), timeoutMs)
  try {
    const res = await fetch(url, {
      method: 'PUT',
      headers: {
        [CSRF_HEADER]: csrfToken,
        'Content-Type': 'application/json',
      },
      body: JSON.stringify(data),
      signal: controller.signal,
    })
    const body = await res.text()
    clearTimeout(timer)
    return { status: res.status, body }
  } catch (e) {
    clearTimeout(timer)
    return { status: 0, body: String(e) }
  }
}

async function httpPost(url, data = {}, timeoutMs = 5000) {
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), timeoutMs)
  try {
    const res = await fetch(url, {
      method: 'POST',
      headers: {
        [CSRF_HEADER]: csrfToken,
        'Content-Type': 'application/json',
      },
      body: JSON.stringify(data),
      signal: controller.signal,
    })
    const body = await res.text()
    clearTimeout(timer)
    return { status: res.status, body }
  } catch (e) {
    clearTimeout(timer)
    return { status: 0, body: String(e) }
  }
}

// ---- Setup ----
const repoPath = process.env.HEIMDALL_TEST_REPO || `${import.meta.dirname}/.tmp-file-indexing-repo`
if (existsSync(repoPath)) rmSync(repoPath, { recursive: true, force: true })
mkdirSync(repoPath, { recursive: true })
writeFileSync(`${repoPath}/README.md`, 'hello indexing\n')
mkdirSync(`${repoPath}/src`, { recursive: true })
writeFileSync(`${repoPath}/src/main.rs`, 'fn main() { println!("hello"); }\n')
spawnSync('git', ['init'], { cwd: repoPath })
spawnSync('git', ['add', '-A'], { cwd: repoPath })
spawnSync('git', ['-c', 'user.name=Test', '-c', 'user.email=test@test.com', 'commit', '-m', 'init'], { cwd: repoPath })

// ---- V0 后端启动 ----
const ready = await httpGet(`${BASE}/api/health`).catch(() => ({ status: 0 }))
check('V0 后端启动（2652 端口可达）', ready.status === 200)

// 获取 CSRF token
const indexRes = await httpGet(`${BASE}/`)
const m = indexRes.body.match(/name="heimdall-csrf" content="([^"]+)"/)
csrfToken = m ? m[1] : ''
check('V0 获取 CSRF token', csrfToken.length > 0)

// ---- FI-07: 设置 UI——索引开关 ----
console.log('\n[FI-07] 设置 API——索引开关')
const settingsRes = await httpGet(`${BASE}/api/settings`)
check('FI-07a GET /api/settings 返回 200', settingsRes.status === 200)
const settings = JSON.parse(settingsRes.body || '{}')
check('FI-07b settings 含 indexing 字段', typeof settings.indexing === 'boolean')

// 先禁用索引
const disableRes = await httpPut(`${BASE}/api/settings`, { indexing: false })
check('FI-07c PUT /api/settings {indexing:false} 返回 200', disableRes.status === 200)
const disabledSettings = JSON.parse(disableRes.body || '{}')
check('FI-07d 禁用后 indexing=false', disabledSettings.indexing === false)

// 验证持久化
const settingsAfterDisable = await httpGet(`${BASE}/api/settings`)
const afterDisable = JSON.parse(settingsAfterDisable.body || '{}')
check('FI-07e 禁用后 GET 确认 indexing=false', afterDisable.indexing === false)

// ---- FI-01: 索引禁用模式——打开项目不启动扫描 ----
console.log('\n[FI-01] 索引禁用模式——打开项目')
const openRes = await httpPost(`${BASE}/api/projects`, { path: repoPath })
const project = JSON.parse(openRes.body || '{}')
const projectId = project.id
check('FI-01a 打开项目成功', !!projectId)

// 索引禁用时不应有索引进度（done=true, total=0）
const progressRes = await httpGet(`${BASE}/api/indexing/progress?project_id=${projectId}`)
check('FI-01b GET /api/indexing/progress 返回 200', progressRes.status === 200)
const progress = JSON.parse(progressRes.body || '{}')
check('FI-01c 索引禁用时 progress.done=true', progress.done === true)

// ---- FI-02: 索引禁用时 VFS REST 端点可用 ----
console.log('\n[FI-02] 索引禁用时 VFS REST 端点可用')
const treeRes = await httpGet(`${BASE}/api/vfs/${projectId}/tree`)
check('FI-02a GET /api/vfs/:id/tree 返回 200', treeRes.status === 200)
const treeData = JSON.parse(treeRes.body || '{}')
const entries = treeData.entries || []
check('FI-02b tree 含 README.md', entries.some((e) => e.name === 'README.md'))
check('FI-02c tree 含 src（目录）', entries.some((e) => e.name === 'src' && e.is_dir))

const fileRes = await httpGet(`${BASE}/api/vfs/${projectId}/file?path=${encodeURIComponent('README.md')}`)
check('FI-02d GET /api/vfs/:id/file 返回 200', fileRes.status === 200)
const fileData = JSON.parse(fileRes.body || '{}')
check('FI-02e file 内容含 hello indexing', (fileData.content || '').includes('hello indexing'))
check('FI-02f file encoding=text', fileData.encoding === 'text')

const refreshRes = await httpPost(`${BASE}/api/vfs/${projectId}/refresh`)
check('FI-02g POST /api/vfs/:id/refresh 返回 200', refreshRes.status === 200)
const refreshData = JSON.parse(refreshRes.body || '{}')
check('FI-02h refresh 返回 refreshed=true', refreshData.refreshed === true)

// ---- FI-05: VFS REST 端点路径遍历防护 ----
console.log('\n[FI-05] VFS REST 端点路径遍历防护')
const travRes = await httpGet(`${BASE}/api/vfs/${projectId}/file?path=${encodeURIComponent('../../etc/passwd')}`)
check('FI-05a 路径遍历返回 400', travRes.status === 400)

const notFoundRes = await httpGet(`${BASE}/api/vfs/unknown-project-id/tree`)
check('FI-05b 未打开 project_id 返回 404', notFoundRes.status === 404)

// ---- FI-06: 文件名搜索始终可用 ----
console.log('\n[FI-06] 文件名搜索始终可用')
const filenameSearchRes = await httpGet(`${BASE}/api/search/filename?project_id=${projectId}&q=main`)
check('FI-06a GET /api/search/filename 返回 200', filenameSearchRes.status === 200)
const filenameResults = JSON.parse(filenameSearchRes.body || '{}')
const filenameItems = filenameResults.results || []
check('FI-06b 文件名搜索返回 src/main.rs', filenameItems.some((r) => r.path && r.path.includes('main.rs')))

// 模糊匹配
const fuzzyRes = await httpGet(`${BASE}/api/search/filename?project_id=${projectId}&q=READ`)
check('FI-06c 模糊匹配 README.md', fuzzyRes.status === 200)
const fuzzyResults = JSON.parse(fuzzyRes.body || '{}')
check('FI-06d 模糊匹配返回 README.md', (fuzzyResults.results || []).some((r) => r.name && r.name.includes('README')))

// ---- 恢复索引启用 ----
console.log('\n[恢复] 重新启用索引')
const enableRes = await httpPut(`${BASE}/api/settings`, { indexing: true })
check('恢复索引启用返回 200', enableRes.status === 200)

// ---- 清理 ----
// 关闭项目（DELETE 方法）——停止 VFS watcher 释放文件句柄，否则 Windows 上 rmSync EPERM
await fetch(`${BASE}/api/projects/${projectId}`, {
  method: 'DELETE',
  headers: { [CSRF_HEADER]: csrfToken },
}).catch(() => {})
await new Promise((r) => setTimeout(r, 500)) // 等待 watcher 完全停止
rmSync(repoPath, { recursive: true, force: true })

// ---- 汇总 ----
console.log(`\n==== 文件索引 E2E 测试结果 ====`)
console.log(`通过: ${passed}, 失败: ${failed}`)
if (failures.length > 0) {
  console.log('\n失败项:')
  failures.forEach((f) => console.log(`  - ${f}`))
  process.exit(1)
} else {
  console.log('全部通过 ✓')
}
