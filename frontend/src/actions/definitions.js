/**
 * 内置动作定义——菜单的"可见清单"与"可执行实现"的唯一来源。
 *
 * 规则（R2 审计 P1）：
 * - 每个菜单项必须有一条对应动作；**不再**用 `if/else` 字符串分发。
 * - 未实现的动作显式标 `implemented: false`（点击给出「尚未实现」反馈）。
 * - 依赖上下文的动作显式给 `enabled` + `disabledReason`（无仓库时 Git 菜单灰显并说明）。
 * - 菜单上标注的快捷键必须真实绑定（见 `shortcut` 字段与 App.vue 的 keydown 处理）。
 */
import { defineActions } from './registry'

let registered = false

// 菜单顶级顺序（place 的 menuOrder 取组内最小值，这里显式给数值保证稳定）
const M = { FILE: 10, EDIT: 20, VIEW: 30, NAVIGATE: 40, GIT: 50, HELP: 60 }

export function registerBuiltinActions() {
  if (registered) return
  registered = true

  defineActions([
    // ---------------- File ----------------
    {
      id: 'file.open-project',
      title: '打开项目...',
      shortcut: 'Ctrl+O',
      place: 'main-menu:File',
      menuOrder: M.FILE,
      order: 10,
      run: (ctx) => ctx.openProject(),
    },
    {
      id: 'file.clone',
      title: '克隆仓库...',
      place: 'main-menu:File',
      menuOrder: M.FILE,
      order: 20,
      // CloneDialog 已存在（Welcome 屏可用），菜单直接复用同一个对话框
      run: (ctx) => ctx.openClone(),
    },
    {
      id: 'file.close-project',
      title: '关闭项目',
      place: 'main-menu:File',
      menuOrder: M.FILE,
      order: 25,
      enabled: (ctx) => ctx.hasProject(),
      disabledReason: '当前没有打开的项目',
      run: (ctx) => ctx.closeProject(),
    },
    {
      id: 'file.settings',
      title: '设置...',
      shortcut: 'Ctrl+Alt+S',
      place: 'main-menu:File',
      menuOrder: M.FILE,
      order: 30,
      separatorBefore: true,
      run: (ctx) => ctx.openSettings(),
    },
    {
      id: 'file.exit',
      title: '退出 Heimdall',
      place: 'main-menu:File',
      menuOrder: M.FILE,
      order: 40,
      separatorBefore: true,
      // 后端已有 POST /system/shutdown（api.rs:129），此处接线
      run: (ctx) => ctx.exitApp(),
    },

    // ---------------- Edit ----------------
    {
      id: 'edit.undo',
      title: '撤销',
      shortcut: 'Ctrl+Z',
      place: 'main-menu:Edit',
      menuOrder: M.EDIT,
      order: 10,
      // 转发给 CodeMirror 的 history（编辑器内由 CM 自身处理，此处为菜单/全局入口）
      run: (ctx) => ctx.undo(),
    },
    {
      id: 'edit.redo',
      title: '重做',
      shortcut: 'Ctrl+Y',
      place: 'main-menu:Edit',
      menuOrder: M.EDIT,
      order: 20,
      run: (ctx) => ctx.redo(),
    },
    {
      id: 'edit.find-in-files',
      title: '在文件中查找',
      place: 'main-menu:Edit',
      menuOrder: M.EDIT,
      order: 30,
      separatorBefore: true,
      // 未实现：不标注快捷键（避免"写着但不生效"）
      implemented: false,
    },

    // ---------------- View ----------------
    {
      id: 'view.tool-windows',
      title: '工具窗口',
      place: 'main-menu:View',
      menuOrder: M.VIEW,
      order: 10,
      enabled: (ctx) => ctx.hasProject() && ctx.toolWindowItems().length > 0,
      disabledReason: '需要先打开项目（暂无已注册的工具窗口）',
      // 子菜单由工具窗口注册表现算：带勾选态 + Alt+1..9 标注
      submenu: (ctx) => ctx.toolWindowItems().map((w, i) => ({
        key: `toolwindow.${w.id}`,
        title: w.title,
        shortcut: i < 9 ? `Alt+${i + 1}` : '',
        checked: w.checked,
        enabled: true,
        run: () => ctx.toggleToolWindowById(w.id),
      })),
    },
    {
      id: 'view.native-editor',
      title: '使用原生编辑器',
      place: 'main-menu:View',
      menuOrder: M.VIEW,
      order: 20,
      separatorBefore: true,
      enabled: (ctx) => ctx.hasProject(),
      disabledReason: '需要先打开项目',
      checked: (ctx) => ctx.nativeEditor(),
      run: (ctx) => ctx.toggleNativeEditor(),
    },
    {
      id: 'view.toggle-fullscreen',
      title: '切换全屏',
      shortcut: 'F11',
      place: 'main-menu:View',
      menuOrder: M.VIEW,
      order: 30,
      run: (ctx) => ctx.toggleFullscreen(),
    },

    // ---------------- Navigate ----------------
    {
      id: 'navigate.project',
      title: '项目',
      place: 'main-menu:Navigate',
      menuOrder: M.NAVIGATE,
      order: 10,
      enabled: (ctx) => ctx.hasProject(),
      disabledReason: '需要先打开项目',
      run: (ctx) => ctx.openProjectToolWindow(),
    },
    {
      id: 'navigate.log-tab',
      title: '新建日志 Tab',
      shortcut: 'Alt+G',
      place: 'main-menu:Navigate',
      menuOrder: M.NAVIGATE,
      order: 20,
      enabled: (ctx) => ctx.hasProject(),
      disabledReason: '需要先打开项目',
      run: (ctx) => ctx.openLogTab(),
    },
    {
      id: 'navigate.recent-files',
      title: '最近文件',
      place: 'main-menu:Navigate',
      menuOrder: M.NAVIGATE,
      order: 30,
      separatorBefore: true,
      // 无最近文件数据结构：不标注 Ctrl+E（原实现标注了但未绑定）
      implemented: false,
    },
    {
      id: 'navigate.reopen-last-project',
      title: '重新打开最近项目',
      place: 'main-menu:Navigate',
      menuOrder: M.NAVIGATE,
      order: 40,
      // F5-02：后端 projects.json 已有最近项目列表，这里提供可达入口；
      // 启动自动重开的接线在 WelcomeTab（属 i18n 修复员 ownership），见报告。
      run: (ctx) => ctx.reopenLastProject(),
    },

    // ---------------- Git ----------------
    {
      id: 'git.commit',
      title: '提交...',
      // 3.5.3 Modal Commit：Ctrl+K 是提交入口（modal 弹对话框 / non-modal 聚焦工具窗）
      shortcut: 'Ctrl+K',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 10,
      enabled: (ctx) => ctx.hasRepo(),
      disabledReason: '需要先打开 Git 仓库',
      run: (ctx) => ctx.openCommit(),
    },
    {
      id: 'git.stage-all',
      title: '全部暂存',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 20,
      enabled: (ctx) => ctx.hasRepo() && ctx.hasUnstaged(),
      disabledReason: '没有可暂存的变更',
      run: (ctx) => ctx.stageAll(),
    },
    {
      id: 'git.unstage-all',
      title: '全部取消暂存',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 30,
      enabled: (ctx) => ctx.hasRepo() && ctx.hasStaged(),
      disabledReason: '暂存区为空',
      run: (ctx) => ctx.unstageAll(),
    },
    {
      id: 'git.fetch',
      title: '获取（Fetch）',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 40,
      separatorBefore: true,
      enabled: (ctx) => ctx.hasRepo() && ctx.hasRemote(),
      disabledReason: '未配置远程仓库',
      run: (ctx) => ctx.fetchRemote(),
    },
    {
      id: 'git.pull',
      title: '拉取（Pull）',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 50,
      enabled: (ctx) => ctx.hasRepo() && ctx.hasRemote(),
      disabledReason: '未配置远程仓库',
      run: (ctx) => ctx.openPull?.(),
    },
    {
      id: 'git.push',
      title: '推送（Push）',
      // 3.5.3：提交后 Ctrl+Shift+K 推送（与 IntelliJ 默认键位一致）
      shortcut: 'Ctrl+Shift+K',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 60,
      enabled: (ctx) => ctx.hasRepo() && ctx.hasRemote(),
      disabledReason: '未配置远程仓库',
      run: (ctx) => ctx.openPush?.(),
    },
    {
      id: 'git.branches',
      title: '分支...',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 70,
      separatorBefore: true,
      enabled: (ctx) => ctx.hasRepo(),
      disabledReason: '需要先打开 Git 仓库',
      run: (ctx) => ctx.openBranches?.(),
    },
    {
      id: 'git.stash',
      title: 'Stash...',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 80,
      enabled: (ctx) => ctx.hasRepo(),
      disabledReason: '需要先打开 Git 仓库',
      run: (ctx) => ctx.openStash?.(),
    },
    {
      id: 'git.merge',
      title: '合并分支...',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 90,
      enabled: (ctx) => ctx.hasRepo(),
      disabledReason: '需要先打开 Git 仓库',
      run: (ctx) => ctx.openMerge?.(),
    },
    {
      id: 'git.rebase',
      title: '交互式变基...',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 100,
      enabled: (ctx) => ctx.hasRepo(),
      disabledReason: '需要先打开 Git 仓库',
      run: (ctx) => ctx.openRebase?.(),
    },
    {
      id: 'git.update-project',
      title: 'Update Project（拉取所有仓库）',
      place: 'main-menu:Git',
      menuOrder: M.GIT,
      order: 110,
      enabled: (ctx) => ctx.hasRepo() && ctx.hasRemote(),
      disabledReason: '未配置远程仓库',
      run: (ctx) => ctx.updateProject?.(),
    },

    // ---------------- Help ----------------
    {
      id: 'help.git-tutorial',
      title: 'Git 交互式教程',
      place: 'main-menu:Help',
      menuOrder: M.HELP,
      order: 5,
      run: () => window.dispatchEvent(new CustomEvent('heimdall:open-trainer')),
    },
    {
      id: 'help.about',
      title: '关于 Heimdall',
      place: 'main-menu:Help',
      menuOrder: M.HELP,
      order: 10,
      run: (ctx) => ctx.showAbout(),
    },
    {
      id: 'help.shortcuts',
      title: '键盘快捷键',
      place: 'main-menu:Help',
      menuOrder: M.HELP,
      order: 20,
      run: (ctx) => ctx.showShortcuts(),
    },
  ])
}