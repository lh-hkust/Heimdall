/**
 * 配置中心化 Settings API E2E 验收测试（对应 Comet change: centralize-config / T0 3.2.4）。
 *
 * 覆盖 Scenario：
 *   - A12: GET /api/settings/general 仅需 Host check（无 CSRF）返回当前设置
 *   - A13: PUT /api/settings/general 原子保存 config.toml + 更新 AppState 内存值
 *   - A14: PUT /api/settings/general CSRF 失败返回 403
 *   - A10/A11: store_project_settings_in_project_root 默认值 true（对齐 Rebased）
 *   - A9: DELETE /api/projects/:id/config?path=<dot_idea> 清理全局配置子目录
 *   - P0-1 修复：close 后再 DELETE 不再 404（path 查询参数）
 *   - P0-2 修复：默认模式下 close_project 返回 orphaned_config_dir=null
 *   - P1-2 修复：DELETE config 路径白名单校验（拒绝项目根 .idea）
 *   - P1-6 修复：PUT settings 并发不丢更新（unique tmp 文件）
 *
 * 该套件独立于 run-verification.sh 的共享后端实例——它自己 spawn heimdall.exe 子进程
 * （临时配置目录 HEIMDALL_CONFIG_PATH + 临时端口），不竞争 2652 端口。
 *
 * 运行：node tests/settings-general-test.mjs
 */
import { spawnSync, spawn } from 'node:child_process';
import { existsSync, mkdtempSync, writeFileSync, rmSync, mkdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, '../..');
const EXE_NAME = process.platform === 'win32' ? 'heimdall.exe' : 'heimdall';
const HEIMDALL_EXE = path.join(ROOT, 'backend/target/release', EXE_NAME);

const passed = [];
const failed = [];
function check(name, cond, detail = '') {
  if (cond) { passed.push(name); console.log(`  OK ${name}`); }
  else { failed.push(name); console.log(`  FAIL ${name} ${detail}`); }
}

if (!existsSync(HEIMDALL_EXE)) {
  console.error(`SKIP: release 二进制不存在: ${HEIMDALL_EXE}`);
  console.error('请先 `cargo build --release`。');
  process.exit(2);
}

// ---- 辅助：HTTP GET/PUT/DELETE ----
function httpRequest(method, url, body, headers = {}, timeoutMs = 5000) {
  return new Promise((resolve, reject) => {
    const u = new URL(url);
    const opts = {
      method,
      hostname: u.hostname,
      port: u.port,
      path: u.pathname + u.search,
      headers: { ...headers },
    };
    if (body) {
      opts.headers['Content-Type'] = 'application/json';
    }
    const req = http.request(opts, (res) => {
      let data = '';
      res.on('data', (c) => { data += c; });
      res.on('end', () => resolve({ status: res.statusCode, body: data, headers: res.headers }));
    });
    req.setTimeout(timeoutMs, () => { req.destroy(new Error('timeout')); });
    req.on('error', reject);
    if (body) req.write(JSON.stringify(body));
    req.end();
  });
}

function httpGet(url, headers = {}, timeoutMs = 5000) {
  return httpRequest('GET', url, null, headers, timeoutMs);
}

// ---- 辅助：从 index.html meta 提取 CSRF token ----
async function fetchCsrfToken(base) {
  const res = await httpGet(`${base}/`);
  const m = res.body.match(/<meta name="heimdall-csrf" content="([^"]+)"/);
  return m ? m[1] : null;
}

// ---- 辅助：kill heimdall.exe ----
function killHeimdall() {
  // windowsHide: 无控制台父进程下 taskkill 会弹 CMD 窗口（fe32993 修复同类问题）
  spawnSync('taskkill', ['/F', '/IM', 'heimdall.exe'], { encoding: 'utf8', windowsHide: true });
}

// ---- 辅助：等待端口可达 ----
async function waitForPort(port, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await httpGet(`http://localhost:${port}/api/health`, 2000);
      if (res.status === 200) return true;
    } catch (_) { /* retry */ }
    await new Promise((r) => setTimeout(r, 500));
  }
  return false;
}

async function waitForPortExit(port, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await httpGet(`http://localhost:${port}/api/health`, 1500);
      if (res.status !== 200) return true;
    } catch (_) { return true; }
    await new Promise((r) => setTimeout(r, 500));
  }
  return false;
}

// ---- 启动后端 + 获取 CSRF ----
async function startBackend(cfgPath, port = 4652) {
  killHeimdall();
  await new Promise((r) => setTimeout(r, 1000));
  const env = { ...process.env, HEIMDALL_CONFIG_PATH: cfgPath, HEIMDALL_TEST: '1', HEIMDALL_PORT: String(port) };
  const child = spawn(HEIMDALL_EXE, [], { env, windowsHide: true });
  let stderrText = '';
  child.stderr.on('data', (d) => { stderrText += d.toString(); });
  const ready = await waitForPort(port, 20000);
  if (!ready) {
    child.kill();
    throw new Error(`端口 ${port} 未就绪。stderr: ${stderrText.slice(0, 500)}`);
  }
  return { child, base: `http://localhost:${port}`, port };
}

// =====================================================================
// Scenario A10/A11+A12+A13+A14: Settings API 往返 + CSRF + 持久化
// =====================================================================
console.log('\n[Scenario A10/A11/A12/A13/A14] Settings API 往返 + 默认值 + CSRF + 持久化');
{
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-settings-'));
  const cfgPath = path.join(tmpDir, 'config.toml');
  // 初始 config.toml：默认值（store=true）。
  // R2-8：config.toml 的 port=4651 与 HEIMDALL_PORT env 的 4652 不同，
  // 用于验证 PUT 后 config.toml 不被 env 端口值泄漏覆盖（load_for_update 不应用 env 覆盖）。
  writeFileSync(cfgPath, 'port = 4651\napi_prefix = "/api"\nmax_body_size = 1048576\nmax_recent_projects = 20\nstore_project_settings_in_project_root = true\n');

  const { child, base, port } = await startBackend(cfgPath, 4652);
  try {
    const csrf = await fetchCsrfToken(base);
    check('A10 获取 CSRF token（index.html meta）', csrf !== null && csrf.length > 0);

    // A12: GET /settings/general 仅需 Host check（无 CSRF 也应返回 200？）
    // spec A12：「仅需 Host check」——GET 读端点不需要 CSRF，仅需 Host 头
    const getRes = await httpGet(`${base}/api/settings/general`, { Host: `localhost:${port}` });
    let getOk = false;
    try {
      const j = JSON.parse(getRes.body);
      getOk = j.store_project_settings_in_project_root === true;
    } catch (_) {}
    check('A12 GET /api/settings/general 返回 200 + store_project_settings_in_project_root=true',
      getRes.status === 200 && getOk, `status=${getRes.status} body=${getRes.body}`);

    // A11: 默认值 true（对齐 Rebased）
    check('A11 默认值 store_project_settings_in_project_root=true',
      JSON.parse(getRes.body).store_project_settings_in_project_root === true);

    // A14: PUT 无 CSRF 头 → 403
    const putNoCsrf = await httpRequest('PUT', `${base}/api/settings/general`,
      { store_project_settings_in_project_root: false },
      { Host: `localhost:${port}` });
    check('A14 PUT /settings/general 无 CSRF 头返回 403', putNoCsrf.status === 403,
      `status=${putNoCsrf.status}`);

    // A21: PUT 请求体字段类型非法 → 400（不是 422）
    const putBadType = await httpRequest('PUT', `${base}/api/settings/general`,
      { store_project_settings_in_project_root: 'not_a_bool' },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('A21 PUT /settings/general 字段类型非法返回 400',
      putBadType.status === 400,
      `status=${putBadType.status} body=${putBadType.body}`);

    // A13: PUT 有 CSRF 头 → 200 + 持久化到 config.toml + AppState 更新
    const putRes = await httpRequest('PUT', `${base}/api/settings/general`,
      { store_project_settings_in_project_root: false },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    let putOk = false;
    try {
      const j = JSON.parse(putRes.body);
      putOk = j.store_project_settings_in_project_root === false;
    } catch (_) {}
    check('A13 PUT /settings/general 返回 200 + 新值 false',
      putRes.status === 200 && putOk, `status=${putRes.status} body=${putRes.body}`);

    // A13: GET 再读应反映新值（AppState 内存值已更新）
    const getAfter = await httpGet(`${base}/api/settings/general`, { Host: `localhost:${port}` });
    let afterOk = false;
    try {
      afterOk = JSON.parse(getAfter.body).store_project_settings_in_project_root === false;
    } catch (_) {}
    check('A13 GET /settings/general 反映 PUT 后的新值（AppState 已更新）',
      getAfter.status === 200 && afterOk, `body=${getAfter.body}`);

    // A13: config.toml 文件内容应被持久化（store_project_settings_in_project_root = false）
    const cfgContent = readFileSync(cfgPath, 'utf8');
    check('A13 config.toml 持久化 store_project_settings_in_project_root = false',
      cfgContent.includes('store_project_settings_in_project_root = false'),
      `config.toml 内容: ${cfgContent.slice(0, 300)}`);

    // A13: PUT 切回 true 验证往返回一致
    const putBack = await httpRequest('PUT', `${base}/api/settings/general`,
      { store_project_settings_in_project_root: true },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('A13 PUT 切回 true 返回 200', putBack.status === 200, `status=${putBack.status}`);
    const cfgAfterBack = readFileSync(cfgPath, 'utf8');
    check('A13 config.toml 反映切回 true',
      cfgAfterBack.includes('store_project_settings_in_project_root = true'),
      `config.toml 内容: ${cfgAfterBack.slice(0, 300)}`);

    // R2-8：PUT 后 config.toml 不应被 HEIMDALL_PORT env 值（4652）泄漏覆盖——
    // load_for_update 不应用 env 覆盖，config.toml 的 port 应保持初始值 4651
    check('R2-8 config.toml port 未被 HEIMDALL_PORT env 泄漏覆盖',
      cfgAfterBack.includes('port = 4651') && !cfgAfterBack.includes('port = 4652'),
      `config.toml 内容: ${cfgAfterBack.slice(0, 300)}`);

    // A20: 部分更新语义——只传一个字段时其余字段保持原值（不重置为默认）。
    // 先固化基线（indexing=true、vcslog=false、store=true），再只传 store=false。
    await httpRequest('PUT', `${base}/api/settings/general`,
      { store_project_settings_in_project_root: true, indexing: true, vcslog_show_in_editor: false },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    const putPartial = await httpRequest('PUT', `${base}/api/settings/general`,
      { store_project_settings_in_project_root: false },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    let partialBody = null;
    try { partialBody = JSON.parse(putPartial.body); } catch (_) {}
    check('A20 部分更新：只传 store 字段返回 200 且该字段生效',
      putPartial.status === 200 && partialBody
        && partialBody.store_project_settings_in_project_root === false,
      `status=${putPartial.status} body=${putPartial.body}`);
    check('A20 部分更新：indexing 保持原值 true（未被重置）',
      partialBody && partialBody.indexing === true,
      `body=${putPartial.body}`);
    check('A20 部分更新：vcslog_show_in_editor 保持原值 false（未被重置为默认 true）',
      partialBody && partialBody.vcslog_show_in_editor === false,
      `body=${putPartial.body}`);

    // A22: PUT /api/settings（兼容端点）不得覆盖 store_project_settings_in_project_root。
    // 当前 store=false（上一步写入），调用 /settings 后应仍为 false。
    const putCompat = await httpRequest('PUT', `${base}/api/settings`,
      { indexing: true },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    const getAfterCompat = await httpGet(`${base}/api/settings/general`, { Host: `localhost:${port}` });
    let compatBody = null;
    try { compatBody = JSON.parse(getAfterCompat.body); } catch (_) {}
    check('A22 /settings 兼容端点返回 200',
      putCompat.status === 200, `status=${putCompat.status}`);
    check('A22 /settings 兼容端点不覆盖 store_project_settings_in_project_root（仍为 false）',
      compatBody && compatBody.store_project_settings_in_project_root === false,
      `body=${getAfterCompat.body}`);
    check('A22 /settings 持久化 indexing 到 config.toml',
      readFileSync(cfgPath, 'utf8').includes('indexing = true'),
      `config.toml: ${readFileSync(cfgPath, 'utf8').slice(0, 300)}`);

    // 恢复 store=true，避免影响后续断言
    await httpRequest('PUT', `${base}/api/settings/general`,
      { store_project_settings_in_project_root: true, vcslog_show_in_editor: true },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });

    // P1-6: 并发 PUT 不丢更新——两个 PUT 顺序 await（current_thread runtime 串行）
    // 真正的并发验证在 config/mod.rs 单测中（unique_tmp_path_yields_distinct_paths +
    // save_atomic_concurrent_writes_do_not_lose_updates）。这里仅验证 API 层无 500
    const put1 = await httpRequest('PUT', `${base}/api/settings/general`,
      { store_project_settings_in_project_root: false },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    const put2 = await httpRequest('PUT', `${base}/api/settings/general`,
      { store_project_settings_in_project_root: true },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('P1-6 并发 PUT 无 500（unique tmp 文件避免竞态）',
      put1.status === 200 && put2.status === 200,
      `put1=${put1.status} put2=${put2.status}`);

    // R4-P2-3：PUT /api/settings（indexing 端点）的端口泄漏断言——
    // 与 R2-8 同模式扩散排查：update_settings 也用 load_for_update + config_rw_lock，
    // 必须验证 PUT /api/settings 后 config.toml port 不被 HEIMDALL_PORT env 值（4652）泄漏覆盖。
    // 这是 R3 update_settings 同类遗漏修复的回归保护，避免 load_for_update 修复被回退。
    const putIndexing = await httpRequest('PUT', `${base}/api/settings`,
      { indexing: false },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('R4-P2-3 PUT /api/settings 返回 200',
      putIndexing.status === 200, `status=${putIndexing.status}`);
    const cfgAfterIndexing = readFileSync(cfgPath, 'utf8');
    check('R4-P2-3 PUT /api/settings 后 config.toml port 未被 HEIMDALL_PORT env 泄漏覆盖',
      cfgAfterIndexing.includes('port = 4651') && !cfgAfterIndexing.includes('port = 4652'),
      `config.toml 内容: ${cfgAfterIndexing.slice(0, 300)}`);
    check('R4-P2-3 PUT /api/settings 后 config.toml 持久化 indexing = false',
      cfgAfterIndexing.includes('indexing = false'),
      `config.toml 内容: ${cfgAfterIndexing.slice(0, 300)}`);
  } finally {
    child.kill();
    killHeimdall();
    await waitForPortExit(port);
    rmSync(tmpDir, { recursive: true, force: true });
  }
}

// =====================================================================
// Scenario P0-2+A9+P0-1: 默认模式 close 不返回 orphaned_config_dir
// =====================================================================
console.log('\n[Scenario P0-2] 默认模式 close_project 返回 orphaned_config_dir=null');
{
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-default-close-'));
  const cfgPath = path.join(tmpDir, 'config.toml');
  writeFileSync(cfgPath, 'port = 4653\nstore_project_settings_in_project_root = true\n');

  const projectRoot = path.join(tmpDir, 'my-project');
  mkdirSync(projectRoot, { recursive: true });

  const { child, base, port } = await startBackend(cfgPath, 4653);
  try {
    const csrf = await fetchCsrfToken(base);

    // 打开项目（默认模式 dot_idea = <project_root>/.idea）
    const openRes = await httpRequest('POST', `${base}/api/projects`,
      { path: projectRoot },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('POST /projects 返回 200', openRes.status === 200, `status=${openRes.status}`);
    const projectId = JSON.parse(openRes.body).id;
    check('POST /projects 返回 dot_idea 指向项目根 .idea（默认模式）',
      JSON.parse(openRes.body).dot_idea && JSON.parse(openRes.body).dot_idea.replace(/\\/g, '/').endsWith('/my-project/.idea'),
      `body=${openRes.body}`);

    // close_project（默认模式应返回 orphaned_config_dir=null——P0-2 修复）
    const closeRes = await httpRequest('DELETE', `${base}/api/projects/${projectId}`,
      null,
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    let closeBody = null;
    try { closeBody = JSON.parse(closeRes.body); } catch (_) {}
    check('P0-2 默认模式 close_project 返回 orphaned_config_dir=null',
      closeRes.status === 200 && closeBody && closeBody.orphaned_config_dir === null,
      `status=${closeRes.status} body=${closeRes.body}`);

    // P0-1 修复：项目已从列表移除，DELETE config 查列表不会再 404（用 path 查询参数）
    // 即使再查列表返回 404，path 参数已让端点能处理；这里验证幂等性
    const deleteRes = await httpRequest('DELETE',
      `${base}/api/projects/${projectId}/config?path=${encodeURIComponent(path.join(projectRoot, '.idea'))}`,
      null,
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    // P1-2：默认模式 dot_idea 指向项目根 .idea，不在 config_dir/.idea 下 → 400 拒绝
    check('P1-2 DELETE config 默认模式 dot_idea 拒绝删除（路径白名单校验）',
      deleteRes.status === 400,
      `status=${deleteRes.status} body=${deleteRes.body}`);
  } finally {
    child.kill();
    killHeimdall();
    await waitForPortExit(port);
    rmSync(tmpDir, { recursive: true, force: true });
  }
}

// =====================================================================
// Scenario A9+P0-1+P1-2: 配置中心化模式清理流程（path 参数 + 白名单 + 幂等）
// =====================================================================
console.log('\n[Scenario A9/P0-1/P1-2] 配置中心化模式清理流程');
{
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-centralized-cleanup-'));
  const cfgPath = path.join(tmpDir, 'config.toml');
  // 配置中心化模式：store=false + config.toml 在 tmpDir
  writeFileSync(cfgPath, 'port = 4654\nstore_project_settings_in_project_root = false\n');

  const projectRoot = path.join(tmpDir, 'my-project');
  mkdirSync(projectRoot, { recursive: true });

  const { child, base, port } = await startBackend(cfgPath, 4654);
  try {
    const csrf = await fetchCsrfToken(base);

    // 打开项目——A24 应自动创建全局子目录 <config_dir>/.idea/<project_key>/
    const openRes = await httpRequest('POST', `${base}/api/projects`,
      { path: projectRoot },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('A24 POST /projects 配置中心化模式返回 200', openRes.status === 200);
    const openBody = JSON.parse(openRes.body);
    const projectId = openBody.id;
    const dotIdea = openBody.dot_idea;
    check('A24 dot_idea 指向 config_dir/.idea/<project_key>（自动创建）',
      dotIdea && dotIdea.replace(/\\/g, '/').includes('/.idea/'),
      `body=${openRes.body}`);
    // A24: 全局子目录应已自动创建
    check('A24 全局子目录实际存在于文件系统',
      existsSync(dotIdea), `dot_idea=${dotIdea} 不存在`);

    // A3 核心断言（R2 补齐）：配置中心化模式下项目根不产生 .idea 目录
    check('A3 配置中心化模式下项目根不产生 .idea 目录',
      !existsSync(path.join(projectRoot, '.idea')),
      `项目根意外创建了 .idea: ${path.join(projectRoot, '.idea')}`);

    // A9: close_project 返回 orphaned_config_dir=Some(dot_idea)（仅配置中心化模式）
    const closeRes = await httpRequest('DELETE', `${base}/api/projects/${projectId}`,
      null,
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    const closeBody = JSON.parse(closeRes.body);
    check('A9 配置中心化模式 close_project 返回 orphaned_config_dir=非 null',
      closeRes.status === 200 && closeBody.orphaned_config_dir === dotIdea,
      `body=${closeRes.body}`);

    // P0-1: 项目已从列表移除，DELETE config 用 path 查询参数（不再依赖列表查找）
    const deleteRes = await httpRequest('DELETE',
      `${base}/api/projects/${projectId}/config?path=${encodeURIComponent(dotIdea)}`,
      null,
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    let deleteBody = null;
    try { deleteBody = JSON.parse(deleteRes.body); } catch (_) {}
    check('P0-1 DELETE /projects/:id/config?path= 返回 200 + cleaned=true（path 参数避免 404）',
      deleteRes.status === 200 && deleteBody && deleteBody.cleaned === true,
      `status=${deleteRes.status} body=${deleteRes.body}`);

    // A9 幂等：目录已被删除，再次 DELETE 应返回 cleaned:false（不报错）
    const deleteAgain = await httpRequest('DELETE',
      `${base}/api/projects/${projectId}/config?path=${encodeURIComponent(dotIdea)}`,
      null,
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    let deleteAgainBody = null;
    try { deleteAgainBody = JSON.parse(deleteAgain.body); } catch (_) {}
    check('A9 DELETE config 幂等：目录不存在返回 cleaned=false（不 500）',
      deleteAgain.status === 200 && deleteAgainBody && deleteAgainBody.cleaned === false,
      `status=${deleteAgain.status} body=${deleteAgain.body}`);

    // P1-2: 拒绝删除白名单外的路径（例如 config_dir 本身）
    const configDir = tmpDir; // HEIMDALL_CONFIG_PATH 的父目录 == tmpDir
    const deleteBad = await httpRequest('DELETE',
      `${base}/api/projects/${projectId}/config?path=${encodeURIComponent(configDir)}`,
      null,
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('P1-2 DELETE config 拒绝删除 config_dir 本身（白名单）',
      deleteBad.status === 400,
      `status=${deleteBad.status} body=${deleteBad.body}`);

    // P1-2: 拒绝 NTFS ADS 变体（keyA::$INDEX_ALLOCATION 会删掉整个 keyA 目录）
    {
      const keyDir = path.join(tmpDir, '.idea', 'probe-key');
      mkdirSync(keyDir, { recursive: true });
      writeFileSync(path.join(keyDir, 'keep.txt'), 'keep\n');
      for (const adsVariant of ['probe-key::$INDEX_ALLOCATION', 'probe-key:$DATA']) {
        const badAds = path.join(tmpDir, '.idea', adsVariant);
        const res = await httpRequest('DELETE',
          `${base}/api/projects/${projectId}/config?path=${encodeURIComponent(badAds)}`,
          null,
          { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
        check(`P1-2 DELETE config 拒绝 ADS 变体 ${JSON.stringify(adsVariant)} 返回 400`,
          res.status === 400, `status=${res.status} body=${res.body}`);
      }
      check('P1-2 ADS 尝试后 probe-key 目录仍存在', existsSync(keyDir));
      check('P1-2 ADS 尝试后 probe-key 内容完好',
        existsSync(path.join(keyDir, 'keep.txt')));
    }

    // P1-2: 拒绝删除全局 .idea 根的大小写/尾点变体（Windows 归一化后可绕过词法比较）
    for (const variant of ['.IDEA', '.idea.', '.idea ']) {
      const badRoot = path.join(tmpDir, variant);
      const res = await httpRequest('DELETE',
        `${base}/api/projects/${projectId}/config?path=${encodeURIComponent(badRoot)}`,
        null,
        { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
      check(`P1-2 DELETE config 拒绝全局 .idea 根变体 ${JSON.stringify(variant)} 返回 400`,
        res.status === 400, `status=${res.status} body=${res.body}`);
    }

    // P1-2: 拒绝删除任意路径
    const arbitraryPath = path.join(os.tmpdir(), 'arbitrary-test-dir-' + Date.now());
    mkdirSync(arbitraryPath, { recursive: true });
    const deleteArbitrary = await httpRequest('DELETE',
      `${base}/api/projects/${projectId}/config?path=${encodeURIComponent(arbitraryPath)}`,
      null,
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('P1-2 DELETE config 拒绝删除任意路径（白名单）',
      deleteArbitrary.status === 400,
      `status=${deleteArbitrary.status}`);
    rmSync(arbitraryPath, { recursive: true, force: true });

    // R3-P2 归属验证：项目仍在列表时，用合法 path 但与该项目 dot_idea 不一致去 DELETE，断言 400。
    // 先打开第二个项目（仍在列表），它的 dot_idea 与已 close 的 projectId 的 dot_idea 不同。
    const projectRoot2 = path.join(tmpDir, 'my-project-2');
    mkdirSync(projectRoot2, { recursive: true });
    const openRes2 = await httpRequest('POST', `${base}/api/projects`,
      { path: projectRoot2 },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('R3-P2 打开第二个项目返回 200', openRes2.status === 200, `status=${openRes2.status}`);
    const project2Id = JSON.parse(openRes2.body).id;
    const project2DotIdea = JSON.parse(openRes2.body).dot_idea;
    // 用 project2 的 id 但传 project1 的 dotIdea（不一致）——应被归属验证拒绝
    const deleteMismatch = await httpRequest('DELETE',
      `${base}/api/projects/${project2Id}/config?path=${encodeURIComponent(dotIdea)}`,
      null,
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('R3-P2 DELETE config 项目在列表但 path 与 dot_idea 不一致返回 400（归属验证）',
      deleteMismatch.status === 400,
      `status=${deleteMismatch.status} body=${deleteMismatch.body}`);
    // 用 project2 的 id + project2 的 dot_idea（一致）——应通过归属验证（但目录存在则 cleaned:true）
    const deleteMatch = await httpRequest('DELETE',
      `${base}/api/projects/${project2Id}/config?path=${encodeURIComponent(project2DotIdea)}`,
      null,
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('R3-P2 DELETE config 项目在列表且 path 与 dot_idea 一致返回 200（归属验证通过）',
      deleteMatch.status === 200,
      `status=${deleteMatch.status} body=${deleteMatch.body}`);
  } finally {
    child.kill();
    killHeimdall();
    await waitForPortExit(port);
    rmSync(tmpDir, { recursive: true, force: true });
  }
}

// =====================================================================
// Scenario A10: 全局子目录创建失败降级为内存临时配置（dot_idea = null）
// =====================================================================
console.log('\n[Scenario A10] 全局子目录创建失败降级');
{
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'heimdall-degrade-'));
  // 构造创建失败：config_dir = tmpDir，而 tmpDir/.idea 是普通文件（非目录），
  // 使 create_dir_all(<config_dir>/.idea/<project_key>) 必然失败 → 降级 dot_idea=null。
  const realCfg = path.join(tmpDir, 'config.toml');
  writeFileSync(realCfg, 'port = 4655\nstore_project_settings_in_project_root = false\n');
  writeFileSync(path.join(tmpDir, '.idea'), 'blocked\n');

  const projectRoot = path.join(tmpDir, 'my-project');
  mkdirSync(projectRoot, { recursive: true });

  const { child, base, port } = await startBackend(realCfg, 4655);
  try {
    const csrf = await fetchCsrfToken(base);
    const openRes = await httpRequest('POST', `${base}/api/projects`,
      { path: projectRoot },
      { 'X-Heimdall-CSRF': csrf, Host: `localhost:${port}` });
    check('A10 全局子目录创建失败时 POST /projects 仍返回 200',
      openRes.status === 200, `status=${openRes.status} body=${openRes.body}`);
    let openBody = null;
    try { openBody = JSON.parse(openRes.body); } catch (_) {}
    check('A10 降级时 dot_idea 为 null', openBody && openBody.dot_idea === null,
      `body=${openRes.body}`);
    check('A10 降级时项目根不产生 .idea',
      !existsSync(path.join(projectRoot, '.idea')));
  } finally {
    child.kill();
    killHeimdall();
    await waitForPortExit(port);
    rmSync(tmpDir, { recursive: true, force: true });
  }
}

// =====================================================================
// Summary
// =====================================================================
console.log(`\n===== Summary: ${passed.length} passed, ${failed.length} failed =====`);
if (failed.length > 0) {
  console.log('Failed:');
  for (const f of failed) console.log(`  - ${f}`);
  process.exit(1);
}
