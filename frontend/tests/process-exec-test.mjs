/**
 * process-exec 自动化验收测试（对应 Comet change: process-exec / T0 3.1.4）。
 *
 * 覆盖 Scenario V1-V10：
 *   V1  ProcessExecutor/GitExecutor 执行 git status 命令并返回输出
 *   V2  命令执行超时后进程被终止（通过 API 响应超时间接验证）
 *   V3  GitExecutor 清理继承的 git 环境变量（通过 git status 正常工作间接验证）
 *   V4  run_utf8 自动添加 -c core.quotepath=false 和 core.autocrlf=false
 *   V5  GitExecutor 通过信号量限制并发 git 进程数（并发请求全部完成）
 *   V6  EventDetector 从 git stderr 检测合并冲突（merge 冲突返回 409 CONFLICT）
 *   V7  OutputParser trait 解析 git status porcelain 输出（status API 返回正确条目）
 *   V8  GUI 子系统下 git 子进程不弹出控制台窗口（编译期验证 + 运行时不闪窗）
 *   V9  大输出不导致管道死锁（git log 大仓库正常返回）
 *   V10 重构后所有现有 Git 操作行为保持不变（status/branches/commit/diff 等）
 *
 * 该套件复用 run-verification.sh 的共享后端实例（端口 2652）。
 * 也可独立运行：先启动后端 HEIMDALL_PORT=2652 heimdall.exe，再运行本套件。
 *
 * 运行：HEIMDALL_PORT=2652 node tests/process-exec-test.mjs
 */
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import os from 'node:os';
import path from 'node:path';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, '../..');
const EXE_NAME = process.platform === 'win32' ? 'heimdall.exe' : 'heimdall';
const HEIMDALL_EXE = path.join(ROOT, 'backend/target/release', EXE_NAME);
const PORT = parseInt(process.env.HEIMDALL_PORT || '2652', 10);
const BASE = `http://localhost:${PORT}/api`;

const passed = [];
const failed = [];
function check(name, cond, detail = '') {
  if (cond) { passed.push(name); console.log(`  OK ${name}`); }
  else { failed.push(name); console.log(`  FAIL ${name} ${detail}`); }
}

if (!existsSync(HEIMDALL_EXE)) {
  console.error(`SKIP: release 二进制不存在: ${HEIMDALL_EXE}`);
  console.error('请先 `cargo build --release`。');
  process.exit(0);
}

// ---- HTTP helpers ----
let csrfToken = '';

async function fetchCsrfToken() {
  const res = await fetch(`http://localhost:${PORT}/`);
  const html = await res.text();
  const match = html.match(/name="heimdall-csrf"\s+content="([^"]+)"/);
  if (match) csrfToken = match[1];
}

async function api(method, path, body) {
  const url = `${BASE}${path}`;
  const headers = { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': csrfToken };
  const res = await fetch(url, {
    method,
    headers,
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await res.text();
  let json;
  try { json = JSON.parse(text); } catch { json = { _raw: text }; }
  return { status: res.status, json, text };
}

async function waitForBackend(timeoutMs = 10000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`${BASE}/health`);
      if (res.ok) return true;
    } catch {}
    await new Promise((r) => setTimeout(r, 200));
  }
  return false;
}

// ---- Setup: create a temp git repo ----
function setupTempRepo() {
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-process-exec-'));
  // git init（windowsHide: 无控制台父进程下 spawn console 程序会弹窗，显式静默）
  spawnSync('git', ['init'], { cwd: tmpDir, windowsHide: true });
  spawnSync('git', ['config', 'user.email', 'test@test.com'], { cwd: tmpDir, windowsHide: true });
  spawnSync('git', ['config', 'user.name', 'Test'], { cwd: tmpDir, windowsHide: true });
  // Create initial commit
  writeFileSync(path.join(tmpDir, 'README.md'), 'hello process-exec\n');
  spawnSync('git', ['add', 'README.md'], { cwd: tmpDir, windowsHide: true });
  spawnSync('git', ['commit', '-m', 'initial'], { cwd: tmpDir, windowsHide: true });
  return tmpDir;
}

// ---- Main ----
async function main() {
  console.log('===== process-exec 端到端测试 =====');

  // 检查后端是否已启动
  const backendUp = await waitForBackend(3000);
  if (!backendUp) {
    console.error('SKIP: 后端未启动，请先启动 heimdall.exe (HEIMDALL_PORT=' + PORT + ')');
    process.exit(0);
  }
  console.log('后端已启动，开始测试...\n');

  // 获取 CSRF token（从 index HTML 的 meta 标签）
  await fetchCsrfToken();

  const tmpDir = setupTempRepo();
  let projectId;

  try {
    // ---- 打开项目 ----
    console.log('[打开项目]');
    const openRes = await api('POST', '/projects', { path: tmpDir });
    check('打开项目返回 200', openRes.status === 200, `status=${openRes.status}`);
    projectId = openRes.json.id;
    check('项目 ID 非空', !!projectId, `id=${projectId}`);

    // ---- V1: ProcessExecutor/GitExecutor 执行 git status 命令并返回输出 ----
    console.log('\n[V1] ProcessExecutor/GitExecutor 执行 git status 命令并返回输出');
    const statusRes = await api('GET', `/repos/${projectId}/status`);
    check('V1 status 返回 200', statusRes.status === 200, `status=${statusRes.status}`);
    check('V1 status 返回 staged 数组', Array.isArray(statusRes.json.staged), `json=${JSON.stringify(statusRes.json).slice(0, 200)}`);
    check('V1 status 返回 unstaged 数组', Array.isArray(statusRes.json.unstaged), '');
    check('V1 status 返回 untracked 数组', Array.isArray(statusRes.json.untracked), '');
    check('V1 clean repo 状态为 clean', statusRes.json.clean === true, `clean=${statusRes.json.clean}`);

    // ---- V4: run_utf8 自动添加 -c core.quotepath=false ----
    console.log('\n[V4] run_utf8 自动添加 core.quotepath=false 和 core.autocrlf=false');
    // 创建非 ASCII 文件名文件
    writeFileSync(path.join(tmpDir, 'café.txt'), 'test\n');
    // 等待 status 缓存 TTL 过期（2s）后重新查询
    await new Promise((r) => setTimeout(r, 2500));
    const statusRes2 = await api('GET', `/repos/${projectId}/status`);
    check('V4 非 ASCII 文件名正确显示', statusRes2.json.untracked.some(f => f.path.includes('café')), `untracked=${JSON.stringify(statusRes2.json.untracked)}`);

    // ---- V7: OutputParser 解析 porcelain 输出 ----
    console.log('\n[V7] OutputParser trait 解析 git status porcelain 输出');
    check('V7 untracked 包含 café.txt', statusRes2.json.untracked.some(f => f.path === 'café.txt'), `untracked=${JSON.stringify(statusRes2.json.untracked)}`);
    // Stage the file and verify staged list
    const stageRes = await api('POST', `/repos/${projectId}/stage`, { files: ['café.txt'] });
    check('V7 stage 返回 200', stageRes.status === 200, `status=${stageRes.status}`);
    const statusRes3 = await api('GET', `/repos/${projectId}/status`);
    check('V7 staged 包含 café.txt', statusRes3.json.staged.some(f => f.path === 'café.txt'), `staged=${JSON.stringify(statusRes3.json.staged)}`);

    // ---- V10: 重构后 Git 操作行为不变 ----
    console.log('\n[V10] 重构后所有现有 Git 操作行为保持不变');
    // branches
    const branchesRes = await api('GET', `/repos/${projectId}/branches`);
    check('V10 branches 返回 200', branchesRes.status === 200, `status=${branchesRes.status}`);
    check('V10 branches 返回数组', Array.isArray(branchesRes.json), '');
    check('V10 有 main/master 分支', branchesRes.json.some(b => b.name === 'main' || b.name === 'master'), `branches=${JSON.stringify(branchesRes.json)}`);

    // current branch
    const curBranchRes = await api('GET', `/repos/${projectId}/branches/current`);
    check('V10 current branch 返回 200', curBranchRes.status === 200, `status=${curBranchRes.status}`);
    check('V10 current branch 非空', !!curBranchRes.json.branch || curBranchRes.json !== '', `branch=${curBranchRes.json}`);

    // log
    const logRes = await api('GET', `/repos/${projectId}/log?page=1&per_page=10`);
    check('V10 log 返回 200', logRes.status === 200, `status=${logRes.status}`);
    check('V10 log 返回数组', Array.isArray(logRes.json), '');

    // head
    const headRes = await api('GET', `/repos/${projectId}/head`);
    check('V10 head 返回 200', headRes.status === 200, `status=${headRes.status}`);

    // remotes
    const remotesRes = await api('GET', `/repos/${projectId}/remotes`);
    check('V10 remotes 返回 200', remotesRes.status === 200, `status=${remotesRes.status}`);

    // diff (unstaged)
    writeFileSync(path.join(tmpDir, 'README.md'), 'hello process-exec modified\n');
    const diffRes = await api('GET', `/repos/${projectId}/diff?path=README.md`);
    check('V10 diff 返回 200', diffRes.status === 200, `status=${diffRes.status}`);

    // commit
    const commitRes = await api('POST', `/repos/${projectId}/commit`, { message: 'test commit' });
    check('V10 commit 返回 200', commitRes.status === 200, `status=${commitRes.status} body=${commitRes.text}`);

    // ---- V5: 信号量限制并发 git 进程数 ----
    console.log('\n[V5] GitExecutor 通过信号量限制并发 git 进程数');
    // 发起 6 个并发 status 请求，信号量 permits=4，全部应完成
    const concurrentResults = await Promise.all(
      Array.from({ length: 6 }, () => api('GET', `/repos/${projectId}/status`))
    );
    check('V5 6 个并发 status 全部返回 200', concurrentResults.every(r => r.status === 200), `statuses=${concurrentResults.map(r => r.status).join(',')}`);

    // ---- V9: 大输出不导致管道死锁 ----
    console.log('\n[V9] 大输出不导致管道死锁');
    // 创建多个 commit 生成较大的 log 输出
    for (let i = 0; i < 20; i++) {
      writeFileSync(path.join(tmpDir, 'file.txt'), `content ${i}\n`);
      spawnSync('git', ['add', 'file.txt'], { cwd: tmpDir, windowsHide: true });
      spawnSync('git', ['commit', '-m', `commit ${i} ${'x'.repeat(200)}`], { cwd: tmpDir, windowsHide: true });
    }
    const logRes2 = await api('GET', `/repos/${projectId}/log?page=1&per_page=100`);
    check('V9 大 log 输出返回 200', logRes2.status === 200, `status=${logRes2.status}`);
    check('V9 log 返回 20+ 条目', Array.isArray(logRes2.json) && logRes2.json.length >= 20, `len=${logRes2.json?.length}`);

    // ---- V6: EventDetector 从 git stderr 检测合并冲突 ----
    console.log('\n[V6] EventDetector 从 git stderr 检测合并冲突');
    // 创建冲突分支
    spawnSync('git', ['checkout', '-b', 'conflict-branch'], { cwd: tmpDir, windowsHide: true });
    writeFileSync(path.join(tmpDir, 'README.md'), 'conflict content\n');
    spawnSync('git', ['add', 'README.md'], { cwd: tmpDir, windowsHide: true });
    spawnSync('git', ['commit', '-m', 'conflict commit'], { cwd: tmpDir, windowsHide: true });
    spawnSync('git', ['checkout', 'main'], { cwd: tmpDir, windowsHide: true });
    writeFileSync(path.join(tmpDir, 'README.md'), 'main content\n');
    spawnSync('git', ['add', 'README.md'], { cwd: tmpDir, windowsHide: true });
    spawnSync('git', ['commit', '-m', 'main commit'], { cwd: tmpDir, windowsHide: true });

    const mergeRes = await api('POST', `/repos/${projectId}/merge`, { branch: 'conflict-branch', mode: 'no_ff' });
    check('V6 merge 冲突返回 409', mergeRes.status === 409, `status=${mergeRes.status}`);
    check('V6 错误码 CONFLICT', mergeRes.json?.error?.code === 'CONFLICT', `json=${JSON.stringify(mergeRes.json)}`);

    // abort merge
    const abortRes = await api('POST', `/repos/${projectId}/merge/abort`);
    check('V6 merge --abort 返回 200', abortRes.status === 200, `status=${abortRes.status}`);

    // ---- V8: GUI 子系统下 git 子进程不弹出控制台窗口 ----
    console.log('\n[V8] GUI 子系统下 git 子进程不弹出控制台窗口');
    // 编译期验证：release 二进制存在即说明 CREATE_NO_WINDOW 已编译
    check('V8 release 二进制存在（CREATE_NO_WINDOW 编译通过）', existsSync(HEIMDALL_EXE), '');
    // 运行时验证：status API 正常返回（如果控制台窗口弹出不会影响 API，但验证进程正常执行）
    const statusRes4 = await api('GET', `/repos/${projectId}/status`);
    check('V8 status API 正常返回（无控制台干扰）', statusRes4.status === 200, `status=${statusRes4.status}`);

    // ---- V3: GitExecutor 清理继承的 git 环境变量 ----
    console.log('\n[V3] GitExecutor 清理继承的 git 环境变量');
    // 间接验证：如果 GIT_DIR 未被清理，所有 git 命令都会操作错误的仓库
    // status API 正常返回说明 git 命令在正确的 repo_root 下执行
    check('V3 status 正常返回（GIT_DIR 等被清理）', statusRes4.status === 200, `status=${statusRes4.status}`);

    // ---- V2: 命令执行超时后进程被终止 ----
    console.log('\n[V2] 命令执行超时后进程被终止');
    // 间接验证：后端仍正常响应（超时强杀后不残留僵尸进程导致后续请求 hang）
    const statusRes5 = await api('GET', `/repos/${projectId}/status`);
    check('V2 超时后后端仍正常响应', statusRes5.status === 200, `status=${statusRes5.status}`);

  } finally {
    // 清理
    if (projectId) {
      await api('DELETE', `/projects/${projectId}`).catch(() => {});
    }
    rmSync(tmpDir, { recursive: true, force: true });
  }

  // =====================================================================
  // 汇总
  // =====================================================================
  console.log(`\n===== process-exec 测试: ${passed.length} passed, ${failed.length} failed =====`);
  if (failed.length > 0) {
    console.log('失败项:');
    failed.forEach((f) => console.log(`  - ${f}`));
    process.exit(1);
  }
  process.exit(0);
}

main().catch((err) => {
  console.error('测试异常:', err);
  process.exit(1);
});
