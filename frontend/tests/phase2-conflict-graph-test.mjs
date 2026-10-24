/**
 * Heimdall Phase 2 E2E — 三路冲突解决 (7) + Git 日志图 (4) 共 11 个验收场景。
 *
 * 全部走 Node.js 直接 HTTP 调用 (helpers.mjs 的 nodeApi)，不依赖 Playwright。
 * 每个场景使用独立临时 git 仓库，通过 POST /api/projects {path} 获取 repo id。
 * 后端需已在 HEIMDALL_PORT (默认 2652) 运行，BASE = http://localhost:${TEST_PORT}。
 *
 * 冲突场景说明：git merge/rebase 冲突时 spawnSync 返回非零状态码，gitIn 会抛错，
 * 因此冲突创建统一改用 gitRaw（直接 spawnSync，返回 {status, stdout, stderr} 不抛错）。
 *
 * 字段说明（与后端 model.rs 对齐，非任务描述里的笔误字段）：
 *   - ConflictContent: { path, kind, base: Option<String>, ours: Option<String>,
 *                        theirs: Option<String>, binary }
 *   - GraphNode: { hash, short_hash, parents: Vec<String>, author, relative_date,
 *                  message, is_current }
 *   - GraphResponse: { nodes, has_more, cursor: Option<String> }
 */
// Ensure localhost connections bypass any corporate proxy.
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1';
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1';

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { makeReporter, gitIn, nodeApi, TEST_PORT } from './helpers.mjs';

const BASE = `http://localhost:${TEST_PORT}`;

// ---- 获取真实 CSRF token（后端随机生成，从首页 <meta> 解析）----
async function fetchCsrfToken() {
  const res = await fetch(`${BASE}/`);
  const html = await res.text();
  const m = html.match(/<meta name="heimdall-csrf" content="([^"]+)">/);
  return m ? m[1] : 'test-token';
}
const CSRF = await fetchCsrfToken();
console.log(`CSRF token acquired: ${CSRF.slice(0, 6)}…`);

/** 带重试的 API 调用：网络瞬断 / 后端短暂饱和（S9 分页高负载）时重试。
 *  重试上限 6 次，退避 300ms 起翻倍（总窗口 ~19s）；超时 10s 防止请求悬挂。
 *  仅重试网络层错误与 5xx 瞬时错误；4xx（CSRF/校验）与预期错误直接抛出。 */
const FETCH_TIMEOUT_MS = 10_000;
async function apiWithRetry(method, ep, body, retries = 6) {
  let lastErr;
  for (let i = 0; i < retries; i++) {
    try {
      const res = await fetch(BASE + '/api/' + ep, {
        method,
        headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': CSRF },
        body: body ? JSON.stringify(body) : undefined,
        signal: AbortSignal.timeout(FETCH_TIMEOUT_MS),
      });
      const text = await res.text();
      let j = null;
      try { j = JSON.parse(text); } catch (err) { j = { _raw: text }; }
      const r = { status: res.status, body: j };
      // TEMP-DIAG: log non-2xx for diagnosis
      if (res.status >= 400 && process.env.HEIMDALL_DIAG) {
        console.log(`  [DIAG] ${method} /${ep} -> ${res.status} ${JSON.stringify(j)?.slice(0, 160)}`);
      }
      // 5xx（如 git 饱和导致的 500/504）为瞬时后端错误，可重试；4xx 为确定性错误不重试。
      if (res.status >= 500 && res.status < 600) {
        lastErr = new Error(`HTTP ${res.status}: ${ep}`);
        await new Promise((r2) => setTimeout(r2, 300 * (i + 1)));
        continue;
      }
      return r;
    } catch (e) {
      lastErr = e;
      const netErr = e.name === 'TimeoutError' || e.message.includes('fetch failed')
        || e.cause?.code === 'ECONNREFUSED' || e.cause?.code === 'UND_ERR_SOCKET';
      if (netErr) {
        await new Promise((r) => setTimeout(r, 300 * (i + 1)));
        continue;
      }
      throw e;
    }
  }
  throw lastErr;
}

const { check, summary } = makeReporter();

const GIT_MAX_BUFFER = 256 * 1024 * 1024;

/** 直接 spawnSync 调用 git，不抛错；冲突场景必需。返回 {status, stdout, stderr}。 */
function gitRaw(cwd, ...args) {
  return spawnSync('git', ['-c', 'core.autocrlf=false', ...args], {
    cwd,
    encoding: 'utf8',
    maxBuffer: GIT_MAX_BUFFER,
    windowsHide: true,
  });
}

/** 每个场景用独立临时仓库；返回 { repoPath, git, tmp }。git 抛错版用于非冲突操作。 */
function setupRepo(prefix) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), `heimdall-phase2-${prefix}-`));
  const repoPath = path.join(tmp, 'repo');
  fs.mkdirSync(repoPath, { recursive: true });
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 'test@test.com');
  git('config', 'user.name', 'Test');
  return { repoPath, git, tmp };
}

/** 通过 POST /api/projects 打开仓库，返回 repo id。 */
async function openRepo(repoPath) {
  const r = await apiWithRetry('POST', 'projects', { path: repoPath });
  return r.body?.id;
}

/** 场景隔离：单个场景抛错不影响后续场景。 */
let scenarioCount = 0;
async function scenario(label, fn) {
  scenarioCount++;
  console.log(`\n${label}`);
  try {
    await fn();
  } catch (e) {
    console.log(`  FAIL ${label} 执行异常（已隔离，继续后续场景）: ${String(e).slice(0, 200)}`);
    check(`${label} 未崩溃继续`, false);
  }
  // 场景间短暂延迟：给后端喘息时间，避免 S9 分页高负载后端口/状态竞争导致后续 fetch 被拒。
  await new Promise((r) => setTimeout(r, 200));
}

// =====================================================================
// 三路冲突解决（7 个场景）
// =====================================================================

// S1: 三路冲突解决——加载三版本
await scenario('[S1] 三路冲突解决——加载三版本', async () => {
  const { repoPath, git } = setupRepo('merge-conflict');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'init');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nFEATURE\nline3\n');
  git('add', '.');
  git('commit', '-m', 'feature change');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nMAIN\nline3\n');
  git('add', '.');
  git('commit', '-m', 'main change');
  // merge 产生冲突（git 非零退出，用 gitRaw）
  const m = gitRaw(repoPath, 'merge', 'feature');
  check('S1 git merge 产生冲突（非零退出）', m.status !== 0);

  const repoId = await openRepo(repoPath);
  check('S1 打开仓库成功', !!repoId);

  // status 应标记 merge 进行中 + 冲突文件
  const st = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  check('S1 status merge_in_progress=true', st.body?.merge_in_progress === true);
  check('S1 status conflicted 含 file.txt', (st.body?.conflicted || []).some((e) => e.path === 'file.txt'));

  const resp = await apiWithRetry('GET', `repos/${repoId}/conflict?path=file.txt`, null);
  check('S1 GET conflict 返回 200', resp.status === 200);
  check('S1 返回 path=file.txt', resp.body?.path === 'file.txt');
  check('S1 base 版本含 line2', (resp.body?.base || '').includes('line2'));
  check('S1 ours 版本含 MAIN', (resp.body?.ours || '').includes('MAIN'));
  check('S1 theirs 版本含 FEATURE', (resp.body?.theirs || '').includes('FEATURE'));
  check('S1 kind 为 UU', resp.body?.kind === 'UU');
  check('S1 binary=false', resp.body?.binary === false);
});

// S2: 三路冲突解决——解决后标记
await scenario('[S2] 三路冲突解决——解决后标记', async () => {
  const { repoPath, git } = setupRepo('resolve-mark');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'init');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nFEATURE\nline3\n');
  git('add', '.');
  git('commit', '-m', 'feature change');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nMAIN\nline3\n');
  git('add', '.');
  git('commit', '-m', 'main change');
  const m = gitRaw(repoPath, 'merge', 'feature');
  check('S2 merge 产生冲突', m.status !== 0);

  const repoId = await openRepo(repoPath);
  check('S2 打开仓库成功', !!repoId);

  const before = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  check('S2 解决前冲突列表含 file.txt', (before.body?.conflicted || []).some((e) => e.path === 'file.txt'));

  const resolvedContent = 'line1\nRESOLVED\nline3\n';
  const r = await apiWithRetry(
    'POST',
    `repos/${repoId}/conflict/resolve?path=file.txt`,
    { content: resolvedContent },
  );
  check('S2 POST resolve 返回 200', r.status === 200);
  check('S2 resolve 返回 resolved=true', r.body?.resolved === true);

  // 工作区文件应被写回解决内容
  check('S2 工作区文件含 RESOLVED', fs.readFileSync(path.join(repoPath, 'file.txt'), 'utf8').includes('RESOLVED'));

  // git add 应已执行：冲突列表中 file.txt 消失
  const after = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  check('S2 解决后冲突列表不再含 file.txt', !(after.body?.conflicted || []).some((e) => e.path === 'file.txt'));
  // 已 stage
  check('S2 file.txt 已暂存', (after.body?.staged || []).some((e) => e.path === 'file.txt'));
});

// S3: 三路冲突——deleted by us 类型（DU）
// ours（当前 main）删除文件、theirs（feature）修改文件 → merge 冲突为 DU
await scenario('[S3] 三路冲突——deleted by us 类型 (DU)', async () => {
  const { repoPath, git } = setupRepo('du-conflict');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'init');
  git('checkout', '-b', 'feature');
  // feature 修改文件
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nFEATURE\nline3\n');
  git('add', '.');
  git('commit', '-m', 'feature modify');
  git('checkout', 'main');
  // main 删除文件
  fs.rmSync(path.join(repoPath, 'file.txt'));
  git('add', '.');
  git('commit', '-m', 'main delete');
  const m = gitRaw(repoPath, 'merge', 'feature');
  check('S3 merge 产生冲突', m.status !== 0);

  const repoId = await openRepo(repoPath);
  check('S3 打开仓库成功', !!repoId);

  const resp = await apiWithRetry('GET', `repos/${repoId}/conflict?path=file.txt`, null);
  check('S3 GET conflict 返回 200', resp.status === 200);
  // DU 类型：ours（stage 2）不存在 → ours 为 null/空
  check('S3 ours 为空（已删除）', resp.body?.ours === null || resp.body?.ours === '');
  // theirs（stage 3）存在 → 含 FEATURE
  check('S3 theirs 含 FEATURE', (resp.body?.theirs || '').includes('FEATURE'));
  // base（stage 1）存在
  check('S3 base 含 line2', (resp.body?.base || '').includes('line2'));
  check('S3 kind 为 DU', resp.body?.kind === 'DU');
});

// S4: 三路冲突——both added 类型（AA）
// 双方都新增同一文件（base 无此文件）→ AA
await scenario('[S4] 三路冲突——both added 类型 (AA)', async () => {
  const { repoPath, git } = setupRepo('aa-conflict');
  fs.writeFileSync(path.join(repoPath, 'base.txt'), 'base\n');
  git('add', '.');
  git('commit', '-m', 'init');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'new.txt'), 'feature content\n');
  git('add', '.');
  git('commit', '-m', 'feature add new.txt');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'new.txt'), 'main content\n');
  git('add', '.');
  git('commit', '-m', 'main add new.txt');
  const m = gitRaw(repoPath, 'merge', 'feature');
  check('S4 merge 产生冲突', m.status !== 0);

  const repoId = await openRepo(repoPath);
  check('S4 打开仓库成功', !!repoId);

  const resp = await apiWithRetry('GET', `repos/${repoId}/conflict?path=new.txt`, null);
  check('S4 GET conflict 返回 200', resp.status === 200);
  // AA 类型：base（stage 1）不存在 → base 为 null/空
  check('S4 base 为空（双方新增）', resp.body?.base === null || resp.body?.base === '');
  check('S4 ours 含 main content', (resp.body?.ours || '').includes('main content'));
  check('S4 theirs 含 feature content', (resp.body?.theirs || '').includes('feature content'));
  check('S4 kind 为 AA', resp.body?.kind === 'AA');
});

// S5: 三路冲突——rebase 场景反转
// rebase 产生冲突：GET conflict 左栏=被变基分支（ours 被交换为 feature）、右栏=上游
await scenario('[S5] 三路冲突——rebase 场景反转', async () => {
  const { repoPath, git } = setupRepo('rebase-reverse');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'init');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nFEATURE\nline3\n');
  git('add', '.');
  git('commit', '-m', 'feature change');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nMAIN\nline3\n');
  git('add', '.');
  git('commit', '-m', 'main change');
  git('checkout', 'feature');
  // rebase main 产生冲突（git 非零退出）
  const rb = gitRaw(repoPath, 'rebase', 'main');
  check('S5 rebase 产生冲突', rb.status !== 0);

  const repoId = await openRepo(repoPath);
  check('S5 打开仓库成功', !!repoId);

  // status 应标记 rebase 进行中
  const st = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  check('S5 status rebase_in_progress=true', st.body?.rebase_in_progress === true);

  const resp = await apiWithRetry('GET', `repos/${repoId}/conflict?path=file.txt`, null);
  check('S5 GET conflict 返回 200', resp.status === 200);
  // rebase 场景 ours/theirs 被交换：ours=被变基分支(feature, 含 FEATURE)、theirs=上游(main, 含 MAIN)
  check('S5 ours（被变基分支）含 FEATURE', (resp.body?.ours || '').includes('FEATURE'));
  check('S5 theirs（上游）含 MAIN', (resp.body?.theirs || '').includes('MAIN'));
  check('S5 base 含 line2', (resp.body?.base || '').includes('line2'));
  // kind 应带 -rebase 后缀
  check('S5 kind 带 -rebase 标记', (resp.body?.kind || '').includes('rebase'));
});

// S6: rebase 中止
await scenario('[S6] rebase 中止', async () => {
  const { repoPath, git } = setupRepo('rebase-abort');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'init');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nFEATURE\nline3\n');
  git('add', '.');
  git('commit', '-m', 'feature change');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nMAIN\nline3\n');
  git('add', '.');
  git('commit', '-m', 'main change');
  git('checkout', 'feature');

  // 记录 rebase 前 HEAD
  const headBefore = git('rev-parse', 'HEAD');
  const rb = gitRaw(repoPath, 'rebase', 'main');
  check('S6 rebase 产生冲突', rb.status !== 0);

  const repoId = await openRepo(repoPath);
  check('S6 打开仓库成功', !!repoId);

  const stBefore = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  check('S6 中止前 rebase_in_progress=true', stBefore.body?.rebase_in_progress === true);

  const ab = await apiWithRetry('POST', `repos/${repoId}/rebase/abort`, null);
  check('S6 POST rebase/abort 返回 200', ab.status === 200);
  check('S6 abort 返回 aborted=true', ab.body?.aborted === true);

  const stAfter = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  check('S6 中止后 rebase_in_progress=false', stAfter.body?.rebase_in_progress === false);
  check('S6 中止后冲突列表为空', (stAfter.body?.conflicted || []).length === 0);

  // HEAD 应回到 rebase 前
  const headAfter = git('rev-parse', 'HEAD');
  check('S6 HEAD 回到 rebase 前', headAfter === headBefore);
});

// S7: 三路冲突——部分解决与继续（3 个冲突文件解决 2 个）
await scenario('[S7] 三路冲突——部分解决与继续', async () => {
  const { repoPath, git } = setupRepo('partial-resolve');
  // 3 个独立文件，各自产生冲突
  for (const f of ['a.txt', 'b.txt', 'c.txt']) {
    fs.writeFileSync(path.join(repoPath, f), `${f} base\n`);
  }
  git('add', '.');
  git('commit', '-m', 'init');
  git('checkout', '-b', 'feature');
  for (const f of ['a.txt', 'b.txt', 'c.txt']) {
    fs.writeFileSync(path.join(repoPath, f), `${f} feature\n`);
  }
  git('add', '.');
  git('commit', '-m', 'feature changes');
  git('checkout', 'main');
  for (const f of ['a.txt', 'b.txt', 'c.txt']) {
    fs.writeFileSync(path.join(repoPath, f), `${f} main\n`);
  }
  git('add', '.');
  git('commit', '-m', 'main changes');
  const m = gitRaw(repoPath, 'merge', 'feature');
  check('S7 merge 产生冲突', m.status !== 0);

  const repoId = await openRepo(repoPath);
  check('S7 打开仓库成功', !!repoId);

  const st0 = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  check('S7 初始 3 个冲突文件', (st0.body?.conflicted || []).length === 3);

  // 解决 a.txt 和 b.txt，保留 c.txt 未解决
  for (const f of ['a.txt', 'b.txt']) {
    const r = await apiWithRetry(
      'POST',
      `repos/${repoId}/conflict/resolve?path=${f}`,
      { content: `${f} resolved\n` },
    );
    check(`S7 解决 ${f} 返回 200`, r.status === 200);
  }

  const st1 = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  const conflicted1 = st1.body?.conflicted || [];
  check('S7 解决 2 个后冲突列表剩 1 个', conflicted1.length === 1);
  check('S7 剩余冲突为 c.txt', conflicted1.some((e) => e.path === 'c.txt'));
  check('S7 a.txt 不在冲突列表', !conflicted1.some((e) => e.path === 'a.txt'));
  check('S7 b.txt 不在冲突列表', !conflicted1.some((e) => e.path === 'b.txt'));

  // merge 仍进行中（c.txt 未解决）
  check('S7 merge_in_progress 仍为 true', st1.body?.merge_in_progress === true);

  // 未解决的 c.txt 仍可通过 GET conflict 访问三版本
  const cResp = await apiWithRetry('GET', `repos/${repoId}/conflict?path=c.txt`, null);
  check('S7 未解决 c.txt 仍可 GET conflict', cResp.status === 200);
  check('S7 c.txt ours 含 main', (cResp.body?.ours || '').includes('main'));
  check('S7 c.txt theirs 含 feature', (cResp.body?.theirs || '').includes('feature'));
});

// =====================================================================
// Git 日志图（4 个场景）
// =====================================================================

// S8: Git 日志图——跨分支提交历史
await scenario('[S8] Git 日志图——跨分支提交历史', async () => {
  const { repoPath, git } = setupRepo('graph-cross-branch');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'commit on main 1');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'b.txt'), 'b\n');
  git('add', '.');
  git('commit', '-m', 'commit on feature');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'c.txt'), 'c\n');
  git('add', '.');
  git('commit', '-m', 'commit on main 2');

  const repoId = await openRepo(repoPath);
  check('S8 打开仓库成功', !!repoId);

  const resp = await apiWithRetry('GET', `repos/${repoId}/graph?page=1&per_page=100`, null);
  check('S8 GET graph 返回 200', resp.status === 200);
  const nodes = resp.body?.nodes || [];
  check('S8 返回节点数 >= 3', nodes.length >= 3);
  // 每个节点应含 hash/parents/author/message 字段
  check('S8 节点含 hash', nodes.every((n) => typeof n.hash === 'string' && n.hash.length > 0));
  check('S8 节点含 parents 数组', nodes.every((n) => Array.isArray(n.parents)));
  check('S8 节点含 author', nodes.every((n) => typeof n.author === 'string'));
  check('S8 节点含 message', nodes.every((n) => typeof n.message === 'string'));
  // 至少有一个节点标记 is_current
  check('S8 至少一个 is_current 节点', nodes.some((n) => n.is_current === true));
  // 含跨分支提交 message
  const msgs = nodes.map((n) => n.message).join('\n');
  check('S8 含 feature 分支提交', msgs.includes('commit on feature'));
  check('S8 含 main 分支提交', msgs.includes('commit on main'));
});

// S9: 日志图——分页边连续性
await scenario('[S9] 日志图——分页边连续性', async () => {
  const { repoPath, git } = setupRepo('graph-paging');
  // 生成 120 个提交
  for (let i = 1; i <= 120; i++) {
    fs.writeFileSync(path.join(repoPath, `f${i}.txt`), `content ${i}\n`);
    git('add', '.');
    git('commit', '-m', `commit ${i}`);
  }

  const repoId = await openRepo(repoPath);
  check('S9 打开仓库成功', !!repoId);

  const p1 = await apiWithRetry('GET', `repos/${repoId}/graph?page=1&per_page=100`, null);
  check('S9 第 1 页返回 200', p1.status === 200);
  const page1 = p1.body?.nodes || [];
  check('S9 第 1 页 100 个节点', page1.length === 100);
  check('S9 第 1 页 has_more=true', p1.body?.has_more === true);

  const p2 = await apiWithRetry('GET', `repos/${repoId}/graph?page=2&per_page=100`, null);
  check('S9 第 2 页返回 200', p2.status === 200);
  const page2 = p2.body?.nodes || [];
  check('S9 第 2 页 20 个节点', page2.length === 20);
  check('S9 第 2 页 has_more=false', p2.body?.has_more === false);

  // 无重复：两页 hash 集合不相交
  const set1 = new Set(page1.map((n) => n.hash));
  const set2 = new Set(page2.map((n) => n.hash));
  const overlap = [...set1].filter((h) => set2.has(h));
  check('S9 两页无重复 hash', overlap.length === 0);

  // 无缺失：两页合计 120 个唯一 hash
  const all = new Set([...set1, ...set2]);
  check('S9 两页合计 120 唯一节点', all.size === 120);
});

// S10: 日志图——线性历史退化
await scenario('[S10] 日志图——线性历史退化', async () => {
  const { repoPath, git } = setupRepo('graph-linear');
  for (let i = 1; i <= 5; i++) {
    fs.writeFileSync(path.join(repoPath, `f${i}.txt`), `content ${i}\n`);
    git('add', '.');
    git('commit', '-m', `linear commit ${i}`);
  }

  const repoId = await openRepo(repoPath);
  check('S10 打开仓库成功', !!repoId);

  const resp = await apiWithRetry('GET', `repos/${repoId}/graph?page=1&per_page=100`, null);
  check('S10 GET graph 返回 200', resp.status === 200);
  const nodes = resp.body?.nodes || [];
  check('S10 返回 5 个节点', nodes.length === 5);
  check('S10 has_more=false', resp.body?.has_more === false);

  // 线性历史：除第一个（根提交）外，每个节点 parents 恰好 1 个
  const nonRoot = nodes.filter((n) => n.parents.length > 0);
  check('S10 非根节点 parents 恰好 1 个', nonRoot.every((n) => n.parents.length === 1));
  check('S10 根提交 parents 为空', nodes.some((n) => n.parents.length === 0));

  // 节点按 date-order 排列，最新提交应为第一个节点
  check('S10 首节点为最新提交 (linear commit 5)', nodes[0]?.message === 'linear commit 5');
  check('S10 首节点 is_current=true', nodes[0]?.is_current === true);
});

// S11: 日志图——merge commit 双父边
await scenario('[S11] 日志图——merge commit 双父边', async () => {
  const { repoPath, git } = setupRepo('graph-merge-parents');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'b.txt'), 'b\n');
  git('add', '.');
  git('commit', '-m', 'feature commit');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'c.txt'), 'c\n');
  git('add', '.');
  git('commit', '-m', 'main commit');
  // merge feature into main（--no-ff 保证产生 merge commit）
  git('merge', '--no-ff', 'feature', '-m', 'merge feature into main');

  const repoId = await openRepo(repoPath);
  check('S11 打开仓库成功', !!repoId);

  const resp = await apiWithRetry('GET', `repos/${repoId}/graph?page=1&per_page=100`, null);
  check('S11 GET graph 返回 200', resp.status === 200);
  const nodes = resp.body?.nodes || [];
  check('S11 返回节点数 >= 4', nodes.length >= 4);

  // 存在 merge commit：parents 含 2 个
  const mergeNodes = nodes.filter((n) => n.parents.length === 2);
  check('S11 存在双父 merge commit', mergeNodes.length >= 1);
  // merge commit message 应为指定的合并消息
  check('S11 merge commit 含合并消息', mergeNodes.some((n) => n.message.includes('merge feature')));
  // 当前 HEAD 应为 merge commit
  const current = nodes.find((n) => n.is_current);
  check('S11 当前节点为 merge commit', current && current.parents.length === 2);
});

// =====================================================================
// rebase continue（补充验收：审计指出 rebase/continue 端点未测）
// =====================================================================

// S12: rebase 冲突后 resolve 全部文件 → POST rebase/continue → 完成变基
await scenario('[S12] rebase 冲突解决后 continue', async () => {
  const { repoPath, git } = setupRepo('rebase-continue');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'init');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nFEATURE\nline3\n');
  git('add', '.');
  git('commit', '-m', 'feature change');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'file.txt'), 'line1\nMAIN\nline3\n');
  git('add', '.');
  git('commit', '-m', 'main change');
  git('checkout', 'feature');
  const rb = gitRaw(repoPath, 'rebase', 'main');
  check('S12 rebase 产生冲突', rb.status !== 0);

  const repoId = await openRepo(repoPath);
  check('S12 打开仓库成功', !!repoId);

  const stBefore = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  check('S12 continue 前 rebase_in_progress=true', stBefore.body?.rebase_in_progress === true);
  check('S12 冲突列表含 file.txt', (stBefore.body?.conflicted || []).some((e) => e.path === 'file.txt'));

  // 解决全部冲突文件：写回合并内容并 git add。
  const resolved = 'line1\nRESOLVED\nline3\n';
  const r = await apiWithRetry(
    'POST',
    `repos/${repoId}/conflict/resolve?path=file.txt`,
    { content: resolved },
  );
  check('S12 resolve 返回 200', r.status === 200);

  const stMid = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  check('S12 解决后冲突列表为空', (stMid.body?.conflicted || []).length === 0);

  // POST rebase/continue → 200，rebase 完成（rebase_in_progress=false）。
  const cont = await apiWithRetry('POST', `repos/${repoId}/rebase/continue`, null);
  check('S12 POST rebase/continue 返回 200', cont.status === 200);
  check('S12 continue 返回 continued=true', cont.body?.continued === true);

  const stAfter = await apiWithRetry('GET', `repos/${repoId}/status`, null);
  check('S12 continue 后 rebase_in_progress=false', stAfter.body?.rebase_in_progress === false);
  check('S12 continue 后无冲突', (stAfter.body?.conflicted || []).length === 0);

  // 工作区文件应为解决后的合并内容。
  check('S12 工作区文件为合并内容', fs.readFileSync(path.join(repoPath, 'file.txt'), 'utf8').includes('RESOLVED'));
  // 变基后的提交应应用在 main 之上。
  const log = git('log', '--oneline', '-3');
  check('S12 提交历史含 feature change', log.includes('feature change'));
  check('S12 提交历史含 main change', log.includes('main change'));
});

// S13: 无进行中 rebase 时 continue → 400 防护
await scenario('[S13] rebase continue——无进行中 rebase 拒绝', async () => {
  const { repoPath, git } = setupRepo('rebase-continue-guard');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  const repoId = await openRepo(repoPath);
  check('S13 打开仓库成功', !!repoId);

  const cont = await apiWithRetry('POST', `repos/${repoId}/rebase/continue`, null);
  check('S13 无 rebase 时 continue 返回 400', cont.status === 400);
  check('S13 错误信息含 rebase', String(cont.body?.error?.message || '').includes('rebase'));
});

console.log(`\n共执行 ${scenarioCount} 个场景（每个场景独立隔离，单个失败不中断整体）`);
process.exit(summary('Phase 2 冲突解决 + 日志图') === 0 ? 0 : 1);
