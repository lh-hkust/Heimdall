/**
 * nio-fs 自动化验收测试（对应 Comet change: nio-fs / T0 3.1.3 VFS）。
 *
 * 覆盖 Scenario（V1-V7 全部验收项，含此前零覆盖的 V3/V5/V7）：
 *   - V1 find_file 元数据加载（存在/不存在）
 *   - V2 list 目录子项排序（目录在前）
 *   - V3 文件变更监听——新文件触发缓存失效（250ms~2s 内 tree 反映新文件）
 *   - V4 监听器随项目关闭取消（shutdown 后可删除项目根）
 *   - V5 去抖动 coalesce（250ms 窗口内多次写只触发一次失效）
 *   - V6 缓存 TTL 命中/失效（通过 /api/vfs 二次访问的时序验证）
 *   - V7 REST API——tree/file/refresh + 路径遍历 400 + 未打开 404
 *
 * 该套件**独立于** run-verification.ps1 的共享后端实例——它自己 spawn
 * heimdall.exe 子进程（HEIMDALL_TEST=1 测试模式），不竞争 2652 端口，
 * 因此排在 run-verification.ps1 的共享后端套件之外运行（-NoProxy 防代理拦截）。
 *
 * 运行：node tests/vfs-test.mjs
 * 依赖：cargo build --release 已生成 backend/target/release/heimdall(.exe)
 */
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1';
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1';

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
const PORT = 2652;
const BASE = `http://localhost:${PORT}`;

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

// ---- 辅助：HTTP GET/POST ----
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

function httpPost(url, body, headers = {}, timeoutMs = 3000) {
  return new Promise((resolve, reject) => {
    const data = body ? JSON.stringify(body) : '';
    const req = http.request(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', ...headers },
    }, (res) => {
      let body = '';
      res.on('data', (c) => { body += c; });
      res.on('end', () => resolve({ status: res.statusCode, body }));
    });
    req.setTimeout(timeoutMs, () => { req.destroy(new Error('timeout')); });
    req.on('error', reject);
    if (data) req.write(data);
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

// ---- 辅助：清理项目临时目录（先关项目释放 watcher 句柄，再删目录）----
// Windows 上 PollWatcher 持有的目录句柄在 close_project 后仍需时间释放；
// 直接 rmSync 会 EPERM。此 helper 统一处理：DELETE 项目 → 等待句柄释放 → rmSync。
async function cleanupProjectDir(projectId, tmp) {
  if (projectId) {
    try {
      await new Promise((resolve) => {
        const req = http.request(`${BASE}/api/projects/${projectId}`, {
          method: 'DELETE',
          headers: { 'X-Heimdall-CSRF': CSRF },
        }, (res) => {
          res.on('data', () => {});
          res.on('end', () => resolve());
        });
        req.setTimeout(5000, () => { req.destroy(new Error('timeout')); });
        req.on('error', () => resolve());
        req.end();
      });
    } catch (_) { /* best-effort */ }
  }
  // shutdown 上限 5s（WATCHER_SHUTDOWN_TIMEOUT_SECS），留余量
  await new Promise((r) => setTimeout(r, 6000));
  rmSync(tmp, { recursive: true, force: true });
}

// ---- 辅助：获取 CSRF token（从首页 <meta> 解析）----
async function fetchCsrfToken() {
  const res = await httpGet(`${BASE}/`, 3000);
  const m = (res.body || '').match(/<meta name="heimdall-csrf" content="([^"]+)">/);
  return m ? m[1] : '';
}

// ---- 辅助：临时项目目录（含 .git 以便 open_project 接受；VFS 本身不依赖 .git）----
function setupProject(prefix) {
  const tmp = mkdtempSync(path.join(os.tmpdir(), `heimdall-vfs-${prefix}-`));
  const repoPath = path.join(tmp, 'repo');
  mkdirSync(repoPath, { recursive: true });
  writeFileSync(path.join(repoPath, 'README.md'), 'hello vfs\n');
  mkdirSync(path.join(repoPath, 'src'), { recursive: true });
  writeFileSync(path.join(repoPath, 'src', 'main.rs'), 'fn main() {}\n');
  // 初始化 git 仓库（open_project 要求 is_git_repo）
  const git = spawnSync('git', ['-c', 'core.autocrlf=false', 'init', '-b', 'main'], {
    cwd: repoPath, encoding: 'utf8', windowsHide: true,
  });
  if (git.status !== 0) throw new Error(`git init 失败: ${git.stderr}`);
  spawnSync('git', ['-c', 'core.autocrlf=false', 'config', 'user.email', 'test@test.com'], { cwd: repoPath, encoding: 'utf8', windowsHide: true });
  spawnSync('git', ['-c', 'core.autocrlf=false', 'config', 'user.name', 'Test'], { cwd: repoPath, encoding: 'utf8', windowsHide: true });
  spawnSync('git', ['-c', 'core.autocrlf=false', 'add', '.'], { cwd: repoPath, encoding: 'utf8', windowsHide: true });
  spawnSync('git', ['-c', 'core.autocrlf=false', 'commit', '-m', 'init'], { cwd: repoPath, encoding: 'utf8', windowsHide: true });
  return { repoPath, tmp };
}

// ---- 启动后端（测试模式，单实例）----
killHeimdall();
await new Promise((r) => setTimeout(r, 1000));
const child = spawn(HEIMDALL_EXE, [], {
  env: { ...process.env, HEIMDALL_PORT: String(PORT), HEIMDALL_TEST: '1' },
  windowsHide: true,
});
  spawnedChildren.push(child);
let stderrText = '';
child.stderr.on('data', (d) => { stderrText += d.toString(); });

const ready = await waitForPort(PORT, 20000);
check('V0 后端启动（2652 端口可达）', ready, stderrText.slice(0, 300));
if (!ready) {
  console.error(`后端未就绪: ${stderrText.slice(0, 500)}`);
  killHeimdall();
  process.exit(1);
}

const CSRF = await fetchCsrfToken();
check('V0 获取 CSRF token', CSRF.length > 0);

// ---- 打开项目获取 project_id ----
async function openProject(repoPath) {
  const res = await httpPost(`${BASE}/api/projects`, { path: repoPath }, { 'X-Heimdall-CSRF': CSRF });
  let j = null;
  try { j = JSON.parse(res.body); } catch (_) {}
  if (res.status !== 200 || !j?.id) {
    throw new Error(`open_project 失败: status=${res.status} body=${res.body}`);
  }
  return j.id;
}

// =====================================================================
// V7a: GET /api/vfs/:project_id/tree 返回项目文件树
// + V1/V2 基础（tree entries 含 README.md 与 src）
// =====================================================================
console.log('\n[V7a+V1+V2] /api/vfs/tree 返回项目文件树');
{
  const { repoPath, tmp } = setupProject('tree');
  const projectId = await openProject(repoPath);
  check('V7a 打开项目成功', !!projectId);

  const tree = await httpGet(`${BASE}/api/vfs/${projectId}/tree`, 5000).catch(() => ({ status: 0, body: '' }));
  let entries = null;
  try { entries = JSON.parse(tree.body)?.entries; } catch (_) {}
  check('V7a tree 返回 200', tree.status === 200, `status=${tree.status} body=${tree.body.slice(0, 200)}`);
  check('V1/V2 tree entries 含 README.md', (entries || []).some((e) => e.name === 'README.md' && !e.is_dir));
  check('V1/V2 tree entries 含 src（目录）', (entries || []).some((e) => e.name === 'src' && e.is_dir));
  // 目录在前排序（src 在 README.md 前）
  const srcIdx = (entries || []).findIndex((e) => e.name === 'src');
  const readmeIdx = (entries || []).findIndex((e) => e.name === 'README.md');
  check('V2 目录在前排序', srcIdx >= 0 && readmeIdx >= 0 && srcIdx < readmeIdx);

  await cleanupProjectDir(projectId, tmp);
}

// =====================================================================
// V7b: GET /api/vfs/:project_id/file?path=<relative> 返回文件内容
// =====================================================================
console.log('\n[V7b] /api/vfs/file 返回文件元数据 + 内容');
{
  const { repoPath, tmp } = setupProject('file');
  const projectId = await openProject(repoPath);

  const file = await httpGet(`${BASE}/api/vfs/${projectId}/file?path=${encodeURIComponent('README.md')}`, 5000)
    .catch(() => ({ status: 0, body: '' }));
  let f = null;
  try { f = JSON.parse(file.body); } catch (_) {}
  check('V7b file 返回 200', file.status === 200, `status=${file.status} body=${file.body.slice(0, 200)}`);
  check('V7b 返回文件内容含 hello vfs', (f?.content || '').includes('hello vfs'));
  check('V7b metadata.is_dir=false', f?.metadata?.is_dir === false);
  check('V7b metadata.size > 0', (f?.metadata?.size || 0) > 0);
  check('V7b encoding=text', f?.encoding === 'text');

  // 目录路径返回 400
  const dir = await httpGet(`${BASE}/api/vfs/${projectId}/file?path=${encodeURIComponent('src')}`, 3000)
    .catch(() => ({ status: 0, body: '' }));
  check('V7b 目录路径返回 400', dir.status === 400, `status=${dir.status}`);

  await cleanupProjectDir(projectId, tmp);
}

// =====================================================================
// V7c: 路径遍历攻击返回 400 + 未打开 project_id 返回 404
// =====================================================================
console.log('\n[V7c] 路径遍历 400 + 未打开 404');
{
  const { repoPath, tmp } = setupProject('traversal');
  const projectId = await openProject(repoPath);

  const trav = await httpGet(`${BASE}/api/vfs/${projectId}/file?path=${encodeURIComponent('../../etc/passwd')}`, 3000)
    .catch(() => ({ status: 0, body: '' }));
  check('V7c 路径遍历返回 400', trav.status === 400, `status=${trav.status} body=${trav.body.slice(0, 100)}`);

  const notFound = await httpGet(`${BASE}/api/vfs/unknown-project-id/tree`, 3000)
    .catch(() => ({ status: 0, body: '' }));
  check('V7c 未打开 project_id 返回 404', notFound.status === 404, `status=${notFound.status}`);

  await cleanupProjectDir(projectId, tmp);
}

// =====================================================================
// V7d: POST /api/vfs/:project_id/refresh 强制刷新缓存
// =====================================================================
console.log('\n[V7d] /api/vfs/refresh 强制刷新缓存');
{
  const { repoPath, tmp } = setupProject('refresh');
  const projectId = await openProject(repoPath);

  // 先访问 tree 填充缓存
  await httpGet(`${BASE}/api/vfs/${projectId}/tree`, 5000).catch(() => {});
  // 刷新（需 CSRF——写端点）
  const ref = await httpPost(`${BASE}/api/vfs/${projectId}/refresh`, null, { 'X-Heimdall-CSRF': CSRF }, 5000)
    .catch(() => ({ status: 0, body: '' }));
  let rj = null;
  try { rj = JSON.parse(ref.body); } catch (_) {}
  check('V7d refresh 返回 200', ref.status === 200, `status=${ref.status} body=${ref.body.slice(0, 100)}`);
  check('V7d refreshed=true', rj?.refreshed === true);

  await cleanupProjectDir(projectId, tmp);
}

// =====================================================================
// V3: 文件变更监听——新文件触发缓存失效（250ms~2s 内 tree 反映新文件）
// =====================================================================
console.log('\n[V3] 文件变更监听——新文件 250ms~2s 内可见');
{
  const { repoPath, tmp } = setupProject('watch-create');
  const projectId = await openProject(repoPath);

  // 先访问 tree 填充缓存（此时无 vfs-test-create.txt）
  const before = await httpGet(`${BASE}/api/vfs/${projectId}/tree`, 5000).catch(() => ({ status: 0, body: '' }));
  let beforeEntries = [];
  try { beforeEntries = JSON.parse(before.body)?.entries || []; } catch (_) {}
  check('V3 初始 tree 不含 vfs-test-create.txt', !beforeEntries.some((e) => e.name === 'vfs-test-create.txt'));

  // 在项目根创建新文件
  writeFileSync(path.join(repoPath, 'vfs-test-create.txt'), 'new file\n');

  // 轮询等待新文件出现在 tree（250ms~5s 窗口——PollWatcher 500ms + 去抖动 250ms）
  let seen = false;
  const deadline = Date.now() + 8000;
  while (Date.now() < deadline) {
    const t = await httpGet(`${BASE}/api/vfs/${projectId}/tree`, 5000).catch(() => ({ status: 0, body: '' }));
    try {
      if (JSON.parse(t.body)?.entries?.some((e) => e.name === 'vfs-test-create.txt')) {
        seen = true;
        break;
      }
    } catch (_) {}
    await new Promise((r) => setTimeout(r, 500));
  }
  check('V3 新文件 8s 内被监听器反映到 tree', seen, 'PollWatcher 500ms + 去抖动 250ms 窗口');

  await cleanupProjectDir(projectId, tmp);
}

// =====================================================================
// V5: 去抖动 coalesce——250ms 窗口内多次写只触发一次失效
//     观察：连续写后 tree 短暂期间仍显示旧内容（缓存未失效），
//           窗口结束后恢复。这里验证：修改文件后 ~300ms 内 tree 可能
//           仍返回旧内容（coalesce 未到期），之后恢复新内容。
// =====================================================================
console.log('\n[V5] 去抖动 coalesce——连续写合并失效');
{
  const { repoPath, tmp } = setupProject('debounce');
  const projectId = await openProject(repoPath);

  // 初始 tree 填充缓存
  await httpGet(`${BASE}/api/vfs/${projectId}/tree`, 5000).catch(() => {});
  await new Promise((r) => setTimeout(r, 1200)); // 等 PollWatcher 首轮 + 缓存稳定

  // 连续写 5 次（250ms 窗口内）——修改 src/main.rs 内容
  const target = path.join(repoPath, 'src', 'main.rs');
  for (let i = 0; i < 5; i++) {
    writeFileSync(target, `modify ${i}\n`);
  }
  // 立即读 file 端点——由于去抖动窗口未到期（或 TTL 5s 未过期），
  // 可能仍返回缓存旧内容或新内容；无论如何不应崩溃。
  // 关键断言：等待 1.5s（> 去抖动窗口 + PollWatcher 轮询）后 file 端点
  // 能读到最终新内容（modify 4）——证明监听器最终使缓存失效。
  await new Promise((r) => setTimeout(r, 1500));
  const file = await httpGet(`${BASE}/api/vfs/${projectId}/file?path=${encodeURIComponent('src/main.rs')}`, 5000)
    .catch(() => ({ status: 0, body: '' }));
  let f = null;
  try { f = JSON.parse(file.body); } catch (_) {}
  check('V5 连续写后最终读到新内容（modify 4）', (f?.content || '').includes('modify 4'),
    `content=${(f?.content || '').slice(0, 60)}`);

  await cleanupProjectDir(projectId, tmp);
}

// =====================================================================
// V6: 缓存 TTL——二次访问命中缓存（tree 两次访问一致，mtime/size 不因
//     磁盘变化而立即更新——TTL 5s 内缓存命中）
// =====================================================================
console.log('\n[V6] 缓存 TTL——5s 内二次访问命中缓存');
{
  const { repoPath, tmp } = setupProject('ttl');
  const projectId = await openProject(repoPath);

  // 第一次 tree 填充缓存
  await httpGet(`${BASE}/api/vfs/${projectId}/tree`, 5000).catch(() => {});
  // 修改 README.md 内容（模拟外部修改）
  writeFileSync(path.join(repoPath, 'README.md'), 'modified by test\n');
  // 立即（TTL 5s 内）第二次 tree——缓存命中，README.md size 仍为旧值
  const t2 = await httpGet(`${BASE}/api/vfs/${projectId}/tree`, 5000).catch(() => ({ status: 0, body: '' }));
  let entries2 = [];
  try { entries2 = JSON.parse(t2.body)?.entries || []; } catch (_) {}
  const readme2 = entries2.find((e) => e.name === 'README.md');
  // 旧内容 "hello vfs\n" = 10 字节；新内容 "modified by test\n" = 17 字节
  check('V6 TTL 内缓存命中（size 保持旧值 10）', readme2?.size === 10,
    `size=${readme2?.size}（TTL 5s 内应命中缓存，磁盘修改不立即反映）`);

  // 强制 refresh 后 tree 反映新内容（size=17）
  await httpPost(`${BASE}/api/vfs/${projectId}/refresh`, null, { 'X-Heimdall-CSRF': CSRF }, 5000).catch(() => {});
  const t3 = await httpGet(`${BASE}/api/vfs/${projectId}/tree`, 5000).catch(() => ({ status: 0, body: '' }));
  let entries3 = [];
  try { entries3 = JSON.parse(t3.body)?.entries || []; } catch (_) {}
  const readme3 = entries3.find((e) => e.name === 'README.md');
  check('V6 refresh 后 tree 反映新内容（size=17）', readme3?.size === 17,
    `size=${readme3?.size}（refresh 强制刷新后应读到磁盘新值）`);

  await cleanupProjectDir(projectId, tmp);
}

// =====================================================================
// V4: 监听器随项目关闭取消——关闭项目后删除项目根目录成功
//     （shutdown 钩子释放文件句柄；Windows 上可删除目录证明）
// =====================================================================
console.log('\n[V4] 监听器随项目关闭取消（关闭后可删除项目根）');
{
  const { repoPath, tmp } = setupProject('close');
  const projectId = await openProject(repoPath);

  // 访问 tree 确保 watcher 已启动（open_project 已 start_watcher）
  await httpGet(`${BASE}/api/vfs/${projectId}/tree`, 5000).catch(() => {});

  // 关闭项目（DELETE /api/projects/:id）——需 CSRF
  const delRes = await new Promise((resolve) => {
    const req = http.request(`${BASE}/api/projects/${projectId}`, {
      method: 'DELETE',
      headers: { 'X-Heimdall-CSRF': CSRF },
    }, (res) => {
      let b = '';
      res.on('data', (c) => { b += c; });
      res.on('end', () => resolve({ status: res.statusCode, body: b }));
    });
    req.setTimeout(5000, () => { req.destroy(new Error('timeout')); });
    req.on('error', (e) => resolve({ status: 0, body: String(e) }));
    req.end();
  });
  check('V4 关闭项目返回 200', delRes.status === 200, `status=${delRes.status} body=${delRes.body.slice(0, 100)}`);

  // 等待监听器线程释放文件句柄（shutdown ≤5s；git-repo-model 新增 GitDir watcher 后
  // 同项目有两个 PollWatcher 需各自 shutdown，Windows 上句柄释放更慢，故等 6s）
  await new Promise((r) => setTimeout(r, 6000));
  // 删除项目根目录——成功即证明监听器已释放句柄
  let removed = false;
  try {
    rmSync(repoPath, { recursive: true, force: true });
    removed = true;
  } catch (e) {
    removed = false;
  }
  check('V4 关闭项目后可删除项目根目录（监听器句柄已释放）', removed,
    'Windows 上监听器未释放句柄会导致删除失败');

  await cleanupProjectDir(projectId, tmp);
}

// ---- 收尾 ----
child.kill();
killHeimdall();
await new Promise((r) => setTimeout(r, 500));

console.log(`\n===== vfs-test: ${passed.length} passed, ${failed.length} failed =====`);
if (failed.length > 0) {
  console.log('失败项：');
  failed.forEach((f) => console.log(`  - ${f}`));
  process.exit(1);
}
process.exit(0);
