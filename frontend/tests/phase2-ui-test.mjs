/**
 * Heimdall Phase 2 UI 渲染 E2E：Playwright DOM 断言。
 *
 * 覆盖 Phase 2 前端组件的 DOM 渲染（审计第 10 轮 P0 缺口：40 个 spec UI 交互
 * 场景 0/40 UI 覆盖，全部为 API 级验证）：
 *   U1 ConflictViewer 三栏渲染（ours / base / theirs + 合并结果区）
 *   U2 LogGraph SVG 拓扑（跨分支历史 + merge commit 双父边）
 *   U3 StashDialog 列表打开（stash 列表项 + 消息）
 *   U4 TagDialog 列表打开（tag 名渲染）
 *   U5 BlameView 渲染（作者/行列表）
 *   U6 DiffViewer 行选择 + 行级暂存按钮可用性
 *   U7 暗色模式切换（html.dark class）
 *   U8 ResetDialog hard 确认（checkbox + danger 按钮）
 *
 * 约束：
 *   - Playwright 用 chromium channel（与 e2e-smoke.mjs 一致），headless。
 *   - 浏览器访问一律 localhost（公司代理拦截 127.0.0.1 回环）。
 *   - 后端需已在 HEIMDALL_PORT（默认 2652）运行（单实例）。
 *   - CSRF 从首页 <meta name="heimdall-csrf"> 获取（helpers.mjs 的 injectCsrf）。
 *   - 每个场景独立临时 git 仓库，通过 page.evaluate 调 POST /api/projects 打开。
 *   - 场景隔离：单个场景抛错只记 FAIL，不中断后续场景。
 *   - 运行：`timeout 180s bash -c 'cd frontend && NO_PROXY=... node tests/phase2-ui-test.mjs | tail -1'`
 */
// Ensure localhost connections bypass any corporate proxy (Node fetch
// respects NO_PROXY). Without this, fetch to localhost fails on machines
// behind a proxy that intercepts loopback traffic.
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1';
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1';

import { chromium } from 'playwright';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { makeReporter, pageApi, injectCsrf, TEST_PORT } from './helpers.mjs';

const BASE = `http://localhost:${TEST_PORT}`;
const { check, summary } = makeReporter();

// ---- 临时 git 仓库工厂 ------------------------------------------------
function setupRepo(prefix) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), `heimdall-ui-${prefix}-`));
  const repoPath = path.join(tmp, 'repo');
  fs.mkdirSync(repoPath, { recursive: true });
  const gitRaw = (...args) => spawnSync('git', ['-c', 'core.autocrlf=false', ...args], {
    cwd: repoPath, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, windowsHide: true,
  });
  const git = (...args) => {
    const r = gitRaw(...args);
    if (r.status !== 0) throw new Error(`git ${args.join(' ')}: ${(r.stderr || '').slice(0, 200)}`);
    return r.stdout.trim();
  };
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'T');
  return { repoPath, git, gitRaw, tmp };
}

// ---- Playwright 启动（chromium channel，与 e2e-smoke.mjs 一致）---------
const browser = await chromium.launch({
  channel: 'chrome',
  headless: true,
  args: ['--no-proxy-server', '--proxy-bypass-list=*'],
});
const page = await browser.newPage();
page.setDefaultTimeout(15000);

// ---- 页面导航助手 ------------------------------------------------------
/** 回到首页并注入 CSRF token（每次全量 goto 后 window 状态被重置）。 */
async function home() {
  await page.goto(BASE);
  await page.waitForSelector('meta[name="heimdall-csrf"]', { state: 'attached' });
  await injectCsrf(page);
}

/** 通过 POST /api/projects 打开仓库（page 内 fetch，带 CSRF header）。 */
async function openRepoApi(repoPath) {
  const r = await pageApi(page, 'POST', 'projects', { path: repoPath });
  if (!r.body?.id) throw new Error(`open project failed: status=${r.status}`);
  return r.body.id;
}

/** 导航到仓库视图并等待 status 加载完成（顶栏标签不再显示「加载中...」）。 */
async function gotoRepo(id) {
  await page.goto(`${BASE}/#/repo/${id}`);
  await page.waitForSelector('.el-tabs__item', { state: 'attached', timeout: 15000 });
  await page.waitForFunction(() => {
    const tags = document.querySelectorAll('.topbar .el-tag');
    return tags.length > 0 && ![...tags].some((t) => t.textContent.includes('加载中'));
  }, { timeout: 15000 });
}

/** 等待顶栏按钮文本包含期望计数（如 Stash (1) / Tags (1)）。 */
async function waitTopbarText(text) {
  await page.waitForFunction(
    (needle) => [...document.querySelectorAll('.topbar button')]
      .some((b) => b.textContent.includes(needle)),
    text,
    { timeout: 10000 },
  );
}

// ---- 场景隔离包装 ------------------------------------------------------
let scenarioCount = 0;
async function scenario(label, fn) {
  scenarioCount++;
  console.log(`\n[U${scenarioCount}] ${label}`);
  try {
    await fn();
  } catch (e) {
    console.log(`  FAIL 执行异常（已隔离）: ${String(e).slice(0, 200)}`);
    check(`${label} 未崩溃继续`, false);
  }
  // 场景结束后回首页，重置应用状态供下一场景使用。
  await page.goto(BASE).catch(() => {});
  await page.waitForTimeout(300);
}

// =====================================================================
// U1 ConflictViewer 三栏渲染
// =====================================================================
await scenario('U1 ConflictViewer 三栏渲染', async () => {
  const { repoPath, git, gitRaw } = setupRepo('conflict');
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
  const m = gitRaw('merge', 'feature');
  check('U1 merge 产生冲突', m.status !== 0);

  await home();
  const id = await openRepoApi(repoPath);
  check('U1 打开仓库成功', !!id);
  await gotoRepo(id);

  check('U1 冲突横幅显示', await page.locator('.conflict-banner').count() > 0);
  check('U1 冲突文件行存在', await page.locator('.file-row.conflict').count() > 0);

  // 点冲突文件 → mainView 切换为 conflict
  await page.locator('.file-row.conflict').click();
  await page.waitForSelector('.conflict-viewer', { timeout: 10000 });
  // loadConflict 是异步的：容器先渲染空态，三栏在 API 返回后出现
  await page.waitForSelector('.conflict-viewer .col-title', { timeout: 10000 });
  await page.waitForSelector('.conflict-viewer .result-area', { timeout: 10000 });

  check('U1 ConflictViewer 渲染', await page.locator('.conflict-viewer').count() > 0);
  const titles = await page.locator('.col-title').allInnerTexts();
  check('U1 出现 ours 栏', titles.some((t) => t.includes('ours')));
  check('U1 出现 theirs 栏', titles.some((t) => t.includes('theirs')));
  check('U1 三栏渲染（ours/base/theirs）', titles.length >= 3);
  check('U1 合并结果区 .result-area', await page.locator('.result-area').count() > 0);
  const resultText = await page.locator('.result-area').innerText().catch(() => '');
  check('U1 结果区含冲突内容', resultText.includes('line1'));
  const headerText = await page.locator('.conflict-viewer .main-area-header').innerText().catch(() => '');
  check('U1 冲突文件路径显示', headerText.includes('file.txt'));
});

// =====================================================================
// U2 LogGraph SVG 拓扑
// =====================================================================
await scenario('U2 LogGraph SVG 拓扑', async () => {
  const { repoPath, git } = setupRepo('loggraph');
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
  git('merge', '--no-ff', 'feature', '-m', 'merge feature');

  await home();
  const id = await openRepoApi(repoPath);
  check('U2 打开仓库成功', !!id);
  await gotoRepo(id);

  // 提交 tab → 日志图
  await page.locator('.el-tabs__item', { hasText: '提交' }).click();
  await page.waitForTimeout(400);
  await page.click('text=日志图');
  await page.waitForSelector('.vcslog-graph-table .vcslog-graph-row', { timeout: 10000 });

  check('U2 LogGraph 显示', await page.locator('.vcslog-graph-table').count() > 0);
  check('U2 SVG 元素渲染', await page.locator('.vcslog-graph-table svg').count() > 0);
  check('U2 提交行 > 0', await page.locator('.vcslog-graph-table .vcslog-graph-row').count() > 0);
  const msgs = await page.locator('.vcslog-graph-table .vcslog-graph-row .vcslog-msg').allInnerTexts();
  check('U2 含 merge commit 消息', msgs.some((m) => m.includes('merge feature')));
  check('U2 含跨分支提交', msgs.some((m) => m.includes('feature commit')) && msgs.some((m) => m.includes('main commit')));
});

// =====================================================================
// U3 StashDialog 列表打开
// =====================================================================
await scenario('U3 StashDialog 列表打开', async () => {
  const { repoPath, git } = setupRepo('stash');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'base');
  fs.appendFileSync(path.join(repoPath, 'f.txt'), 'line4\n');
  git('stash', 'push', '-m', 'wip stash msg');

  await home();
  const id = await openRepoApi(repoPath);
  check('U3 打开仓库成功', !!id);
  await gotoRepo(id);
  await waitTopbarText('Stash (1)');

  // 点顶栏 Stash 按钮 → 对话框打开
  await page.locator('.topbar button', { hasText: 'Stash' }).click();
  await page.waitForSelector('.el-dialog:visible', { timeout: 10000 });
  await page.waitForSelector('.stash-item', { timeout: 10000 });

  check('U3 Stash 对话框打开', await page.locator('.el-dialog:visible').count() > 0);
  check('U3 stash 列表项 > 0', await page.locator('.stash-item').count() > 0);
  const dlgText = await page.locator('.stash-dialog').innerText().catch(() => '');
  check('U3 含 stash 消息文本', dlgText.includes('wip stash msg'));
  check('U3 含 stash 编号', dlgText.includes('stash@{0}'));
});

// =====================================================================
// U4 TagDialog 列表打开
// =====================================================================
await scenario('U4 TagDialog 列表打开', async () => {
  const { repoPath, git } = setupRepo('tag');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'base');
  git('tag', 'v1.0');

  await home();
  const id = await openRepoApi(repoPath);
  check('U4 打开仓库成功', !!id);
  await gotoRepo(id);
  await waitTopbarText('Tags (1)');

  await page.locator('.topbar button', { hasText: 'Tags' }).click();
  await page.waitForSelector('.el-dialog:visible', { timeout: 10000 });
  await page.waitForSelector('.tag-item', { timeout: 10000 });

  check('U4 Tags 对话框打开', await page.locator('.el-dialog:visible').count() > 0);
  const tagText = await page.locator('.tag-item').innerText().catch(() => '');
  check('U4 tag 列表含 v1.0', tagText.includes('v1.0'));
  check('U4 tag 类型标识渲染', tagText.includes('轻量'));
});

// =====================================================================
// U5 BlameView 渲染
// =====================================================================
await scenario('U5 BlameView 渲染', async () => {
  const { repoPath, git } = setupRepo('blame');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'base');
  fs.appendFileSync(path.join(repoPath, 'f.txt'), 'line4\n');

  await home();
  const id = await openRepoApi(repoPath);
  check('U5 打开仓库成功', !!id);
  await gotoRepo(id);

  await page.locator('.change-list .file-row', { hasText: 'f.txt' }).click();
  await page.waitForSelector('.diff-body .line-content', { timeout: 10000 });
  check('U5 Blame 按钮存在', await page.locator('.main-area-header button', { hasText: 'Blame' }).count() > 0);

  await page.click('text=Blame');
  await page.waitForSelector('.blame-view .blame-row', { timeout: 10000 });

  check('U5 BlameView 渲染', await page.locator('.blame-view').count() > 0);
  check('U5 行列表 > 0', await page.locator('.blame-row').count() > 0);
  check('U5 作者信息渲染', await page.locator('.blame-author').count() > 0);
  const authorText = await page.locator('.blame-author').first().innerText().catch(() => '');
  check('U5 作者为测试用户', authorText.includes('T'));
  const blameContent = await page.locator('.blame-content').first().innerText().catch(() => '');
  check('U5 行内容渲染', blameContent.includes('line'));
});

// =====================================================================
// U6 DiffViewer 行选择 + 行级暂存按钮
// =====================================================================
await scenario('U6 DiffViewer 行选择 + 行级暂存按钮', async () => {
  const { repoPath, git } = setupRepo('line-stage');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'base');
  fs.appendFileSync(path.join(repoPath, 'f.txt'), 'line4\n');

  await home();
  const id = await openRepoApi(repoPath);
  check('U6 打开仓库成功', !!id);
  await gotoRepo(id);

  await page.locator('.change-list .file-row', { hasText: 'f.txt' }).click();
  await page.waitForSelector('.line-content.right.plus', { timeout: 10000 });

  const stageBtn = page.locator('.main-area-header button', { hasText: '暂存选中行' });
  check('U6 暂存选中行按钮存在', await stageBtn.count() > 0);
  check('U6 初始按钮禁用', await stageBtn.isDisabled());

  // 点击一个新增行（kind='+'）→ 选中，.selected class 生效
  const plusRow = page.locator('.diff-row').filter({ has: page.locator('.line-content.right.plus') }).first();
  await plusRow.click();
  await page.waitForTimeout(300);

  check('U6 选中行有 .selected', await page.locator('.diff-row.selected').count() > 0);
  check('U6 暂存选中行按钮可用', !(await stageBtn.isDisabled()));
  const headerText = await page.locator('.main-area-header').innerText().catch(() => '');
  check('U6 头部显示已选行数', headerText.includes('已选 1 行'));
});

// =====================================================================
// U7 暗色模式切换
// =====================================================================
await scenario('U7 暗色模式切换', async () => {
  await page.goto(`${BASE}/#/settings`);
  await page.waitForSelector('.el-switch', { timeout: 10000 });

  check('U7 主题开关存在', await page.locator('.el-switch').count() > 0);
  const dark0 = await page.evaluate(() => document.documentElement.classList.contains('dark'));
  check('U7 初始为亮色', dark0 === false);

  await page.locator('.el-switch').click();
  await page.waitForTimeout(400);
  const dark1 = await page.evaluate(() => document.documentElement.classList.contains('dark'));
  check('U7 切换后 html.dark = true', dark1 === true);
  check('U7 界面文本显示暗色', (await page.locator('body').innerText().catch(() => '')).includes('暗色'));

  // 还原亮色，避免影响后续场景
  await page.locator('.el-switch').click();
  await page.waitForTimeout(300);
});

// =====================================================================
// U8 ResetDialog hard 确认
// =====================================================================
await scenario('U8 ResetDialog hard 确认', async () => {
  const { repoPath, git } = setupRepo('reset');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'line1\nline2\nline3\n');
  git('add', '.');
  git('commit', '-m', 'base');
  fs.appendFileSync(path.join(repoPath, 'f.txt'), 'line4\n');

  await home();
  const id = await openRepoApi(repoPath);
  check('U8 打开仓库成功', !!id);
  await gotoRepo(id);

  // Reset 按钮在远程 tab 底部
  await page.locator('.el-tabs__item', { hasText: '远程' }).click();
  await page.waitForTimeout(400);
  await page.click('text=Reset...');
  await page.waitForSelector('.el-dialog:visible', { timeout: 10000 });

  check('U8 Reset 对话框打开', await page.locator('.el-dialog:visible').count() > 0);
  const hardRadio = page.locator('.el-dialog .el-radio', { hasText: '--hard' });
  check('U8 hard 模式选项存在', await hardRadio.count() > 0);
  await hardRadio.click();
  await page.waitForTimeout(300);

  const confirmChk = page.locator('.el-dialog label.el-checkbox', { hasText: '我已知晓此操作不可恢复' });
  check('U8 hard 确认 checkbox 出现', await confirmChk.count() > 0);
  const dangerBtn = page.locator('.el-dialog__footer .el-button--danger');
  check('U8 danger 按钮初始禁用', await dangerBtn.isDisabled());

  await confirmChk.click();
  await page.waitForTimeout(300);
  check('U8 勾选后 danger 按钮可用', !(await dangerBtn.isDisabled()));
  const dangerText = await dangerBtn.innerText().catch(() => '');
  check('U8 danger 按钮文案为 Reset --hard', dangerText.includes('Reset --hard'));
});

// ---- 收尾 --------------------------------------------------------------
await browser.close();

console.log(`\n共执行 ${scenarioCount} 个场景（每个场景独立隔离，单个失败不中断整体）`);
process.exit(summary('Phase 2 UI 渲染测试') === 0 ? 0 : 1);
