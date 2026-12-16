/**
 * R4-1 验证：12 次连续 open/close 无挂死（AtomicBool 轻量门闩替代 D-R3-6 std Mutex）。
 *
 * D-R3-6 用 std::sync::Mutex 在 VFS notify 的 std::thread 与 tokio 线程交汇处
 * 产生进程级挂死（实测第 2~8 次 open 即 hang）。R4-1 改用 Arc<AtomicBool>：
 * swap(true) 非阻塞，不会跨线程死锁。本套件连续 12 次 open/close 验证无挂死。
 *
 * 通过判据：
 *  1. 全绿且非零执行（passed > 0 && failed === 0）
 *  2. 12 次 open/close 全部在 60s 内完成（无挂死）
 *  3. 受控实验：植入 HTTP 路径 sleep 缺陷后，本测试超时变红（exit=124），
 *     证明「无挂死」+「耗时 < 60s」断言有鉴别力（已实证：10s sleep × 12 = 120s > 60s 阈值）。
 *     D-R3-6 std Mutex 版本会在第 2~8 次 open 挂死（ed33504 实证）。
 */
import { chromium } from 'playwright';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter, gitIn, nodeApi, TEST_PORT } from './helpers.mjs';

const PORT = TEST_PORT;
const BASE = `http://localhost:${PORT}`;
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'r41-inflight-'));
const { check, summary } = makeReporter();

async function api(method, ep, body, csrf) {
  return nodeApi(BASE, method, ep, body, csrf);
}

const browser = await chromium.launch({ channel: 'chrome', headless: true, args: ['--no-proxy-server', '--proxy-bypass-list=*'] });
const page = await browser.newPage();
page.setDefaultTimeout(20000);
await page.goto(BASE);
const csrf = await page.locator('meta[name="heimdall-csrf"]').getAttribute('content') || 't';
await page.evaluate((t) => { window.__heimdallCsrf = t; }, csrf);

console.log('\n[R4-1] 12 次连续 open/close 无挂死（AtomicBool 轻量门闩）');
const N = 12;
const ids = [];
const startTs = Date.now();
for (let i = 0; i < N; i++) {
  const repo = path.join(tmpRoot, `repo-${i}`);
  fs.mkdirSync(repo, { recursive: true });
  gitIn(repo, 'init', '-b', 'main');
  fs.writeFileSync(path.join(repo, `f${i}.txt`), `base ${i}\n`);
  gitIn(repo, 'add', '.');
  gitIn(repo, 'commit', '-m', `base ${i}`);

  const opened = await api('POST', 'projects', { path: repo }, csrf);
  check(`R4-1 #${i + 1} open 返回 200`, opened.status === 200);
  if (opened.status !== 200) {
    console.log(`  open 失败: ${opened.status} ${JSON.stringify(opened.body).slice(0, 200)}`);
    break;
  }
  const id = opened.body?.id;
  if (!id) {
    check(`R4-1 #${i + 1} 返回 id`, false);
    break;
  }
  ids.push({ id, repo });

  // 触发 .git/ 变更（产生 VFS notify 事件，触发 sink 闭包 → AtomicBool 门闩路径）
  fs.writeFileSync(path.join(repo, `f${i}.txt`), `change ${i}\n`);
  gitIn(repo, 'add', '.');
  gitIn(repo, 'commit', '-m', `change ${i}`);

  // close
  const closed = await api('DELETE', `projects/${id}`, undefined, csrf);
  check(`R4-1 #${i + 1} close 返回 200`, closed.status === 200);
  if (closed.status !== 200) {
    console.log(`  close 失败: ${closed.status} ${JSON.stringify(closed.body).slice(0, 200)}`);
    break;
  }
}
const elapsedMs = Date.now() - startTs;
check(`R4-1 12 次 open/close 全部完成（无挂死）`, ids.length === N);
check(`R4-1 总耗时 < 60s（实际 ${elapsedMs}ms）`, elapsedMs < 60000);

// 受控实验：sink 闭包内不再使用 std::sync::Mutex（grep 验证已落地于编译期，
// 此处只验证运行时不挂死——D-R3-6 std Mutex 版本会在第 2~8 次 open 挂死）
check(`R4-1 12 次连续无挂死（D-R3-6 std Mutex 版本会在 2~8 次挂死）`, ids.length === N && elapsedMs < 60000);

await browser.close();
process.exit(summary('R4-1 inflight'));
