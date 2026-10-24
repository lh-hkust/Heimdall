/**
 * Heimdall Phase 2 验收测试：Stash / Tag / Blame / Reset / 项目历史 / 分支删除。
 *
 * 覆盖 22 个验收场景：
 *   Stash 管理（5）+ Tag 管理（4）+ Blame（3）+ Reset --hard（3）
 *   + 项目历史管理（3）+ 分支删除（4）
 *
 * 约束：
 *   - 仅用 Node.js 直接 HTTP 调用后端 API（helpers.mjs 的 nodeApi），不使用 Playwright。
 *   - 后端已在 HEIMDALL_PORT（默认 2652）运行；访问一律用 localhost（避开代理回环拦截）。
 *   - CSRF token 从首页 <meta name="heimdall-csrf"> 动态获取（后端会校验真实 token）。
 *   - 每个场景创建自己的临时 git 仓库，通过 POST /api/projects {path} 获取 repo id。
 *   - 文件末尾 process.exit(summary(...) === 0 ? 0 : 1)。
 *
 * 注意：
 *   - reset 端点 mode:"hard" 执行 git reset --hard（丢弃工作区与暂存区变更）。
 *   - reset 端点对 hard 模式在 merge/rebase 进行中显式拦截（409 MERGE_IN_PROGRESS）。
 *   - stash-show 端点返回 { id, files, diff }（git stash show -p --stat）。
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

async function fetchCsrfToken() {
  const res = await fetch(`${BASE}/`);
  const html = await res.text();
  const m = html.match(/<meta name="heimdall-csrf" content="([^"]+)">/);
  return m ? m[1] : 'test-token';
}
const CSRF = await fetchCsrfToken();
const { check, summary } = makeReporter();

// ---- 临时仓库工厂 --------------------------------------------------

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

/** 直接 spawn git，不因非零退出码抛错（用于构造冲突等场景）。 */
function gitRaw(cwd, ...args) {
  return spawnSync('git', ['-c', 'core.autocrlf=false', ...args], {
    cwd,
    encoding: 'utf8',
    maxBuffer: 256 * 1024 * 1024,
    windowsHide: true,
  });
}

async function openRepo(repoPath) {
  const r = await api('POST', 'projects', { path: repoPath });
  return r.body?.id;
}

/** 带重试的 API 调用：网络瞬断 / 后端短暂饱和时重试。
 *  重试上限 6 次，退避 300ms 起翻倍；超时 10s 防止请求悬挂。
 *  仅重试网络层错误与 5xx 瞬时错误；4xx 确定性错误直接抛出。 */
const FETCH_TIMEOUT_MS = 10_000;
async function api(method, ep, body, retries = 6) {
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

/** 场景隔离：单个场景抛错只记 FAIL，不中断后续场景。 */
async function scenario(label, fn) {
  try {
    await fn();
  } catch (e) {
    console.log(`  FAIL ${label} 执行异常（已隔离，继续后续场景）: ${String(e).slice(0, 200)}`);
    check(`${label} 未崩溃继续`, false);
  }
  // 场景间短暂延迟：给后端喘息时间，避免端口/状态竞争导致后续 fetch 被拒。
  await new Promise((r) => setTimeout(r, 200));
}

// ====================================================================
// Stash 管理（4 个）
// ====================================================================

await scenario('[S1] Stash 管理——完整 UI', async () => {
  console.log('\n[S1] Stash 管理——完整 UI');
  const { repoPath, git } = setupRepo('stash-full');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  // 制造未提交变更。
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\nchanged\n');
  const id = await openRepo(repoPath);

  const before = await api('GET', `repos/${id}/stash`);
  check('stash 初始为空', Array.isArray(before.body) && before.body.length === 0);

  const created = await api('POST', `repos/${id}/stash`, {
    message: 'wip change',
    include_untracked: false,
  });
  check('POST stash 返回 200', created.status === 200);
  check('POST stash 返回 stashed:true', created.body?.stashed === true);

  const stAfter = await api('GET', `repos/${id}/status`, undefined);
  // stash 后工作区应变干净（已跟踪变更被收走）。
  check('stash 后工作区干净', (stAfter.body?.unstaged || []).length === 0);

  const list = await api('GET', `repos/${id}/stash`);
  check('stash 列表新增一条', Array.isArray(list.body) && list.body.length === 1);
  check('stash 记录含 message', typeof list.body[0]?.message === 'string');

  // apply（不 drop）后工作区应恢复变更。
  const applied = await api('POST', `repos/${id}/stash/0`, { drop: false });
  check('apply stash 返回 200', applied.status === 200);
  check('apply stash 返回 applied:true', applied.body?.applied === true);
  const stApplied = await api('GET', `repos/${id}/status`, undefined);
  check('apply 后工作区恢复变更', (stApplied.body?.unstaged || []).some((e) => e.path === 'a.txt'));

  // drop 该 stash。
  const dropped = await api('DELETE', `repos/${id}/stash/0`);
  check('drop stash 返回 200', dropped.status === 200);
  check('drop stash 返回 dropped:true', dropped.body?.dropped === true);
  const listFinal = await api('GET', `repos/${id}/stash`);
  check('drop 后 stash 列表为空', Array.isArray(listFinal.body) && listFinal.body.length === 0);
});

await scenario('[S2] Stash——无变更时创建', async () => {
  console.log('\n[S2] Stash——无变更时创建');
  const { repoPath, git } = setupRepo('stash-clean');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  const id = await openRepo(repoPath);

  const before = await api('GET', `repos/${id}/stash`);
  check('干净仓库 stash 初始为空', Array.isArray(before.body) && before.body.length === 0);

  // 工作区干净时 POST stash：后端 git stash push 会被 git 视为 "No local changes to save"
  // 但仍返回 200/stashed:true（git 退出码为 0）。这里按真实行为断言：不创建新 stash。
  const created = await api('POST', `repos/${id}/stash`, {
    message: 'nothing',
    include_untracked: false,
  });
  check('干净仓库 POST stash 不报错', created.status === 200);

  const list = await api('GET', `repos/${id}/stash`);
  check('干净仓库 stash 仍为空（无新记录）', Array.isArray(list.body) && list.body.length === 0);
});

await scenario('[S3] Stash——应用冲突', async () => {
  console.log('\n[S3] Stash——应用冲突');
  const { repoPath, git } = setupRepo('stash-conflict');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'line\n');
  git('add', '.');
  git('commit', '-m', 'base');
  // 第一次变更 → stash。
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'line\nstashed\n');
  const id = await openRepo(repoPath);
  await api('POST', `repos/${id}/stash`, {
    message: 'first',
    include_untracked: false,
  });
  // 工作区制造与 stash 冲突的内容。
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'line\nworkspace\n');
  // apply stash@{0}：应产生冲突，stash 保留（drop:false）。
  const applied = await api('POST', `repos/${id}/stash/0`, { drop: false });
  // 后端 stash_apply 冲突时检测 CONFLICT_SIGNALS → 返回 409 CONFLICT（审计要求，
  // 而非原先的 500 GIT_ERROR）。
  check('冲突 apply 返回 409', applied.status === 409);
  check('冲突 apply 错误码 CONFLICT', applied.body?.error?.code === 'CONFLICT');

  // stash 应保留（未 drop）。
  const list = await api('GET', `repos/${id}/stash`);
  check('冲突 apply 后 stash 保留', Array.isArray(list.body) && list.body.length >= 1);
});

await scenario('[S4] Stash——删除后序号重排', async () => {
  console.log('\n[S4] Stash——删除后序号重排');
  const { repoPath, git } = setupRepo('stash-renumber');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  const id = await openRepo(repoPath);

  // 连续创建 3 条 stash。
  for (let i = 0; i < 3; i++) {
    fs.writeFileSync(path.join(repoPath, 'a.txt'), `a\nv${i}\n`);
    if (i === 0) fs.writeFileSync(path.join(repoPath, `u${i}.txt`), 'u\n');
    await api('POST', `repos/${id}/stash`, {
      message: `stash-${i}`,
      include_untracked: i === 0,
    });
  }
  const list0 = await api('GET', `repos/${id}/stash`);
  check('创建 3 条 stash', Array.isArray(list0.body) && list0.body.length === 3);
  const firstMsgBefore = list0.body[0]?.message;

  // 删除 stash@{0}。
  const dropped = await api('DELETE', `repos/${id}/stash/0`);
  check('DELETE stash/0 返回 200', dropped.status === 200);

  const list1 = await api('GET', `repos/${id}/stash`);
  check('删除后剩 2 条', Array.isArray(list1.body) && list1.body.length === 2);
  // 原 stash@{1} 重排为 stash@{0}，成为列表第一项。
  check('原 stash/1 变为列表第一项', list1.body[0]?.message !== firstMsgBefore);
  check('删除后首项 id 仍为 0', list1.body[0]?.id === 0);
});

await scenario('[S5] Stash——查看详情（stash-show）', async () => {
  console.log('\n[S5] Stash——查看详情（stash-show）');
  const { repoPath, git } = setupRepo('stash-show');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  fs.writeFileSync(path.join(repoPath, 'b.txt'), 'b\n');
  git('add', '.');
  git('commit', '-m', 'add b');
  // 两个已跟踪文件各制造未提交变更（stash 默认只收已跟踪变更）。
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\nchanged-a\n');
  fs.writeFileSync(path.join(repoPath, 'b.txt'), 'b\nchanged-b\n');
  const id = await openRepo(repoPath);

  const created = await api('POST', `repos/${id}/stash`, {
    message: 'show me',
    include_untracked: false,
  });
  check('创建 stash 返回 200', created.status === 200);

  // GET /stash-show/0：返回 files 数组 + diff 文本。
  const show = await api('GET', `repos/${id}/stash-show/0`);
  check('GET stash-show/0 返回 200', show.status === 200);
  check('stash-show 返回 id=0', show.body?.id === 0);
  check('stash-show 返回 files 数组', Array.isArray(show.body?.files));
  check('stash-show files 含 a.txt', (show.body?.files || []).some((e) => e.path === 'a.txt'));
  check('stash-show files 含 b.txt', (show.body?.files || []).some((e) => e.path === 'b.txt'));
  check('stash-show 返回 diff 文本', typeof show.body?.diff === 'string' && show.body.diff.length > 0);
  check('stash-show diff 含 a.txt 变更', (show.body?.diff || '').includes('changed-a'));
  check('stash-show diff 含 b.txt 变更', (show.body?.diff || '').includes('changed-b'));

  // 越界 stash-show 应返回 404（与 stash_drop 一致）。
  const missing = await api('GET', `repos/${id}/stash-show/9`);
  check('越界 stash-show 返回 404', missing.status === 404);
});

// ====================================================================
// Tag 管理（4 个）
// ====================================================================

await scenario('[T1] Tag 管理——创建/删除/推送', async () => {
  console.log('\n[T1] Tag 管理——创建/删除/推送');
  const { repoPath, git, tmp } = setupRepo('tag-crud');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');

  // 创建 bare 远程。
  const remotePath = path.join(tmp, 'remote.git');
  gitRaw(tmp, 'init', '--bare', '-b', 'main', remotePath);
  git('remote', 'add', 'origin', remotePath);
  git('push', '-u', 'origin', 'main');

  const id = await openRepo(repoPath);

  // 创建 tag。
  const created = await api('POST', `repos/${id}/tags`, { name: 'v1.0', ref: 'HEAD' });
  check('创建 tag 返回 200', created.status === 200);
  check('创建 tag 返回 created:true', created.body?.created === true);
  const list1 = await api('GET', `repos/${id}/tags`);
  check('tag 列表含 v1.0', Array.isArray(list1.body) && list1.body.some((t) => t.name === 'v1.0'));

  // 推送 tag 到远程。
  const pushed = await api('POST', `repos/${id}/tags/v1.0/push`);
  check('推送 tag 返回 200', pushed.status === 200);
  check('推送 tag 返回 pushed:true', pushed.body?.pushed === true);
  // 远程应存在该 tag。
  const remoteTags = gitRaw(remotePath, 'tag', '-l').stdout.trim();
  check('远程含 v1.0', remoteTags.includes('v1.0'));

  // 删除本地 tag。
  const deleted = await api('DELETE', `repos/${id}/tags/v1.0`);
  check('删除 tag 返回 200', deleted.status === 200);
  check('删除 tag 返回 deleted:true', deleted.body?.deleted === true);
  const list2 = await api('GET', `repos/${id}/tags`);
  check('tag 列表不再含 v1.0', Array.isArray(list2.body) && !list2.body.some((t) => t.name === 'v1.0'));
});

await scenario('[T2] Tag——创建重名', async () => {
  console.log('\n[T2] Tag——创建重名');
  const { repoPath, git } = setupRepo('tag-dup');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  const id = await openRepo(repoPath);

  const c1 = await api('POST', `repos/${id}/tags`, { name: 'v1.0', ref: 'HEAD' });
  check('首次创建 v1.0 成功', c1.status === 200);

  const c2 = await api('POST', `repos/${id}/tags`, { name: 'v1.0', ref: 'HEAD' });
  check('重名创建返回 409', c2.status === 409);
  check('重名错误码 TAG_EXISTS', c2.body?.error?.code === 'TAG_EXISTS');
});

await scenario('[T3] Tag——非法名称', async () => {
  console.log('\n[T3] Tag——非法名称');
  const { repoPath, git } = setupRepo('tag-invalid');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  const id = await openRepo(repoPath);

  // 含空格的名称。
  const c1 = await api('POST', `repos/${id}/tags`, { name: 'bad name', ref: 'HEAD' });
  check('含空格名称返回 400', c1.status === 400);
  check('含空格错误码 TAG_INVALID', c1.body?.error?.code === 'TAG_INVALID');

  // 含非法字符的名称。
  const c2 = await api('POST', `repos/${id}/tags`, { name: 'bad~name', ref: 'HEAD' });
  check('含 ~ 名称返回 400', c2.status === 400);
  check('含 ~ 错误码 TAG_INVALID', c2.body?.error?.code === 'TAG_INVALID');

  // 含 : 的名称。
  const c3 = await api('POST', `repos/${id}/tags`, { name: 'bad:name', ref: 'HEAD' });
  check('含 : 名称返回 400', c3.status === 400);
});

await scenario('[T4] Tag——推送已存在远程 Tag', async () => {
  console.log('\n[T4] Tag——推送已存在远程 Tag');
  const { repoPath, git, tmp } = setupRepo('tag-push-dup');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');

  const remotePath = path.join(tmp, 'remote.git');
  gitRaw(tmp, 'init', '--bare', '-b', 'main', remotePath);
  git('remote', 'add', 'origin', remotePath);
  git('push', '-u', 'origin', 'main');

  const id = await openRepo(repoPath);

  // 先在远程创建同名 tag 指向当前 HEAD（commit 1）。
  git('tag', 'shared');
  git('push', 'origin', 'shared');
  git('tag', '-d', 'shared');

  // 创建第二个 commit，本地 tag 指向新 commit → 远程 tag 指向旧 commit。
  fs.writeFileSync(path.join(repoPath, 'b.txt'), 'b\n');
  git('add', '.');
  git('commit', '-m', 'second');

  // 本地重新创建同名 tag（指向新 HEAD），再推送 → 远程已存在指向不同 commit。
  const created = await api('POST', `repos/${id}/tags`, { name: 'shared', ref: 'HEAD' });
  check('本地创建 shared 成功', created.status === 200);

  const pushed = await api('POST', `repos/${id}/tags/shared/push`);
  check('推送已存在远程 tag 返回非 200', pushed.status !== 200);
  check('推送拒绝返回错误体', !!pushed.body?.error);
  // 本地 tag 应保留。
  const list = await api('GET', `repos/${id}/tags`);
  check('本地 tag 保留', Array.isArray(list.body) && list.body.some((t) => t.name === 'shared'));
});

// ====================================================================
// Blame（3 个）
// ====================================================================

await scenario('[B1] Blame/Annotate', async () => {
  console.log('\n[B1] Blame/Annotate');
  const { repoPath, git } = setupRepo('blame-basic');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'base');
  const id = await openRepo(repoPath);

  const r = await api('GET', `repos/${id}/blame?path=a.txt`);
  check('blame 返回 200', r.status === 200);
  check('blame 返回数组', Array.isArray(r.body));
  check('blame 返回 3 行', r.body.length === 3);
  const first = r.body[0];
  check('blame 行含 hash', typeof first?.hash === 'string' && first.hash.length > 0);
  check('blame 行含 author', typeof first?.author === 'string' && first.author.length > 0);
  check('blame 行含 content', typeof first?.content === 'string');
  check('blame 行号正确', first?.line_number === 1);
  check('blame 内容为 line1', first?.content === 'line1');
});

await scenario('[B2] Blame——大文件分段加载', async () => {
  console.log('\n[B2] Blame——大文件分段加载');
  const { repoPath, git } = setupRepo('blame-large');
  // 生成 5000 行文件。
  const lines = [];
  for (let i = 1; i <= 5000; i++) lines.push(`line${i}`);
  fs.writeFileSync(path.join(repoPath, 'big.txt'), lines.join('\n') + '\n');
  git('add', '.');
  git('commit', '-m', 'big file');
  const id = await openRepo(repoPath);

  const r1 = await api('GET', `repos/${id}/blame?path=big.txt&from=1&to=500`);
  check('第一段 blame 返回 200', r1.status === 200);
  check('第一段返回 500 行', Array.isArray(r1.body) && r1.body.length === 500);
  check('第一段首行号为 1', r1.body[0]?.line_number === 1);
  check('第一段末行号为 500', r1.body[499]?.line_number === 500);
  check('第一段首行内容正确', r1.body[0]?.content === 'line1');

  const r2 = await api('GET', `repos/${id}/blame?path=big.txt&from=501&to=1000`);
  check('第二段 blame 返回 200', r2.status === 200);
  check('第二段返回 500 行', Array.isArray(r2.body) && r2.body.length === 500);
  check('第二段首行号为 501', r2.body[0]?.line_number === 501);
  check('第二段末行号为 1000', r2.body[499]?.line_number === 1000);
  check('第二段首行内容正确', r2.body[0]?.content === 'line501');
});

await scenario('[B3] Blame——二进制文件禁用', async () => {
  console.log('\n[B3] Blame——二进制文件禁用');
  const { repoPath, git } = setupRepo('blame-binary');
  // 写入含 NUL 字节的二进制内容。
  const bin = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x00, 0x0d, 0x0a, 0x1a, 0x0a, 0x01, 0x02, 0x03]);
  fs.writeFileSync(path.join(repoPath, 'blob.bin'), bin);
  git('add', '.');
  git('commit', '-m', 'binary');
  const id = await openRepo(repoPath);

  const r = await api('GET', `repos/${id}/blame?path=blob.bin`);
  check('二进制 blame 返回 400', r.status === 400);
  check('二进制 blame 错误信息含二进制', String(r.body?.error?.message || '').includes('二进制'));
});

// ====================================================================
// Reset --hard（3 个）
// ====================================================================

await scenario('[R1] Reset --hard', async () => {
  console.log('\n[R1] Reset --hard');
  const { repoPath, git } = setupRepo('reset-hard');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'v1\n');
  git('add', '.');
  git('commit', '-m', 'c1');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'v2\n');
  git('add', '.');
  git('commit', '-m', 'c2');
  // 工作区未提交变更（已跟踪文件修改）。
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'v2\nuncommitted\n');
  const id = await openRepo(repoPath);

  // 记录 c1（HEAD~1）完整 hash 用于 HEAD 移动断言。
  const c1Full = git('rev-parse', 'HEAD~1');

  // mode:"hard" 语义：丢弃工作区与暂存区，HEAD 移动到 HEAD~1。
  const r = await api('POST', `repos/${id}/reset`, { mode: 'hard', ref: 'HEAD~1' });
  check('reset 返回 200', r.status === 200);
  check('reset 返回 reset:true', r.body?.reset === true);

  // HEAD 应移到 c1。
  const head = await api('GET', `repos/${id}/head`);
  const c1Short = git('rev-parse', '--short', 'HEAD');
  check('HEAD 已移动到 HEAD~1', head.body?.hash === c1Short && head.body?.hash.length > 0);
  // 与本地 git rev-parse HEAD~1 对比（避免 --short 截断歧义）。
  check('HEAD 完整 hash 等于 HEAD~1', c1Short === c1Full.slice(0, 7));

  // hard：已跟踪变更被丢弃，工作区文件恢复为 HEAD~1（c1=v1）内容。
  check('工作区文件恢复为 HEAD~1 内容', fs.readFileSync(path.join(repoPath, 'a.txt'), 'utf8') === 'v1\n');

  // status 应无 a.txt 变更（既不在 unstaged 也不在 staged）。
  const st = await api('GET', `repos/${id}/status`, undefined);
  check('status 无 a.txt 变更', !(st.body?.unstaged || []).some((e) => e.path === 'a.txt') && !(st.body?.staged || []).some((e) => e.path === 'a.txt'));
});

await scenario('[R2] Reset——merge 进行中防护', async () => {
  console.log('\n[R2] Reset——merge 进行中防护');
  const { repoPath, git } = setupRepo('reset-merge-block');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'a\nb\nc\n');
  git('add', '.');
  git('commit', '-m', 'c1');
  git('checkout', '-b', 'feat');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'a\nFEAT\nc\n');
  git('add', '.');
  git('commit', '-m', 'c2');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'a\nMAIN\nc\n');
  git('add', '.');
  git('commit', '-m', 'c3');
  // 触发冲突 merge（gitRaw 不抛错）。
  gitRaw(repoPath, 'merge', 'feat');

  const id = await openRepo(repoPath);
  // 确认 merge 进行中。
  const st = await api('GET', `repos/${id}/status`, undefined);
  check('merge 进行中', st.body?.merge_in_progress === true);

  // reset handler 对 hard 模式在 merge/rebase 进行中显式拦截（api.rs::reset）：
  // 返回 409 MERGE_IN_PROGRESS，且仓库 merge 状态保持不变。
  const r = await api('POST', `repos/${id}/reset`, { mode: 'hard', ref: 'HEAD~1' });
  check('merge 中 hard reset 返回 409', r.status === 409);
  check('merge 中 hard reset 错误码 MERGE_IN_PROGRESS', r.body?.error?.code === 'MERGE_IN_PROGRESS');

  // 防护后 merge 仍进行中（未被 reset 清除）。
  const st2 = await api('GET', `repos/${id}/status`, undefined);
  check('防护后 merge 仍进行中', st2.body?.merge_in_progress === true);
});

await scenario('[R3] Reset——未跟踪文件保留', async () => {
  console.log('\n[R3] Reset——未跟踪文件保留');
  const { repoPath, git } = setupRepo('reset-untracked');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'v1\n');
  git('add', '.');
  git('commit', '-m', 'c1');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'v1\nchanged\n');
  // 未跟踪文件。
  fs.writeFileSync(path.join(repoPath, 'untracked.txt'), 'untracked\n');
  const id = await openRepo(repoPath);

  const r = await api('POST', `repos/${id}/reset`, { mode: 'hard', ref: 'HEAD' });
  check('reset 返回 200', r.status === 200);

  // mode:"hard" 执行 --hard：丢弃已跟踪工作区与暂存区变更（HEAD 不动）。
  // 已跟踪变更 a.txt 应被丢弃，恢复为 HEAD 内容 v1。
  check('已跟踪变更被丢弃（a.txt 恢复 HEAD 内容）', fs.readFileSync(path.join(repoPath, 'a.txt'), 'utf8') === 'v1\n');
  // 未跟踪文件不受 --hard 影响，应保留。
  check('未跟踪文件保留', fs.existsSync(path.join(repoPath, 'untracked.txt')));
  const st = await api('GET', `repos/${id}/status`, undefined);
  // 未跟踪文件仍出现在 untracked 列表。
  check('未跟踪文件仍在 status untracked 列表', (st.body?.untracked || []).some((e) => e.path === 'untracked.txt'));
  // 已跟踪变更 a.txt 不在 unstaged/staged 列表。
  check('a.txt 不在未暂存/已暂存列表', !(st.body?.unstaged || []).some((e) => e.path === 'a.txt') && !(st.body?.staged || []).some((e) => e.path === 'a.txt'));
});

// ====================================================================
// 项目历史管理（3 个）
// ====================================================================

await scenario('[H1] 项目历史管理——最近项目与视图还原', async () => {
  console.log('\n[H1] 项目历史管理——最近项目与视图还原');
  const { repoPath, git } = setupRepo('history-restore');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  const id = await openRepo(repoPath);

  // 最近项目列表应含刚打开的仓库。
  const projects = await api('GET', 'projects');
  check('GET /projects 返回 200', projects.status === 200);
  check('最近项目列表含当前仓库', Array.isArray(projects.body) && projects.body.some((p) => p.id === id));

  // 保存视图状态。
  const viewState = {
    leftTab: 'remote',
    selectedFile: 'a.txt',
    expandedDirs: ['src'],
  };
  const saved = await api('PUT', `projects/${id}/view-state`, viewState);
  check('PUT view-state 返回 200', saved.status === 200);
  check('PUT view-state 返回 saved:true', saved.body?.saved === true);

  // 重新 GET → 状态还原。
  const loaded = await api('GET', `projects/${id}/view-state`);
  check('GET view-state 返回 200', loaded.status === 200);
  check('view-state leftTab 还原', loaded.body?.leftTab === 'remote');
  check('view-state selectedFile 还原', loaded.body?.selectedFile === 'a.txt');
});

await scenario('[H2] 项目历史——失效状态降级', async () => {
  console.log('\n[H2] 项目历史——失效状态降级');
  const { repoPath, git } = setupRepo('history-degrade');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  fs.writeFileSync(path.join(repoPath, 'X.txt'), 'x\n');
  git('add', '.');
  git('commit', '-m', 'base');
  const id = await openRepo(repoPath);

  // 保存选中已存在的文件 X。
  const saved = await api('PUT', `projects/${id}/view-state`, { selectedFile: 'X.txt' });
  check('PUT view-state 选中 X 成功', saved.status === 200);

  // 删除文件 X。
  fs.unlinkSync(path.join(repoPath, 'X.txt'));
  git('add', '-A');
  git('commit', '-m', 'remove X');

  // 重新 GET view-state → 不崩溃，仍返回保存的状态（后端只存 JSON，不校验文件存在性）。
  const loaded = await api('GET', `projects/${id}/view-state`);
  check('删除文件后 GET view-state 不崩溃', loaded.status === 200);
  check('view-state 仍返回 selectedFile', loaded.body?.selectedFile === 'X.txt');
});

await scenario('[H3] 项目历史——保存-还原往返', async () => {
  console.log('\n[H3] 项目历史——保存-还原往返');
  const { repoPath, git } = setupRepo('history-roundtrip');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  const id = await openRepo(repoPath);

  // PUT {leftTab:"remote"}。
  const saved = await api('PUT', `projects/${id}/view-state`, { leftTab: 'remote' });
  check('PUT view-state {leftTab:remote} 成功', saved.status === 200);

  // GET → 返回 leftTab:"remote"。
  const loaded = await api('GET', `projects/${id}/view-state`);
  check('GET view-state 返回 200', loaded.status === 200);
  check('GET view-state leftTab === remote', loaded.body?.leftTab === 'remote');
});

// ====================================================================
// 分支删除（4 个）
// ====================================================================

await scenario('[D1] 分支删除——已合并', async () => {
  console.log('\n[D1] 分支删除——已合并');
  const { repoPath, git } = setupRepo('branch-merged');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'b.txt'), 'b\n');
  git('add', '.');
  git('commit', '-m', 'feat');
  git('checkout', 'main');
  // fast-forward merge feature → feature 已合并到 main。
  git('merge', 'feature');
  const id = await openRepo(repoPath);

  const r = await api('POST', `repos/${id}/branches/delete`, { name: 'feature', force: false });
  check('删除已合并分支返回 200', r.status === 200);
  check('删除返回 deleted:true', r.body?.deleted === true);

  const branches = await api('GET', `repos/${id}/branches`);
  check('分支列表不再含 feature', Array.isArray(branches.body) && !branches.body.some((b) => b.name === 'feature'));
});

await scenario('[D2] 分支删除——未合并', async () => {
  console.log('\n[D2] 分支删除——未合并');
  const { repoPath, git } = setupRepo('branch-unmerged');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'b.txt'), 'b\n');
  git('add', '.');
  git('commit', '-m', 'feat');
  git('checkout', 'main');
  // feature 未合并到 main。
  const id = await openRepo(repoPath);

  // 不带 force → 409 BRANCH_UNMERGED。
  const r1 = await api('POST', `repos/${id}/branches/delete`, { name: 'feature', force: false });
  check('未合并分支删除返回 409', r1.status === 409);
  check('未合并错误码 BRANCH_UNMERGED', r1.body?.error?.code === 'BRANCH_UNMERGED');

  // 带 force → 强制删除成功。
  const r2 = await api('POST', `repos/${id}/branches/delete`, { name: 'feature', force: true });
  check('强制删除未合并分支返回 200', r2.status === 200);
  check('强制删除返回 deleted:true', r2.body?.deleted === true);

  const branches = await api('GET', `repos/${id}/branches`);
  check('分支列表不再含 feature', Array.isArray(branches.body) && !branches.body.some((b) => b.name === 'feature'));
});

await scenario('[D3] 分支删除——当前分支拒绝', async () => {
  console.log('\n[D3] 分支删除——当前分支拒绝');
  const { repoPath, git } = setupRepo('branch-current');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  const id = await openRepo(repoPath);

  // 当前分支为 main。
  const r = await api('POST', `repos/${id}/branches/delete`, { name: 'main', force: false });
  check('删除当前分支返回 400', r.status === 400);
  check('当前分支错误码 BRANCH_IN_USE', r.body?.error?.code === 'BRANCH_IN_USE');

  // force 也应拒绝。
  const r2 = await api('POST', `repos/${id}/branches/delete`, { name: 'main', force: true });
  check('force 删除当前分支仍返回 400', r2.status === 400);
  check('force 删除当前分支错误码 BRANCH_IN_USE', r2.body?.error?.code === 'BRANCH_IN_USE');
});

await scenario('[D4] 分支删除——含斜杠分支名', async () => {
  console.log('\n[D4] 分支删除——含斜杠分支名');
  const { repoPath, git } = setupRepo('branch-slash');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a\n');
  git('add', '.');
  git('commit', '-m', 'base');
  git('checkout', '-b', 'feature/foo');
  fs.writeFileSync(path.join(repoPath, 'b.txt'), 'b\n');
  git('add', '.');
  git('commit', '-m', 'feat');
  git('checkout', 'main');
  git('merge', 'feature/foo');
  const id = await openRepo(repoPath);

  const r = await api('POST', `repos/${id}/branches/delete`, { name: 'feature/foo', force: false });
  check('删除含斜杠分支返回 200', r.status === 200);
  check('删除返回 deleted:true', r.body?.deleted === true);
  check('删除返回 name === feature/foo', r.body?.name === 'feature/foo');

  const branches = await api('GET', `repos/${id}/branches`);
  check('分支列表不再含 feature/foo', Array.isArray(branches.body) && !branches.body.some((b) => b.name === 'feature/foo'));
});

// ====================================================================
// 汇总
// ====================================================================
process.exit(summary('Phase 2 验收（Stash/Tag/Blame/Reset/历史/分支删除）') === 0 ? 0 : 1);
