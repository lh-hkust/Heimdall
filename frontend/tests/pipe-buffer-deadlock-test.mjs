/**
 * R-回归-1 verification: pipe-buffer deadlock fix.
 *
 * Creates a repo with a 5000-line file (diff output ~180KB, well past the
 * 64KB Windows pipe buffer), then requests the diff through the Heimdall
 * backend API. Before the fix this deadlocked into a 120s GIT_TIMEOUT;
 * after the fix the diff must complete in well under 5 seconds.
 *
 * Self-contained: spawns the backend itself on a random/free port.
 */
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const FRONTEND_DIR = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(FRONTEND_DIR, '..', '..');
const BACKEND_BIN = path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe');

// ---- fixture repo: 5000-line file, modified in worktree ----
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'pipe-buffer-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });
function g(...a) {
  const r = spawnSync('git', ['-c', 'core.autocrlf=false', ...a], { cwd: repoPath, encoding: 'utf8' });
  if (r.status !== 0) throw new Error(`git ${a.join(' ')} failed: ${r.stderr}`);
  return r.stdout.trim();
}
g('init', '-b', 'main');
g('config', 'user.email', 't@t'); g('config', 'user.name', 't');

const filePath = path.join(repoPath, 'big.txt');
const lines = [];
for (let i = 0; i < 5000; i++) lines.push(`line ${i} base content padding padding padding padding`);
fs.writeFileSync(filePath, lines.join('\n') + '\n');
g('add', '.'); g('commit', '-m', 'base');

const lines2 = lines.map((l, i) => (i % 2 === 0 ? l.replace('base', 'changed') : l));
fs.writeFileSync(filePath, lines2.join('\n') + '\n');

// Direct git diff output size (sanity: must exceed 64KB to trigger the bug).
const diffDirect = spawnSync('git', ['diff', '--no-color', '--', 'big.txt'], { cwd: repoPath, encoding: 'utf8' });
const diffBytes = diffDirect.stdout.length;
console.log(`direct git diff output: ${diffBytes} bytes`);
if (diffBytes < 70000) {
  console.error('Fixture too small to exercise the pipe-buffer bug; aborting.');
  process.exit(2);
}

// ---- spawn backend ----
const backendPort = 28731;
const proc = spawn(BACKEND_BIN, [], { env: { ...process.env, HEIMDALL_PORT: String(backendPort) }, stdio: 'ignore' });
process.on('exit', () => { try { proc.kill(); } catch {} });

const BASE = `http://localhost:${backendPort}`;
async function waitReady() {
  for (let i = 0; i < 60; i++) {
    try {
      const res = await fetch(`${BASE}/api/fs/drives`);
      if (res.ok) return;
    } catch {}
    await new Promise(r => setTimeout(r, 250));
  }
  throw new Error('backend did not start');
}

// ---- helpers ----
function gitId(p) {
  return fetch(`${BASE}/api/projects`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Host: `localhost:${backendPort}` },
    body: JSON.stringify({ path: p }),
  }).then(r => r.json());
}

let passed = 0, failed = 0;
function check(name, cond) {
  if (cond) { passed++; console.log(`  OK ${name}`); }
  else { failed++; console.log(`  FAIL ${name}`); }
}

// ---- run ----
await waitReady();
const t0 = Date.now();
const proj = await gitId(repoPath);
const openMs = Date.now() - t0;
console.log(`open project: ${openMs}ms (id=${proj.id})`);
check('open project ok', !!proj.id);

const t1 = Date.now();
const res = await fetch(`${BASE}/api/repos/${proj.id}/diff?path=big.txt`);
const elapsed = Date.now() - t1;
console.log(`diff API: HTTP ${res.status} in ${elapsed}ms`);
check('diff HTTP 200', res.status === 200);
check('diff < 5s (no deadlock)', elapsed < 5000);

if (res.status === 200) {
  const body = await res.json();
  check('diff returns content', Array.isArray(body.left_lines) && Array.isArray(body.right_lines));
  check('diff not empty', body.left_lines.length + body.right_lines.length > 0);
  console.log(`  diff lines: left=${body.left_lines.length} right=${body.right_lines.length}`);
} else {
  const body = await res.text();
  console.log(`  diff body: ${body.slice(0, 300)}`);
}

// Also exercise a big-status (repeated status triggers) to ensure no lingering issue.
const t2 = Date.now();
const st = await fetch(`${BASE}/api/repos/${proj.id}/status`);
const stElapsed = Date.now() - t2;
console.log(`status API: HTTP ${st.status} in ${stElapsed}ms`);
check('status HTTP 200', st.status === 200);
check('status < 5s', stElapsed < 5000);

try { proc.kill(); } catch {}

console.log(`\n===== pipe-buffer-deadlock-test: ${passed} passed, ${failed} failed =====`);
process.exit(failed > 0 ? 1 : 0);
