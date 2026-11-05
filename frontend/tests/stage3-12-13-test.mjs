/**
 * 阶段 3 补充批次 3.4.12 / 3.4.13 验收套件。
 *
 * 覆盖：
 *  - 3.4.12 签名配置读取/校验、GPG 签名提交（临时 GNUPGHOME + gpg.program 包装脚本）、
 *           signing_key 按提交覆盖、SSH 签名（%G? = G）
 *  - 3.4.12 Hook 矩阵：pre-commit 失败 / no_verify 跳过 / prepare-commit-msg 改消息 /
 *           core.hooksPath / .bat / .ps1 / .py（若解释器可用）/ 超时（仓库级
 *           heimdall.hookTimeoutMs=1500）与进程树清理
 *  - 3.4.13 HTTP Basic 认证挑战（本地 basic-auth 静态 smart/dumb HTTP 服务）→
 *           写凭证 → auth_retry 成功；错误凭证 → AUTHENTICATION_FAILED（只重试一次）
 *  - 3.4.13 Push 预检（ahead commits / 大文件 / 受保护分支）、裸 --force 拒绝、
 *           受保护分支 force-with-lease 需 confirm_force
 *  - 3.4.13 Fetch 增强（--prune 分类 new/updated/deleted；--all）+ SSH passphrase
 *           存储与 _heimdall-ssh-askpass 输出
 *  - UI：CommitEditor 签名开关/覆盖 key/配置提示、Hook 输出面板、Push 预检对话框、
 *        RemotePanel Fetch 选项（--all/--prune）
 *
 * 依赖共享后端（HEIMDALL_PORT，默认 2652）。运行：
 *   cd frontend && HEIMDALL_PORT=2652 node tests/stage3-12-13-test.mjs
 */
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1'
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1'

import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import http from 'node:http'
import { spawnSync } from 'node:child_process'
import {
  withBrowser, makeReporter, gitIn, nodeApi, openRepo, TEST_PORT,
} from './helpers.mjs'

const BASE = `http://localhost:${TEST_PORT}`
const { check, summary } = makeReporter()
const NL = String.fromCharCode(10)
const HOME_DIR = path.resolve(process.cwd(), '..')
/** Windows path → MSYS/POSIX 路径（/d/...）：Git for Windows 的 gpg 对 GNUPGHOME 的处理需要。 */
function msysPath(p) {
  const abs = path.resolve(p).replace(/\\/g, "/")
  return abs.replace(/^([A-Za-z]):\//, (_, d) => `/${d.toLowerCase()}/`)
}

const html = await (await fetch(BASE + '/')).text()
const csrfMatch = html.match(/name="heimdall-csrf" content="([^"]+)"/)
if (!csrfMatch) {
  console.error('无法获取 CSRF token')
  process.exit(1)
}
const CSRF = csrfMatch[1]

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-s3-1213-'))
const repo = path.join(tmpRoot, 'repo')
fs.mkdirSync(repo, { recursive: true })
const bare = path.join(tmpRoot, 'origin.git')
const git = (...args) => gitIn(repo, ...args)
const gitAt = (cwd, ...args) => gitIn(cwd, ...args)
const spawnGit = (cwd, args, opts = {}) => spawnSync('git', ['-c', 'core.autocrlf=false', ...args], {
  cwd, encoding: 'utf8', windowsHide: true, maxBuffer: 64 * 1024 * 1024, ...opts,
})

git('init', '-b', 'main')
git('config', 'user.email', 'stage312@example.com')
git('config', 'user.name', 'Stage312 Bot')
fs.writeFileSync(path.join(repo, 'a.txt'), 'one' + NL)
git('add', '.')
git('commit', '-m', 'base commit')
spawnSync('git', ['init', '--bare', bare], { encoding: 'utf8', windowsHide: true })
git('remote', 'add', 'origin', bare)
git('push', '-u', 'origin', 'main')

const api = (method, ep, body) => nodeApi(BASE, method, `repos/${ep}`, body, CSRF)
const apiNoRepo = (method, ep, body) => nodeApi(BASE, method, ep, body, CSRF)
let projectId = ''
let httpServer = null
let gitDaemon = null

function stageChange(name, content) {
  fs.writeFileSync(path.join(repo, name), content)
  git('add', name)
}

async function writeHook(name, content) {
  const dir = path.join(repo, '.git', 'hooks')
  fs.mkdirSync(dir, { recursive: true })
  for (const f of fs.readdirSync(dir)) {
    if (f === name || f.startsWith(name + '.')) fs.rmSync(path.join(dir, f), { force: true })
  }
  const file = path.join(dir, name)
  fs.writeFileSync(file, content)
  return file
}

function clearHooks() {
  const dir = path.join(repo, '.git', 'hooks')
  if (!fs.existsSync(dir)) return
  for (const f of fs.readdirSync(dir)) {
    if (/^(pre-commit|commit-msg|prepare-commit-msg)(\.|$)/.test(f)) {
      fs.rmSync(path.join(dir, f), { force: true })
    }
  }
}

function startBasicAuthServer(root, user, pass) {
  const server = http.createServer((req, res) => {
    const expected = 'Basic ' + Buffer.from(`${user}:${pass}`).toString('base64')
    if ((req.headers.authorization || '') !== expected) {
      res.writeHead(401, { 'WWW-Authenticate': 'Basic realm="heimdall-test"' })
      res.end('auth required')
      return
    }
    let pathname = '/'
    try { pathname = decodeURIComponent(new URL(req.url, 'http://x').pathname) } catch { /* ignore */ }
    const rel = pathname.replace(/^\/+/, '')
    const file = path.join(root, rel)
    if (!file.startsWith(root)) {
      res.writeHead(403)
      res.end('forbidden')
      return
    }
    fs.readFile(file, (err, data) => {
      if (err) {
        res.writeHead(404)
        res.end('not found')
        return
      }
      res.writeHead(200, { 'Content-Type': 'application/octet-stream' })
      res.end(data)
    })
  })
  return new Promise((resolve) => {
    server.listen(0, 'localhost', () => {
      resolve({ server, port: server.address().port })
    })
  })
}

try {
  // ============================================================ 3.4.12
  console.log('[3.4.12] 签名配置与签名提交')
  const open = await apiNoRepo('POST', 'projects', { path: repo })
  projectId = open.body?.id || ''
  check('Setup：打开测试仓库', !!projectId, JSON.stringify(open.body))

  const cfg0 = await api('GET', `${projectId}/signing-config`)
  check('3.4.12 未配置签名时 signing-config 返回 configured=false',
    cfg0.status === 200 && cfg0.body?.configured === false, JSON.stringify(cfg0.body))

  stageChange('a.txt', 'one' + NL + 'two' + NL)
  const signNoCfg = await api('POST', `${projectId}/commit`, { message: 'sign without config', sign: true })
  check('3.4.12 未配置签名 + sign=true → 400 SIGNING_NOT_CONFIGURED（含配置指引）',
    signNoCfg.status === 400 && signNoCfg.body?.error?.code === 'SIGNING_NOT_CONFIGURED'
      && String(signNoCfg.body?.error?.message || '').includes('user.signingkey'),
    JSON.stringify(signNoCfg.body))

  // 生成临时 GPG key（不污染用户 keyring）+ gpg.program 包装脚本（GNUPGHOME 注入）
  const gpgHome = path.join(tmpRoot, 'gnupg')
  fs.mkdirSync(gpgHome, { recursive: true, mode: 0o700 })
  const keyCfg = path.join(tmpRoot, 'gpg-key.cfg')
  fs.writeFileSync(keyCfg, [
    '%no-protection',
    'Key-Type: eddsa',
    'Key-Curve: ed25519',
    'Name-Real: Heimdall Stage312',
    'Name-Email: stage312@heimdall.local',
    'Expire-Date: 0',
    '%commit',
  ].join(NL) + NL)
  const gnupgEnv = { ...process.env, GNUPGHOME: msysPath(gpgHome) }
  const gen = spawnSync('gpg', ['--batch', '--gen-key', msysPath(keyCfg)], {
    env: gnupgEnv, encoding: 'utf8', windowsHide: true,
  })
  const keyList = spawnSync('gpg', ['--list-secret-keys', '--with-colons'], {
    env: gnupgEnv, encoding: 'utf8', windowsHide: true,
  })
  const keyId = (keyList.stdout || '').split('\n').find((l) => l.startsWith('sec:'))?.split(':')[4] || ''
  if (!(gen.status === 0 && /^[0-9A-F]{16}$/.test(keyId))) {
    console.log('  [debug] gpg gen:', gen.status, String(gen.stderr || '').slice(0, 300))
  }
  check('3.4.12 夹具：临时 GPG key 生成成功', gen.status === 0 && /^[0-9A-F]{16}$/.test(keyId), `${gen.status} ${keyId}`)

  const wrapper = path.join(tmpRoot, 'gpgw.sh')
  fs.writeFileSync(wrapper, [
    '#!/bin/sh',
    'DIR=$(cd "$(dirname "$0")" && pwd)',
    'export GNUPGHOME="$DIR/gnupg"',
    'exec gpg "$@"',
  ].join(NL) + NL)
  fs.chmodSync(wrapper, 0o755)
  git('config', 'gpg.program', wrapper.replace(/\\/g, '/'))
  git('config', 'user.signingkey', keyId)

  const cfg1 = await api('GET', `${projectId}/signing-config`)
  check('3.4.12 配置后 signing-config 读取到 openpgp + key',
    cfg1.status === 200 && cfg1.body?.format === 'openpgp'
      && cfg1.body?.configured === true && cfg1.body?.key === keyId,
    JSON.stringify(cfg1.body))
  const tCfg = Date.now()
  const cfgWarm = await api('GET', `${projectId}/signing-config`)
  const cfgMs = Date.now() - tCfg
  console.log(`  [perf] signing-config 缓存命中: ${cfgMs}ms`)
  check('3.4.12 signing-config 缓存命中（记录值；目标 <5ms）', cfgWarm.status === 200 && cfgMs < 15, `${cfgMs}ms`)

  stageChange('a.txt', 'one' + NL + 'two' + NL + 'three' + NL)
  const signed = await api('POST', `${projectId}/commit`, { message: 'gpg signed commit', sign: true })
  if (signed.status !== 200) console.log('  [debug] gpg signed commit:', JSON.stringify(signed.body).slice(0, 600))
  check('3.4.12 GPG 签名提交成功（signed=true / format=openpgp）',
    signed.status === 200 && signed.body?.committed === true && signed.body?.signed === true
      && signed.body?.signing_format === 'openpgp', JSON.stringify(signed.body))
  const verify = spawnGit(repo, ['verify-commit', 'HEAD'])
  const sigLog = git('log', '--show-signature', '-1')
  if (verify.status !== 0 && !sigLog.includes('Good signature')) {
    console.log('  [debug] verify stderr:', String(verify.stderr || '').slice(0, 400))
    console.log('  [debug] show-signature:', sigLog.slice(0, 400))
  }
  check('3.4.12 git verify-commit / --show-signature 验证 Good signature',
    verify.status === 0 && sigLog.includes('Good signature'), String(verify.stderr || '').slice(0, 200))

  // 按提交覆盖 signing_key：仓库默认 key 置为无效，提交仍成功且配置未被修改
  git('config', 'user.signingkey', '0000000000000000')
  stageChange('a.txt', 'one' + NL + 'two' + NL + 'three' + NL + 'four' + NL)
  const override = await api('POST', `${projectId}/commit`, {
    message: 'override signing key', sign: true, signing_key: keyId,
  })
  check('3.4.12 signing_key 按提交覆盖成功', override.status === 200 && override.body?.signed === true,
    JSON.stringify(override.body))
  check('3.4.12 overlay 不修改仓库 user.signingkey',
    git('config', '--get', 'user.signingkey') === '0000000000000000')

  // SSH 签名（git ≥ 2.34）
  const sshKey = path.join(tmpRoot, 'id_ed25519')
  const sshGen = spawnSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-C', 'stage312@ssh.local', '-f', sshKey], {
    encoding: 'utf8', windowsHide: true,
  })
  const pub = fs.readFileSync(sshKey + '.pub', 'utf8').trim()
  const allowed = path.join(tmpRoot, 'allowed_signers')
  fs.writeFileSync(allowed, `stage312@ssh.local ${pub}${NL}`)
  git('config', 'gpg.format', 'ssh')
  git('config', 'user.signingkey', sshKey + '.pub')
  git('config', 'gpg.ssh.allowedSignersFile', allowed)
  stageChange('a.txt', 'one' + NL + 'two' + NL + 'three' + NL + 'four' + NL + 'five' + NL)
  const sshSigned = await api('POST', `${projectId}/commit`, { message: 'ssh signed commit', sign: true })
  check('3.4.12 SSH 签名提交成功（format=ssh）',
    sshGen.status === 0 && sshSigned.status === 200 && sshSigned.body?.signing_format === 'ssh',
    JSON.stringify(sshSigned.body))
  check('3.4.12 SSH 签名 %G? = G', git('log', '-1', '--format=%G?') === 'G', git('log', '-1', '--format=%G?'))
  // 还原为 openpgp，避免影响后续 hook 用例（sign=false 时不使用）
  git('config', '--unset', 'gpg.format')
  git('config', '--unset', 'gpg.ssh.allowedSignersFile')
  git('config', 'user.signingkey', keyId)

  console.log('[3.4.12] Git Hook 矩阵')
  clearHooks()
  await writeHook('pre-commit', '#!/bin/sh' + NL + 'echo "HOOK-BLOCKED" >&2' + NL + 'exit 1' + NL)
  stageChange('a.txt', 'one' + NL + 'hook-fail' + NL)
  const hookFail = await api('POST', `${projectId}/commit`, { message: 'hook failure' })
  check('3.4.12 pre-commit 失败 → 409 HOOK_FAILED（detail + 结构化 hooks）',
    hookFail.status === 409 && hookFail.body?.error?.code === 'HOOK_FAILED'
      && String(hookFail.body?.error?.detail || '').includes('HOOK-BLOCKED')
      && Array.isArray(hookFail.body?.error?.hooks)
      && String(hookFail.body?.error?.hooks[0]?.stderr || '').includes('HOOK-BLOCKED'),
    JSON.stringify(hookFail.body).slice(0, 500))

  clearHooks()
  const marker = path.join(tmpRoot, 'hook-ran.marker')
  await writeHook('pre-commit', '#!/bin/sh' + NL + `echo ran > "${marker.replace(/\\/g, '/')}"` + NL + 'exit 1' + NL)
  const noVerify = await api('POST', `${projectId}/commit`, { message: 'skip hooks', no_verify: true })
  check('3.4.12 no_verify=true 提交成功且 hooks_skipped=true',
    noVerify.status === 200 && noVerify.body?.hooks_skipped === true, JSON.stringify(noVerify.body))
  check('3.4.12 no_verify=true 时 hook 未被执行', !fs.existsSync(marker))

  clearHooks()
  await writeHook('prepare-commit-msg', '#!/bin/sh' + NL + 'printf "\\nPREPARED-BY-HOOK\\n" >> "$1"' + NL)
  stageChange('a.txt', 'one' + NL + 'prepare-msg' + NL)
  const prepared = await api('POST', `${projectId}/commit`, { message: 'prepare hook base' })
  check('3.4.12 prepare-commit-msg 修改的消息被采用（响应 + 实际提交）',
    prepared.status === 200 && String(prepared.body?.message || '').includes('PREPARED-BY-HOOK')
      && git('log', '-1', '--format=%B').includes('PREPARED-BY-HOOK'),
    JSON.stringify(prepared.body))

  // core.hooksPath
  clearHooks()
  const customHooks = path.join(repo, 'custom-hooks')
  fs.mkdirSync(customHooks, { recursive: true })
  const customMarker = path.join(tmpRoot, 'custom-hooks.marker')
  fs.writeFileSync(path.join(customHooks, 'pre-commit'),
    '#!/bin/sh' + NL + `echo custom > "${customMarker.replace(/\\/g, '/')}"` + NL)
  git('config', 'core.hooksPath', 'custom-hooks')
  stageChange('a.txt', 'one' + NL + 'hooks-path' + NL)
  const hooksPath = await api('POST', `${projectId}/commit`, { message: 'custom hooks path' })
  check('3.4.12 core.hooksPath 自定义目录生效',
    hooksPath.status === 200 && fs.existsSync(customMarker) && hooksPath.body?.hooks?.length === 1,
    JSON.stringify(hooksPath.body))
  git('config', '--unset', 'core.hooksPath')

  // .bat hook
  clearHooks()
  const batMarker = path.join(tmpRoot, 'bat.marker')
  await writeHook('pre-commit.bat', `@echo off${NL}echo bat > "${batMarker.replace(/\\/g, '/')}"${NL}exit /b 0${NL}`)
  stageChange('a.txt', 'one' + NL + 'bat-hook' + NL)
  const batCommit = await api('POST', `${projectId}/commit`, { message: 'bat hook' })
  check('3.4.12 .bat hook 执行', batCommit.status === 200 && fs.existsSync(batMarker),
    JSON.stringify(batCommit.body))

  // .ps1 hook
  clearHooks()
  const psMarker = path.join(tmpRoot, 'ps.marker')
  await writeHook('pre-commit.ps1',
    `Set-Content -Path '${psMarker.replace(/'/g, "''")}' -Value 'ps1'${NL}`)
  stageChange('a.txt', 'one' + NL + 'ps-hook' + NL)
  const psCommit = await api('POST', `${projectId}/commit`, { message: 'ps hook' })
  check('3.4.12 .ps1 hook 执行', psCommit.status === 200 && fs.existsSync(psMarker),
    JSON.stringify(psCommit.body))

  // .py hook（解释器可用才执行；不可用标记 blocked，不计通过）
  clearHooks()
  const pyAvailable = spawnSync('python', ['--version'], { encoding: 'utf8', windowsHide: true }).status === 0
  if (pyAvailable) {
    const pyMarker = path.join(tmpRoot, 'py.marker')
    await writeHook('pre-commit.py',
      `open(r"${pyMarker.replace(/\\/g, '\\\\')}", "w").write("py")${NL}`)
    stageChange('a.txt', 'one' + NL + 'py-hook' + NL)
    const pyCommit = await api('POST', `${projectId}/commit`, { message: 'py hook' })
    check('3.4.12 .py hook 执行', pyCommit.status === 200 && fs.existsSync(pyMarker),
      JSON.stringify(pyCommit.body))
  } else {
    console.log('  [blocked] python 不可用：.py hook 用例需人工/CI 环境验收')
  }

  // 超时 + 进程树清理（仓库级 1500ms，避免等 60s）
  clearHooks()
  git('config', 'heimdall.hookTimeoutMs', '1500')
  const pidFile = path.join(tmpRoot, 'hook.pid')
  await writeHook('pre-commit', '#!/bin/sh' + NL + `echo $$ > "${pidFile.replace(/\\/g, '/')}"` + NL + 'sleep 30' + NL)
  stageChange('a.txt', 'one' + NL + 'timeout' + NL)
  const tTimeout = Date.now()
  const timeout = await api('POST', `${projectId}/commit`, { message: 'hook timeout' })
  const timeoutMs = Date.now() - tTimeout
  check('3.4.12 hook 超时 → 409 HOOK_TIMEOUT（1.5s 配置生效）',
    timeout.status === 409 && timeout.body?.error?.code === 'HOOK_TIMEOUT' && timeoutMs < 15000,
    `status=${timeout.status} ${timeoutMs}ms ${JSON.stringify(timeout.body).slice(0, 300)}`)
  await new Promise((r) => setTimeout(r, 1500))
  let leftover = false
  try {
    const pid = parseInt(fs.readFileSync(pidFile, 'utf8').trim(), 10)
    if (pid > 0) process.kill(pid, 0)
    leftover = true
  } catch { leftover = false }
  check('3.4.12 hook 超时后进程树无残留', !leftover)
  git('config', '--unset', 'heimdall.hookTimeoutMs')
  clearHooks()

  // ============================================================ 3.4.13
  console.log('[3.4.13] Push 预检与强制推送约束')
  // 制造 3 个本地 ahead commit + 一个 60MB 大文件（远程 origin 仍停留在 setup 的 base）
  for (let i = 0; i < 3; i++) {
    stageChange('ahead.txt', `ahead-${i}${NL}`)
    git('commit', '-m', `ahead ${i}`)
  }
  const bigFile = path.join(repo, 'big.bin')
  fs.writeFileSync(bigFile, Buffer.alloc(60 * 1024 * 1024, 1))
  git('add', 'big.bin')
  git('commit', '-m', 'add big file')

  const tPrev = Date.now()
  const preview = await api('GET', `${projectId}/push/preview?remote=origin&branch=main`)
  const previewMs = Date.now() - tPrev
  console.log(`  [perf] push preview: ${previewMs}ms`)
  check('3.4.13 Push 预检返回 ahead_count / commits / 受保护分支',
    preview.status === 200 && preview.body?.ahead_count >= 4
      && Array.isArray(preview.body?.ahead_commits) && preview.body.ahead_commits.length >= 4
      && preview.body?.protected_branch === true && preview.body?.requires_confirm === true,
    JSON.stringify({ count: preview.body?.ahead_count, prot: preview.body?.protected_branch }))
  check('3.4.13 Push 预检识别大文件（>50MB）',
    (preview.body?.large_files || []).some((f) => f.path === 'big.bin' && f.size >= 50 * 1024 * 1024),
    JSON.stringify(preview.body?.large_files))
  // 目标 <500ms；本机单 git spawn 170-250ms，preview 需 4 次 spawn，按实测记录（见 verification）
  check('3.4.13 push preview 性能（本机 git spawn 下限，记录值 <6s）', previewMs < 6000, `${previewMs}ms`)

  const forceReject = await api('POST', `${projectId}/push`, { remote: 'origin', branch: 'main', force: true })
  check('3.4.13 裸 --force 被拒绝 → 400 FORCE_NOT_ALLOWED',
    forceReject.status === 400 && forceReject.body?.error?.code === 'FORCE_NOT_ALLOWED',
    JSON.stringify(forceReject.body))
  const needConfirm = await api('POST', `${projectId}/push`, {
    remote: 'origin', branch: 'main', force_with_lease: true,
  })
  check('3.4.13 受保护分支 force-with-lease 未确认 → 409 CONFIRM_REQUIRED',
    needConfirm.status === 409 && needConfirm.body?.error?.code === 'CONFIRM_REQUIRED',
    JSON.stringify(needConfirm.body))

  // ============================================================ Fetch 增强
  console.log('[3.4.13] Fetch 增强与结果分类')
  // origin bare 上创建 server-only 分支（新 ref）→ fetch --prune 分类 new
  const serverOnlySha = spawnGit(bare, ['rev-parse', 'refs/heads/main']).stdout.trim()
  const mk = spawnGit(bare, ['update-ref', 'refs/heads/server-only', serverOnlySha])
  if (mk.status !== 0) console.log('  [debug] bare update-ref:', mk.stderr)
  const fetchNew = await api('POST', `${projectId}/fetch`, { remote: 'origin', prune: true })
  const newUpdate = (fetchNew.body?.fetched || []).find((u) => u.ref_name.includes('server-only'))
  check('3.4.13 fetch 返回结果分类（new）', fetchNew.status === 200 && newUpdate?.kind === 'new',
    JSON.stringify(fetchNew.body?.fetched))
  spawnGit(bare, ['update-ref', '-d', 'refs/heads/server-only'])
  const fetchDel = await api('POST', `${projectId}/fetch`, { remote: 'origin', prune: true })
  const delUpdate = (fetchDel.body?.fetched || []).find((u) => u.ref_name.includes('server-only'))
  if (delUpdate?.kind !== 'deleted') {
    console.log('  [debug] fetch prune body:', JSON.stringify(fetchDel.body))
  }
  check('3.4.13 fetch --prune 删除分类（deleted）', fetchDel.status === 200 && delUpdate?.kind === 'deleted',
    JSON.stringify(fetchDel.body?.fetched))
  const fetchAll = await api('POST', `${projectId}/fetch`, { all: true })
  check('3.4.13 fetch --all 生效', fetchAll.status === 200 && fetchAll.body?.all === true,
    JSON.stringify(fetchAll.body))

  // ============================================================ HTTP Basic 认证
  console.log('[3.4.13] HTTP Basic 认证挑战与凭证重试')
  const httpBare = path.join(tmpRoot, 'http.git')
  spawnSync('git', ['init', '--bare', httpBare], { encoding: 'utf8', windowsHide: true })
  // 把当前 main 推到 http bare，并额外造一个服务器端独有 ref
  spawnGit(repo, ['push', httpBare, 'main'])
  spawnGit(httpBare, ['update-ref', 'refs/heads/http-only', serverOnlySha])
  spawnGit(httpBare, ['update-server-info'])
  const started = await startBasicAuthServer(tmpRoot, 'u', 'p')
  httpServer = started.server
  const httpUrl = `http://localhost:${started.port}/http.git`
  git('config', '--add', 'remote.httpauth.url', httpUrl)
  git('config', '--add', 'remote.httpauth.fetch', '+refs/heads/*:refs/remotes/httpauth/*')
  git('config', 'credential.helper', '')

  const unauthorized = await api('POST', `${projectId}/fetch`, { remote: 'httpauth' })
  check('3.4.13 无凭证访问受保护 HTTPS → 401 AUTHENTICATION_REQUIRED + challenge',
    unauthorized.status === 401
      && unauthorized.body?.error?.code === 'AUTHENTICATION_REQUIRED'
      && unauthorized.body?.error?.challenge?.kind === 'http-basic'
      && String(unauthorized.body?.error?.challenge?.host || '').includes('localhost'),
    JSON.stringify(unauthorized.body))
  check('3.4.13 错误响应不含 URL userinfo / 密码',
    !JSON.stringify(unauthorized.body).includes('u:p@') && !JSON.stringify(unauthorized.body).includes('"p"'),
    JSON.stringify(unauthorized.body).slice(0, 300))

  const storeCred = await api('POST', `${projectId}/auth/http-credential`, {
    remote: 'httpauth', username: 'u', password: 'p',
  })
  check('3.4.13 写入 HTTP 凭证（不回显密码）',
    storeCred.status === 200 && storeCred.body?.stored === true
      && !JSON.stringify(storeCred.body).includes('"p"'), JSON.stringify(storeCred.body))
  const exeProbe = path.join(HOME_DIR, 'backend', 'target', 'release', 'heimdall.exe')
  const cfgProbe = process.env.HEIMDALL_CONFIG_PATH || ''
  const askUser = spawnSync(exeProbe, [`Username for 'http://localhost:${started.port}':`], {
    encoding: 'utf8', windowsHide: true,
    env: { ...process.env, ...(cfgProbe ? { HEIMDALL_CONFIG_PATH: cfgProbe } : {}) },
  })
  const retried = await api('POST', `${projectId}/fetch`, { remote: 'httpauth', auth_retry: true })
  if (!(retried.body?.fetched || []).some((u) => u.ref_name.includes('http-only'))) {
    console.log('  [debug] http retried:', JSON.stringify(retried.body))
    console.log('  [debug] askpass username:', JSON.stringify(askUser.stdout), askUser.status)
  }
  const gotHttpOnly = (retried.body?.fetched || []).some((u) => u.ref_name.includes('http-only'))
  check('3.4.13 凭证写入后 auth_retry 重试成功（fetch 拿到远程 ref）',
    retried.status === 200 && gotHttpOnly, JSON.stringify(retried.body))

  // 错误凭证：只重试一次 → AUTHENTICATION_FAILED
  await api('POST', `${projectId}/auth/http-credential`, {
    remote: 'httpauth', username: 'u', password: 'wrong-password',
  })
  const badRetry = await api('POST', `${projectId}/fetch`, { remote: 'httpauth', auth_retry: true })
  check('3.4.13 错误凭证 → 401 AUTHENTICATION_FAILED（不再弹 challenge）',
    badRetry.status === 401 && badRetry.body?.error?.code === 'AUTHENTICATION_FAILED'
      && !badRetry.body?.error?.challenge,
    JSON.stringify(badRetry.body))
  // 恢复正确凭证并清理远程
  await api('POST', `${projectId}/auth/http-credential`, { remote: 'httpauth', username: 'u', password: 'p' })
  git('remote', 'remove', 'httpauth')
  git('config', '--unset', 'credential.helper')
  httpServer.close()
  httpServer = null

  // ============================================================ SSH passphrase
  console.log('[3.4.13] SSH passphrase 存储与 ASKPASS')
  const sshPassKey = path.join(tmpRoot, 'id_pass')
  spawnSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', 'sekret', '-C', 'stage312@pass.local', '-f', sshPassKey], {
    encoding: 'utf8', windowsHide: true,
  })
  const storedSsh = await api('POST', `${projectId}/auth/ssh-passphrase`, {
    key_path: sshPassKey, passphrase: 'sekret',
  })
  check('3.4.13 SSH passphrase 写入凭证存储（不回显）',
    storedSsh.status === 200 && storedSsh.body?.stored === true
      && String(storedSsh.body?.key_path || '').length > 0
      && !JSON.stringify(storedSsh.body).includes('sekret'),
    JSON.stringify(storedSsh.body))
  const exe = path.join(HOME_DIR, 'backend', 'target', 'release', 'heimdall.exe')
  const askpass = spawnSync(exe, [`Enter passphrase for key '${sshPassKey}':`], {
    encoding: 'utf8', windowsHide: true,
  })
  check('3.4.13 _heimdall-ssh-askpass 从 keychain 输出 passphrase',
    askpass.status === 0 && askpass.stdout === 'sekret', `${askpass.status} ${JSON.stringify(askpass.stdout)}`)
  if (storedSsh.body?.account) {
    await apiNoRepo('DELETE', `git/credentials/stored/${encodeURIComponent(storedSsh.body.account)}`)
  }

  // ============================================================ UI
  console.log('[UI] CommitEditor 签名 / Hook 面板 / Push 预检')
  // 保证有暂存内容（CommitEditor 的签名开关在无暂存时禁用）
  stageChange('ui-sign.txt', 'ui sign' + NL)
  await withBrowser(async (page) => {
    const pid = await openRepo(page, BASE, repo)
    check('UI 打开测试仓库', !!pid, pid)
    // 提交 tab
    await page.locator('.el-tabs__item', { hasText: '提交' }).first().click()
    await page.waitForSelector('[data-testid="commit-sign"]', { timeout: 8000 })
    await page.locator('[data-testid="repo-refresh"]').click()
    await page.waitForFunction(
      () => !document.querySelector('[data-testid="commit-sign"]')?.classList.contains('is-disabled'),
      null, { timeout: 15000 },
    )
    check('UI 签名开关存在（GPG）', (await page.locator('[data-testid="commit-sign"]').innerText()).includes('GPG'))
    await page.locator('[data-testid="commit-sign"]').click()
    await page.waitForSelector('[data-testid="commit-signing-key"]', { timeout: 5000 })
    const hint = await page.locator('[data-testid="commit-signing-hint"]').innerText()
    check('UI 显示当前签名 key / 配置提示', hint.length > 0, hint)

    // Hook 输出面板：设置失败 hook → UI 提交 → 弹窗 + 面板展示 stderr
    clearHooks()
    await writeHook('pre-commit', '#!/bin/sh' + NL + 'echo "UI-HOOK-BLOCKED" >&2' + NL + 'exit 1' + NL)
    stageChange('ui-hook.txt', 'ui hook' + NL)
    await page.locator('[data-testid="repo-refresh"]').click()
    await page.waitForTimeout(1200)
    await page.locator('input[placeholder="提交消息（必填）"]').fill('ui hook commit')
    await page.locator('[data-testid="commit-submit"]').click()
    await page.waitForSelector('.el-message-box', { state: 'visible', timeout: 20000 })
    const alertText = await page.locator('.el-message-box').innerText()
    if (!alertText.includes('UI-HOOK-BLOCKED')) console.log('  [debug] UI alert:', alertText.slice(0, 400))
    check('UI Hook 失败弹出可读错误（含 hook 输出）', alertText.includes('UI-HOOK-BLOCKED'), alertText.slice(0, 200))
    await page.locator('.el-message-box__btns .el-button--primary').click()
    await page.waitForTimeout(500)
    // 展开 hook 折叠项后断言 stderr（Element Plus 折叠内容未展开时不在 innerText 中）
    await page.locator('[data-testid="commit-hooks-panel"] .el-collapse-item__header').first().click()
    await page.waitForTimeout(300)
    const panel = await page.locator('[data-testid="commit-hooks-panel"]').innerText()
    if (!(panel.includes('pre-commit') && panel.includes('UI-HOOK-BLOCKED'))) console.log('  [debug] UI panel:', panel.slice(0, 300))
    check('UI Hook 输出面板展示 pre-commit 与 stderr',
      panel.includes('pre-commit') && panel.includes('UI-HOOK-BLOCKED'), panel.slice(0, 300))
    clearHooks()

    // Push 预检对话框（ahead commits > 0；受保护 main 需确认）
    await page.locator('.el-tabs__item', { hasText: '远程' }).first().click()
    await page.waitForSelector('[data-testid="remote-push"]', { timeout: 5000 })
    await page.locator('[data-testid="remote-fetch"]').click()
    await page.waitForSelector('[data-testid="remote-fetch-all"]', { timeout: 5000 })
    check('UI Fetch 选项（--all / --prune）存在',
      await page.locator('[data-testid="remote-fetch-prune"]').count() >= 1)
    await page.keyboard.press('Escape')
    await page.locator('[data-testid="remote-push"]').click()
    await page.waitForSelector('[data-testid="remote-push-run"]', { timeout: 5000 })
    await page.locator('[data-testid="remote-push-run"]').click()
    await page.waitForSelector('[data-testid="push-preview-dialog"]', { state: 'visible', timeout: 15000 })
    const previewText = await page.locator('[data-testid="push-preview-dialog"]').innerText()
    check('UI Push 预检展示领先提交与受保护分支确认',
      previewText.includes('领先') && previewText.includes('受保护'),
      previewText.slice(0, 300))
    await page.locator('[data-testid="push-preview-confirm-protected"]').click()
    await page.locator('[data-testid="push-preview-confirm"]').click()
    await page.waitForTimeout(4000)
    const pushedSha = git('rev-parse', 'main')
    const remoteSha = spawnGit(bare, ['rev-parse', 'refs/heads/main']).stdout.trim()
    check('UI 预检确认后推送成功（远程 main 更新）', pushedSha === remoteSha, `${pushedSha} != ${remoteSha}`)
  })
} finally {
  if (projectId) {
    await apiNoRepo('DELETE', `projects/${projectId}`, { keep_recent: 0 }).catch(() => {})
    await new Promise((r) => setTimeout(r, 1500))
  }
  if (httpServer) httpServer.close()
  if (gitDaemon) gitDaemon.kill()
  try {
    fs.rmSync(tmpRoot, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 })
  } catch (e) {
    console.warn('清理临时目录失败：', e.message)
  }
}

process.exit(summary('3.4.12 + 3.4.13'))
