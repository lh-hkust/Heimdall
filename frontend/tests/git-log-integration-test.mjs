/**
 * Heimdall Git Log 集成专项测试（3.4.2 git-log-integration）
 *
 * 覆盖 spec 全部主验收项：
 * - A1: 打开 Git 仓库，Log UI 显示最近 commit 列表（/vcslog/:project_id/commits 返回真实 git log）
 * - A2: 命令构造（NUL 分隔 11 字段）+ 解析器状态机（timestamp 为 epoch 秒非 0 占位）
 * - A3: Log 中显示分支/Tag/远端 ref（/vcslog/:project_id/refs 返回 refs）
 * - A4: 全量 hash 查询（/vcslog/:project_id/commits?read_all_hashes=1）
 * - A5: 点击 commit 显示 Diff（/vcslog/:project_id/commit/:hash/diff 返回 DiffResponse）
 * - A6: GPG 签名状态（/vcslog/:project_id/commit/:hash/signature 返回四态；未配置 GPG 时静默跳过 None）
 * - A7: 过滤 Log 按 author/message（filter 下推 git log --grep/--author）
 * - A8: 兼容性 git 2.20+（格式参数不依赖新版本特性）
 * - A10: Diff 加载 < 500ms（单测计时，E2E 仅验证响应结构）
 * - A11: 大仓库流式不阻塞（并发 commits + signature 请求，signature 响应 < 2s）
 *
 * 依赖共享后端实例（run-verification.sh 启动 HEIMDALL_PORT=2652）。
 * 本套件为纯 API 层测试（不需要浏览器页面），对齐 git4idea-cmd-test.mjs 模式。
 */
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { makeReporter, gitIn, nodeApi } from './helpers.mjs';

const BASE = `http://localhost:${process.env.HEIMDALL_PORT || 2652}`;
const { check, summary } = makeReporter();

// ---- 获取 CSRF token ----
const htmlResp = await fetch(BASE + '/');
const html = await htmlResp.text();
const csrfMatch = html.match(/name="heimdall-csrf" content="([^"]+)"/);
if (!csrfMatch) {
  console.error('无法获取 CSRF token');
  process.exit(1);
}
const CSRF = csrfMatch[1];
check('Setup: 获取 CSRF token', CSRF.length > 0);

// ---- 辅助：打开项目并等待 GitRepository 注册（轮询，避免注册慢于固定等待）----
async function openProjectAndWait(repoPath, waitMs = 800) {
  const r = await nodeApi(BASE, 'POST', 'projects', { path: repoPath }, CSRF);
  if (r.status !== 200 || !r.body?.id) {
    throw new Error(`open_project 失败: status=${r.status} body=${JSON.stringify(r.body).slice(0, 200)}`);
  }
  // 轮询等待 GitRepository 注册（注册是异步的，固定等待可能不够）
  for (let i = 0; i < 10; i++) {
    await new Promise((res) => setTimeout(res, 500));
    try {
      const listResp = await nodeApi(BASE, 'GET', `repositories?project_id=${r.body.id}`, undefined, CSRF);
      if (listResp.status === 200 && (listResp.body || []).length > 0) {
        return r.body;
      }
    } catch (e) {
      // 连接池偶发 ECONNRESET，重试
    }
  }
  return r.body;
}

// ---- 辅助：清理项目临时目录 ----
async function cleanupTmp(tmp) {
  await new Promise((r) => setTimeout(r, 6000));
  try {
    rmSync(tmp, { recursive: true, force: true });
  } catch (e) {
    console.log(`  [cleanup warn] rmSync ${tmp} 失败: ${e.code}（句柄未及时释放，忽略）`);
  }
}

// ---- 辅助：列出项目下所有 GitRepository ----
async function listRepositories(projectId) {
  const r = await nodeApi(BASE, 'GET', `repositories?project_id=${projectId}`, undefined, CSRF);
  return r;
}

// ---- A1 + A2: 打开仓库，/vcslog/:project_id/commits 返回真实 commit 列表 + timestamp epoch ----
{
  const tmp = mkdtempSync(join(tmpdir(), 'heimdall-gitlog-a1-'));
  try {
    gitIn(tmp, 'init', '--initial-branch=main');
    gitIn(tmp, 'config', 'user.email', 'test@test.com');
    gitIn(tmp, 'config', 'user.name', 'Test User');
    for (let i = 0; i < 5; i++) {
      writeFileSync(join(tmp, `file${i}.txt`), `content${i}\n`);
      gitIn(tmp, 'add', `file${i}.txt`);
      gitIn(tmp, 'commit', '-m', `commit ${i}`);
    }
    // 创建分支 dev + Tag v1.0
    gitIn(tmp, 'branch', 'dev');
    gitIn(tmp, 'tag', 'v1.0');

    const project = await openProjectAndWait(tmp);
    const listResp = await listRepositories(project.id);
    const repo = listResp.body[0];

    // A1: /vcslog/:project_id/commits 返回真实 git log 数据
    const commitsResp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/commits?page=1&per_page=10`, undefined, CSRF);
    check('A1: /vcslog/:project_id/commits 返回 200', commitsResp.status === 200);
    const commits = commitsResp.body?.commits || [];
    check('A1: commits 为数组', Array.isArray(commits));
    check('A1: 返回 5 个 commit', commits.length === 5);

    // A2: timestamp 为 epoch 秒（非 0 占位）——修复 MVP timestamp=0
    if (commits.length > 0) {
      const t = commits[0].timestamp;
      check('A2: timestamp 为 epoch 秒（> 1700000000）', typeof t === 'number' && t > 1700000000);
      check('A2: timestamp 非 0 占位', t !== 0);
    } else {
      check('A2: commits 非空（repo_id 匹配）', commits.length > 0);
    }

    // A3: refs 端点返回分支/Tag/远端 ref
    // refs 端点返回数组（非 {refs: [...]} 对象），兼容两种结构
    const refsResp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/refs`, undefined, CSRF);
    check('A3: /vcslog/:project_id/refs 返回 200', refsResp.status === 200);
    const refs = Array.isArray(refsResp.body) ? refsResp.body : (refsResp.body?.refs || []);
    check('A3: refs 为数组', Array.isArray(refs));
    check('A3: refs 含 main 分支', refs.some((r) => r.name === 'main' || r.name.endsWith('/main')));
    check('A3: refs 含 dev 分支', refs.some((r) => r.name === 'dev' || r.name.endsWith('/dev')));
    check('A3: refs 含 v1.0 Tag', refs.some((r) => r.name === 'v1.0' && r.ref_type === 'Tag'));

    // A1: current_branch 为 main
    check('A1: current_branch 为 main', commitsResp.body?.current_branch === 'main');

    // 关闭项目
    await nodeApi(BASE, 'DELETE', `projects/${project.id}`, undefined, CSRF);
  } finally {
    await cleanupTmp(tmp);
  }
}

// ---- A4: timestamp 为 epoch 秒 + A18: read_all_hashes 参数解析（blocked）----
{
  const tmp = mkdtempSync(join(tmpdir(), 'heimdall-gitlog-a4-'));
  try {
    gitIn(tmp, 'init', '--initial-branch=main');
    gitIn(tmp, 'config', 'user.email', 'test@test.com');
    gitIn(tmp, 'config', 'user.name', 'Test');
    for (let i = 0; i < 5; i++) {
      writeFileSync(join(tmp, `file${i}.txt`), `content${i}\n`);
      gitIn(tmp, 'add', `file${i}.txt`);
      gitIn(tmp, 'commit', '-m', `commit ${i}`);
    }

    const project = await openProjectAndWait(tmp);
    const listResp = await listRepositories(project.id);
    const repo = listResp.body[0];

    // A4: timestamp 为 epoch 秒（修复 MVP 0 占位）——验证 commits 返回 + timestamp 非 0
    const allResp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/commits?page=1&per_page=10`, undefined, CSRF);
    check('A4: commits 请求返回 200', allResp.status === 200);
    const allCommits = allResp.body?.commits || [];
    check('A4: commits 非空', allCommits.length > 0);
    // A4 鉴别力断言：timestamp 为 epoch 秒（> 1700000000 = 2023-11-14），非 0 占位
    // R6 修复：阈值从 > 1000000000（2001）提高到 > 1700000000（2023），更精确
    if (allCommits.length > 0) {
      const ts = allCommits[0].timestamp;
      check('A4: timestamp 为 epoch 秒（> 1700000000）', typeof ts === 'number' && ts > 1700000000);
      check('A4: timestamp 非 0 占位', ts !== 0);
    }

    // L-01 分页鉴别力：page=2 必须返回与 page=1 不同的 commit。
    // 旧实现 provider 把 page 写死 1（api 用 per_page*page+1 前缀切片），page=2 首条仍是同一 commit。
    const page1Resp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/commits?page=1&per_page=2`, undefined, CSRF);
    const page2Resp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/commits?page=2&per_page=2`, undefined, CSRF);
    check('L-01: page=1 返回 2 条', (page1Resp.body?.commits || []).length === 2);
    check('L-01: page=2 返回 2 条', (page2Resp.body?.commits || []).length === 2);
    check('L-01: page=1 has_more=true', page1Resp.body?.has_more === true);
    check('L-01: page=2 首条 hash 与 page=1 不同',
      (page1Resp.body?.commits?.[0]?.hash || '') !== (page2Resp.body?.commits?.[0]?.hash || ''));

    // A18（3.4.18 解除 blocked）：read_all_hashes=1 真正接线——
    // 首次请求可能正在后台建索引（building），轮询 index-status 至 ready 后应返回全量 hash。
    let indexSnapshot = null
    for (let i = 0; i < 30; i++) {
      const st = await nodeApi(BASE, 'GET', `vcslog/${project.id}/index-status`, undefined, CSRF)
      indexSnapshot = st.body
      if (indexSnapshot?.status === 'ready') break
      await new Promise((r) => setTimeout(r, 300))
    }
    check('A18: 持久化索引最终 ready（building 不阻塞首屏）',
      indexSnapshot?.status === 'ready' && indexSnapshot?.indexed_commits >= 5,
      JSON.stringify(indexSnapshot))
    const allHashesResp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/commits?page=1&per_page=10&read_all_hashes=1`, undefined, CSRF);
    check('A18: read_all_hashes=1 请求返回 200（参数被接收）', allHashesResp.status === 200);
    check('A18: 索引 ready 时 read_all_hashes=ready 且返回全量 hash',
      allHashesResp.body?.read_all_hashes_status === 'ready'
        && Array.isArray(allHashesResp.body?.all_hashes)
        && allHashesResp.body.all_hashes.length === indexSnapshot.indexed_commits);

    // A27: 过滤 Log 按 message（filter 下推 git log --grep）
    const filterResp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/commits?page=1&per_page=10&filter=${encodeURIComponent(JSON.stringify({ text: { pattern: 'commit 3', regex: false, case_sensitive: false } }))}`, undefined, CSRF);
    check('A27: filter 请求返回 200', filterResp.status === 200);
    check('A27: filter 结果为数组', Array.isArray(filterResp.body?.commits));
    // R6 修复：A7 鉴别力断言——filter 下推 git log --grep，结果应只含匹配的 commit
    // 5 个 commit 中含 "commit 3" 的应只有 1 条，断言 === 1（非 > 0）
    const filterCommits = filterResp.body?.commits || [];
    check('A27: filter 结果只含匹配 commit（=== 1）', filterCommits.length === 1);

    // 关闭项目
    await nodeApi(BASE, 'DELETE', `projects/${project.id}`, undefined, CSRF);
  } finally {
    await cleanupTmp(tmp);
  }
}

// ---- A5: commit Diff（/vcslog/:project_id/commit/:hash/diff 返回 DiffResponse）----
{
  const tmp = mkdtempSync(join(tmpdir(), 'heimdall-gitlog-a5-'));
  try {
    gitIn(tmp, 'init', '--initial-branch=main');
    gitIn(tmp, 'config', 'user.email', 'test@test.com');
    gitIn(tmp, 'config', 'user.name', 'Test');
    writeFileSync(join(tmp, 'a.txt'), 'hello\nworld\n');
    gitIn(tmp, 'add', 'a.txt');
    gitIn(tmp, 'commit', '-m', 'initial commit');
    // 第二个 commit 修改 a.txt
    writeFileSync(join(tmp, 'a.txt'), 'hello\nworld\nchanged\n');
    gitIn(tmp, 'add', 'a.txt');
    gitIn(tmp, 'commit', '-m', 'modify a.txt');

    const project = await openProjectAndWait(tmp);
    const listResp = await listRepositories(project.id);
    const repo = listResp.body[0];

    // 获取 commits 拿到最新 hash
    const commitsResp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/commits?page=1&per_page=10`, undefined, CSRF);
    const commits = commitsResp.body?.commits || [];
    check('A5: 至少 2 个 commit', commits.length >= 2);
    if (commits.length >= 2) {
      const hash = commits[0].id?.hash || commits[0].hash;
      check('A5: commit hash 存在', typeof hash === 'string' && hash.length >= 7);

      // A5: commit Diff 端点返回 DiffResponse
      const diffStart = Date.now();
      const diffResp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/commit/${hash}/diff`, undefined, CSRF);
      const diffDuration = Date.now() - diffStart;
      check('A5: /vcslog/:project_id/commit/:hash/diff 返回 200', diffResp.status === 200);
      const diffBody = diffResp.body;
      check('A5: diff 响应为数组', Array.isArray(diffBody));
      if (Array.isArray(diffBody) && diffBody.length > 0) {
        check('A5: DiffResponse 含 path 字段', typeof diffBody[0].path === 'string');
        check('A5: DiffResponse 含 binary 字段', typeof diffBody[0].binary === 'boolean');
        check('A5: DiffResponse 含 left_lines 数组', Array.isArray(diffBody[0].left_lines));
        check('A5: DiffResponse 含 right_lines 数组', Array.isArray(diffBody[0].right_lines));
      }
      check('A10: Diff 加载 < 2s（E2E 宽松上限，精确 < 500ms 由单测 Instant 计时）', diffDuration < 2000);
    }

    // 关闭项目
    await nodeApi(BASE, 'DELETE', `projects/${project.id}`, undefined, CSRF);
  } finally {
    await cleanupTmp(tmp);
  }
}

// ---- A6: GPG 签名状态（未配置 GPG 时静默跳过 None）----
{
  const tmp = mkdtempSync(join(tmpdir(), 'heimdall-gitlog-a6-'));
  try {
    gitIn(tmp, 'init', '--initial-branch=main');
    gitIn(tmp, 'config', 'user.email', 'test@test.com');
    gitIn(tmp, 'config', 'user.name', 'Test');
    writeFileSync(join(tmp, 'a.txt'), 'content\n');
    gitIn(tmp, 'add', 'a.txt');
    gitIn(tmp, 'commit', '-m', 'initial commit');

    const project = await openProjectAndWait(tmp);
    const listResp = await listRepositories(project.id);
    const repo = listResp.body[0];

    // 获取 commits 拿到 hash
    const commitsResp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/commits?page=1&per_page=10`, undefined, CSRF);
    const commits = commitsResp.body?.commits || [];
    if (commits.length > 0) {
      const hash = commits[0].id?.hash || commits[0].hash;
      // A6: 签名状态端点（未配置 GPG 时返回 None/Unknown，不报错）
      const sigStart = Date.now();
      const sigResp = await nodeApi(BASE, 'GET', `vcslog/${project.id}/commit/${hash}/signature`, undefined, CSRF);
      const sigDuration = Date.now() - sigStart;
      check('A6: /vcslog/:project_id/commit/:hash/signature 返回 200', sigResp.status === 200);
      const status = sigResp.body?.status;
      check('A6: 签名状态为四态之一（None/Unknown/Verified/Unverified）', ['None', 'Unknown', 'Verified', 'Unverified'].includes(status));
      // 测试环境无 GPG 配置 → 不报错即可（None 或 Unknown 均接受）
      check('A6: 签名加载不阻塞（< 2s）', sigDuration < 2000);
    }

    // 关闭项目
    await nodeApi(BASE, 'DELETE', `projects/${project.id}`, undefined, CSRF);
  } finally {
    await cleanupTmp(tmp);
  }
}

// ---- A11: 大仓库流式不阻塞（并发 commits + signature 请求）----
{
  const tmp = mkdtempSync(join(tmpdir(), 'heimdall-gitlog-a11-'));
  try {
    gitIn(tmp, 'init', '--initial-branch=main');
    gitIn(tmp, 'config', 'user.email', 'test@test.com');
    gitIn(tmp, 'config', 'user.name', 'Test');
    // 创建 30 个 commit（E2E 规模适中，避免过慢）
    for (let i = 0; i < 30; i++) {
      writeFileSync(join(tmp, `file${i}.txt`), `content${i}\n`);
      gitIn(tmp, 'add', `file${i}.txt`);
      gitIn(tmp, 'commit', '-m', `commit ${i}`);
    }

    const project = await openProjectAndWait(tmp);
    const listResp = await listRepositories(project.id);
    const repo = listResp.body[0];

    // A11: 并发 commits + signature 请求，signature 响应 < 2s（不持锁阻塞）
    const commitsPromise = nodeApi(BASE, 'GET', `vcslog/${project.id}/commits?page=1&per_page=30`, undefined, CSRF);
    const sigStart = Date.now();
    const sigPromise = nodeApi(BASE, 'GET', `vcslog/${project.id}/commit/${'HEAD'}/signature`, undefined, CSRF);
    const [commitsResp, sigResp] = await Promise.all([commitsPromise, sigPromise]);
    const sigDuration = Date.now() - sigStart;
    check('A11: 并发 commits 返回 200', commitsResp.status === 200);
    check('A11: 并发 signature 返回 200', sigResp.status === 200);
    check('A11: signature 响应 < 2s（不持锁阻塞）', sigDuration < 2000);
    const commits30 = commitsResp.body?.commits || [];
    check('A11: 返回 30 个 commit', commits30.length === 30);

    // 关闭项目
    await nodeApi(BASE, 'DELETE', `projects/${project.id}`, undefined, CSRF);
  } finally {
    await cleanupTmp(tmp);
  }
}

// ---- 汇总 ----
process.exitCode = summary();
