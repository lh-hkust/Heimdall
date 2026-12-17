/**
 * config-bootstrap 自动化验收测试（对应 Comet change: config-bootstrap / T0 3.1.1）。
 *
 * 覆盖 Scenario：
 *   - 全局配置文件不存在时使用默认值启动（A4）
 *   - 全局配置文件存在时按文件值覆盖默认值——port=3987 实际监听 3987（A5）
 *   - 全局配置文件解析失败时降级默认值并记录错误（A6）
 *   - 环境变量优先级高于配置文件（A7）
 *   - 应用启动后 running 阶段 /api/health 返回 phase=running（A1）
 *   - 测试模式 HEIMDALL_SHUTDOWN_FILE 触发 graceful shutdown（A3）
 *   - /api/about 返回品牌信息 JSON（A9）
 *
 * 该套件**独立于** run-verification.sh 的共享后端实例——它自己 spawn
 * heimdall.exe 子进程（临时配置目录 HEIMDALL_CONFIG_PATH + shutdown 标记文件），
 * 不竞争 2652 端口。因此排在 run-verification.sh 的共享后端套件之外运行。
 *
 * 运行：node tests/config-bootstrap-test.mjs
 */
import { killHeimdallPid } from './helpers.mjs';
import { spawnSync, spawn } from 'node:child_process';
import { existsSync, mkdtempSync, writeFileSync, rmSync, mkdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, '../..');
const EXE_NAME = process.platform === 'win32' ? 'heimdall.exe' : 'heimdall';
const HEIMDALL_EXE = path.join(ROOT, 'backend/target/release', EXE_NAME);

// ---- 端口常量（集中管理；D-20261216-02 测试健壮性加固）----
// 原 A5/A3 用 3000、A7 用 4000：均为 dev server 常用端口。本机 3000 被外部进程
// （EvalMind dev server，0.0.0.0:3000 + [::]:3000）占用时，httpGet('localhost:3000')
// 解析 ::1 优先命中外部进程返回 JSON 404 → 8 条断言假红（审计 D-20261216-02 定性：
// 环境性，产品无缺陷）。改用冷门端口 3987/3988（避开 3000/3001/8080/4000/5000 等
// dev 常用端口）。断言语义完全不变：config.toml 指定端口生效 + 默认 2652 不可达 +
// 环境变量优先级高于配置文件。
const CFG_PORT = 3987;  // A5/A3/A7 场景 config.toml 指定端口
const ENV_PORT = 3988;  // A7 场景 HEIMDALL_PORT 环境变量覆盖端口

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
      res.on('end', () => resolve({ status: res.statusCode, body }));
    });
    req.setTimeout(timeoutMs, () => { req.destroy(new Error('timeout')); });
    req.on('error', reject);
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

// ---- 辅助：等待端口不再可访问（进程退出）----
async function waitForPortExit(port, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await httpGet(`http://localhost:${port}/api/health`, 1500);
      if (res.status !== 200) return true;
    } catch (_) { return true; }
    await new Promise((r) => setTimeout(r, 500));
  }
  return false;
}

// ---- 辅助：等待端口可访问 ----
async function waitForPort(port, timeoutMs = 15000) {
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

// =====================================================================
// Scenario A5: 配置文件存在时按文件值覆盖默认值（port=CFG_PORT 监听 CFG_PORT）
// + A1: /api/health phase=running + A9: /api/about 品牌信息
// =====================================================================
console.log('\n[Scenario A5+A1+A9] config.toml port=3987 生效 + health/about 端点');
{
  killHeimdall();
  await new Promise((r) => setTimeout(r, 1000));
  // 临时配置目录：port=CFG_PORT（3987，冷门端口）
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-cfg-'));
  const cfgPath = path.join(tmpDir, 'config.toml');
  // 注：csrf_token_header 已从 AppConfig 移除（R3 审查问题 1：CSRF header 名是安全协议，
  // 静态常量不可配置）——config.toml 不再包含该字段
  writeFileSync(cfgPath, `port = ${CFG_PORT}\napi_prefix = "/api"\nmax_body_size = 1048576\nmax_recent_projects = 20\n`);

  const env = { ...process.env, HEIMDALL_CONFIG_PATH: cfgPath, HEIMDALL_TEST: '1' };
  delete env.HEIMDALL_PORT;
  const child = spawn(HEIMDALL_EXE, [], { env, windowsHide: true });
  spawnedChildren.push(child);
  let stderrText = '';
  child.stderr.on('data', (d) => { stderrText += d.toString(); });

  // 等待 CFG_PORT 端口就绪
  const ready = await waitForPort(CFG_PORT, 20000);
  check('A5 config.toml port=3987 生效（3987 端口可达）', ready, stderrText.slice(0, 300));

  // 2652 不可达
  let port2652 = false;
  try {
    const res = await httpGet('http://localhost:2652/api/health', 1500);
    port2652 = res.status === 200;
  } catch (_) { port2652 = false; }
  check('A5 2652 端口不可达（config.port 生效而非默认 2652）', !port2652);

  // /api/health 返回 phase=running
  const health = await httpGet(`http://localhost:${CFG_PORT}/api/health`, 3000).catch(() => ({ status: 0, body: '' }));
  let healthPhase = null;
  try { healthPhase = JSON.parse(health.body).phase; } catch (_) {}
  check('A1 /api/health 返回 200 且 phase=running',
    health.status === 200 && healthPhase === 'running',
    `status=${health.status} body=${health.body}`);

  // /api/about 返回品牌信息
  const about = await httpGet(`http://localhost:${CFG_PORT}/api/about`, 3000).catch(() => ({ status: 0, body: '' }));
  let aboutOk = false;
  try {
    const j = JSON.parse(about.body);
    // 2026-11-12 修正：断言仍是 Rebased 时期的 detachhead 品牌（3.6.1 品牌切换后未同步），
    // 与 backend/src/brand/mod.rs 的 Heimdall 品牌真值不一致。改为断言当前品牌。
    aboutOk = j.product_name === 'Heimdall' && j.company === 'Heimdall Project' &&
              j.company_url === 'https://github.com/heimdall-project' &&
              j.motto === 'Local-first Git client by Heimdall' &&
              typeof j.version === 'string' && j.show_splash === false && j.show_ai_promotion === false;
  } catch (_) {}
  check('A9 /api/about 返回品牌信息 JSON', aboutOk, about.body);

  child.kill();
  killHeimdall();
  rmSync(tmpDir, { recursive: true, force: true });
}

// =====================================================================
// Scenario A7: HEIMDALL_PORT=ENV_PORT(3988) 覆盖 config.toml port=CFG_PORT(3987)
// =====================================================================
console.log('\n[Scenario A7] HEIMDALL_PORT 环境变量优先级高于配置文件');
{
  killHeimdall();
  await new Promise((r) => setTimeout(r, 1000));
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-cfg-env-'));
  const cfgPath = path.join(tmpDir, 'config.toml');
  writeFileSync(cfgPath, `port = ${CFG_PORT}\n`);

  const env = { ...process.env, HEIMDALL_CONFIG_PATH: cfgPath, HEIMDALL_TEST: '1', HEIMDALL_PORT: String(ENV_PORT) };
  const child = spawn(HEIMDALL_EXE, [], { env, windowsHide: true });
  spawnedChildren.push(child);
  let stderrText = '';
  child.stderr.on('data', (d) => { stderrText += d.toString(); });

  const ready = await waitForPort(ENV_PORT, 20000);
  check('A7 HEIMDALL_PORT=3988 生效（3988 端口可达）', ready, stderrText.slice(0, 300));

  // CFG_PORT 不可达（环境变量覆盖配置文件）
  let portCfg = false;
  try {
    const res = await httpGet(`http://localhost:${CFG_PORT}/api/health`, 1500);
    portCfg = res.status === 200;
  } catch (_) { portCfg = false; }
  check('A7 3987 端口不可达（环境变量 > 配置文件）', !portCfg);

  child.kill();
  killHeimdall();
  rmSync(tmpDir, { recursive: true, force: true });
}

// =====================================================================
// Scenario A6: 配置文件解析失败降级默认值（2652 启动 + 记录错误）
// =====================================================================
console.log('\n[Scenario A6] 非法 config.toml 降级默认值');
{
  killHeimdall();
  await new Promise((r) => setTimeout(r, 1000));
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-cfg-invalid-'));
  const cfgPath = path.join(tmpDir, 'config.toml');
  writeFileSync(cfgPath, 'this is not valid toml {{{{\n');

  const env = { ...process.env, HEIMDALL_CONFIG_PATH: cfgPath, HEIMDALL_TEST: '1' };
  delete env.HEIMDALL_PORT;
  const child = spawn(HEIMDALL_EXE, [], { env, windowsHide: true });
  spawnedChildren.push(child);
  let stderrText = '';
  child.stderr.on('data', (d) => { stderrText += d.toString(); });

  // 降级默认值 2652 启动
  const ready = await waitForPort(2652, 20000);
  check('A6 非法 config.toml 降级默认值 2652 启动', ready, stderrText.slice(0, 300));
  check('A6 记录解析失败错误到 stderr', stderrText.includes('解析失败'), stderrText.slice(0, 300));

  child.kill();
  killHeimdall();
  rmSync(tmpDir, { recursive: true, force: true });
}

// =====================================================================
// Scenario A4: 配置文件不存在使用默认值（2652 启动）
// =====================================================================
console.log('\n[Scenario A4] 配置文件不存在使用默认值');
{
  killHeimdall();
  await new Promise((r) => setTimeout(r, 1000));
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-cfg-none-'));
  const cfgPath = path.join(tmpDir, 'nonexistent-config.toml');

  const env = { ...process.env, HEIMDALL_CONFIG_PATH: cfgPath, HEIMDALL_TEST: '1' };
  delete env.HEIMDALL_PORT;
  const child = spawn(HEIMDALL_EXE, [], { env, windowsHide: true });
  spawnedChildren.push(child);

  const ready = await waitForPort(2652, 20000);
  check('A4 配置文件不存在使用默认值 2652 启动', ready);

  child.kill();
  killHeimdall();
  rmSync(tmpDir, { recursive: true, force: true });
}

// =====================================================================
// Scenario A3: HEIMDALL_SHUTDOWN_FILE 触发 graceful shutdown（上升沿）
// =====================================================================
console.log('\n[Scenario A3] HEIMDALL_SHUTDOWN_FILE 触发 graceful shutdown');
{
  killHeimdall();
  await new Promise((r) => setTimeout(r, 1000));
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-shutdown-'));
  const cfgPath = path.join(tmpDir, 'config.toml');
  writeFileSync(cfgPath, `port = ${CFG_PORT}\n`);
  const shutdownFile = path.join(tmpDir, 'shutdown.flag');

  // R3 P1-3：上升沿反证——启动前预置标记文件，应用应清理它且不退出
  writeFileSync(shutdownFile, '');

  const env = {
    ...process.env,
    HEIMDALL_CONFIG_PATH: cfgPath,
    HEIMDALL_TEST: '1',
    HEIMDALL_SHUTDOWN_FILE: shutdownFile,
  };
  delete env.HEIMDALL_PORT;
  const child = spawn(HEIMDALL_EXE, [], { env, windowsHide: true });
  spawnedChildren.push(child);
  let stderrText = '';
  child.stderr.on('data', (d) => { stderrText += d.toString(); });

  const ready = await waitForPort(CFG_PORT, 20000);
  check('A3 测试模式启动就绪（3987 端口）', ready, stderrText.slice(0, 300));

  // 反证断言：预置标记文件被启动清理，应用不退出（端口保持可达）
  await new Promise((r) => setTimeout(r, 1500));
  const stillUp = await waitForPort(CFG_PORT, 3000).catch(() => false);
  check('A3 上升沿：预置标记文件被清理且应用不退出', stillUp, stderrText.slice(0, 300));
  check('A3 清理日志出现', stderrText.includes('清理既有 shutdown 标记文件'), stderrText.slice(0, 300));

  // 主路径：启动后新写标记文件 → graceful shutdown 完成
  writeFileSync(shutdownFile, '');

  // 等待应用退出（graceful shutdown 完成）——用端口轮询确认（child.on('exit')
  // 在 GUI 子系统进程下可能因 taskkill 时序不可靠）。
  const exited = await waitForPortExit(CFG_PORT, 20000);
  check('A3 创建标记文件后应用退出（graceful shutdown）', exited, stderrText.slice(0, 500));
  check('A3 shutdown 钩子执行（日志含 "shutdown 钩子执行"）',
    stderrText.includes('shutdown 钩子执行'), stderrText.slice(0, 500));

  killHeimdall();
  rmSync(tmpDir, { recursive: true, force: true });
}

// =====================================================================
// 汇总
// =====================================================================
console.log(`\n===== config-bootstrap 测试: ${passed.length} passed, ${failed.length} failed =====`);
if (failed.length > 0) {
  console.log('失败项:');
  failed.forEach((f) => console.log(`  - ${f}`));
  process.exit(1);
}
process.exit(0);
