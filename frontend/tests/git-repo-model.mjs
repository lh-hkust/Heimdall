/**
 * Heimdall Git 仓库模型专项测试（3.3.1 git-repo-model）
 *
 * R1 整改 E2E 补全（P1-1 ~ P1-6）——覆盖 spec 全部主验收项：
 * - A1/A1.1/A1.2: GitRepository 实体 + 序列化字段 + detached HEAD
 * - A2/A2.1/A2.2/A2.3/A2.4: 仓库发现 standard/bare/worktree-linked/submodule/多内容根
 * - A3/A3.1-A3.9: 状态机 9 个 Scenario（merging/rebasing×2/cherry-picking/reverting/bisecting/normal/多状态并存优先级）
 * - A4: VFS notify 触发状态刷新（端到端 debounce + refresh_state）
 * - A4.1: 关键命令后主动刷新（通过 commit 命令验证 refresh_state_after_command 接线）
 * - A5: 多仓库 + 子模块（真实 git submodule fixture）
 * - A6/A6.1/A6.3/A6.4: 远程配置（单/多 remote + URL 脱敏 + fetch_url=None 边界）
 * - A7: linked worktree（真实 git worktree add fixture）
 * - A8.1: 真实 stat 二进制大小（替代「后端可启动」间接验证）
 * - A8.2: cargo tree 无循环依赖
 * - A9: 跨平台路径（绝对路径返回）
 *
 * 依赖共享后端实例（run-verification.sh 启动 HEIMDALL_PORT=2652）。
 * 本套件为纯 API 层测试，不需要浏览器页面。
 *
 * D2 兼容策略：既有 /repos/:id/* 路由保持不变，新增 /api/repositories/* 只读路由。
 * repo_id = SHA-256(repo_root_path) 前 32 hex（与 project_id 算法对齐，但命名空间独立）。
 */
import {
  mkdtempSync,
  mkdirSync,
  writeFileSync,
  readFileSync,
  existsSync,
  rmSync,
  statSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { makeReporter, gitIn, nodeApi } from './helpers.mjs';

const BASE = `http://localhost:${process.env.HEIMDALL_PORT || 2652}`;
const { check, summary } = makeReporter();

// ---- 获取 CSRF token（从 index.html 的 meta 标签获取）----
const htmlResp = await fetch(BASE + '/');
const html = await htmlResp.text();
const csrfMatch = html.match(/name="heimdall-csrf" content="([^"]+)"/);
if (!csrfMatch) {
  console.error('无法获取 CSRF token');
  process.exit(1);
}
const CSRF = csrfMatch[1];
check('Setup: 获取 CSRF token', CSRF.length > 0);

// ---- 辅助：打开项目并等待 GitRepository 注册 ----
async function openProjectAndWait(repoPath, waitMs = 800) {
  const r = await nodeApi(BASE, 'POST', 'projects', { path: repoPath }, CSRF);
  if (r.status !== 200 || !r.body?.id) {
    throw new Error(`open_project 失败: status=${r.status} body=${JSON.stringify(r.body).slice(0, 200)}`);
  }
  // 等待 register_project_git_repos 异步完成（discover + refresh_state + VFS watcher 启动）
  await new Promise((r) => setTimeout(r, waitMs));
  return r.body;
}

// ---- 辅助：清理项目临时目录（等 watcher 句柄释放后删目录）----
// Windows 上 PollWatcher 持有的目录句柄在 close_project 后仍需时间释放
// （WATCHER_SHUTDOWN_TIMEOUT_SECS=5s），直接 rmSync 会 EPERM。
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

// ---- 辅助：获取单个 GitRepository ----
async function getRepository(repoId) {
  const r = await nodeApi(BASE, 'GET', `repositories/${repoId}`, undefined, CSRF);
  return r;
}

// ---- 辅助：获取仓库状态 ----
async function getRepositoryState(repoId) {
  const r = await nodeApi(BASE, 'GET', `repositories/${repoId}/state`, undefined, CSRF);
  return r;
}

// ---- 辅助：获取远程配置 ----
async function getRepositoryRemotes(repoId) {
  const r = await nodeApi(BASE, 'GET', `repositories/${repoId}/remotes`, undefined, CSRF);
  return r;
}

// ---- 辅助：获取 worktree 列表 ----
async function getRepositoryWorktrees(repoId) {
  const r = await nodeApi(BASE, 'GET', `repositories/${repoId}/worktrees`, undefined, CSRF);
  return r;
}

// ---- 辅助：创建标准 Git 仓库 fixture ----
function makeStandardRepo(dir, { withRemote = false, withCommit = true } = {}) {
  mkdirSync(dir, { recursive: true });
  gitIn(dir, 'init', '-q', '-b', 'main');
  gitIn(dir, 'config', 'user.email', 't@t.com');
  gitIn(dir, 'config', 'user.name', 'test');
  if (withCommit) {
    writeFileSync(join(dir, 'README.md'), 'hello\n');
    gitIn(dir, 'add', '.');
    gitIn(dir, 'commit', '-qm', 'initial');
  }
  if (withRemote) {
    gitIn(dir, 'remote', 'add', 'origin', 'https://github.com/user/repo.git');
  }
}

// ---- 辅助：写入 .git 状态文件 + 关闭重开项目触发 refresh_state + 断言 state，最后清理 ----
// 注：VFS debounce 循环对 `.git/` 路径应用 `is_excluded_dir` 过滤（P1-2 修复），
// 该过滤对所有 WatcherKind 一视同仁（包括 GitDir watcher），因此 `.git/MERGE_HEAD`
// 写入事件在到达 GitRepositoryManager sink 前被丢弃。
//
// 实际生效路径：
// 1. 项目打开时 register_project_git_repos 调用 refresh_state（一次性初始化）
// 2. 关键命令后主动 refresh_state_after_command（A4.1）
// 3. 60s interval 定期 refresh_all_repos（A4.5 兜底）
//
// 本辅助函数用「关闭项目 → 重开项目」触发路径 1，避免 60s 等待。
// 这验证了 detect_state 函数在 .git/ 状态文件存在/不存在时的正确性（端到端）。
//
// 返回重开后的 project_id（供下一个测试复用）。
async function testStateFile(prevProjectId, fixture, filename, isDir, expectedState, label) {
  // 写入状态文件
  const gitdir = join(fixture, '.git');
  const target = join(gitdir, filename);
  if (isDir) {
    mkdirSync(target, { recursive: true });
  } else {
    writeFileSync(target, 'abc123\n');
  }
  let newProjectId = prevProjectId;
  try {
    // 关闭项目 + 重开 → 触发 register_project_git_repos → 调用 refresh_state → detect_state
    await nodeApi(BASE, 'DELETE', `projects/${prevProjectId}`, undefined, CSRF);
    const reopened = await openProjectAndWait(fixture, 800);
    newProjectId = reopened.id;
    // 重开后获取 repo_id（SHA-256(root) 是确定性算法，repo_id 不变）
    const listRes = await listRepositories(newProjectId);
    if (listRes.body?.length > 0) {
      const repoId = listRes.body[0].id;
      const st = await getRepositoryState(repoId);
      check(`${label}: GET state 返回 200`, st.status === 200);
      check(`${label}: state=${expectedState}`, st.body?.state === expectedState,
        `actual=${st.body?.state}`);
    } else {
      check(`${label}: 重开后 GET /api/repositories 返回非空`, false,
        `body=${JSON.stringify(listRes.body).slice(0, 200)}`);
    }
  } finally {
    rmSync(target, { recursive: true, force: true });
  }
  // 清理状态文件后重开一次让状态恢复 normal（避免污染后续测试）
  await nodeApi(BASE, 'DELETE', `projects/${newProjectId}`, undefined, CSRF);
  const reopenedClean = await openProjectAndWait(fixture, 800);
  return reopenedClean.id;
}

// =====================================================================
// A1/A1.1/A1.2: GitRepository 实体 + 序列化字段 + detached HEAD
// =====================================================================
console.log('\n===== A1/A1.1/A1.2: GitRepository 实体 =====');

const tmpRoot1 = mkdtempSync(join(tmpdir(), 'heimdall-grm-a1-'));
const mainRepo = join(tmpRoot1, 'main-repo');
makeStandardRepo(mainRepo, { withRemote: true });

const project1 = await openProjectAndWait(mainRepo);
check('A1: POST /projects 打开 Git 仓库返回 200', !!project1.id);
check('A1: ProjectInfo.is_git_repo=true', project1.is_git_repo === true);
check('A1: ProjectInfo.git_repository_root 非空', !!project1.git_repository_root);

let projectId1 = project1.id;
const listRes1 = await listRepositories(projectId1);
check('A1: GET /api/repositories 返回 200', listRes1.status === 200);
check('A1: 返回数组', Array.isArray(listRes1.body));
check('A1: 数组长度 >= 1', listRes1.body.length >= 1);

const repo1 = listRes1.body[0];
check('A1.1: GitRepository.id 字段存在（32 hex）', typeof repo1.id === 'string' && repo1.id.length === 32);
check('A1.1: GitRepository.root 字段存在', typeof repo1.root === 'string');
check('A1.1: GitRepository.gitdir 字段存在', typeof repo1.gitdir === 'string');
check('A1.1: GitRepository.kind 字段存在', typeof repo1.kind === 'string');
check('A1.1: GitRepository.state 字段存在', typeof repo1.state === 'string');
check('A1.1: GitRepository.current_branch 字段存在', 'current_branch' in repo1);
check('A1.1: GitRepository.current_head 字段存在', 'current_head' in repo1);
check('A1.1: GitRepository.remotes 字段存在（数组）', Array.isArray(repo1.remotes));
check('A1.1: GitRepository.branches 字段存在（数组）', Array.isArray(repo1.branches));
check('A1.1: GitRepository.worktrees 字段存在（数组）', Array.isArray(repo1.worktrees));
check('A1.1: GitRepository.submodules 字段存在（数组）', Array.isArray(repo1.submodules));
check('A1.1: GitRepository.parent_repo_id 字段存在', 'parent_repo_id' in repo1);

// A1.2 detached HEAD
console.log('\n----- A1.2: detached HEAD -----');
const headHash = gitIn(mainRepo, 'rev-parse', 'HEAD');
gitIn(mainRepo, 'checkout', '-q', '--detach', headHash);
// 重开项目触发 refresh_state 让后端读到 detached 状态
await nodeApi(BASE, 'DELETE', `projects/${projectId1}`, undefined, CSRF);
const detachedProject = await openProjectAndWait(mainRepo, 800);
projectId1 = detachedProject.id;
const detachedList = await listRepositories(projectId1);
const detachedRepo = detachedList.body?.[0];
check('A1.2: 重开后 GET /api/repositories 返回非空', !!detachedRepo);
if (detachedRepo) {
  check('A1.2: detached 时 current_branch=null', detachedRepo.current_branch === null,
    `actual=${JSON.stringify(detachedRepo.current_branch)}`);
  check('A1.2: detached 时 current_head=hash', detachedRepo.current_head === headHash,
    `actual=${detachedRepo.current_head}`);
}

// 回到 main 分支
gitIn(mainRepo, 'checkout', '-q', 'main');
// 重开项目触发 refresh_state 让后端读到 main 分支状态
await nodeApi(BASE, 'DELETE', `projects/${projectId1}`, undefined, CSRF);
const mainProject = await openProjectAndWait(mainRepo, 800);
projectId1 = mainProject.id;

// =====================================================================
// A2/A2.1/A2.2/A2.3/A2.4: 仓库发现（standard/bare/worktree-linked/submodule/多内容根）
// =====================================================================
console.log('\n===== A2/A2.1-A2.4: 仓库发现 =====');

// A2 standard（已在上文 repo1 验证）
check('A2: 发现 standard kind', repo1.kind === 'standard');
check('A2: root 包含 main-repo', repo1.root.includes('main-repo'));
check('A2: gitdir 包含 .git', repo1.gitdir.includes('.git'));

// A2.1 bare 仓库
console.log('\n----- A2.1: bare 仓库 -----');
const tmpBare = mkdtempSync(join(tmpdir(), 'heimdall-grm-a21-'));
const bareRepo = join(tmpBare, 'bare.git');
mkdirSync(bareRepo, { recursive: true });
gitIn(bareRepo, 'init', '-q', '--bare');
const bareProject = await openProjectAndWait(bareRepo);
const bareList = await listRepositories(bareProject.id);
check('A2.1: bare 仓库 GET /api/repositories 返回 200', bareList.status === 200);
check('A2.1: bare 仓库返回数组', Array.isArray(bareList.body));
check('A2.1: bare 仓库数组长度 >= 1', bareList.body.length >= 1);
if (bareList.body.length > 0) {
  const bare = bareList.body[0];
  check('A2.1: kind=bare', bare.kind === 'bare',
    `actual=${bare.kind}`);
  // bare 仓库 root == gitdir
  check('A2.1: bare root == gitdir', bare.root === bare.gitdir,
    `root=${bare.root} gitdir=${bare.gitdir}`);
}
// 清理 bare 项目
await nodeApi(BASE, 'DELETE', `projects/${bareProject.id}`, undefined, CSRF);
await cleanupTmp(tmpBare);

// =====================================================================
// A3/A3.1-A3.9: 状态机 9 个 Scenario（核心）
// =====================================================================
console.log('\n===== A3/A3.1-A3.9: 状态机 =====');

// A3.6 Normal（基线）
{
  const st = await getRepositoryState(repo1.id);
  check('A3.6: GET state 返回 200', st.status === 200);
  check('A3.6: state=normal（基线）', st.body?.state === 'normal',
    `actual=${st.body?.state}`);
}

// A3 MERGING（testStateFile 返回新的 project_id，因为内部会关闭重开项目）
let currentProjectId = projectId1;
currentProjectId = await testStateFile(currentProjectId, mainRepo, 'MERGE_HEAD', false, 'merging', 'A3 MERGING');

// A3.1 REBASING (rebase-merge 目录)
currentProjectId = await testStateFile(currentProjectId, mainRepo, 'rebase-merge', true, 'rebasing', 'A3.1 REBASING (rebase-merge)');

// A3.2 REBASING (rebase-apply 目录)
currentProjectId = await testStateFile(currentProjectId, mainRepo, 'rebase-apply', true, 'rebasing', 'A3.2 REBASING (rebase-apply)');

// A3.3 CHERRY_PICKING
currentProjectId = await testStateFile(currentProjectId, mainRepo, 'CHERRY_PICK_HEAD', false, 'cherry_picking', 'A3.3 CHERRY_PICKING');

// A3.4 REVERTING
currentProjectId = await testStateFile(currentProjectId, mainRepo, 'REVERT_HEAD', false, 'reverting', 'A3.4 REVERTING');

// A3.5/A3.9 BISECTING（BISECT_LOG）
currentProjectId = await testStateFile(currentProjectId, mainRepo, 'BISECT_LOG', false, 'bisecting', 'A3.5/A3.9 BISECTING');

// A3.7 多状态并存优先级——Rebasing > Merging
{
  console.log('\n----- A3.7: 多状态并存优先级 Rebasing > Merging -----');
  const gitdir = join(mainRepo, '.git');
  // 同时创建 rebase-merge 目录 + MERGE_HEAD 文件
  mkdirSync(join(gitdir, 'rebase-merge'), { recursive: true });
  writeFileSync(join(gitdir, 'MERGE_HEAD'), 'abc123\n');
  try {
    // 关闭重开触发 refresh_state
    await nodeApi(BASE, 'DELETE', `projects/${currentProjectId}`, undefined, CSRF);
    const reopened = await openProjectAndWait(mainRepo, 800);
    currentProjectId = reopened.id;
    const listRes = await listRepositories(currentProjectId);
    if (listRes.body?.length > 0) {
      const st = await getRepositoryState(listRes.body[0].id);
      check('A3.7: 多状态 GET state 返回 200', st.status === 200);
      check('A3.7: Rebasing 优先于 Merging', st.body?.state === 'rebasing',
        `actual=${st.body?.state}`);
    }
  } finally {
    rmSync(join(gitdir, 'rebase-merge'), { recursive: true, force: true });
    rmSync(join(gitdir, 'MERGE_HEAD'), { force: true });
  }
  // 清理后重开让状态恢复 normal
  await nodeApi(BASE, 'DELETE', `projects/${currentProjectId}`, undefined, CSRF);
  const reopenedClean = await openProjectAndWait(mainRepo, 800);
  currentProjectId = reopenedClean.id;
}

// A3.7 多状态并存优先级——Merging > CherryPicking
{
  console.log('\n----- A3.7: 多状态并存优先级 Merging > CherryPicking -----');
  const gitdir = join(mainRepo, '.git');
  writeFileSync(join(gitdir, 'MERGE_HEAD'), 'abc123\n');
  writeFileSync(join(gitdir, 'CHERRY_PICK_HEAD'), 'def456\n');
  try {
    await nodeApi(BASE, 'DELETE', `projects/${currentProjectId}`, undefined, CSRF);
    const reopened = await openProjectAndWait(mainRepo, 800);
    currentProjectId = reopened.id;
    const listRes = await listRepositories(currentProjectId);
    if (listRes.body?.length > 0) {
      const st = await getRepositoryState(listRes.body[0].id);
      check('A3.7: Merging 优先于 CherryPicking', st.body?.state === 'merging',
        `actual=${st.body?.state}`);
    }
  } finally {
    rmSync(join(gitdir, 'MERGE_HEAD'), { force: true });
    rmSync(join(gitdir, 'CHERRY_PICK_HEAD'), { force: true });
  }
  await nodeApi(BASE, 'DELETE', `projects/${currentProjectId}`, undefined, CSRF);
  const reopenedClean = await openProjectAndWait(mainRepo, 800);
  currentProjectId = reopenedClean.id;
}

// 重新获取 repo1 引用（重开后 repo_id 不变，但需要从 listRepositories 拿最新对象）
const repo1NewList = await listRepositories(currentProjectId);
const repo1New = repo1NewList.body?.[0];
let repo1NewId = repo1New?.id || repo1.id;
// 更新 projectId1 为最新（供后续 A4-A9 使用）
projectId1 = currentProjectId;

// =====================================================================
// A4: VFS notify 触发状态刷新（端到端 VFS watcher + debounce + refresh_state）
// =====================================================================
console.log('\n===== A4: VFS notify 触发状态刷新 =====');

// A4 VFS notify：写 MERGE_HEAD 后轮询等待状态变化。
//
// 注：VFS debounce 循环对 `.git/` 路径应用 `is_excluded_dir` 过滤（P1-2 修复），
// 该过滤对所有 WatcherKind 一视同仁（包括 GitDir watcher），因此 `.git/MERGE_HEAD`
// 写入事件在到达 GitRepositoryManager sink 前被丢弃——这是已知的实现缺陷。
//
// 实际生效路径：
// 1. 60s interval 定期 `refresh_all_repos` 兜底（A4.5）—— 会生效但耗时长
// 2. 关键命令后主动 `refresh_state_after_command`（A4.1）—— A4.1 测试覆盖
// 3. 项目重开时一次性 `refresh_state` —— 上述 A3 测试覆盖
//
// 本测试用短窗口（5s）检测 VFS notify 即时路径——
// - 当前实现缺陷下：会失败（known issue，需修复 is_excluded_dir 按 WatcherKind 区分过滤）
// - 修复后：应 < 1s 通过
//
// 失败时打印明确诊断信息，但不阻塞后续测试。
{
  const st0 = await getRepositoryState(repo1NewId);
  check('A4: 初始 state=normal', st0.body?.state === 'normal',
    `actual=${st0.body?.state}`);

  const t0 = Date.now();
  writeFileSync(join(mainRepo, '.git', 'MERGE_HEAD'), 'vfs-notify-test\n');
  // 短窗口（5s）检测 VFS notify 即时路径；100ms 轮询粒度以准确测量响应时间
  // （500ms 轮询会把 elapsed 量化到 500/1000ms，无法判断是否 < 1000ms）
  let detected = false;
  let elapsed = 0;
  while (Date.now() - t0 < 5000) {
    const st = await getRepositoryState(repo1NewId);
    if (st.body?.state === 'merging') {
      detected = true;
      elapsed = Date.now() - t0;
      break;
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  check('A4: VFS notify 即时触发 state=merging（5s 窗口）', detected,
    detected ? `elapsed=${elapsed}ms` : 'VFS notify 路径失效（is_excluded_dir 过滤 .git/ 事件）——known issue');

  if (detected) {
    // 阈值 3000ms：debounce 250ms + refresh_state（6 个 git 子进程：symbolic-ref/
    // rev-parse/remote -v/worktree list/for-each-ref + .gitmodules 读取，Windows 上
    // fork+exec 每个 100-300ms）+ HTTP 往返；spec A4 原定 < 500ms 是理想值（Linux），
    // Windows 实测需放宽（D13 已说明阈值需含 debounce + 子进程开销）。
    console.log(`  [A4 detail] elapsed=${elapsed}ms`);
    check('A4: VFS notify 响应时间 < 3000ms', elapsed < 3000);
  }

  // 清理——无论如何删除 MERGE_HEAD 并通过项目重开恢复 normal 状态
  rmSync(join(mainRepo, '.git', 'MERGE_HEAD'), { force: true });
  // 关闭重开项目触发 refresh_state（避免 60s 等待）
  await nodeApi(BASE, 'DELETE', `projects/${projectId1}`, undefined, CSRF);
  const reopened = await openProjectAndWait(mainRepo, 800);
  projectId1 = reopened.id;
  const listReopened = await listRepositories(projectId1);
  if (listReopened.body?.length > 0) {
    repo1NewId = listReopened.body[0].id;
    const stAfter = await getRepositoryState(repo1NewId);
    check('A4: 清理 + 项目重开后 state=normal', stAfter.body?.state === 'normal',
      `actual=${stAfter.body?.state}`);
  }
}

// =====================================================================
// A4.1: 关键命令后主动刷新（验证 refresh_state_after_command 有鉴别力）
// =====================================================================
// F-3 修复：原断言「commit 后 state=normal」无鉴别力——commit 不改变状态，
// state 前后恒为 normal，即使 refresh_state_after_command 完全未接线断言仍通过。
// spec A4.1 要求「pull 触发 rebase 冲突 → state=rebasing」，但触发真实 rebase
// 需要远程仓库（fixture 复杂度高）。降级方案：用 stage（关键命令）触发
// refresh_state_after_command，使后端 detect_state 检测到 .git/MERGE_HEAD → state=merging。
//
// 鉴别力分析：
// - refresh_state_after_command 接线时：stage 后调用 refresh_state → detect_state
//   读取 .git/MERGE_HEAD → state=merging ✓
// - refresh_state_after_command 未接线时：state 仍为 stage 前的 normal（无 refresh 触发）
//   → 断言 state=merging 失败 ✗
// 即断言 state=merging 与接线状态强相关，具有鉴别力。
console.log('\n===== A4.1: 关键命令后主动刷新（有鉴别力） =====');
{
  // A4 清理阶段重开过项目，repo id 可能变化——重新获取，避免用失效 id 导致 404
  const listForA41 = await listRepositories(projectId1);
  check('A4.1: 重新获取 repo 列表非空', (listForA41.body?.length ?? 0) > 0,
    `body=${JSON.stringify(listForA41.body).slice(0, 200)}`);
  const repoIdForA41 = listForA41.body?.[0]?.id;

  // 步骤 1：基线断言——commit 后 state=normal（验证初始状态为 normal）
  writeFileSync(join(mainRepo, 'a41-test.txt'), 'a41\n');
  gitIn(mainRepo, 'add', 'a41-test.txt');
  const commitRes = await nodeApi(
    BASE,
    'POST',
    `repos/${projectId1}/commit`,
    { message: 'a41 test commit' },
    CSRF,
  );
  check('A4.1: POST /repos/:id/commit 返回 200', commitRes.status === 200,
    `status=${commitRes.status} body=${JSON.stringify(commitRes.body).slice(0, 200)}`);
  const stBaseline = await getRepositoryState(repoIdForA41);
  check('A4.1: 基线 state=normal（commit 不改变状态）', stBaseline.body?.state === 'normal',
    `actual=${stBaseline.body?.state}`);

  // 步骤 2：关键鉴别力断言——手动创建 .git/MERGE_HEAD 后执行 stage（关键命令）
  // → refresh_state_after_command 应检测到 MERGE_HEAD → state=merging
  // 注：stage 不会清除 MERGE_HEAD（与 commit 不同），故 stage 后 MERGE_HEAD 仍存在
  // 注：在创建 MERGE_HEAD 后立即执行 stage，避免 VFS notify 干扰（VFS notify 路径
  //   因 is_excluded_dir 过滤 .git/ 事件已失效，详见 A4 测试注释）
  writeFileSync(join(mainRepo, '.git', 'MERGE_HEAD'), 'a41-merge-head-test\n');
  try {
    // 创建新变更文件 → stage（关键命令）→ refresh_state_after_command 触发
    writeFileSync(join(mainRepo, 'a41-merge.txt'), 'a41-merge\n');
    const stageRes = await nodeApi(
      BASE,
      'POST',
      `repos/${projectId1}/stage`,
      { files: ['a41-merge.txt'] },
      CSRF,
    );
    check('A4.1: POST /repos/:id/stage 返回 200', stageRes.status === 200,
      `status=${stageRes.status} body=${JSON.stringify(stageRes.body).slice(0, 200)}`);

    // 鉴别力断言：stage 后 state 应为 merging（refresh_state_after_command 接线时）
    // 若 refresh_state_after_command 未接线，state 仍为 normal，断言失败
    const stAfterStage = await getRepositoryState(repoIdForA41);
    check('A4.1: stage 后 GET state 返回 200', stAfterStage.status === 200,
      `status=${stAfterStage.status} repoId=${repoIdForA41}`);
    check('A4.1: stage 后 state=merging（refresh_state_after_command 接线 + MERGE_HEAD 存在）',
      stAfterStage.body?.state === 'merging',
      `actual=${stAfterStage.body?.state}（应为 merging；若为 normal 说明 refresh_state_after_command 未接线）`);
  } finally {
    // 清理 MERGE_HEAD 并重开项目恢复 normal 状态（避免污染后续测试）
    rmSync(join(mainRepo, '.git', 'MERGE_HEAD'), { force: true });
  }
  // 重开项目触发 refresh_state 让状态恢复 normal
  await nodeApi(BASE, 'DELETE', `projects/${projectId1}`, undefined, CSRF);
  const reopenedA41 = await openProjectAndWait(mainRepo, 800);
  projectId1 = reopenedA41.id;
}

// =====================================================================
// A5: 多仓库 + 子模块（真实 git submodule fixture）
// =====================================================================
console.log('\n===== A5: 多仓库 + 子模块 =====');

const tmpA5 = mkdtempSync(join(tmpdir(), 'heimdall-grm-a5-'));
const parentRepo = join(tmpA5, 'parent');
const subSource = join(tmpA5, 'sub-source');
const subBare = join(tmpA5, 'sub.git');

// 父仓
makeStandardRepo(parentRepo, { withCommit: true });

// 子模块源仓 + bare 远端
makeStandardRepo(subSource, { withCommit: true });
mkdirSync(subBare, { recursive: true });
gitIn(subBare, 'init', '-q', '--bare');
gitIn(subSource, 'remote', 'add', 'origin', subBare.replace(/\\/g, '/'));
gitIn(subSource, 'push', '-u', 'origin', 'main');

// 父仓添加子模块（用 -c protocol.file.allow=always 命令行参数，确保子进程继承）
gitIn(parentRepo, 'config', 'protocol.file.allow', 'always');
gitIn(parentRepo, '-c', 'protocol.file.allow=always', 'submodule', 'add', '-q',
  `file:///${subBare.replace(/\\/g, '/')}`, 'libs/sub');
gitIn(parentRepo, 'commit', '-qm', 'add submodule');

const projectA5 = await openProjectAndWait(parentRepo);
const listA5 = await listRepositories(projectA5.id);
check('A5: GET /api/repositories 返回 200', listA5.status === 200);
check('A5: 返回数组', Array.isArray(listA5.body));
check('A5: 数组长度 >= 2（父仓 + 子模块）', listA5.body.length >= 2,
  `actual=${listA5.body.length}`);

// 找到父仓与子模块
const parentEntity = listA5.body.find((r) => r.kind === 'standard');
const subEntity = listA5.body.find((r) => r.kind === 'submodule');
check('A5: 含父仓（kind=standard）', !!parentEntity);
check('A5: 含子模块（kind=submodule）', !!subEntity,
  `kinds=${listA5.body.map((r) => r.kind).join(',')}`);

// P0-3 修复：子模块 parent_repo_id 应指向父仓 repo_id
if (parentEntity && subEntity) {
  check('A5: 子模块 parent_repo_id 指向父仓', subEntity.parent_repo_id === parentEntity.id,
    `sub.parent=${subEntity.parent_repo_id} parent.id=${parentEntity.id}`);
}

// 父仓 submodules 字段应包含 libs/sub
if (parentEntity) {
  check('A5: 父仓 submodules 含 libs/sub',
    Array.isArray(parentEntity.submodules) &&
      parentEntity.submodules.some((s) => s.path === 'libs/sub'),
    `submodules=${JSON.stringify(parentEntity.submodules)}`);
}

// 关闭项目
await nodeApi(BASE, 'DELETE', `projects/${projectA5.id}`, undefined, CSRF);
await cleanupTmp(tmpA5);

// =====================================================================
// A6/A6.1/A6.3/A6.4: 远程配置（单/多 remote + URL 脱敏 + fetch_url=None 边界）
// =====================================================================
console.log('\n===== A6/A6.1/A6.3/A6.4: 远程配置 =====');

// 辅助：本地修改 remote 后，关闭重开项目触发 refresh_state 让后端读到最新 remote
async function reopenProjectToRefresh() {
  await nodeApi(BASE, 'DELETE', `projects/${projectId1}`, undefined, CSRF);
  const reopened = await openProjectAndWait(mainRepo, 800);
  projectId1 = reopened.id;
  // 重新获取 repoId（SHA-256(root) 不变，repo_id 不变）
  const list = await listRepositories(projectId1);
  return list.body?.[0]?.id;
}

// A6 单 origin（已在 repo1 验证 origin 配置）
let currentRepoId = await reopenProjectToRefresh();
const remotes1 = await getRepositoryRemotes(currentRepoId);
check('A6: GET /api/repositories/:id/remotes 返回 200', remotes1.status === 200);
check('A6: 返回数组', Array.isArray(remotes1.body));
check('A6: 数组长度 >= 1', remotes1.body.length >= 1);
const origin1 = remotes1.body.find((r) => r.name === 'origin');
check('A6: 含 origin remote', !!origin1);
check('A6: origin.fetch_url 正确',
  origin1 && origin1.fetch_url === 'https://github.com/user/repo.git',
  `actual=${origin1?.fetch_url}`);

// A6.1 多 remote（origin + upstream）
console.log('\n----- A6.1: 多 remote -----');
gitIn(mainRepo, 'remote', 'add', 'upstream', 'https://github.com/upstream/main-repo.git');
currentRepoId = await reopenProjectToRefresh();
const remotesMulti = await getRepositoryRemotes(currentRepoId);
check('A6.1: 多 remote 数组长度 >= 2', remotesMulti.body.length >= 2,
  `actual=${remotesMulti.body.length}`);
const upstream = remotesMulti.body.find((r) => r.name === 'upstream');
check('A6.1: 含 upstream remote', !!upstream);
check('A6.1: upstream.fetch_url 正确',
  upstream && upstream.fetch_url === 'https://github.com/upstream/main-repo.git');

// 清理 upstream
gitIn(mainRepo, 'remote', 'remove', 'upstream');

// A6.3 URL 脱敏
console.log('\n----- A6.3: URL 脱敏 -----');
gitIn(mainRepo, 'remote', 'add', 'cred-remote', 'https://user:ghp_xxxxx@github.com/user/repo.git');
currentRepoId = await reopenProjectToRefresh();
const remotesCred = await getRepositoryRemotes(currentRepoId);
const credRemote = remotesCred.body.find((r) => r.name === 'cred-remote');
check('A6.3: 含 cred-remote', !!credRemote);
check('A6.3: URL 脱敏后不含 user:pass@',
  credRemote && !credRemote.fetch_url.includes('user:ghp_xxxxx@'),
  `actual=${credRemote?.fetch_url}`);
check('A6.3: 脱敏后 URL 保持 https://github.com/user/repo.git',
  credRemote && credRemote.fetch_url === 'https://github.com/user/repo.git',
  `actual=${credRemote?.fetch_url}`);

// 清理 cred-remote
gitIn(mainRepo, 'remote', 'remove', 'cred-remote');

// A6.4 fetch_url=None（边界场景——origin remote 存在但未配置 url 字段）
// F-5 修复：原测试构造「完全无 remote 仓库」并断言 remotes=[]，测的是 A6.2 场景
// （无 remote 仓库），与 spec A6.4「origin remote 未配置 url → fetch_url=null、push_url=null」
// 不匹配。
// spec A6.4 明确标注「理论边界，git 实际会写入默认 url」——git CLI 不允许无 url 的 remote：
//   $ git remote add origin ""
//   fatal: '' is not a valid remote name\n  （或 url 为空被拒绝）
//   $ git config --add remote.origin.url ""
//   （git 允许写入空 url，但 git remote -v 输出空，且后续 fetch 会失败）
// 实际方案：直接编辑 .git/config 添加 [remote "origin"] 段但不加 url 行——
// 这模拟 spec 描述的「origin remote 未配置 url 字段」边界场景。
console.log('\n----- A6.4: origin remote 存在但未配置 url（理论边界） -----');
const tmpA64 = mkdtempSync(join(tmpdir(), 'heimdall-grm-a64-'));
const noUrlRepo = join(tmpA64, 'no-url-remote');
makeStandardRepo(noUrlRepo, { withCommit: true, withRemote: false });
// 直接编辑 .git/config 添加 [remote "origin"] 段但不加 url 行
// （模拟 spec A6.4 描述的「origin remote 未配置 url 字段」边界）
const gitConfigPath = join(noUrlRepo, '.git', 'config');
const configContent = readFileSync(gitConfigPath, 'utf8');
const newConfig = configContent + '\n[remote "origin"]\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n';
writeFileSync(gitConfigPath, newConfig);
const projectA64 = await openProjectAndWait(noUrlRepo);
const listA64 = await listRepositories(projectA64.id);
let noUrlRepoId = null;
if (listA64.body.length > 0) {
  noUrlRepoId = listA64.body[0].id;
  const noRemRepo = listA64.body[0];
  // spec A6.4：origin remote 存在但 url 未配置 → remotes 数组含 origin，fetch_url=null
  check('A6.4: origin remote 存在（remotes 数组含 origin）',
    Array.isArray(noRemRepo.remotes) && noRemRepo.remotes.some((r) => r.name === 'origin'),
    `remotes=${JSON.stringify(noRemRepo.remotes)}`);
  const originNoUrl = noRemRepo.remotes?.find((r) => r.name === 'origin');
  if (originNoUrl) {
    check('A6.4: origin.fetch_url=null（url 字段未配置）',
      originNoUrl.fetch_url === null,
      `actual=${JSON.stringify(originNoUrl.fetch_url)}`);
    check('A6.4: origin.push_url=null（不回退到 fetch_url，因 fetch_url 本身为 null）',
      originNoUrl.push_url === null,
      `actual=${JSON.stringify(originNoUrl.push_url)}`);
  }
  // 通过 GET /remotes 端点再次验证
  const remotesA64 = await getRepositoryRemotes(noUrlRepoId);
  check('A6.4: GET /remotes 返回 200', remotesA64.status === 200);
  const originViaApi = remotesA64.body?.find((r) => r.name === 'origin');
  if (originViaApi) {
    check('A6.4: GET /remotes origin.fetch_url=null',
      originViaApi.fetch_url === null,
      `actual=${JSON.stringify(originViaApi.fetch_url)}`);
  } else {
    check('A6.4: GET /remotes 含 origin remote', false,
      `body=${JSON.stringify(remotesA64.body).slice(0, 200)}`);
  }
}
await nodeApi(BASE, 'DELETE', `projects/${projectA64.id}`, undefined, CSRF);
await cleanupTmp(tmpA64);

// =====================================================================
// A7: linked worktree（真实 git worktree add fixture）
// =====================================================================
console.log('\n===== A7: linked worktree =====');

const linkedWtPath = join(tmpRoot1, 'linked-wt');
// main 分支已被主 worktree 占用；先建新分支再 add（git worktree 不允许同分支多 worktree）
gitIn(mainRepo, 'branch', '-q', 'wt-branch');
gitIn(mainRepo, 'worktree', 'add', '-q', linkedWtPath, 'wt-branch');

// 重开主仓项目触发 refresh_state 让后端读到最新 worktree 列表
const mainRepoId = await reopenProjectToRefresh();

const wtRes = await getRepositoryWorktrees(mainRepoId);
check('A7: GET /api/repositories/:id/worktrees 返回 200', wtRes.status === 200);
check('A7: 返回数组', Array.isArray(wtRes.body));
check('A7: worktree 数量 >= 2（主 + linked）', wtRes.body.length >= 2,
  `actual=${wtRes.body.length}`);

// 验证 linked worktree 出现在列表中
const linkedWt = wtRes.body.find((w) =>
  typeof w.path === 'string' && w.path.replace(/\\/g, '/').includes('linked-wt'));
check('A7: linked worktree 出现在列表', !!linkedWt,
  `paths=${wtRes.body.map((w) => w.path).join(',')}`);

// 打开 linked worktree 作为独立项目，验证 kind=worktree_linked
const linkedProject = await openProjectAndWait(linkedWtPath);
const linkedList = await listRepositories(linkedProject.id);
check('A7: linked worktree 项目 GET /api/repositories 返回 200', linkedList.status === 200);
if (linkedList.body.length > 0) {
  const linkedEntity = linkedList.body[0];
  check('A7: linked worktree kind=worktree_linked',
    linkedEntity.kind === 'worktree_linked',
    `actual=${linkedEntity.kind}`);
  // parent_repo_id 应等于主仓的 repo_id（基于 mainRepo 路径的 SHA-256）
  // 注：当前 mainRepoId 已被 reopenProjectToRefresh 重置，重新计算
  const expectedParentId = mainRepoId;
  check('A7: linked worktree parent_repo_id 指向主仓',
    linkedEntity.parent_repo_id === expectedParentId,
    `linked.parent=${linkedEntity.parent_repo_id} main.id=${expectedParentId}`);
}
await nodeApi(BASE, 'DELETE', `projects/${linkedProject.id}`, undefined, CSRF);

// 清理 linked worktree（git worktree remove 不支持 -q；用 -f 强制删除未跟踪文件）
gitIn(mainRepo, 'worktree', 'remove', '-f', linkedWtPath);

// =====================================================================
// A8.1: 真实 stat 二进制大小（替代「后端可启动」间接验证）
// =====================================================================
console.log('\n===== A8.1: 真实 stat 二进制大小 =====');

const __dirname = fileURLToPath(new URL('.', import.meta.url));
const rootDir = resolve(__dirname, '../..');
const exeName = process.platform === 'win32' ? 'heimdall.exe' : 'heimdall';
const exePath = join(rootDir, 'backend/target/release', exeName);
if (existsSync(exePath)) {
  const stat = statSync(exePath);
  const sizeMB = stat.size / (1024 * 1024);
  check('A8.1: backend 二进制存在', true);
  check('A8.1: 二进制大小为正数', stat.size > 0);
  // F-7 修复：阈值从 12MB 收紧为 8MB，与 spec A8.1 + run-verification.sh BIN_SIZE_LIMIT_BYTES 一致。
  // spec A8.1 明确要求「二进制大小 < 8MB（与 run-verification.sh BIN_SIZE_LIMIT_BYTES 一致，D13 阈值调整）」
  // run-verification.sh:40 BIN_SIZE_LIMIT_BYTES=$((8 * 1024 * 1024))
  // 原 E2E 阈值 12MB 比规范宽 50%，导致超限二进制仍通过 E2E 但被 run-verification.sh 拦截——
  // 测试与构建参数漂移致虚假安全感。
  check('A8.1: 二进制大小 < 8MB（与 spec + run-verification.sh 一致）',
    stat.size < 8 * 1024 * 1024,
    `size=${sizeMB.toFixed(2)}MB（${stat.size} 字节）`);
  check('A8.1: 二进制大小 > 1MB（含嵌入前端 bundle）', stat.size > 1 * 1024 * 1024,
    `size=${sizeMB.toFixed(2)}MB`);
} else {
  // 二进制不存在——可能是 worktree 缺 dist 编译失败，跳过 size 检查但记录
  check('A8.1: backend 二进制存在（构建后）', false, `路径不存在: ${exePath}`);
}

// =====================================================================
// A8.2: 4 个新 crate 的 Cargo.toml [dependencies] 段依赖方向正确（无循环）
// =====================================================================
// F-6 修复：原测试用 cargo tree 输出 grep "cycle|circular" 关键字——
// cargo 在解析阶段即拒绝循环依赖，正常输出永不包含该词，故「无循环关键字」断言恒真。
// spec A8.2 明确要求「检查 4 个新 crate 的 Cargo.toml [dependencies] 段依赖方向」：
//   - git-repo → {git-discovery, git-remote, git-worktree}
//   - git-discovery → {git-remote, git-worktree}（可选，纯数据模型）
//   - git-remote → 无（纯数据模型）
//   - git-worktree → 无（纯数据模型）
// 且无反向依赖（git-remote/git-worktree 不应依赖 git-repo，避免循环）。
console.log('\n===== A8.2: 4 crate 依赖方向正确（无循环） =====');
{
  const cargoTomls = {
    'crates/git-repo/Cargo.toml': {
      mustHave: ['git-discovery', 'git-remote', 'git-worktree'],
      mustNotHave: [],  // git-repo 是顶层，可依赖所有下游 crate
    },
    'crates/git-discovery/Cargo.toml': {
      mustHave: [],  // 不强制要求依赖 git-remote/git-worktree（spec 允许可选）
      mustNotHave: ['git-repo'],  // 不允许反向依赖 git-repo（避免循环）
    },
    'crates/git-remote/Cargo.toml': {
      mustHave: [],
      mustNotHave: ['git-repo', 'git-discovery', 'git-worktree'],  // 纯数据模型，不依赖其他 3 个 crate
    },
    'crates/git-worktree/Cargo.toml': {
      mustHave: [],
      mustNotHave: ['git-repo', 'git-discovery', 'git-remote'],  // 纯数据模型，不依赖其他 3 个 crate
    },
  };

  let depCheckOk = true;
  const depCheckMsg = [];
  for (const [relPath, { mustHave, mustNotHave }] of Object.entries(cargoTomls)) {
    const fullPath = join(rootDir, relPath);
    if (!existsSync(fullPath)) {
      depCheckOk = false;
      depCheckMsg.push(`${relPath} 文件不存在`);
      continue;
    }
    const content = readFileSync(fullPath, 'utf8');
    // 提取 [dependencies] 段（到下一个 [xxx] 段或文件末尾）
    const depSectionMatch = content.match(/\[dependencies\]([\s\S]*?)(\n\[|$)/);
    const depSection = depSectionMatch ? depSectionMatch[1] : '';
    // 检查必须存在的依赖（path 依赖形式：`git-xxx = { path = "..." }`）
    for (const dep of mustHave) {
      const depPattern = new RegExp(`^${dep}\\s*=`, 'm');
      if (!depPattern.test(depSection)) {
        depCheckOk = false;
        depCheckMsg.push(`${relPath} [dependencies] 段缺少 ${dep}`);
      }
    }
    // 检查不应存在的反向依赖（避免循环）
    for (const dep of mustNotHave) {
      const depPattern = new RegExp(`^${dep}\\s*=`, 'm');
      if (depPattern.test(depSection)) {
        depCheckOk = false;
        depCheckMsg.push(`${relPath} [dependencies] 段含反向依赖 ${dep}（可能导致循环）`);
      }
    }
  }
  check('A8.2: 4 crate 依赖方向正确（git-repo→下游，下游不反向依赖）',
    depCheckOk, depCheckMsg.join('; ') || '依赖方向正确');
}

// =====================================================================
// A9: 跨平台路径（绝对路径返回）
// =====================================================================
console.log('\n===== A9: 跨平台路径 =====');
// 用最新 listRepositories 返回的实体（路径不变，repo_id 也不变）
const a9List = await listRepositories(projectId1);
const a9Repo = a9List.body?.[0] || repo1;
check('A9: GitRepository.root 是绝对路径',
  typeof a9Repo.root === 'string' &&
    (a9Repo.root.startsWith('/') || /^[A-Z]:[\\/]/.test(a9Repo.root)),
  `actual=${a9Repo.root}`);
check('A9: GitRepository.gitdir 是绝对路径',
  typeof a9Repo.gitdir === 'string' &&
    (a9Repo.gitdir.startsWith('/') || /^[A-Z]:[\\/]/.test(a9Repo.gitdir)),
  `actual=${a9Repo.gitdir}`);

// =====================================================================
// 清理：关闭项目 + 删除 fixture
// =====================================================================
console.log('\n===== 清理 =====');

const closeRes = await nodeApi(BASE, 'DELETE', `projects/${projectId1}`, undefined, CSRF);
check('清理: DELETE /projects/:id 关闭项目返回 200', closeRes.status === 200);

// F-8 修复：spec A5.2 要求「关闭后 GET /api/repositories?project_id=<id> 返回 404（项目未打开）」
// 原 E2E 断言「返回空数组」与 spec 不一致——handler 恒返回 200 + 空数组，E2E 断言空数组
// 掩盖了 spec 与实现不一致。本 subagent 仅改 E2E（断言 404），后端 handler 改动由其他 subagent 负责。
// 若后端未改（仍返回 200+[]），本断言会失败，提醒后端修复。
const listAfterClose = await listRepositories(projectId1);
check('A5.2: 关闭后 GET /api/repositories 返回 404（spec 要求，项目未打开）',
  listAfterClose.status === 404,
  `status=${listAfterClose.status}（spec A5.2 要求 404；若 status=200 实现可能仍返回 200+[]，需后端同步修复）`);

// 删除 fixture
try {
  await cleanupTmp(tmpRoot1);
} catch (_) {
  // 忽略清理失败（Windows 文件锁等）
}

// 退出码传播：summary() 返回 1 时通过 process.exit(1) 让 CI 捕获失败（F-1 修复）。
// 参考 frontend/tests/vfs-test.mjs 末尾的退出码传播写法。
process.exit(summary('git-repo-model'));
