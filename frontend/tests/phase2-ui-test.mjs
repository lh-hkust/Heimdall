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
try {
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

  /** 关闭项目（best-effort，不因清理失败影响测试结论）。 */
  async function closeProject(id) {
    if (!id) return;
    await pageApi(page, 'DELETE', `projects/${id}`).catch(() => {});
  }

  /** 导航到仓库视图并等待 status 加载完成（顶栏标签不再显示「加载中...」）。
   *
   * R3 修复（R2 审计 §8.2 P1）：原实现用 `page.goto('#/repo/<id>')`，但 `main.js`
   * 从未 `app.use(router)`（`router.js` 为零引用死文件）→ hash 路由不会挂载 RepoView，
   * 后续 `.el-tabs__item` 全部超时（实测 8 passed / 8 failed）。
   * 方案 A（不触碰 main.js）：走真实 UI 导航——WelcomeTab 最近项目列表点击
   * （`App.vue onOpenRecent` → currentProject → GitWorkspace → RepoView）。
   *
   * 按仓库路径匹配最近项目（列表按 most-recent-first 排序，但跨场景会累积多个项目，
   * 只有路径能唯一确定目标；Windows 路径大小写/斜杠归一后比较）。
   */
  async function gotoRepo(repoPath) {
    // 重新加载首页，确保 projectStore.loadProjects() 拉取到刚通过 API 打开的项目
    await home();
    await page.waitForSelector('.recent-project-item', { timeout: 15000 });

    const normalize = (p) => String(p).replace(/\//g, '\\').replace(/\\+$/, '').toLowerCase();
    const wanted = normalize(repoPath);
    const items = page.locator('.recent-project-item');
    const count = await items.count();
    let target = null;
    for (let i = 0; i < count; i++) {
      const item = items.nth(i);
      const p = await item.locator('.recent-project-path').innerText().catch(() => '');
      if (normalize(p) === wanted) { target = item; break; }
    }
    if (!target) {
      throw new Error(`最近项目列表未找到 ${repoPath}（共 ${count} 项）`);
    }
    await target.click();

    await page.waitForSelector('.repo-view', { timeout: 15000 });
    // 左侧栏 el-tabs 是 RepoView 的真实结构（`.sidebar > .el-tabs > .el-tabs__item`）
    await page.waitForSelector('.repo-view .sidebar .el-tabs__item', { state: 'attached', timeout: 15000 });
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
    await gotoRepo(repoPath);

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

    await closeProject(id);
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
    await gotoRepo(repoPath);

    // 提交 tab → 日志图（R3 迁移：mainView='graph' 现在挂载 VcsLogPanel，唯一数据加载者）
    await page.locator('.sidebar .el-tabs__item', { hasText: '提交' }).click();
    await page.waitForTimeout(400);
    await page.locator('.history-head button', { hasText: '日志图' }).click();
    await page.waitForSelector('.vcslog-graph-table', { timeout: 10000 });

    check('U2 日志图面板显示', await page.locator('.vcslog-graph-table').count() > 0);

    // 3.4.2 GitLogProvider 未交付前注入 MockVcsLogProvider（返回空 DetailedLogData），
    // 因此图表只有两种合法状态：有真实提交行，或明确的空态文案。
    // 禁止把「静默空白」当作通过——必须命中其中一种确定状态。
    await page.waitForFunction(() => {
      const t = document.querySelector('.vcslog-graph-table');
      if (!t) return false;
      return t.querySelector('.vcslog-graph-row') !== null
        || t.querySelector('.vcslog-empty-text') !== null
        || t.querySelector('.vcslog-error-text') !== null;
    }, { timeout: 10000 });
    const rows = await page.locator('.vcslog-graph-table .vcslog-graph-row').count();
    const emptyText = rows === 0
      ? (await page.locator('.vcslog-empty-text').innerText().catch(() => '')).trim()
      : '';
    check(
      'U2 图表为「提交行」或明确空态（Provider 未就绪 / 无匹配提交）',
      rows > 0 || emptyText === 'VCS Log Provider 未就绪' || emptyText === '无匹配提交',
    );
    if (rows > 0) {
      check('U2 SVG 元素渲染', await page.locator('.vcslog-graph-table svg').count() > 0);
      const msgs = await page.locator('.vcslog-graph-table .vcslog-graph-row .vcslog-msg').allInnerTexts();
      check('U2 含 merge commit 消息', msgs.some((m) => m.includes('merge feature')));
    } else {
      // Mock Provider 无数据：跳过数据内容断言（不伪装通过，汇总中记录实际分支）
      console.log('  SKIP U2 SVG/消息断言（Mock Provider 无 commit 数据，待 3.4.2 GitLogProvider）');
    }

    await closeProject(id);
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
    await gotoRepo(repoPath);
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

    await closeProject(id);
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
    await gotoRepo(repoPath);
    await waitTopbarText('Tags (1)');

    await page.locator('.topbar button', { hasText: 'Tags' }).click();
    await page.waitForSelector('.el-dialog:visible', { timeout: 10000 });
    await page.waitForSelector('.tag-item', { timeout: 10000 });

    check('U4 Tags 对话框打开', await page.locator('.el-dialog:visible').count() > 0);
    const tagText = await page.locator('.tag-item').innerText().catch(() => '');
    check('U4 tag 列表含 v1.0', tagText.includes('v1.0'));
    check('U4 tag 类型标识渲染', tagText.includes('轻量'));

    await closeProject(id);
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
    await gotoRepo(repoPath);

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

    await closeProject(id);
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
    await gotoRepo(repoPath);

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

    await closeProject(id);
  });

  // =====================================================================
  // U7 暗色模式切换
  //
  // R3 修复（R2 审计 §8.2 P1）：原实现 goto('#/settings') 依赖未注册的 vue-router，
  // 且用 `.el-switch` + `html.dark` class 断言——实际主题由 theme store 写
  // `document.documentElement.dataset.theme`（theme.js:41），SettingsDialog 用
  // 原生 <select>（AppearanceSettings.vue:6）而非 el-switch。
  // 改为真实 UI 路径：工具栏「设置」→ Appearance → Theme 选 Darcula → Apply。
  // =====================================================================
  await scenario('U7 暗色模式切换', async () => {
    await home();
    await page.locator('.ide-toolbar button[title="设置"]').click();
    await page.waitForSelector('.settings-dialog', { timeout: 10000 });

    check('U7 设置对话框打开', await page.locator('.settings-dialog').count() > 0);
    const theme0 = await page.evaluate(() => document.documentElement.dataset.theme || '');
    check('U7 初始为主题 light', theme0 === 'light');

    const themeSelect = page.locator('.settings-content select').first();
    check('U7 主题选择器存在', (await themeSelect.count()) > 0);
    await themeSelect.selectOption('dark');
    await page.locator('.settings-footer .settings-btn-ok', { hasText: 'Apply' }).click();
    await page.waitForTimeout(400);

    const theme1 = await page.evaluate(() => document.documentElement.dataset.theme || '');
    check('U7 Apply 后 data-theme = dark', theme1 === 'dark');
    check('U7 界面文本显示 Darcula', (await page.locator('body').innerText().catch(() => '')).includes('Darcula'));

    // 还原亮色，避免影响后续场景
    await themeSelect.selectOption('light');
    await page.locator('.settings-footer .settings-btn-ok', { hasText: 'Apply' }).click();
    await page.waitForTimeout(300);
    await page.locator('.settings-close').click();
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
    await gotoRepo(repoPath);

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

    await closeProject(id);
  });

  console.log(`\n共执行 ${scenarioCount} 个场景（每个场景独立隔离，单个失败不中断整体）`);
} finally {
  await browser.close().catch(() => {});
}

process.exit(summary('Phase 2 UI 渲染测试') === 0 ? 0 : 1);
