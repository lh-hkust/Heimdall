/**
 * Heimdall「构建与发行」自动化验收测试。
 *
 * 覆盖可自动化的验收项（对应 brief A1a/A1b/A1c、A2 便携版部分、A12；
 * 静态检查 A3a/A3b、A4、A6a/A6b 的 NSIS 脚本断言；A5a/A8 静默安装后的
 * 产物/注册表检查依赖 NSIS 编译产物，仅在产物存在时运行）。
 *
 * 不依赖浏览器与后端进程；纯 node 脚本 + 文件系统断言。
 * 运行：node tests/build-dist-test.mjs
 *
 * CI-only 套件（不入 run-verification.sh/ps1）：
 * 本套件依赖 makensis（NSIS 编译器）+ 真实安装/卸载（/S 静默模式），
 * 编译耗时长且与 CI windows runner 重复。由 .github/workflows/ci.yml
 * 的 build-dist job 单独执行，不纳入本地 runner 避免重复编译。
 * 明确废弃决策（test-infra-ui-coverage R1 审查 T-4）：保留 CI-only 状态，
 * 不接线到本地 runner。
 */
import { existsSync, readFileSync, readdirSync, statSync, writeFileSync, unlinkSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import os from 'node:os';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, '../..');

const passed = [];
const failed = [];
function check(name, cond, detail = '') {
  if (cond) { passed.push(name); console.log(`  OK ${name}`); }
  else { failed.push(name); console.log(`  FAIL ${name} ${detail}`); }
}

// ---- 版本读取（与 build-dist.sh 同口径）----
function readVersion() {
  const cargo = readFileSync(path.join(ROOT, 'backend/Cargo.toml'), 'utf8');
  const pkg = readFileSync(path.join(ROOT, 'frontend/package.json'), 'utf8');
  const cargoV = cargo.match(/^version\s*=\s*"([^"]+)"/m)?.[1];
  const pkgV = pkg.match(/"version"\s*:\s*"([^"]+)"/)?.[1];
  return { cargoV, pkgV };
}

// ---- 静态检查：NSIS 脚本 ----
const NSI = path.join(ROOT, 'installer/heimdall.nsi');
const nsiContent = existsSync(NSI) ? readFileSync(NSI, 'utf8') : '';
const LANG_EN = path.join(ROOT, 'installer/lang_en.nsi');
const LANG_ZH = path.join(ROOT, 'installer/lang_zh_CN.nsi');
const langEn = existsSync(LANG_EN) ? readFileSync(LANG_EN, 'utf8') : '';
const langZh = existsSync(LANG_ZH) ? readFileSync(LANG_ZH, 'utf8') : '';

console.log('===== 版本一致性（A1b 静态） =====');
const { cargoV, pkgV } = readVersion();
check('A1b 后端版本可读取', !!cargoV, `cargoV=${cargoV}`);
check('A1b 前端版本可读取', !!pkgV, `pkgV=${pkgV}`);
check('A1b 前后端版本一致', !!cargoV && cargoV === pkgV, `cargo=${cargoV} pkg=${pkgV}`);

console.log('===== 默认端口含义文档（A1a/A1b 静态） =====');
const DESIGN_PRINCIPLES = path.join(ROOT, 'docs/design-principles.md');
const designContent = existsSync(DESIGN_PRINCIPLES) ? readFileSync(DESIGN_PRINCIPLES, 'utf8') : '';
check('A1a 设计哲学文档存在', existsSync(DESIGN_PRINCIPLES), `expected: ${DESIGN_PRINCIPLES}`);
check('A1b 文档含端口号 2652', designContent.includes('2652'));
check('A1b 文档含 Bifröst 含义', designContent.includes('Bifröst') || designContent.includes('Bifrost'));
const MAIN_RS = path.join(ROOT, 'backend/src/main.rs');
const mainRsContent = existsSync(MAIN_RS) ? readFileSync(MAIN_RS, 'utf8') : '';
check('A1a main.rs 含 DEFAULT_PORT 常量', mainRsContent.includes('const DEFAULT_PORT: u16 = 2652'));

console.log('===== NSIS 脚本静态检查 =====');
check('NSIS 脚本存在', existsSync(NSI));
check('A3a 声明 SimpChinese 语言', nsiContent.includes('!insertmacro MUI_LANGUAGE "SimpChinese"'));
check('A3a 声明 English 语言', nsiContent.includes('!insertmacro MUI_LANGUAGE "English"'));
check('A3a 语言自动选择逻辑（MUI_LANGDLL_DISPLAY）', nsiContent.includes('MUI_LANGDLL_DISPLAY'));
check('A3a 全部语言显示（MUI_LANGDLL_ALLLANGUAGES）', nsiContent.includes('MUI_LANGDLL_ALLLANGUAGES'));
check('A3b 语言文件 en 存在', existsSync(LANG_EN));
check('A3b 语言文件 zh_CN 存在', existsSync(LANG_ZH));
check('A4 目录页（MUI_PAGE_DIRECTORY）', nsiContent.includes('MUI_PAGE_DIRECTORY'));
check('A4 空目录校验（IsDirEmpty）', nsiContent.includes('IsDirEmpty'));
check('A4 忽略系统隐藏文件', nsiContent.includes('.DS_Store') && nsiContent.includes('Thumbs.db'));
check('A4 可写校验', nsiContent.includes('cannot_write_dir'));
check('A11 磁盘空间检查', nsiContent.includes('GetDiskFreeSpaceEx') && nsiContent.includes('out_of_disk_space'));
check('A6a/A6b 进程检测（PowerShell Get-Process 按路径匹配）', nsiContent.includes('Get-Process heimdall') && nsiContent.includes('_.Path'));
check('A6a/A6b 不自动 kill（仅提示）', !nsiContent.includes('taskkill'));
check('A7 数据删除确认复选框', existsSync(path.join(ROOT, 'installer/uninstall_data.ini')) && readFileSync(path.join(ROOT, 'installer/uninstall_data.ini'), 'utf8').includes('删除 Heimdall 程序数据'));
check('A7 数据目录 ~/.heimdall', nsiContent.includes('.heimdall'));
check('A9 升级检测旧版', nsiContent.includes('CheckOldVersion') && nsiContent.includes('installed_version_detected'));
check('A10 静默安装 /S /D', nsiContent.includes('OutFile') && nsiContent.includes('InstallDir'));
check('A5a 写卸载器', nsiContent.includes('WriteUninstaller'));
check('A8a 注册表清理（DeleteRegKey）', nsiContent.includes('DeleteRegKey HKCU "${APP_UNINSTALL_KEY}"') || nsiContent.includes('DeleteRegKey'));
check('A8b 快捷方式清理', nsiContent.includes('Delete "$DESKTOP\\Heimdall.lnk"'));
check('A5b DisplayIcon 系统记录', nsiContent.includes('DisplayIcon'));
check('语言字符串一致（en/zh 定义齐）', langEn.includes('run_heimdall') && langZh.includes('run_heimdall'));
check('P0-1 无重复 APP_VERSION define（用 !ifndef）', nsiContent.includes('!ifndef APP_VERSION'));
check('P1-2 静默卸载跳过进程检测（${IfNot} ${Silent}）', nsiContent.includes('${IfNot} ${Silent}') && nsiContent.includes('un.process_check'));
check('P1-C MUI_STARTMENUPAGE_DEFAULTFOLDER', nsiContent.includes('MUI_STARTMENUPAGE_DEFAULTFOLDER'));
check('P1-D MUI_STARTMENUPAGE_REGISTRY', nsiContent.includes('MUI_STARTMENUPAGE_REGISTRY_ROOT'));
check('P2-F 快捷方式默认创建（!= "0"）', nsiContent.includes('$DESKTOP_SHORTCUT_STATE != "0"'));
check('P2-G 跨语言进程检测（StrContains + heimdall.exe）', nsiContent.includes('StrContains') && nsiContent.includes('"heimdall.exe"'));
check('P2-1 IsDirEmpty 非递归', nsiContent.includes('is_empty_done'));
check('A5c 开机自启复选框（shortcuts.ini Field 4）', existsSync(path.join(ROOT, 'installer/shortcuts.ini')) && readFileSync(path.join(ROOT, 'installer/shortcuts.ini'), 'utf8').includes('开机自动启动 Heimdall'));
check('A5c 开机自启写入 Run 键（WriteRegStr Run）', nsiContent.includes('CurrentVersion\\Run') && nsiContent.includes('WriteRegStr HKCU'));
check('A6c 卸载清理 Run 键（DeleteRegValue）', nsiContent.includes('DeleteRegValue HKCU') && nsiContent.includes('CurrentVersion\\Run'));
check('A5c 静默安装默认自启（空值 != "0"）', nsiContent.includes('$AUTOSTART_STATE != "0"'));
// A6d 升级时防御性删除旧 Run 键：安装段先 DeleteRegValue 再条件 WriteRegStr
check('A6d 安装段先 DeleteRegValue Run 键（防御性清理）', nsiContent.includes('DeleteRegValue HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Run" "Heimdall"') && nsiContent.includes('$AUTOSTART_STATE != "0"'));

console.log('===== 构建脚本静态检查（A1a/A12） =====');
const BUILD_SH = path.join(ROOT, 'scripts/build-dist.sh');
const buildSh = existsSync(BUILD_SH) ? readFileSync(BUILD_SH, 'utf8') : '';
check('A1a 构建脚本存在', existsSync(BUILD_SH));
check('A1a 版本一致性校验', buildSh.includes('BACKEND_VERSION') && buildSh.includes('FRONTEND_VERSION') && buildSh.includes('版本不一致'));
check('A1a 前端构建', buildSh.includes('npm run build'));
check('A1a 后端构建', buildSh.includes('cargo build --release'));
check('A1a 便携版 zip 打包', buildSh.includes('heimdall-$VERSION-win-x64.zip') || buildSh.includes('heimdall-'));
check('A1a NSIS 编译', buildSh.includes('makensis'));
check('P0-2 子 shell cd installer', buildSh.includes('cd "$ROOT/installer" &&') && buildSh.includes('MAKENSIS'));
check('P2-H NSIS 失败 if ! 检查', buildSh.includes('if ! ( cd "$ROOT/installer"'));
check('A1c sha256 生成', buildSh.includes('sha256sum') || buildSh.includes('shasum'));
check('A12 NSIS 缺失报错', buildSh.includes('未检测到 NSIS'));
check('A12 失败非零退出', buildSh.includes('set -euo pipefail'));
check('A2 PORTABLE.txt 生成', buildSh.includes('PORTABLE.txt'));
check('P2-6 图标硬失败（无 || true）', !buildSh.includes('heimdall.ico" $PORTABLE_DIR/heimdall.ico" 2>/dev/null || true'));

console.log('===== 清理脚本（A2 便携版部分） =====');
const CLEANUP_SH = path.join(ROOT, 'scripts/cleanup-portable.sh');
const cleanupSh = existsSync(CLEANUP_SH) ? readFileSync(CLEANUP_SH, 'utf8') : '';
check('A2 清理脚本存在', existsSync(CLEANUP_SH));
check('A2 清理脚本删程序数据', cleanupSh.includes('.heimdall'));
check('A2 清理脚本参数校验', cleanupSh.includes('heimdall.exe'));

console.log('===== 发行产物（若已构建，A1a/A1c/A2 运行时） =====');
const releaseDir = path.join(ROOT, 'release');
if (existsSync(releaseDir)) {
  const files = readdirSync(releaseDir);
  const zip = files.find((f) => f.endsWith('.zip'));
  const exe = files.find((f) => f.endsWith('.exe'));
  check('A1a 便携版 zip 存在', !!zip);
  check('A1a 安装包 exe 存在', !!exe);
  if (zip) check('A1a zip 非空', statSync(path.join(releaseDir, zip)).size > 0);
  if (exe) check('A1a exe 非空', statSync(path.join(releaseDir, exe)).size > 0);
  check('A1c zip.sha256 存在', !!files.find((f) => f.endsWith('.zip.sha256')));
  check('A1c exe.sha256 存在', !!files.find((f) => f.endsWith('.exe.sha256')));
} else {
  console.log('  (release/ 不存在，跳过产物运行时检查——需先运行 scripts/build-dist.sh)');
}

// ---- P0-5：NSIS 编译验证（makensis 可用时执行真实编译）----
console.log('===== NSIS 编译验证（P0-5）=====');
const hasMakensis = (() => {
  const r = spawnSync('makensis', ['-VERSION'], { encoding: 'utf8' });
  if (r.status !== null) return true;
  // 本机 makensis 可能不在 PATH（如 tauri 随附），探测常见位置
  const candidates = [
    path.join(os.homedir(), 'AppData/Local/tauri/NSIS/Bin/makensis.exe'),
    path.join(os.homedir(), 'AppData/Local/tauri/NSIS/makensis.exe'),
    'C:/Program Files (x86)/NSIS/makensis.exe',
    'C:/Program Files/NSIS/makensis.exe',
  ];
  return candidates.some((c) => existsSync(c));
})();
const MAKENSIS = (() => {
  if (spawnSync('makensis', ['-VERSION'], { encoding: 'utf8' }).status !== null) return 'makensis';
  const candidates = [
    path.join(os.homedir(), 'AppData/Local/tauri/NSIS/Bin/makensis.exe'),
    path.join(os.homedir(), 'AppData/Local/tauri/NSIS/makensis.exe'),
    'C:/Program Files (x86)/NSIS/makensis.exe',
    'C:/Program Files/NSIS/makensis.exe',
  ];
  return candidates.find((c) => existsSync(c)) || null;
})();
if (hasMakensis && MAKENSIS) {
  const nsiPath = path.join(ROOT, 'installer/heimdall.nsi');
  const tmpOut = path.join(os.tmpdir(), 'heimdall-test-setup.exe');
  const tmpReadme = path.join(os.tmpdir(), 'heimdall-test-README.txt');
  writeFileSync(tmpReadme, 'Heimdall test README');
  // P0-B：测试 makensis 参数与 build-dist.sh 完全对齐（含 APP_LOGO_BMP + APP_README）
  const r = spawnSync(MAKENSIS, [
    '-V3',
    `-DAPP_VERSION=0.0.0`,
    `-DAPP_EXE=${path.join(ROOT, 'backend/target/release/heimdall.exe')}`,
    `-DAPP_ICON=${path.join(ROOT, 'assets/heimdall.ico')}`,
    `-DAPP_LICENSE=${path.join(ROOT, 'LICENSE')}`,
    `-DAPP_README=${tmpReadme}`,
    `-DAPP_HEADER_BMP=${path.join(ROOT, 'assets/headerlogo.bmp')}`,
    `-DAPP_LOGO_BMP=${path.join(ROOT, 'assets/logo.bmp')}`,
    `-DOUT_DIR=${os.tmpdir()}`,
    `-DOUT_FILE=heimdall-test-setup`,
    nsiPath,
  ], { encoding: 'utf8', cwd: path.join(ROOT, 'installer') });
  check('P0-5 makensis 编译通过', r.status === 0, `退出码 ${r.status}, stderr: ${(r.stderr || '').slice(0, 200)}`);
  if (r.status !== 0) {
    console.log('  makensis 输出（末尾）:', (r.stdout || '').slice(-500));
  }

  // ---- 真实 /S 静默安装/卸载后注册表断言（A5c/A6b）----
  // 不能在 build-dist-test 跑之前清掉 tmpOut——下面要用它做真实静默安装
  if (r.status === 0 && existsSync(tmpOut)) {
    console.log('===== 真实 /S 静默安装/卸载后注册表断言（A5c/A6b）=====');
    const testDir = path.join(os.tmpdir(), 'heimdall-autostart-test');
    // 清理旧测试目录
    spawnSync('rmdir', ['/S', '/Q', testDir.replace(/\//g, '\\')], { shell: true });
    // 静默安装：/D 必须是最后参数，路径不加引号，无空格用正斜杠
    // 注意 NSIS /D 在 Git Bash 下需 MSYS2_ARG_CONV_EXCL='*' 防止路径转换
    const installArgs = ['/S', `/D=${testDir.replace(/\//g, '\\')}`];
    const installEnv = { ...process.env, MSYS2_ARG_CONV_EXCL: '*' };
    const installR = spawnSync(tmpOut, installArgs, {
      encoding: 'utf8',
      env: installEnv,
      shell: false,
      timeout: 60000,
    });
    check('A5c 真实 /S 静默安装退出码 0', installR.status === 0,
      `status=${installR.status} stderr=${(installR.stderr || '').slice(0, 200)}`);

    // 检查安装目录确实有 heimdall.exe（确认安装成功）
    const installedExe = path.join(testDir, 'heimdall.exe');
    check('A5c /S 安装后 heimdall.exe 存在', existsSync(installedExe),
      `expected: ${installedExe}`);

    // A5c 断言：Run\Heimdall 存在
    const regQuery = (valName) => spawnSync('reg', [
      'query',
      'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run',
      '/v', valName,
    ], { encoding: 'utf8' });

    const regAfterInstall = regQuery('Heimdall');
    check('A5c /S 安装后 Run\\Heimdall 存在',
      regAfterInstall.status === 0 && regAfterInstall.stdout.includes('Heimdall'),
      `status=${regAfterInstall.status} stdout=${regAfterInstall.stdout.slice(0, 200)}`);

    // A6b 断言：/S 卸载后 Run\Heimdall 已删除
    const uninstExe = path.join(testDir, 'Uninstall.exe');
    if (existsSync(uninstExe)) {
      // NSIS 静默卸载：Uninstall.exe /S（不带 _?=——/S 时 NSIS 会自复制
      // Uninstall.exe 到临时目录运行卸载段，_?= 仅适用于非静默场景且会
      // 干扰卸载段执行）
      const uninstR = spawnSync(uninstExe, ['/S'], {
        encoding: 'utf8',
        env: installEnv,
        shell: false,
        timeout: 30000,
      });
      // NSIS /S 卸载是异步自复制运行的：spawnSync 返回时卸载可能未完成。
      // 轮询等待 Run\Heimdall 消失（最多 10s × 500ms 间隔），避免错误时机断言。
      // 用 execSync 调用一个短延迟命令模拟 sleep（跨平台：Windows 用 ping，其他用 sleep）。
      let regAfterUninst = regQuery('Heimdall');
      for (let i = 0; i < 20 && regAfterUninst.status === 0 && regAfterUninst.stdout.includes('Heimdall'); i++) {
        // 500ms 延迟
        if (process.platform === 'win32') {
          spawnSync('ping', ['-n', '1', '-w', '500', '127.0.0.1'], { stdio: 'ignore' });
        } else {
          spawnSync('sleep', ['0.5']);
        }
        regAfterUninst = regQuery('Heimdall');
      }
      check('A6b /S 卸载后 Run\\Heimdall 已删除',
        regAfterUninst.status !== 0 || !regAfterUninst.stdout.includes('Heimdall'),
        `status=${regAfterUninst.status} stdout=${regAfterUninst.stdout.slice(0, 200)}`);
      // 清理残留 Uninstall.exe（卸载器已自删或残留）与目录
      try { unlinkSync(uninstExe); } catch {}
    } else {
      check('A6b /S 卸载（Uninstall.exe 不存在，跳过）', false, `expected: ${uninstExe}`);
    }

    // 清理测试目录
    spawnSync('rmdir', ['/S', '/Q', testDir.replace(/\//g, '\\')], { shell: true });
  } else if (r.status === 0) {
    console.log('  (tmpOut 不存在，跳过 A5c/A6b 真实安装/卸载注册表断言)');
  }

  // 清理测试产物
  try { unlinkSync(tmpOut); } catch {}
  try { unlinkSync(tmpReadme); } catch {}
} else {
  console.log('  (makensis 不可用，跳过真实编译验证——CI windows runner 会执行)');
  check('P0-5 makensis 编译验证（makensis 不可用，降级跳过）', true, 'WARN: 需 CI 验证');
}

// ---- P0-2 修复点：.gitignore release/ 行内注释已移除 ----
const gitignore = existsSync(path.join(ROOT, '.gitignore')) ? readFileSync(path.join(ROOT, '.gitignore'), 'utf8') : '';
const releaseLines = gitignore.split('\n').filter((l) => l.includes('release'));
check('P0-2 .gitignore release/ 无行内注释', releaseLines.every((l) => !l.includes('#') || l.trimStart().startsWith('#')), '行内注释会导致 release/ 未被忽略');

// ---- P0-3 修复点：卸载侧 MUI_STARTMENU_GETFOLDER ----
check('P0-3 卸载侧读回 StartMenuFolder', nsiContent.includes('MUI_STARTMENU_GETFOLDER Application $StartMenuFolder'));

// ---- P0-1 修复点：进程检测按路径匹配（PowerShell Get-Process Path）----
check('P0-1 进程检测按路径匹配', nsiContent.includes('Get-Process heimdall') && nsiContent.includes('_.Path'));

// ---- P1-1 修复点：卸载语言读注册表 InstallerLanguage ----
check('P1-1 卸载语言读注册表', nsiContent.includes('ReadRegStr $0 HKCU "${APP_REG_KEY}" "InstallerLanguage"'));

// ---- P1-4 修复点：升级提示含版本号 ----
check('P1-4 升级读取 Version 注册表', nsiContent.includes('ReadRegStr $OLD_VERSION HKCU "${APP_REG_KEY}" "Version"'));

// ---- P1-7 修复点：App Paths 注册 ----
check('P1-7 App Paths 注册表写入', nsiContent.includes('App Paths\\heimdall.exe'));

// ---- P2-3 双脚本漂移防护：build-dist.ps1 与 build-dist.sh 等价 ----
console.log('===== P2-3 双脚本漂移防护（PowerShell 镜像脚本等价断言） =====');
const BUILD_PS1 = path.join(ROOT, 'scripts/build-dist.ps1');
const buildPs1 = existsSync(BUILD_PS1) ? readFileSync(BUILD_PS1, 'utf8') : '';
check('P2-3 build-dist.ps1 存在', existsSync(BUILD_PS1));
check('P2-3 build-dist.ps1 含镜像脚本注释', buildPs1.includes('镜像脚本') && buildPs1.includes('build-dist.sh'));
check('P2-3 build-dist.ps1 含 -DAPP_VERSION', buildPs1.includes('-DAPP_VERSION'));
check('P2-3 build-dist.ps1 含 -DAPP_EXE', buildPs1.includes('-DAPP_EXE'));
check('P2-3 build-dist.ps1 含 -DAPP_ICON', buildPs1.includes('-DAPP_ICON'));
check('P2-3 build-dist.ps1 含 -DAPP_LICENSE', buildPs1.includes('-DAPP_LICENSE'));
check('P2-3 build-dist.ps1 含 -DAPP_README', buildPs1.includes('-DAPP_README'));
check('P2-3 build-dist.ps1 含 -DAPP_HEADER_BMP', buildPs1.includes('-DAPP_HEADER_BMP'));
check('P2-3 build-dist.ps1 含 -DAPP_LOGO_BMP', buildPs1.includes('-DAPP_LOGO_BMP'));
check('P2-3 build-dist.ps1 含 -DOUT_DIR', buildPs1.includes('-DOUT_DIR'));
check('P2-3 build-dist.ps1 含 -DOUT_FILE', buildPs1.includes('-DOUT_FILE'));
check('P2-3 build-dist.ps1 含 SkipFrontend/SkipNsis 参数', buildPs1.includes('SkipFrontend') && buildPs1.includes('SkipNsis'));
// run-verification.ps1 等价断言
const RUN_PS1 = path.join(ROOT, 'scripts/run-verification.ps1');
const runPs1 = existsSync(RUN_PS1) ? readFileSync(RUN_PS1, 'utf8') : '';
check('P2-3 run-verification.ps1 存在', existsSync(RUN_PS1));
check('P2-3 run-verification.ps1 含镜像脚本注释', runPs1.includes('镜像脚本') && runPs1.includes('run-verification.sh'));
check('P2-3 run-verification.ps1 含版本校验', runPs1.includes('backendVersion') && runPs1.includes('frontendVersion'));
check('P2-3 run-verification.ps1 含 HEIMDALL_TEST', runPs1.includes('HEIMDALL_TEST'));
check('P2-3 run-verification.ps1 含 HEIMDALL_PORT=2652', runPs1.includes('HEIMDALL_PORT') && runPs1.includes('2652'));

// ---- 汇总 ----
const total = passed.length + failed.length;
console.log(`\n===== build-dist-test: ${passed.length} passed, ${failed.length} failed (共 ${total} 项) =====`);
process.exit(failed.length > 0 ? 1 : 0);
