/**
 * 安装器矩阵测试（R4 交付防线 P0-4）——**默认跳过**，仅限专用测试机/CI。
 *
 * 背景：升级流程用 `Uninstall.exe /S _?=$OLD_INSTALL_DIR` 原地卸载：
 * - `_?=` 让卸载器以安装目录为 CWD，`RMDir "$INSTDIR"` 必然失败；
 * - 失败提示 MessageBox 在 `/S` 下仍会弹出 → 静默升级永久卡死；
 * - 运行中的旧实例会让替换失败/残留。
 * 用户实测："覆盖安装报 部分文件无法删除…残留路径"。
 *
 * 本套件覆盖四象限中的两个关键路径（运行中覆盖 + 静默升级）：
 *   1) 静默安装 → 启动 → 再次静默安装（覆盖）→ 必须在 120s 内退出 0
 *   2) 升级过程中不得出现 Uninstall/Setup 模态窗口（按窗口标题检测）
 *   3) 升级后安装目录完整（heimdall.exe + Uninstall.exe），无 .tmp 残留
 *   4) 静默卸载 → 安装目录被删除、卸载注册表键被清理
 *
 * 运行（会写 HKCU Run/Uninstall 与临时目录，必须在隔离机执行）：
 *   HEIMDALL_INSTALLER_E2E=1 node tests/installer-matrix-test.mjs
 * 前置：先执行 `bash scripts/build-dist.sh`（或 windows: build-dist.ps1），产生
 *       `release/heimdall-setup-<version>-win-x64.exe`。
 */
import { spawn, spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, readdirSync, rmSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { makeReporter, findFreePort, waitForPortExit } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const RELEASE = path.join(ROOT, 'release')

const { check, summary } = makeReporter()

if (process.platform !== 'win32' || process.env.HEIMDALL_INSTALLER_E2E !== '1') {
  console.log('SKIP: installer-matrix 需要 Windows + HEIMDALL_INSTALLER_E2E=1（会写注册表，仅限隔离机/CI）')
  process.exit(summary('installer-matrix') === 0 ? 0 : 1)
}

const installer = process.env.HEIMDALL_INSTALLER ||
  (existsSync(RELEASE)
    ? readdirSync(RELEASE).filter((f) => /^heimdall-setup-.*\.exe$/.test(f)).sort().pop()
    : null)
if (!installer) {
  console.error('未找到安装包：先运行 scripts/build-dist.* 产出 release/heimdall-setup-*.exe')
  process.exit(1)
}
const installerPath = path.isAbsolute(installer) ? installer : path.join(RELEASE, installer)
check('安装包存在', existsSync(installerPath), installerPath)

const installDir = path.join(os.tmpdir(), 'heimdall-installer-matrix')
const cfgDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-installer-cfg-'))
const port = await findFreePort(4770)
let app = null

function runInstaller(args, timeoutMs) {
  return spawnSync(installerPath, args, {
    encoding: 'utf8',
    timeout: timeoutMs,
    windowsHide: true,
    env: { ...process.env, MSYS2_ARG_CONV_EXCL: '*' },
  })
}

function windowsWithTitle(piece) {
  const r = spawnSync('powershell', ['-NoProfile', '-Command',
    `@(Get-Process | Where-Object { $_.MainWindowTitle -like '*${piece}*' }).Count`], {
    encoding: 'utf8', windowsHide: true, timeout: 15000,
  })
  return Number((r.stdout || '0').trim()) || 0
}

function regExists(key) {
  const r = spawnSync('reg', ['query', key], { encoding: 'utf8', windowsHide: true })
  return r.status === 0
}

try {
  spawnSync('cmd', ['/c', 'rmdir', '/S', '/Q', installDir], { windowsHide: true })
  // 1) 静默安装
  const install = runInstaller(['/S', `/D=${installDir}`], 120000)
  check('静默安装退出码 0', install.status === 0, `status=${install.status} ${(install.stderr || '').slice(0, 160)}`)
  check('安装目录含 heimdall.exe', existsSync(path.join(installDir, 'heimdall.exe')))
  check('安装目录含 Uninstall.exe', existsSync(path.join(installDir, 'Uninstall.exe')))
  check('卸载注册表键存在', regExists('HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Heimdall'))

  // 2) 启动已安装实例（模拟"用户正在使用"）
  const env = { ...process.env, HEIMDALL_PORT: String(port), HEIMDALL_TEST: '1', HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml') }
  app = spawn(path.join(installDir, 'heimdall.exe'), ['--no-browser'], { env, windowsHide: true, stdio: 'ignore' })
  const deadline = Date.now() + 20000
  let up = false
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`http://localhost:${port}/api/health`, { signal: AbortSignal.timeout(1000) })
      if (res.ok) { up = true; break }
    } catch { /* retry */ }
    await new Promise((r) => setTimeout(r, 300))
  }
  check('已安装实例启动可用（覆盖安装前）', up)

  // 3) 运行中覆盖安装（旧实现在此卡在 MessageBox / 失败）
  const startedAt = Date.now()
  const upgrade = runInstaller(['/S', `/D=${installDir}`], 180000)
  const elapsed = Date.now() - startedAt
  check('运行中覆盖安装退出码 0', upgrade.status === 0, `status=${upgrade.status} stderr=${(upgrade.stderr || '').slice(0, 200)}`)
  check('运行中覆盖安装未卡死（< 150s）', elapsed < 150000, `elapsed=${elapsed}ms`)
  check('升级后无 Uninstall/Setup 模态窗口残留', windowsWithTitle('Uninstall') === 0 && windowsWithTitle('Heimdall Setup') === 0)
  check('升级后主程序仍在', existsSync(path.join(installDir, 'heimdall.exe')))
  check('升级后卸载器仍在', existsSync(path.join(installDir, 'Uninstall.exe')))
  const leftovers = existsSync(installDir) ? readdirSync(installDir).filter((f) => /\.tmp$/i.test(f)) : []
  check('升级后无 .tmp 残留', leftovers.length === 0, leftovers.join(','))

  // 4) 静默卸载
  const uninstall = spawnSync(path.join(installDir, 'Uninstall.exe'), ['/S'], {
    encoding: 'utf8', timeout: 120000, windowsHide: true,
  })
  check('静默卸载退出码 0', uninstall.status === 0, `status=${uninstall.status}`)
  // 等待目录清理（删除可能延迟到进程退出）
  const goneDeadline = Date.now() + 20000
  while (Date.now() < goneDeadline && existsSync(path.join(installDir, 'heimdall.exe'))) {
    await new Promise((r) => setTimeout(r, 500))
  }
  check('卸载后 heimdall.exe 已删除', !existsSync(path.join(installDir, 'heimdall.exe')))
  check('卸载后注册表键已清理', !regExists('HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Heimdall'))
} catch (e) {
  check('套件执行未抛异常', false, String(e).slice(0, 200))
} finally {
  try { app?.kill() } catch { /* ignore */ }
  await waitForPortExit(port, 8000)
  try { rmSync(cfgDir, { recursive: true, force: true }) } catch { /* ignore */ }
  try { spawnSync('cmd', ['/c', 'rmdir', '/S', '/Q', installDir], { windowsHide: true }) } catch { /* ignore */ }
}

const code = summary('installer-matrix')
process.exit(code)