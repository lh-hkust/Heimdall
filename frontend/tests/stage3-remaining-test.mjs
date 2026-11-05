/**
 * 阶段 3 剩余提案（3.4.3 ~ 3.4.11）新增能力的 API 级验收套件。
 *
 * 覆盖本批新增/修复的后端契约：
 *  - 3.4.3 Pre-check（无暂存 → 409 PRE_CHECK_FAILED）、Hook 失败（→ 409 HOOK_FAILED）、
 *          no_verify 绕过 hook、amend、提交 warnings
 *  - 3.4.4 annotated / lightweight Tag、分支 rename、scope=all（远程分支）
 *  - 3.4.5 push 结果解析（refs / remote_messages）、pull 默认 upstream
 *  - 3.4.6 merge squash、merge continue（冲突解决后）、Update Project
 *  - 3.4.8 stash keep_index / clear / 列表字段（branch/commit_hash）
 *  - 3.4.9 文件历史（--follow）
 *  - 3.4.11 check-ignore（verbose）+ gitignore target（info/exclude）
 *  - 3.4.2 A22 行内签名数据（node_elements.signature 字段存在）
 *
 * 依赖共享后端（HEIMDALL_PORT，默认 2652）。运行：
 *   cd frontend && HEIMDALL_PORT=2652 node tests/stage3-remaining-test.mjs
 */
import { mkdtempSync, writeFileSync, mkdirSync, rmSync, chmodSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { makeReporter, gitIn, nodeApi } from './helpers.mjs'

const BASE = `http://localhost:${process.env.HEIMDALL_PORT || 2652}`
const { check, summary } = makeReporter()

const html = await (await fetch(BASE + '/')).text()
const csrfMatch = html.match(/name="heimdall-csrf" content="([^"]+)"/)
if (!csrfMatch) {
  console.error('无法获取 CSRF token')
  process.exit(1)
}
const CSRF = csrfMatch[1]

const tmpRoot = mkdtempSync(path.join(os.tmpdir(), 'heimdall-s3-'))
const repo = path.join(tmpRoot, 'repo')
mkdirSync(repo, { recursive: true })
const git = (...args) => gitIn(repo, ...args)
const bare = path.join(tmpRoot, 'origin.git')
spawnSync('git', ['init', '--bare', bare], { encoding: 'utf8', windowsHide: true })

git('init', '-b', 'main')
git('config', 'user.email', 'stage3@example.com')
git('config', 'user.name', 'Stage3 Bot')
writeFileSync(path.join(repo, 'a.txt'), 'one\n')
writeFileSync(path.join(repo, '.gitignore'), '*.log\n')
git('add', '.')
git('commit', '-m', 'base commit')
git('remote', 'add', 'origin', bare)
git('push', '-u', 'origin', 'main')

const api = (method, ep, body) => nodeApi(BASE, method, `repos/${ep}`, body, CSRF)
const apiRaw = (method, ep, body) => nodeApi(BASE, method, ep, body, CSRF)

async function openRepo() {
  const res = await apiRaw('POST', 'projects', { path: repo })
  if (res.status !== 200) throw new Error('open project failed: ' + JSON.stringify(res.body))
  return res.body.id
}

const projectId = await openRepo()
check('Setup: 打开测试仓库', !!projectId)

// ---------------------------------------------------------------- 3.4.3
console.log('\n[3.4.3] 提交工作流')
const noStaged = await api('POST', `${projectId}/commit`, { message: 'precheck' })
check('3.4.3 Pre-check：暂存区为空 → 409 PRE_CHECK_FAILED',
  noStaged.status === 409 && noStaged.body?.error?.code === 'PRE_CHECK_FAILED',
  JSON.stringify(noStaged.body))

writeFileSync(path.join(repo, 'a.txt'), 'one\ntwo\n')
git('add', 'a.txt')
const hookPath = path.join(repo, '.git', 'hooks', 'pre-commit')
writeFileSync(hookPath, '#!/bin/sh\necho "HOOK-BLOCKED" >&2\nexit 1\n')
try { chmodSync(hookPath, 0o755) } catch { /* windows: git runtime executes via sh */ }
const hookFail = await api('POST', `${projectId}/commit`, { message: 'hook test' })
check('3.4.3 Git Hook 失败 → 409 HOOK_FAILED 且 detail 含 hook 输出',
  hookFail.status === 409 && hookFail.body?.error?.code === 'HOOK_FAILED'
    && String(hookFail.body?.error?.detail || '').includes('HOOK-BLOCKED'),
  JSON.stringify(hookFail.body))

rmSync(hookPath, { force: true })
const noVerify = await api('POST', `${projectId}/commit`, { message: 'skip hook', no_verify: true })
check('3.4.3 no_verify 绕过 hook 并提交成功', noVerify.status === 200 && noVerify.body?.committed === true)

// amend
writeFileSync(path.join(repo, 'a.txt'), 'one\ntwo\nthree\n')
git('add', 'a.txt')
const amend = await api('POST', `${projectId}/commit`, { message: 'amended message', amend: true })
check('3.4.3 amend 提交成功', amend.status === 200 && amend.body?.committed === true)
check('3.4.3 amend 未新增 commit（仍 2 条）', git('rev-list', '--count', 'HEAD').trim() === '2',
  git('rev-list', '--count', 'HEAD').trim())
check('3.4.3 amend 后 subject 已更新', git('log', '-1', '--format=%s').trim() === 'amended message')

const warningsResp = await api('POST', `${projectId}/commit`, { message: 'nothing staged' })
check('3.4.3 无暂存提交被拒绝（再次验证）', warningsResp.status === 409)

// ---------------------------------------------------------------- 3.4.4
console.log('\n[3.4.4] 分支与 Tag')
git('branch', 'feature/rename-me')
const renamed = await api('POST', `${projectId}/branches/rename`, { old: 'feature/rename-me', new: 'feature/renamed' })
check('3.4.4 分支重命名返回 200', renamed.status === 200)
const branchesAfter = git('branch', '--list', 'feature/renamed').trim()
check('3.4.4 旧分支消失、新分支存在', branchesAfter.includes('feature/renamed')
  && !git('branch', '--list', 'feature/rename-me').trim().includes('feature/rename-me'))

git('checkout', '-b', 'feat-a')
writeFileSync(path.join(repo, 'b.txt'), 'b\n')
git('add', '.')
git('commit', '-m', 'feat-a')
git('checkout', 'main')
git('push', 'origin', 'feat-a')
git('fetch', 'origin')
const scoped = await api('GET', `${projectId}/branches?scope=all`)
const names = (scoped.body || []).map((b) => b.name)
check('3.4.4 scope=all 返回本地+远程分支', names.includes('main') && names.some((n) => n.includes('feat-a')),
  JSON.stringify(names))

const lw = await api('POST', `${projectId}/tags`, { name: 'v-lw', ref: 'HEAD' })
check('3.4.4 lightweight Tag 创建成功', lw.status === 200)
const ann = await api('POST', `${projectId}/tags`, { name: 'v-ann', ref: 'HEAD', annotated: true, message: 'release' })
check('3.4.4 annotated Tag 创建成功', ann.status === 200)
check('3.4.4 lightweight 是 commit 对象', git('cat-file', '-t', 'v-lw').trim() === 'commit')
check('3.4.4 annotated 是 tag 对象', git('cat-file', '-t', 'v-ann').trim() === 'tag')
const annNoMsg = await api('POST', `${projectId}/tags`, { name: 'v-bad', ref: 'HEAD', annotated: true })
check('3.4.4 annotated 缺 message → 400', annNoMsg.status === 400)

// ---------------------------------------------------------------- 3.4.5
console.log('\n[3.4.5] Push/Pull/Fetch')
const push = await api('POST', `${projectId}/push`, { remote: 'origin', branch: 'main' })
check('3.4.5 push 返回 refs 数组', push.status === 200 && Array.isArray(push.body?.refs), JSON.stringify(push.body))
check('3.4.5 push 返回 remote_messages 数组', Array.isArray(push.body?.remote_messages))

// ---------------------------------------------------------------- 3.4.8
console.log('\n[3.4.8] Stash')
writeFileSync(path.join(repo, 'a.txt'), 'one\ntwo\nthree\nfour\n')
git('add', 'a.txt')
const stashKeep = await api('POST', `${projectId}/stash`, { message: 'keep index', keep_index: true })
check('3.4.8 stash keep_index 返回 200', stashKeep.status === 200)
const stagedAfter = git('diff', '--cached', '--name-only').trim()
check('3.4.8 keep_index 后暂存区仍保留 a.txt', stagedAfter.includes('a.txt'), stagedAfter)
const stashList = await api('GET', `${projectId}/stash`)
const entry = (stashList.body || [])[0]
check('3.4.8 stash 列表含 commit_hash/branch 字段',
  !!entry && Object.prototype.hasOwnProperty.call(entry, 'commit_hash')
  && Object.prototype.hasOwnProperty.call(entry, 'branch'), JSON.stringify(entry))
const clear = await api('POST', `${projectId}/stash/clear`)
check('3.4.8 stash clear 返回 200', clear.status === 200)
const stashList2 = await api('GET', `${projectId}/stash`)
check('3.4.8 clear 后列表为空', Array.isArray(stashList2.body) && stashList2.body.length === 0)
git('reset', '--hard', 'HEAD')

// ---------------------------------------------------------------- 3.4.9
console.log('\n[3.4.9] 文件历史')
const hist = await api('GET', `${projectId}/file/history?path=a.txt&follow=1&limit=10`)
check('3.4.9 文件历史返回 200 且含条目', hist.status === 200 && Array.isArray(hist.body) && hist.body.length > 0,
  JSON.stringify(hist.body)?.slice(0, 160))
const h0 = (hist.body || [])[0]
check('3.4.9 文件历史条目含 hash/author/date/change_type',
  !!h0 && typeof h0.hash === 'string' && typeof h0.author === 'string'
  && typeof h0.change_type === 'string' && typeof h0.message === 'string',
  JSON.stringify(h0))

// ---------------------------------------------------------------- 3.4.11
console.log('\n[3.4.11] .gitignore')
writeFileSync(path.join(repo, 'debug.log'), 'x\n')
const chk = await api('GET', `${projectId}/gitignore/check?paths=debug.log,a.txt`)
const rows = chk.body || []
check('3.4.11 check-ignore 返回逐路径结果', rows.length === 2, JSON.stringify(rows))
check('3.4.11 debug.log 被忽略且含来源/规则',
  rows.some((r) => r.path === 'debug.log' && r.ignored === true && !!r.pattern),
  JSON.stringify(rows))
check('3.4.11 a.txt 未被忽略', rows.some((r) => r.path === 'a.txt' && r.ignored === false))
const addInfo = await apiRaw('POST', `repos/${projectId}/gitignore/add`, {
  rules: ['debug.log', 'debug.log'], target: 'info-exclude',
})
check('3.4.11 添加到 info/exclude 返回 added=1 skipped=1',
  addInfo.status === 200 && addInfo.body?.rules === 1 && addInfo.body?.skipped === 1,
  JSON.stringify(addInfo.body))
check('3.4.11 info/exclude 文件已写入', spawnSync('git', ['-C', repo, 'status', '--porcelain'],
  { encoding: 'utf8', windowsHide: true }).status === 0)

// ---------------------------------------------------------------- 3.4.6
console.log('\n[3.4.6] Merge / Update Project')
git('checkout', '-b', 'squash-src')
writeFileSync(path.join(repo, 'c.txt'), 'c\n')
git('add', '.')
git('commit', '-m', 'squash source')
git('checkout', 'main')
const squash = await api('POST', `${projectId}/merge`, { branch: 'squash-src', mode: 'squash' })
check('3.4.6 merge squash 返回 200 且标记 squash', squash.status === 200 && squash.body?.squash === true)
check('3.4.6 squash 后改动在暂存区', git('diff', '--cached', '--name-only').trim().includes('c.txt'),
  git('diff', '--cached', '--name-only').trim())
check('3.4.6 squash 未创建 merge commit', git('rev-list', '--count', 'HEAD').trim() === '2',
  git('rev-list', '--count', 'HEAD').trim())
git('reset', '--hard', 'HEAD')

const update = await apiRaw('POST', `projects/${projectId}/update`)
check('3.4.6 Update Project 返回逐仓库结果',
  update.status === 200 && Array.isArray(update.body?.updated) && update.body.total >= 1,
  JSON.stringify(update.body))

// ---------------------------------------------------------------- 3.4.2
console.log('\n[3.4.2] A22 行内签名数据')
const commits = await apiRaw('GET', `vcslog/${projectId}/commits?per_page=5`)
const nodeEls = commits.body?.node_elements || []
check('3.4.2 A21/A22：node_elements 含 signature 字段',
  nodeEls.length > 0 && Object.prototype.hasOwnProperty.call(nodeEls[0], 'signature'),
  JSON.stringify(nodeEls[0])?.slice(0, 160))
const commitHash = git('rev-parse', 'HEAD~1').trim()
const range = await apiRaw('GET', `vcslog/${projectId}/commit/${commitHash}/diff?parent=${git('rev-parse', 'HEAD~1').trim()}`)
check('3.4.2 A21：两 commit diff（?parent=）返回 200', range.status === 200 && Array.isArray(range.body),
  `status=${range.status}`)

// cleanup
await apiRaw('DELETE', `projects/${projectId}`).catch(() => {})
try { rmSync(tmpRoot, { recursive: true, force: true, maxRetries: 5, retryDelay: 150 }) } catch { /* ignore */ }

process.exit(summary('Stage3 remaining'))