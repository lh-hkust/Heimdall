/**
 * A27 merge --abort 测试。
 *
 * L3.1 修复（test-infra-ui-coverage R1）：移除冗余浏览器启动。
 * 原实现用 Playwright 浏览器仅用于（1）获取 CSRF token（2）通过 UI 打开项目
 * （welcome-btn → dialog → fill → confirm）+ 浏览器内 evaluate 调 fetch。
 * 本套件无任何 UI 交互断言，浏览器是不必要开销。改为纯 API 测试：
 * HTTP GET 首页提取 CSRF meta + nodeApi 调用所有端点。
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter, gitIn, nodeApi, TEST_PORT } from './helpers.mjs';

const PORT = TEST_PORT;
const BASE = `http://localhost:${PORT}`;

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'dbg-abort-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });
function g(...a) {
  return gitIn(repoPath, ...a);
}

g('init', '-b', 'main');
fs.writeFileSync(path.join(repoPath, 'c.txt'), 'shared\n');
g('add', '.');
g('commit', '-m', 'base');
// feature branch diverges
g('checkout', '-b', 'feature');
fs.writeFileSync(path.join(repoPath, 'c.txt'), 'feature\n');
g('add', '.');
g('commit', '-m', 'feature change');
g('checkout', 'main');
fs.writeFileSync(path.join(repoPath, 'c.txt'), 'main\n');
g('add', '.');
g('commit', '-m', 'main change');

const { check, summary } = makeReporter();

// ---- 辅助：从首页 HTML 提取 CSRF token（与 clone-test/memory-test 同模式）----
async function getCsrfToken() {
  const res = await fetch(BASE, { signal: AbortSignal.timeout(5000) });
  if (!res.ok) throw new Error(`获取首页失败: ${res.status}`);
  const html = await res.text();
  const m = html.match(/<meta\s+name="heimdall-csrf"\s+content="([^"]+)"/);
  if (!m) throw new Error('CSRF meta tag not found in homepage');
  return m[1];
}

const csrf = await getCsrfToken();
console.log('CSRF token acquired');

async function api(method, ep, body) {
  return nodeApi(BASE, method, ep, body, csrf);
}

// 打开项目（纯 API：POST projects + GET projects find by path 获取 repoId）
const openRes = await api('POST', 'projects', { path: repoPath });
const projects = await api('GET', 'projects', undefined);
const hit = (projects.body || []).find((x) => x.path === repoPath);
const repoId = hit ? hit.id : '';
check('项目打开成功', !!repoId, openRes.status);

console.log('\n[A27] merge --abort（冲突场景）');
// Merge feature into main → conflict expected (same file changed differently).
const conflictMerge = await api('POST', `repos/${repoId}/merge`, { branch: 'feature', mode: 'no_ff' });
console.log('  merge 返回:', conflictMerge.status, JSON.stringify(conflictMerge.body));
check('冲突 merge 返回 CONFLICT', conflictMerge.status === 409);
check('错误码 CONFLICT', conflictMerge.body?.error?.code === 'CONFLICT');

// Status should show merge in progress + conflicted files.
const st = await api('GET', `repos/${repoId}/status`);
check('merge 进行中状态', st.body.merge_in_progress === true);
check('冲突文件标记', st.body.conflicted.length > 0);

// Abort the merge.
const abort = await api('POST', `repos/${repoId}/merge/abort`);
check('merge --abort 200', abort.status === 200);
const st2 = await api('GET', `repos/${repoId}/status`);
check('abort 后 merge 状态清除', st2.body.merge_in_progress === false);
check('abort 后冲突文件消失', st2.body.conflicted.length === 0);

process.exit(summary('A27 结果'));
