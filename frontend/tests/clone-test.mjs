/**
 * A28/A29 clone 测试：clone 到新路径 + clone 到已占用路径。
 *
 * L3.1 修复（test-infra-ui-coverage）：移除冗余浏览器启动。
 * 原实现用 Playwright 浏览器仅用于 CSRF token + page.evaluate 调 fetch。
 * 本套件无任何 UI 交互断言，浏览器是不必要开销。改为纯 API 测试：
 * HTTP GET 首页提取 CSRF meta + nodeApi 调用 clone 端点。
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter, nodeApi, TEST_PORT } from './helpers.mjs';

const PORT = TEST_PORT;
const BASE = `http://localhost:${PORT}`;

const { check, summary } = makeReporter();

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'dbg-final-'));
const bare = path.join(tmpRoot, 'origin.git');
spawnSync('git', ['init', '--bare', bare], { encoding: 'utf8', windowsHide: true });

// ---- 辅助：从首页 HTML 提取 CSRF token（与 credential-store-test::getCsrfToken 同模式）----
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

const url = bare.split(path.sep).join('/');

async function api(method, ep, body) {
  return nodeApi(BASE, method, ep, body, csrf);
}

// A28: clone to a fresh path
console.log('\n[A28] Clone 到新路径');
const cloneTarget = path.join(tmpRoot, 'clone-repo');
const cloneRes = await api('POST', 'repos/clone', { url, path: cloneTarget });
console.log('  CLONE (A28):', cloneRes.status, JSON.stringify(cloneRes.body));
check('克隆成功返回 200', cloneRes.status === 200);

// A29: clone to an occupied path
console.log('\n[A29] Clone 到已占用路径');
const occupied = path.join(tmpRoot, 'occupied');
fs.mkdirSync(occupied, { recursive: true });
fs.writeFileSync(path.join(occupied, 'x.txt'), 'occupied');
const cloneFail = await api('POST', 'repos/clone', { url, path: occupied });
console.log('  CLONE EXISTING (A29):', cloneFail.status, JSON.stringify(cloneFail.body));
check('已占用路径正确拒绝返回 409', cloneFail.status === 409);

const exitCode = summary('Clone 测试结果');
// Node 25 / libuv on Windows：`fetch`（undici）的 keep-alive socket 仍在关闭中时
// 立即 process.exit 会触发 `Assertion failed: !(handle->flags & UV_HANDLE_CLOSING)`
// （src\win\async.c:76），使本已全绿的套件以非零码退出、被 runner 记为 FAIL。
// 给事件循环一个短窗口关闭句柄后再退出。
await new Promise((resolve) => setTimeout(resolve, 300));
process.exit(exitCode);
