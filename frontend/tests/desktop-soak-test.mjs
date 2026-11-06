/**
 * 桌面模式长稳测试（R4 交付防线 P0-1）。
 *
 * 背景：`run_windows_desktop_server` 曾把 130s 超时包在整个 serve future 上，
 * 导致发行版在启动 **130 秒后无条件退出**——用户侧表现为"用了两分钟后所有请求
 * 连接被拒"。旧测试（tray-smoke）只观察 3 秒，且静态断言源码含 `from_secs(130)`，
 * 把缺陷当成了正确实现。
 *
 * 本套件的断言（剥离修复后必须变红）：
 *   1. 启动后 /api/health 200（进程可用）
 *   2. 持续 SOAK_SECONDS（默认 200s > 130s）期间每 5s 健康检查全部 200
 *   3. 存活期结束时进程仍在（exitCode === null），且 stderr 不含"强制退出"
 *
 * 运行：
 *   cd frontend && node tests/desktop-soak-test.mjs
 *   HEIMDALL_SOAK_SECONDS=200 node tests/desktop-soak-test.mjs   # 可调
 *
 * 注意：本套件以**桌面模式**启动（不设 HEIMDALL_TEST=1），Windows 上会创建托盘图标；
 * 结束按 PID 精确清理，不用 taskkill /IM。
 */
import { spawn } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { makeReporter, findFreePort, waitForPortExit, killHeimdallPid } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')
const SOAK_SECONDS = Number(process.env.HEIMDALL_SOAK_SECONDS || 200)
const HEALTH_TIMEOUT_MS = 25000

const { check, summary } = makeReporter()
const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-soak-'))
const port = await findFreePort(4710)
let child = null
let stderr = ''

async function health() {
  try {
    const res = await fetch(`http://localhost:${port}/api/health`, { signal: AbortSignal.timeout(2000) })
    if (!res.ok) return { ok: false, status: res.status }
    return { ok: true, body: await res.json() }
  } catch (e) {
    return { ok: false, error: String(e) }
  }
}

try {
  console.log(`[soak] 启动桌面模式：port=${port}, soak=${SOAK_SECONDS}s`)
  const env = { ...process.env, HEIMDALL_PORT: String(port), HEIMDALL_CONFIG_PATH: path.join(tmp, 'config.toml'), HEIMDALL_ALLOW_MULTI_INSTANCE: '10' }
  delete env.HEIMDALL_TEST // 必须走桌面模式（130s 缺陷所在路径）
  child = spawn(EXE, ['--no-browser'], { env, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] })
  child.stderr.on('data', (d) => { stderr += d.toString() })

  // 1) 启动可用
  {
    const deadline = Date.now() + HEALTH_TIMEOUT_MS
    let up = false
    while (Date.now() < deadline) {
      const h = await health()
      if (h.ok) { up = true; break }
      await new Promise((r) => setTimeout(r, 300))
    }
    check(`启动后 /api/health 可用（${HEALTH_TIMEOUT_MS / 1000}s 内）`, up, stderr.slice(-200))
    if (!up) throw new Error('backend 未启动')
  }

  // 2) 长稳：超过 130s 后仍持续可用（旧实现会在 130s 处退出）
  const startedAt = Date.now()
  const samples = []
  while (Date.now() - startedAt < SOAK_SECONDS * 1000) {
    await new Promise((r) => setTimeout(r, 5000))
    const h = await health()
    samples.push(h.ok)
    if (!h.ok) break
  }
  const failedSamples = samples.filter((x) => !x).length
  check(
    `长稳 ${SOAK_SECONDS}s 内健康检查全部通过（采样 ${samples.length} 次）`,
    samples.length > 0 && failedSamples === 0,
    `failed=${failedSamples}, last=${JSON.stringify(samples.slice(-3))}`,
  )

  // 3) 进程仍存活且未触发"强制退出"
  child.refresh?.()
  check('长稳结束时后端进程仍存活（未在 130s 自行退出）', child.exitCode === null, `exitCode=${child.exitCode}`)
  const forced = /强制退出|graceful shutdown 超时/.test(stderr)
  check('stderr 未出现"优雅退出超时/强制退出"', !forced, stderr.split(/\r?\n/).filter(Boolean).slice(-3).join(' | '))

  // 4) 退出前最后一次健康检查
  const finalHealth = await health()
  check('结束前 /api/health 仍 200', finalHealth.ok, JSON.stringify(finalHealth).slice(0, 160))
} catch (e) {
  check('套件执行未抛异常', false, String(e).slice(0, 200))
} finally {
  killHeimdallPid(child)
  await waitForPortExit(port, 10000)
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

const code = summary('desktop-soak')
process.exit(code)