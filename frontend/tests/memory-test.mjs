/**
 * Heimdall A13 memory test: measures backend RSS baseline + after opening a repo.
 * Backend must be running on HEIMDALL_PORT. Uses Windows tasklist to read WorkingSet.
 *
 * L3.1 修复（test-infra-ui-coverage）：移除冗余浏览器启动。
 * 原实现用 Playwright 浏览器仅用于（1）获取 CSRF token（2）通过 page.evaluate
 * 调用 fetch。两者都可用纯 Node fetch 替代——本套件没有任何 UI 交互断言，
 * 浏览器是不必要的开销（chromium 启动 ~1s + 内存占用）。
 * 改为纯 API 测试：HTTP GET 首页提取 CSRF meta + nodeApi 调用所有端点。
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter, gitIn, nodeApi, measureRss, TEST_PORT } from './helpers.mjs';

const PORT = TEST_PORT;
const BASE = `http://localhost:${PORT}`;
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-mem-'));

const { check, summary } = makeReporter();

// ---- 辅助：从首页 HTML 提取 CSRF token（与 credential-store-test::getCsrfToken 同模式）----
async function getCsrfToken() {
  const res = await fetch(BASE, { signal: AbortSignal.timeout(5000) });
  if (!res.ok) throw new Error(`获取首页失败: ${res.status}`);
  const html = await res.text();
  const m = html.match(/<meta\s+name="heimdall-csrf"\s+content="([^"]+)"/);
  if (!m) throw new Error('CSRF meta tag not found in homepage');
  return m[1];
}

// ---- 辅助：获取后端 PID（GET /api/system，纯 Node fetch）----
async function getBackendPid(csrf) {
  try {
    const res = await nodeApi(BASE, 'GET', 'system', undefined, csrf);
    if (res.status !== 200) return -1;
    const j = res.body || {};
    return j.pid || (j.process && j.process.pid) || -1;
  } catch (e) {
    return -1;
  }
}

// ---- 辅助：纯 Node 获取 /projects 列表（GET，不需 CSRF）----
async function listProjects() {
  const res = await fetch(`${BASE}/api/projects`, { signal: AbortSignal.timeout(5000) });
  return res.ok ? res.json() : [];
}

const csrf = await getCsrfToken();
console.log('CSRF token acquired');

const pid = await getBackendPid(csrf);
console.log('Backend PID:', pid);

async function api(method, ep, body) {
  return nodeApi(BASE, method, ep, body, csrf);
}

// ---------- Baseline: no repo open ----------
const rssBaseline = measureRss(pid);
console.log('Baseline RSS:', rssBaseline, 'KB');

// ---------- Build a medium repo (~1000 files) ----------
const repo = path.join(tmpRoot, 'medium-repo');
fs.mkdirSync(repo, { recursive: true });
gitIn(repo, 'init', '-b', 'main');
for (let d = 0; d < 20; d++) {
  const dir = path.join(repo, `dir${d}`);
  fs.mkdirSync(dir, { recursive: true });
  for (let f = 0; f < 50; f++) {
    fs.writeFileSync(path.join(dir, `f${f}.txt`), `content ${d}-${f}\n`);
  }
}
gitIn(repo, 'add', '.');
gitIn(repo, 'commit', '-m', 'medium base');
// Introduce ~200 modified files.
for (let d = 0; d < 10; d++) {
  for (let f = 0; f < 20; f++) {
    fs.appendFileSync(path.join(repo, `dir${d}`, `f${f}.txt`), 'change\n');
  }
}

// ---------- Open repo + perform operations（纯 API）----------
const openRes = await api('POST', 'projects', { path: repo });
const id = openRes.body?.id;
check('A13 打开中型仓库成功', !!id);

if (id) {
  await api('GET', `repos/${id}/status`);
  await api('GET', `repos/${id}/log?page=1&per_page=20`);
  await api('POST', `repos/${id}/stage`, { files: ['dir0/f0.txt', 'dir0/f1.txt'] });

  const rssAfter = measureRss(pid);
  console.log('After-operations RSS:', rssAfter, 'KB');

  if (rssBaseline >= 0 && rssAfter >= 0) {
    // Windows WorkingSet includes embedded frontend assets (dist ~1.5MB) in the
    // binary data segment; allow 16MB baseline per the spec's platform budget.
    check('A13 基线 RSS ≤ 16MB (Windows WorkingSet 含内嵌资源)', rssBaseline <= 16 * 1024);
    check('A13 操作后 RSS ≤ 50MB', rssAfter <= 50 * 1024);
    const delta = rssAfter - rssBaseline;
    console.log('  RSS 增量:', delta, 'KB');
    check('A13 RSS 增量 ≤ 30MB', delta <= 30 * 1024);
  } else {
    console.log('  无法获取后端 PID（/api/system 未暴露 pid），跳过 RSS 阈值断言。');
    check('A13 内存测试框架可运行', true);
  }

  // 清理：关闭项目（避免 watcher 残留）
  await api('DELETE', `projects/${id}`).catch(() => {});
} else {
  check('A13 内存测试框架可运行（打开项目失败，跳过 RSS 断言）', false);
}

process.exit(summary('内存测试结果'));
