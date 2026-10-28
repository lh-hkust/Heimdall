/**
 * credential-store 自动化验收测试（对应 Comet change: credential-store / T0 3.1.5）。
 *
 * 覆盖 Scenario：
 *   - A7: 凭证管理 API CRUD（list/store/get/delete）
 *   - A8: 现有 GET /git/credentials 向后兼容
 *   - A11: 认证失败检测（AUTHENTICATION_FAILED 错误码）
 *   - A3/A4: ASKPASS 两阶段流程（store → ASKPASS 命中 → store 后命中）
 *   - A9: 多账号凭证隔离
 *   - A10: 多 Git 平台凭证隔离
 *
 * 该套件**独立于** run-verification.sh 的共享后端实例——它自己 spawn
 * heimdall.exe 子进程（临时 HEIMDALL_CONFIG_PATH + shutdown 标记文件），
 * 不竞争 2652 端口。
 *
 * 运行：node tests/credential-store-test.mjs
 */
import { killHeimdallPid } from './helpers.mjs';
import { spawnSync, spawn } from 'node:child_process';
import { existsSync, mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, '../..');
const EXE_NAME = process.platform === 'win32' ? 'heimdall.exe' : 'heimdall';
const HEIMDALL_EXE = path.join(ROOT, 'backend/target/release', EXE_NAME);

const passed = [];
const failed = [];
function check(name, cond, detail = '') {
  if (cond) { passed.push(name); console.log(`  OK ${name}`); }
  else { failed.push(name); console.log(`  FAIL ${name} ${detail}`); }
}

if (!existsSync(HEIMDALL_EXE)) {
  console.error(`SKIP: release 二进制不存在: ${HEIMDALL_EXE}`);
  console.error('请先 `cargo build --release`。');
  process.exit(2);
}

// ---- 辅助：HTTP GET ----
function httpGet(url, timeoutMs = 3000) {
  return new Promise((resolve, reject) => {
    const req = http.get(url, (res) => {
      let body = '';
      res.on('data', (c) => { body += c; });
      res.on('end', () => resolve({ status: res.statusCode, body, headers: res.headers }));
    });
    req.setTimeout(timeoutMs, () => { req.destroy(new Error('timeout')); });
    req.on('error', reject);
  });
}

// ---- 辅助：HTTP POST/DELETE（带 CSRF token）----
function httpRequest(method, url, body, csrfToken, timeoutMs = 5000) {
  return new Promise((resolve, reject) => {
    const u = new URL(url);
    const opts = {
      hostname: u.hostname,
      port: u.port,
      path: u.pathname + u.search,
      method,
      headers: { 'Content-Type': 'application/json' },
      timeout: timeoutMs,
    };
    if (csrfToken) opts.headers['X-Heimdall-CSRF'] = csrfToken;
    const req = http.request(opts, (res) => {
      let data = '';
      res.on('data', (c) => { data += c; });
      res.on('end', () => resolve({ status: res.statusCode, body: data }));
    });
    req.on('timeout', () => { req.destroy(new Error('timeout')); });
    req.on('error', reject);
    if (body) req.write(JSON.stringify(body));
    req.end();
  });
}

// ---- 辅助：只终止本套件自己 spawn 的后端 ----
// 不用 `taskkill /F /IM heimdall.exe`：那会杀掉所有 heimdall 进程，包括
// run-verification.sh 的共享后端和其它并发会话的后端。
const spawnedChildren = [];
function killHeimdall() {
  for (const c of spawnedChildren.splice(0)) {
    killHeimdallPid(c);
  }
}

// ---- 辅助：等待端口可访问 ----
async function waitForPort(port, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await httpGet(`http://localhost:${port}/api/health`, 2000);
      if (res.status === 200) return true;
    } catch (_) { /* retry */ }
    await new Promise((r) => setTimeout(r, 500));
  }
  return false;
}

// ---- 辅助：等待端口不再可访问 ----
async function waitForPortExit(port, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      await httpGet(`http://localhost:${port}/api/health`, 1000);
    } catch (_) { return true; }
    await new Promise((r) => setTimeout(r, 300));
  }
  return false;
}

// ---- 辅助：获取 CSRF token ----
async function getCsrfToken(port) {
  const res = await httpGet(`http://localhost:${port}/`, 3000);
  const m = res.body.match(/<meta\s+name="heimdall-csrf"\s+content="([^"]+)"/);
  return m ? m[1] : null;
}

// ---- 辅助：获取 Host header（使用 localhost）----
const HOST = 'localhost';

// =====================================================================
// 启动后端实例
// =====================================================================
console.log('\n[Setup] 启动 credential-store 专用后端实例');
killHeimdall();
await new Promise((r) => setTimeout(r, 1000));

const PORT = 2960; // 专用端口，避免与 2652 冲突
const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-cred-'));
const cfgPath = path.join(tmpDir, 'config.toml');
writeFileSync(cfgPath, `port = ${PORT}\napi_prefix = "/api"\nmax_body_size = 1048576\nmax_recent_projects = 20\n`);

const env = {
  ...process.env,
  HEIMDALL_CONFIG_PATH: cfgPath,
  HEIMDALL_TEST: '1',
  HEIMDALL_PORT: String(PORT),
  NO_PROXY: 'localhost,127.0.0.1',
  no_proxy: 'localhost,127.0.0.1',
};
const child = spawn(HEIMDALL_EXE, [], { env, windowsHide: true });
  spawnedChildren.push(child);
let stderrText = '';
child.stderr.on('data', (d) => { stderrText += d.toString(); });

const ready = await waitForPort(PORT, 20000);
if (!ready) {
  console.error(`FAIL: 后端未在端口 ${PORT} 启动。stderr: ${stderrText.slice(0, 500)}`);
  killHeimdall();
  rmSync(tmpDir, { recursive: true, force: true });
  process.exit(1);
}
console.log(`  后端就绪（端口 ${PORT}）`);

const csrf = await getCsrfToken(PORT);
if (!csrf) {
  console.error('FAIL: 无法获取 CSRF token');
  killHeimdall();
  rmSync(tmpDir, { recursive: true, force: true });
  process.exit(1);
}
console.log(`  CSRF token 已获取`);

const BASE = `http://${HOST}:${PORT}`;

// =====================================================================
// A8: 现有 GET /git/credentials 向后兼容
// =====================================================================
console.log('\n[A8] 现有 GET /git/credentials 向后兼容');
{
  const res = await httpGet(`${BASE}/api/git/credentials`, 3000);
  let j = null;
  try { j = JSON.parse(res.body); } catch (_) {}
  check('A8 GET /git/credentials 返回 200', res.status === 200);
  check('A8 返回 CredentialStatus 结构（含 ssh_keys/ssh_agent/credential_helper/configured）',
    j && Array.isArray(j.ssh_keys) && typeof j.ssh_agent === 'boolean' &&
    'credential_helper' in j && typeof j.configured === 'boolean',
    `body=${res.body.slice(0, 200)}`);
}

// =====================================================================
// A7: 凭证管理 API CRUD
// =====================================================================
console.log('\n[A7] 凭证管理 API CRUD');
{
  // 初始 list 应为空（或仅有之前测试残留——这里用新实例应为空）
  let res = await httpRequest('GET', `${BASE}/api/git/credentials/stored`, null, csrf, 3000);
  let list = [];
  try { list = JSON.parse(res.body); } catch (_) {}
  check('A7 GET /credentials/stored 初始返回数组', Array.isArray(list));

  // Store 凭证
  res = await httpRequest('POST', `${BASE}/api/git/credentials/store`, {
    account: 'https://alice@github.com',
    username: 'alice',
    password: 'token_alice',
  }, csrf, 3000);
  let stored = false;
  try { stored = JSON.parse(res.body).stored === true; } catch (_) {}
  check('A7 POST /credentials/store 存储凭证成功', res.status === 200 && stored, `status=${res.status} body=${res.body.slice(0, 200)}`);

  // List 应包含刚存储的凭证
  res = await httpRequest('GET', `${BASE}/api/git/credentials/stored`, null, csrf, 3000);
  try { list = JSON.parse(res.body); } catch (_) { list = []; }
  const found = list.find(e => e.account === 'https://alice@github.com');
  check('A7 GET /credentials/stored 列表含已存凭证', !!found, `list=${JSON.stringify(list)}`);
  check('A7 list 不含密码明文', found && !('password' in found), `entry=${JSON.stringify(found)}`);

  // Get 单个凭证（含密码明文，供复制使用）
  res = await httpRequest('GET', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://alice@github.com')}`, null, csrf, 3000);
  let cred = null;
  try { cred = JSON.parse(res.body); } catch (_) {}
  check('A7 GET /credentials/stored/:account 返回凭证', res.status === 200 && cred && cred.username === 'alice' && cred.password === 'token_alice',
    `status=${res.status} body=${res.body.slice(0, 200)}`);

  // Delete 凭证
  res = await httpRequest('DELETE', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://alice@github.com')}`, null, csrf, 3000);
  let deleted = false;
  try { deleted = JSON.parse(res.body).deleted === true; } catch (_) {}
  check('A7 DELETE /credentials/stored/:account 删除成功', res.status === 200 && deleted, `status=${res.status} body=${res.body.slice(0, 200)}`);

  // Get 已删除的凭证应返回 404
  res = await httpRequest('GET', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://alice@github.com')}`, null, csrf, 3000);
  check('A7 GET 已删除凭证返回 404', res.status === 404, `status=${res.status}`);
}

// =====================================================================
// A9: 多账号凭证隔离
// =====================================================================
console.log('\n[A9] 多账号凭证隔离');
{
  // 存储两个账号
  await httpRequest('POST', `${BASE}/api/git/credentials/store`, {
    account: 'https://alice@github.com', username: 'alice', password: 'token_alice',
  }, csrf, 3000);
  await httpRequest('POST', `${BASE}/api/git/credentials/store`, {
    account: 'https://bob@github.com', username: 'bob', password: 'token_bob',
  }, csrf, 3000);

  // 各自命中
  let res1 = await httpRequest('GET', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://alice@github.com')}`, null, csrf, 3000);
  let res2 = await httpRequest('GET', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://bob@github.com')}`, null, csrf, 3000);
  let c1 = null, c2 = null;
  try { c1 = JSON.parse(res1.body); } catch (_) {}
  try { c2 = JSON.parse(res2.body); } catch (_) {}
  check('A9 alice 凭证命中 alice token', c1 && c1.password === 'token_alice', `c1=${JSON.stringify(c1)}`);
  check('A9 bob 凭证命中 bob token', c2 && c2.password === 'token_bob', `c2=${JSON.stringify(c2)}`);
  check('A9 alice 和 bob 凭证不交叉', c1 && c2 && c1.password !== c2.password);

  // 清理
  await httpRequest('DELETE', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://alice@github.com')}`, null, csrf, 3000);
  await httpRequest('DELETE', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://bob@github.com')}`, null, csrf, 3000);
}

// =====================================================================
// A10: 多 Git 平台凭证隔离
// =====================================================================
console.log('\n[A10] 多 Git 平台凭证隔离');
{
  await httpRequest('POST', `${BASE}/api/git/credentials/store`, {
    account: 'https://user@github.com', username: 'user', password: 'gh_token',
  }, csrf, 3000);
  await httpRequest('POST', `${BASE}/api/git/credentials/store`, {
    account: 'https://user@gitee.com', username: 'user', password: 'gitee_token',
  }, csrf, 3000);
  await httpRequest('POST', `${BASE}/api/git/credentials/store`, {
    account: 'https://user@gitlab.company.com', username: 'user', password: 'gl_token',
  }, csrf, 3000);

  let res1 = await httpRequest('GET', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://user@github.com')}`, null, csrf, 3000);
  let res2 = await httpRequest('GET', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://user@gitee.com')}`, null, csrf, 3000);
  let res3 = await httpRequest('GET', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://user@gitlab.company.com')}`, null, csrf, 3000);
  let c1 = null, c2 = null, c3 = null;
  try { c1 = JSON.parse(res1.body); } catch (_) {}
  try { c2 = JSON.parse(res2.body); } catch (_) {}
  try { c3 = JSON.parse(res3.body); } catch (_) {}
  check('A10 github 命中 gh_token', c1 && c1.password === 'gh_token');
  check('A10 gitee 命中 gitee_token', c2 && c2.password === 'gitee_token');
  check('A10 gitlab 命中 gl_token', c3 && c3.password === 'gl_token');

  // List 应列出 3 条凭证
  let resList = await httpRequest('GET', `${BASE}/api/git/credentials/stored`, null, csrf, 3000);
  let list = [];
  try { list = JSON.parse(resList.body); } catch (_) {}
  check('A10 list 列出 3 条凭证', Array.isArray(list) && list.length === 3, `len=${list.length}`);

  // 清理
  await httpRequest('DELETE', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://user@github.com')}`, null, csrf, 3000);
  await httpRequest('DELETE', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://user@gitee.com')}`, null, csrf, 3000);
  await httpRequest('DELETE', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://user@gitlab.company.com')}`, null, csrf, 3000);
}

// =====================================================================
// A3/A4: ASKPASS 两阶段流程——store 后凭证可被 get 命中
// =====================================================================
console.log('\n[A3/A4] ASKPASS 两阶段流程——凭证存储后命中');
{
  // 模拟第一阶段：未存储时 get 返回 404（ASKPASS 未命中）
  let res = await httpRequest('GET', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://charlie@github.com')}`, null, csrf, 3000);
  check('A3 第一阶段：未存储凭证时 get 返回 404', res.status === 404, `status=${res.status}`);

  // 模拟第二阶段：前端弹窗收集凭证 → store → get 命中
  await httpRequest('POST', `${BASE}/api/git/credentials/store`, {
    account: 'https://charlie@github.com', username: 'charlie', password: 'charlie_token',
  }, csrf, 3000);

  res = await httpRequest('GET', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://charlie@github.com')}`, null, csrf, 3000);
  let cred = null;
  try { cred = JSON.parse(res.body); } catch (_) {}
  check('A4 第二阶段：存储后 get 命中凭证', res.status === 200 && cred && cred.password === 'charlie_token',
    `status=${res.status} body=${res.body.slice(0, 200)}`);

  // 清理
  await httpRequest('DELETE', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://charlie@github.com')}`, null, csrf, 3000);
}

// =====================================================================
// A11: 认证失败检测——_heimdall-askpass 子命令 exit 1（未命中 keychain）
// =====================================================================
console.log('\n[A11] ASKPASS 子进程行为——未命中 exit 1');
{
  // 测试 _heimdall-askpass 子命令：未命中 keychain 时 exit 1
  // 注意：此测试验证 ASKPASS 子进程在 keychain 未命中时正确 exit 1
  const askpassResult = spawnSync(HEIMDALL_EXE, ['_heimdall-askpass', "Password for 'https://nonexistent@nowhere.com':"], {
    encoding: 'utf8', timeout: 10000, windowsHide: true,
  });
  check('A11 ASKPASS 未命中 keychain 时 exit 1', askpassResult.status === 1,
    `status=${askpassResult.status} stdout=${askpassResult.stdout.slice(0, 100)}`);

  // 测试 ASKPASS prompt 模式检测（git 直接 exec 不经过 shell）
  const askpassResult2 = spawnSync(HEIMDALL_EXE, ["Password for 'https://nonexistent@nowhere.com':"], {
    encoding: 'utf8', timeout: 10000, windowsHide: true,
  });
  check('A11 ASKPASS prompt 模式检测（无子命令前缀）exit 1', askpassResult2.status === 1,
    `status=${askpassResult2.status} stdout=${askpassResult2.stdout.slice(0, 100)}`);

  // 测试无效 prompt：exit 1
  const askpassResult3 = spawnSync(HEIMDALL_EXE, ['_heimdall-askpass', 'invalid prompt'], {
    encoding: 'utf8', timeout: 10000, windowsHide: true,
  });
  check('A11 ASKPASS 无效 prompt exit 1', askpassResult3.status === 1,
    `status=${askpassResult3.status}`);
}

// =====================================================================
// A11: 认证失败检测——AUTHENTICATION_FAILED 错误码
// =====================================================================
// 说明（R2 N3 修正）：
// - `is_auth_failure` 核心识别逻辑由后端单元测试覆盖
//   （backend/src/git.rs auth_failure_tests：Authentication failed / Invalid username
//    / could not read Username / Permission denied (publickey) / Host key verification 不误判）。
// - 本机 git HTTP 传输受公司代理环境拦截（git 到 127.0.0.1 连接挂起），
//   真实 git push 到 mock 401 服务器不可靠，故 E2E 用 ASKPASS 子进程行为验证替代。
console.log('\n[A11] 认证失败检测——ASKPASS 命中场景（凭证存储后子进程可读到）');
{
  // 先通过 API 存储凭证
  await httpRequest('POST', `${BASE}/api/git/credentials/store`, {
    account: 'https://dave@github.com', username: 'dave', password: 'dave_token',
  }, csrf, 3000);

  // ASKPASS 命中：存储了凭证后，子进程应能读到并 exit 0（输出密码到 stdout）
  const askpassHit = spawnSync(HEIMDALL_EXE, ['_heimdall-askpass', "Password for 'https://dave@github.com':"], {
    encoding: 'utf8', timeout: 10000, windowsHide: true,
  });
  check('A11 ASKPASS 命中已存凭证 exit 0 且输出密码',
    askpassHit.status === 0 && askpassHit.stdout === 'dave_token',
    `status=${askpassHit.status} stdout=${JSON.stringify(askpassHit.stdout)}`);

  // ASKPASS 用户名请求也应命中
  const askpassUserHit = spawnSync(HEIMDALL_EXE, ['_heimdall-askpass', "Username for 'https://dave@github.com':"], {
    encoding: 'utf8', timeout: 10000, windowsHide: true,
  });
  check('A11 ASKPASS 命中已存用户名 exit 0 且输出用户名',
    askpassUserHit.status === 0 && askpassUserHit.stdout === 'dave',
    `status=${askpassUserHit.status} stdout=${JSON.stringify(askpassUserHit.stdout)}`);

  // 清理测试凭证
  await httpRequest('DELETE', `${BASE}/api/git/credentials/stored/${encodeURIComponent('https://dave@github.com')}`, null, csrf, 3000);

  // 删除后 ASKPASS 未命中 exit 1（模拟凭证过期/被删除场景）
  const askpassMiss = spawnSync(HEIMDALL_EXE, ['_heimdall-askpass', "Password for 'https://dave@github.com':"], {
    encoding: 'utf8', timeout: 10000, windowsHide: true,
  });
  check('A11 凭证删除后 ASKPASS 未命中 exit 1（过期场景）',
    askpassMiss.status === 1,
    `status=${askpassMiss.status}`);
}

// =====================================================================
// 清理
// =====================================================================
console.log('\n[Teardown] 关闭后端实例');
child.kill();
killHeimdall();
await waitForPortExit(PORT, 10000);
rmSync(tmpDir, { recursive: true, force: true });

// =====================================================================
// 汇总
// =====================================================================
console.log(`\n===== credential-store E2E: ${passed.length} passed, ${failed.length} failed =====`);
if (failed.length > 0) {
  console.log('Failed:');
  failed.forEach(f => console.log(`  - ${f}`));
  process.exit(1);
}
