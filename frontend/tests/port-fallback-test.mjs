/**
 * Heimdall 端口冲突回退自动化验收测试。
 *
 * 对应 spec delta Scenario:
 *   - 默认端口启动（A1c）
 *   - 默认端口冲突回退（A2a/A2b）
 *   - 显式端口冲突退出（A2c）
 *
 * 该套件**独立于** run-verification.sh 第 42 行的共享后端实例——
 * 它需要自己 spawn heimdall.exe 子进程，不能与共享实例竞争 2652 端口。
 * 因此该套件必须排在 run-verification.sh 的共享后端套件之外（最后运行），
 * 或在共享后端关闭后单独运行。
 *
 * 运行：node tests/port-fallback-test.mjs
 */
import { killHeimdallPid, killHeimdallByPort } from './helpers.mjs';
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import net from 'node:net';
import http from 'node:http';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, '../..');
// 平台门控：托盘/端口回退测试依赖 Windows GUI 子系统二进制（.exe），
// Linux/macOS 上 cargo 产物是 `heimdall`（无 .exe 后缀），且无 GUI 子系统。
// 非 Windows 直接 SKIP（exit 0，不计为失败），避免 CI 矩阵在 ubuntu/macos 上必失败。
const EXE_NAME = process.platform === 'win32' ? 'heimdall.exe' : 'heimdall';
const HEIMDALL_EXE = path.join(ROOT, 'backend/target/release', EXE_NAME);

const passed = [];
const failed = [];
function check(name, cond, detail = '') {
  if (cond) { passed.push(name); console.log(`  OK ${name}`); }
  else { failed.push(name); console.log(`  FAIL ${name} ${detail}`); }
}

if (process.platform !== 'win32') {
  console.log('SKIP: 该套件仅支持 Windows（托盘/端口回退依赖 GUI 子系统二进制）');
  process.exit(0);
}

if (!existsSync(HEIMDALL_EXE)) {
  console.error(`SKIP: release 二进制不存在: ${HEIMDALL_EXE}`);
  console.error('请先 `cargo build --release`。');
  process.exit(2);
}

// ---- 辅助：占用端口 IPv4 + IPv6 ----
function blockPort(port) {
  // 在 Windows 上，net.createServer().listen(port, '0.0.0.0') 默认 dual-stack
  // 会同时占用 IPv4 与 IPv6（取决于 ipv6only 默认值）。为可靠起见，显式
  // 创建两个 server，分别绑 127.0.0.1 与 ::1（与 heimdall bind 的 loopback
  // 地址一致，确保真正占用 heimdall 会尝试的地址）。
  return new Promise((resolve, reject) => {
    const v4 = net.createServer();
    const v6 = net.createServer();
    let remaining = 2;
    let errored = false;
    function done() {
      if (errored) return;
      if (--remaining === 0) resolve([v4, v6]);
    }
    function onErr(e) {
      if (errored) return;
      errored = true;
      // 端口已被占用视为成功（端口已被某进程占用，heimdall 会触发 AddrInUse）
      if (e.code === 'EADDRINUSE') {
        // 已被占用——仍 resolve（即使我们的 server 没创建，端口被占的效果一样）
        remaining = 0;
        resolve([v4, v6].filter((s) => s.listening));
        return;
      }
      reject(e);
    }
    v4.once('error', onErr);
    v6.once('error', onErr);
    v4.listen(port, '127.0.0.1', done);
    v6.listen(port, '::1', done);
  });
}

function closeBlockers(servers) {
  for (const s of servers) {
    try { s.close(); } catch (_) { /* ignore */ }
  }
}

// ---- 辅助：探测 HTTP 端点是否可达 ----
function httpGetOk(url) {
  return new Promise((resolve) => {
    const req = http.get(url, (res) => {
      res.resume();
      resolve(res.statusCode === 200);
    });
    req.on('error', () => resolve(false));
    req.setTimeout(3000, () => { req.destroy(); resolve(false); });
  });
}

// ---- 辅助：从 stderr 提取已回退端口号 ----
function extractFallbackPort(stderr) {
  const m = stderr.match(/已回退到端口 (\d+)/);
  return m ? Number(m[1]) : null;
}

// ---- 辅助：只终止本套件自己 spawn 的后端 ----
// 不用 `taskkill /F /IM heimdall.exe`：那会杀掉所有 heimdall 进程，包括
// run-verification.sh 的共享后端和其它并发会话的后端。
const spawnedChildren = [];
function killHeimdall() {
  for (const c of spawnedChildren.splice(0)) {
    killHeimdallPid(c);
  }
  // spawnSync 场景（A1c/A2c）没有 child 句柄，按端口兜底（仅杀监听该端口者）
  killHeimdallByPort(2652);
}

// =====================================================================
// Scenario A1c: 默认端口启动（无 HEIMDALL_PORT，2652 空闲）
// =====================================================================
console.log('\n[Scenario A1c] 默认端口启动（2652 空闲）');
{
  killHeimdall();
  // 确保无 HEIMDALL_PORT 环境变量；同时清除 HEIMDALL_TEST
  // （这两个套件需桌面模式：托盘启动 + 默认端口行为）。
  const env = { ...process.env };
  delete env.HEIMDALL_PORT;
  delete env.HEIMDALL_TEST;
  const r = spawnSync(HEIMDALL_EXE, [], {
    env,
    encoding: 'utf8',
    windowsHide: true,
    timeout: 8000, // 让进程启动并完成绑定；超时被 kill，输出已捕获
  });
  // 不断言字面 127.0.0.1（tests 禁止该字面量，见 docs/how-to/testing-guidelines.md §3）：
  // 只断言「listening on http://」+ 端口，绑定地址由后端日志决定。
  const combinedListen = r.stdout + r.stderr;
  const ok = combinedListen.includes('listening on http://') && combinedListen.includes(':2652');
  check('A1c 启动后日志含 listening on http://<host>:2652', ok,
    `stdout=${r.stdout.slice(0, 200)} stderr=${r.stderr.slice(0, 200)}`);
  // 由于是 GUI 子系统，spawnSync 的 timeout 后子进程被 kill
  killHeimdall();
}

// =====================================================================
// Scenario A2a/A2b: 默认端口冲突回退（2652 被占用 → 回退随机端口）
// =====================================================================
console.log('\n[Scenario A2a/A2b] 默认端口冲突回退');
{
  killHeimdall();
  await new Promise((r) => setTimeout(r, 1500)); // 确保 taskkill 完成
  // 占用 2652（IPv4 + IPv6 loopback，与 heimdall bind localhost 解析的地址一致）
  const blockers = await blockPort(2652);
  await new Promise((r) => setTimeout(r, 1500)); // 确保 blockers 完全就绪

  const env = { ...process.env };
  delete env.HEIMDALL_PORT;
  delete env.HEIMDALL_TEST;
  const r = spawnSync(HEIMDALL_EXE, [], {
    env,
    encoding: 'utf8',
    windowsHide: true,
    timeout: 8000,
  });

  const combinedOut = r.stdout + r.stderr;
  const fallbackPort = extractFallbackPort(combinedOut);
  check('A2a 回退日志出现「已回退到端口」', combinedOut.includes('已回退到端口'),
    `stdout=${r.stdout.slice(0, 200)} stderr=${r.stderr.slice(0, 200)}`);
  // P2-2 修复后递增探测：blockers 只占 2652 → 回退端口应为 2653（2652+1）
  // 期望范围 [2653, 2699]（递增探测上限 48 个端口窗口 2652+48=2700，不含 2700）
  check('A2a 回退端口在递增探测范围 [2653, 2699]',
    fallbackPort !== null && fallbackPort >= 2653 && fallbackPort <= 2699,
    `fallbackPort=${fallbackPort}（期望 2653-2699 范围，blockers 只占 2652 时应为 2653）`);

  // A2b: 回退端口可访问（真正探测）
  // GUI 子系统无 stdout/stderr，无法从 stderr 提取实际端口——改用端口扫描
  // 2653..2699 找到 HTTP 200 响应的端口作为实际回退端口。C 改的递增探测后
  // （blockers 只占 2652）回退端口应为 2653。
  if (fallbackPort) {
    killHeimdall();
    await new Promise((r) => setTimeout(r, 1000));
    // 重新启动并保持运行，以探测该端口
    const env2 = { ...process.env };
    delete env2.HEIMDALL_PORT;
    delete env2.HEIMDALL_TEST;
    const { spawn } = await import('node:child_process');
    const child = spawn(HEIMDALL_EXE, [], { env: env2, windowsHide: true });
  spawnedChildren.push(child);
    // 等待 3 秒让进程启动 + 绑定 + 回退
    await new Promise((r) => setTimeout(r, 3000));
    // 扫描 2653..2699 找到响应 200 的端口（递增探测回退端口范围）
    let actualPort = null;
    for (let p = 2653; p <= 2699; p++) {
      if (await httpGetOk(`http://localhost:${p}/api/fs/drives`)) {
        actualPort = p;
        break;
      }
    }
    check('A2b 回退端口可访问（实际探测，扫描 2653..2699）',
      actualPort !== null,
      '扫描 2653..2699 未找到响应端口');
    if (actualPort !== null) {
      check('A2b 回退端口在递增探测范围内 [2653, 2699]',
        actualPort >= 2653 && actualPort <= 2699,
        `actualPort=${actualPort}`);
    }
    // 2652 被 blockers 占用，应不可达
    const ok2652 = await httpGetOk('http://localhost:2652/api/fs/drives');
    check('A2b 2652 端口不可达（被 blockers 占用）', !ok2652,
      ok2652 ? '2652 仍可访问——blockers 未生效' : '');
    // 杀掉进程
    try { child.kill(); } catch (_) { /* ignore */ }
    killHeimdall();
  } else {
    check('A2b 回退端口可访问（跳过，A2a 未通过）', false);
  }

  closeBlockers(blockers);
  killHeimdall();
}

// =====================================================================
// Scenario A2c: 显式端口冲突退出（HEIMDALL_PORT=2652 + 2652 被占）
// =====================================================================
console.log('\n[Scenario A2c] 显式端口冲突退出');
{
  killHeimdall();
  await new Promise((r) => setTimeout(r, 1500));
  const blockers = await blockPort(2652);
  await new Promise((r) => setTimeout(r, 1500));

  const env = { ...process.env, HEIMDALL_PORT: '2652' };
  delete env.HEIMDALL_TEST;  // 保持桌面模式语义（HEIMDALL_PORT 仅控制端口）
  const r = spawnSync(HEIMDALL_EXE, [], {
    env,
    encoding: 'utf8',
    windowsHide: true,
    timeout: 8000, // 进程应主动退出
  });

  // 显式端口冲突应直接退出（exit code 非 null，通常非 0）
  // 注意：GUI 子系统下 stderr 可能被丢弃，但 exit code 是可靠的
  // spawnSync 在 timeout 时 status=null + signal='SIGTERM'——需区分
  const exitedVoluntarily = r.status !== null;
  check('A2c 进程在 timeout 内主动退出（非超时 kill）', exitedVoluntarily,
    exitedVoluntarily ? `status=${r.status}` : `signal=${r.signal}（超时 kill，进程未触发 exit）`);
  if (exitedVoluntarily) {
    check('A2c 显式端口冲突退出码非 0', r.status !== 0, `status=${r.status}`);
  } else {
    check('A2c 显式端口冲突退出码非 0', false, '进程未主动退出');
  }

  closeBlockers(blockers);
  killHeimdall();
}

// =====================================================================
// 收尾
// =====================================================================
killHeimdall();
console.log(`\n===== port-fallback-test: ${passed.length} passed, ${failed.length} failed =====`);
// 先让 stdout flush，再强制退出：桌面模式子进程/阻塞监听可能残留句柄，
// 只设 exitCode 会让进程挂住（run-verification 以 timeout 记 FAIL）。
const exitCode = failed.length > 0 ? 1 : 0;
process.exitCode = exitCode;
setTimeout(() => process.exit(exitCode), 100);
