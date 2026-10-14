import { chromium } from 'playwright';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter } from './helpers.mjs';

const PORT = Number(process.env.HEIMDALL_PORT || 2652);
const BASE = `http://localhost:${PORT}`;

const { check, summary } = makeReporter();

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'dbg-final-'));
const bare = path.join(tmpRoot, 'origin.git');
spawnSync('git', ['init', '--bare', bare], { encoding: 'utf8' });

const browser = await chromium.launch({
  channel: 'chrome', headless: true, args: ['--no-proxy-server'],
});
const page = await browser.newPage();
await page.goto(BASE);
const csrfToken = await page.locator('meta[name="heimdall-csrf"]').getAttribute('content') || 'test-token';
await page.evaluate((t) => { window.__heimdallCsrf = t; }, csrfToken);
await page.waitForTimeout(1500);

const url = bare.split(path.sep).join('/');

// A28: clone to a fresh path
console.log('\n[A28] Clone 到新路径');
const cloneTarget = path.join(tmpRoot, 'clone-repo');
const cloneRes = await page.evaluate(async ({ u, p }) => {
  const res = await fetch('/api/repos/clone', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
    body: JSON.stringify({ url: u, path: p }),
  });
  return { status: res.status, body: await res.json() };
}, { u: url, p: cloneTarget });
console.log('  CLONE (A28):', cloneRes.status, JSON.stringify(cloneRes.body));
check('克隆成功返回 200', cloneRes.status === 200);

// A29: clone to an occupied path
console.log('\n[A29] Clone 到已占用路径');
const occupied = path.join(tmpRoot, 'occupied');
fs.mkdirSync(occupied, { recursive: true });
fs.writeFileSync(path.join(occupied, 'x.txt'), 'occupied');
const cloneFail = await page.evaluate(async ({ u, p }) => {
  const res = await fetch('/api/repos/clone', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
    body: JSON.stringify({ url: u, path: p }),
  });
  return { status: res.status, body: await res.json() };
}, { u: url, p: occupied });
console.log('  CLONE EXISTING (A29):', cloneFail.status, JSON.stringify(cloneFail.body));
check('已占用路径正确拒绝返回 409', cloneFail.status === 409);

await browser.close();
process.exit(summary('Clone 测试结果'));

