<template>
  <div class="app-root">
    <BackendOfflineBanner />
    <IdeFrame
      :project-id="currentProject?.id || ''"
      :project-name="currentProjectName"
      :project-path="currentProject?.path || ''"
      :branch="currentBranch"
      :ahead="repo.status?.ahead ?? null"
      :behind="repo.status?.behind ?? null"
      :upstream="repo.status?.upstream || ''"
      :git-status="gitStatusSummary"
      :op-state="opInProgress"
      :detached="isDetached"
      :eol="eol"
      :encoding="encoding"
      @open-project="onOpenProject"
      @open-settings="settingsVisible = true"
      @refresh="onRefresh"
      @toggle-theme="onToggleTheme"
      @delete-file="onDeleteFile"
      @rename-file="onRenameFile"
      @create-file="onCreateFile"
      @select-file="onSelectFile"
      @status-project="onStatusProject"
      @status-branch="onStatusBranch"
      @status-status="onStatusStatus"
      @status-op="onStatusOp"
      @status-sync="onStatusSync"
      @status-cursor="onStatusCursor"
      @status-encoding="onStatusEncoding"
      @status-eol="onStatusEol"
    >
      <template #editor>
        <!-- R4 收敛：原生编辑器（无 RepoView 顶栏） 与 兼容视图（旧版单页 RepoView）
             二选一渲染，任何时候只有一套 UI 的顶栏可见。 -->
        <IdeEditorSurface
          v-if="currentProject && nativeEditor"
          :project-id="currentProject.id"
        />
        <GitWorkspace
          v-else-if="currentProject"
          :key="currentProject.id"
          :project-id="currentProject.id"
          @leave-repo="onLeaveRepo"
          @open-settings="settingsVisible = true"
        />
        <WelcomeTab
          v-else
          :projects="projectStore.projects"
          @open-project="onOpenProject"
          @open-recent="onOpenRecent"
          @clone-repo="onCloneRepo"
          @drop-folder="onDropFolder"
        />
      </template>
    </IdeFrame>

    <SettingsDialog v-model:visible="settingsVisible" />
    <FolderPickerModal v-if="pickerVisible" v-model="pickerVisible" @select="handleOpen" />
    <CloneDialog v-if="cloneVisible" v-model="cloneVisible" @done="handleCloneDone" />
    <!-- 3.5.3 Modal Commit：模态提交对话框（懒挂载，避免启动即进 DOM） -->
    <ModalCommitDialog
      v-if="modalCommitVisible"
      v-model="modalCommitVisible"
      :project-id="currentProject?.id || ''"
    />

    <!-- 3.5.4 Git Features Trainer：交互式教程面板（懒挂载，帮助菜单触发） -->
    <el-drawer
      v-if="trainerVisible"
      v-model="trainerVisible"
      title="Git 交互式教程"
      direction="rtl"
      size="400px"
      :with-header="false"
      class="trainer-drawer"
    >
      <TrainerPanel @close="trainerVisible = false" />
    </el-drawer>

    <!-- 关于对话框（懒挂载：未打开过时不进 DOM，避免启动即挂载 15 个 overlay 的问题） -->
    <el-dialog v-if="aboutVisible" v-model="aboutVisible" title="关于 Heimdall" width="420px" class="ide-about-dialog">
      <div class="about-body">
        <div class="about-name">Heimdall</div>
        <div class="about-desc">低内存 Web Git 管理工具 · IntelliJ 经典 UI 风格外壳</div>
        <div class="about-meta">版本 {{ appVersion }}</div>
        <div class="about-meta">主题：{{ themeStore.themeLabel }}</div>
      </div>
      <template #footer>
        <el-button size="small" @click="aboutVisible = false">关闭</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup>
import { computed, defineAsyncComponent, nextTick, onBeforeUnmount, onMounted, provide, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { useThemeStore } from './stores/theme'
import { useProjectStore } from './stores/project'
import { useToolWindowStore } from './stores/toolwindow'
import { useRepoStore } from './stores/repo'
import IdeFrame from './layout/IdeFrame.vue'
import WelcomeTab from './welcome/WelcomeTab.vue'
import SettingsDialog from './settings/SettingsDialog.vue'
import GitWorkspace from './toolwindow/GitWorkspace.vue'
import ChangesPanel from './toolwindow/ChangesPanel.vue'
// 3.5.1 GitHub 集成：底部工具窗口（PR / Issue / Review）
import GithubPanel from './components/github/GithubPanel.vue'
// 3.5.2 GitLab 集成：底部工具窗口（MR / 评论 / CI）
import GitlabPanel from './components/gitlab/GitlabPanel.vue'
import IdeEditorSurface from './layout/IdeEditorSurface.vue'
import ProjectTreeView from './projecttree/ProjectTreeView.vue'
// R4 P2-6（A33/A39）：showLogInEditor=false 时 Log 显示在工具窗口
import VcsLogToolWindow from './components/vcs-log/VcsLogToolWindow.vue'
import { useSettingsStore } from './stores/settings'
import FolderPickerModal from './components/FolderPickerModal.vue'
import BackendOfflineBanner from './components/BackendOfflineBanner.vue'
import CloneDialog from './components/CloneDialog.vue'
import { ProjectViewIcon, ChangesIcon } from './icons'
// 3.5.4 Git Features Trainer：交互式教程面板（按需加载，帮助菜单触发）
// 理由：与 ModalCommitDialog 一致——非首屏路径，拆出独立 chunk 降低首屏 bundle。
const TrainerPanel = defineAsyncComponent(
  () => import('./components/TrainerPanel.vue'),
)
import {
  initRepo, handleError, getWindowBounds, saveWindowBounds,
  deleteFile, renameFile, createFile, fetchRemote as apiFetchRemote, getProject,
} from './api'
import { useEditorStore } from './stores/editor'
import { setActionContext, runAction } from './actions/registry'
import { registerBuiltinActions } from './actions/definitions'
import { isWindowVisible } from './layout/toolwindowMenu'

// 3.5.3 Modal Commit：模态提交对话框按需加载（首次 Ctrl+K 才拉取该 chunk）。
// 理由：它不是首屏路径的一部分，拆出独立 chunk 既降低首屏 bundle，又让
// bundle 预算门禁能区分「首屏增长」与「按需功能增长」。
const ModalCommitDialog = defineAsyncComponent(
  () => import('./components/ModalCommitDialog.vue'),
)

const themeStore = useThemeStore()
const projectStore = useProjectStore()
const tw = useToolWindowStore()
const repo = useRepoStore()
const editorStore = useEditorStore()
const settingsStore = useSettingsStore()

const UI_PREFS_KEY = 'heimdall-ui-prefs'

const currentProject = ref(null)
const settingsVisible = ref(false)
// 3.5.3：模态提交对话框（false 时按 Ctrl+K 聚焦 Changes 工具窗口）
const modalCommitVisible = ref(false)
const pickerVisible = ref(false)
const cloneVisible = ref(false)
const aboutVisible = ref(false)
// 3.5.4：Git 交互式教程面板
const trainerVisible = ref(false)

// 状态栏展示项：编码与行尾目前为"展示 + 明确反馈"（后端暂无对应接口，见报告）
const encoding = ref('UTF-8')
const eol = ref('LF')

const appVersion = '0.3.0'

/** UI 偏好（与主题分开存储）：原生编辑器 / 兼容视图 */
function loadUiPrefs() {
  try {
    return JSON.parse(localStorage.getItem(UI_PREFS_KEY) || '{}')
  } catch {
    return {}
  }
}
function saveUiPrefs(patch) {
  try {
    localStorage.setItem(UI_PREFS_KEY, JSON.stringify({ ...loadUiPrefs(), ...patch }))
  } catch {
    // ignore quota / security errors
  }
}

/**
 * `nativeEditor`：true = IDE 原生编辑器（EditorArea），false = 兼容视图（RepoView 单页）。
 * 默认 false（兼容视图）——既有 45 个 E2E 套件对 `.repo-view`/`.topbar` 有断言，
 * 默认切换属于 test-owner 的后续动作，报告里列明。
 */
const nativeEditor = ref(loadUiPrefs().nativeEditor === true)

// 项目树刷新键——App.vue 文件操作（delete/rename/create）成功后递增此值，
// ProjectTreeView 通过 inject + watch 触发 refresh()
const projectTreeRefreshKey = ref(0)
provide('project-tree-refresh-key', projectTreeRefreshKey)
function triggerProjectTreeRefresh() {
  projectTreeRefreshKey.value++
}

const currentProjectName = computed(() => currentProject.value?.name || '')
// 优先读 repo store 的响应式 current 分支名（checkout 后会更新），
// ProjectInfo.branch 是打开项目时的快照，会陈旧
const currentBranch = computed(() => repo.current || currentProject.value?.branch || '')
const opInProgress = computed(() => repo.status?.op_in_progress || '')
const isDetached = computed(() => !!repo.status?.detached)
// 状态栏 Git 状态摘要——从 repo store 读取 status，反映 staged/unstaged/conflicted
// repo store 在 GitWorkspace / changes 工具窗口挂载后加载数据，响应式引用自动更新
const gitStatusSummary = computed(() => {
  if (!currentProject.value) return ''
  if (currentProject.value.is_git_repo === false) return '非 Git 目录'
  const s = repo.status
  if (!s) return ''
  if (s.conflicted?.length) return '有冲突'
  if (s.clean) return '干净'
  return '有变更'
})

// ---------------- 工具窗口注册 ----------------
function registerToolWindows() {
  if (!currentProject.value) return
  tw.register({
    id: 'project-view',
    title: 'Project',
    icon: ProjectViewIcon,
    side: 'left',
    order: 1,
    component: ProjectTreeView,
  })
  // R3 审计 P1 修复：此前只注册标题、没有 component → 点开左栏只剩 "Changes" 文本，
  // 文件树消失。现在挂真实的 ChangeFileList + CommitEditor（见 toolwindow/ChangesPanel.vue）。
  tw.register({
    id: 'changes',
    title: 'Changes',
    icon: ChangesIcon,
    side: 'left',
    order: 2,
    component: ChangesPanel,
  })
  // 3.5.1 GitHub 集成：底部工具窗口（PR / Issue / Review），仅在项目中可用。
  tw.register({
    id: 'github',
    title: 'GitHub',
    icon: ChangesIcon,
    side: 'bottom',
    order: 4,
    component: GithubPanel,
  })
  // 3.5.2 GitLab 集成：底部工具窗口（MR / 评论 / CI），仅在项目中可用。
  tw.register({
    id: 'gitlab',
    title: 'GitLab',
    icon: ChangesIcon,
    side: 'bottom',
    order: 5,
    component: GitlabPanel,
  })
  // R4 P2-6（A33/A39）：`Show the log in the editor window` 关闭时，
  // Log 作为工具窗口注册（与编辑器 Tab 互斥，切换设置后不重启应用即可生效）。
  registerVcsLogToolWindow()
  // 审计 R2-10：应用上次持久化的 side / 浮动窗口（必须在全部 register 之后）。
  tw.restoreLayout()
}

/**
 * 按 settings.showLogInEditor 决定是否把 Log 注册为底部工具窗口。
 *
 * - true（默认）→ 不注册工具窗口，Log 走编辑器 Tab（openVcsLogTab）
 * - false → 注册 `vcs-log` 底部工具窗口，Log Tab 不再 push 到编辑器区
 */
function registerVcsLogToolWindow() {
  if (settingsStore.showLogInEditor) {
    tw.unregister('vcs-log')
    return
  }
  tw.register({
    id: 'vcs-log',
    title: 'VCS Log',
    icon: ChangesIcon,
    side: 'bottom',
    order: 3,
    component: VcsLogToolWindow,
  })
}

// 设置切换后立即生效（不重启应用，对齐 A62/A68「切换不重启应用」）
watch(
  () => settingsStore.showLogInEditor,
  () => registerVcsLogToolWindow(),
)

watch(currentProject, (val) => {
  if (!val) {
    tw.unregister('project-view')
    tw.unregister('changes')
    tw.unregister('vcs-log')
    tw.unregister('github')
  }
})

/** 向当前仓库视图转发动作（无仓库视图时给出明确提示，不静默）。 */
function dispatchRepoAction(action) {
  if (!currentProject.value) {
    ElMessage.info('需要先打开项目')
    return
  }
  window.dispatchEvent(new CustomEvent('heimdall:repo-action', { detail: { action } }))
}

/**
 * 3.5.3 提交入口统一路由（Ctrl+K / Git 菜单共享）。
 *
 * 模式由后端设置 `git_non_modal_commit` 决定（settings store 的 commitMode getter）：
 * - modal（默认）→ 打开模态提交对话框；
 * - non-modal → 激活 Changes 工具窗口并把焦点送进提交消息输入框。
 *
 * 所有入口必须走这里，禁止各自判断布尔值（单一真值源，切设置立即生效）。
 */
function openCommit() {
  if (!currentProject.value) {
    ElMessage.info('需要先打开项目')
    return
  }
  // 3.5.3 审查 M-09：已有弹层（设置/模态提交）时不再叠加打开，避免焦点与 Esc 语义含糊
  if (settingsVisible.value || modalCommitVisible.value) return
  if (settingsStore.commitMode === 'non-modal') {
    tw.activate('changes')
    // 工具窗口内容按需挂载：等 Vue 完成本次更新后再请求聚焦
    nextTick(() => window.dispatchEvent(new CustomEvent('heimdall:commit-focus')))
    return
  }
  modalCommitVisible.value = true
}


// ---------------- 打开 / 关闭项目 ----------------
function onToggleTheme() {
  themeStore.next()
}

function onOpenProject() {
  pickerVisible.value = true
}

function onOpenRecent(project) {
  currentProject.value = project
  registerToolWindows()
  void maybeAutoFetch(project)
}

function onDropFolder(path) {
  handleOpen(path)
}

function onCloneRepo() {
  cloneVisible.value = true
}

/**
 * 关闭当前项目（审计 R2-01 P1）。
 *
 * 原实现只清前端 `currentProject`，后端 watcher / git 仓库注册 / ChangeListManager /
 * SSE 订阅全部残留，再次打开同一项目会重复注册。现在走 `DELETE /projects/:id`
 * （`projectStore.closeWithCleanupPrompt`），保留 .idea 孤儿目录清理确认流程。
 */
async function closeProject() {
  const proj = currentProject.value
  if (!proj) return
  try {
    await projectStore.closeWithCleanupPrompt(proj.id, async (orphanedConfigDir) => {
      await ElMessageBox.confirm(
        `是否清理该项目的全局配置目录？
${orphanedConfigDir}`,
        '清理配置目录',
        { confirmButtonText: '清理', cancelButtonText: '保留', type: 'warning' },
      )
    }, { keepRecent: true })
    currentProject.value = null
    try { repo.$reset?.() } catch { /* ignore */ }
    ElMessage.success('已关闭项目')
  } catch (e) {
    // 用户取消清理：后端已关闭项目，前端也要回 Welcome（不弹错误）
    if (e === 'cancel' || e === 'close') {
      currentProject.value = null
      return
    }
    // 真实错误：提示，并同步项目列表；若后端已无该项目则清 UI，避免操作已关闭项目
    ElMessage.error(handleError(e, '关闭项目失败'))
    try { await projectStore.loadProjects() } catch { /* ignore */ }
    if (!projectStore.projects.some((p) => p.id === proj.id)) currentProject.value = null
  }
}

function onLeaveRepo() {
  // 返回 Welcome 屏：关闭当前项目（含后端资源释放），显示 Welcome Tab
  return closeProject()
}

// 审计 R2-06：窗口标题从不更新。项目/文件变化时同步 document.title
// （无项目 → 静态默认标题；有项目 → 项目名；打开文件 → 项目 — 文件）。
const activeEditorFileName = computed(() => editorStore.activeTab?.name || '')
watch(
  [() => currentProject.value?.name || '', activeEditorFileName],
  ([projectName, fileName]) => {
    if (!projectName) {
      document.title = 'Heimdall — Git 管理'
      return
    }
    document.title = fileName ? `${projectName} — ${fileName} — Heimdall` : `${projectName} — Heimdall`
  },
  { immediate: true },
)

async function onRefresh() {
  if (!currentProject.value) return
  try {
    // 仅调用 loadAll（内部已包含 status 请求）——避免重复请求 + 乱序覆盖
    // loadAll 内的重入保护会自动拦截快速连点
    await repo.loadAll(currentProject.value.id, true)
    // P3 审计：工具栏"刷新"此前只刷 repo 数据、不动项目树
    triggerProjectTreeRefresh()
  } catch {
    // 静默失败——刷新不应阻塞用户
  }
}

function onSelectFile(path) {
  // 项目树点击文件 → editorStore.openFile 设置 activeTab →
  // GitWorkspace 内 RepoView / IdeEditorSurface 的 watch 自动切换编辑器视图
  if (currentProject.value) {
    editorStore.openFile(currentProject.value.id, path)
  }
}

async function onDeleteFile(path) {
  if (!currentProject.value) return
  try {
    await deleteFile(currentProject.value.id, path)
    ElMessage.success(`已删除 ${path}`)
    triggerProjectTreeRefresh()
  } catch (e) {
    ElMessage.error(handleError(e, '删除失败'))
  }
}

async function onRenameFile({ oldPath, newName }) {
  if (!currentProject.value) return
  try {
    await renameFile(currentProject.value.id, oldPath, newName)
    ElMessage.success(`已重命名为 ${newName}`)
    triggerProjectTreeRefresh()
  } catch (e) {
    ElMessage.error(handleError(e, '重命名失败'))
  }
}

async function onCreateFile({ path, isDir }) {
  if (!currentProject.value) return
  try {
    await createFile(currentProject.value.id, path, isDir)
    ElMessage.success(`已创建 ${path}`)
    triggerProjectTreeRefresh()
  } catch (e) {
    ElMessage.error(handleError(e, '创建失败'))
  }
}

async function handleOpen(path) {
  try {
    const project = await projectStore.open(path)
    if (project.is_git_repo === false) {
      try {
        await ElMessageBox.confirm(
          `「${path}」不是 Git 仓库，是否初始化 Git 仓库？`,
          '初始化提示',
          { confirmButtonText: '初始化 Git 仓库', cancelButtonText: '重新选择', type: 'warning' }
        )
        await initRepo(path)
        ElMessage.success('Git 仓库初始化完成')
        const reopened = await projectStore.open(path)
        currentProject.value = reopened
        registerToolWindows()
        void maybeAutoFetch(reopened)
      } catch (confirmErr) {
        if (confirmErr === 'cancel' || confirmErr === 'close') {
          pickerVisible.value = true
        }
      }
    } else {
      ElMessage.success(`已打开 ${project.name}`)
      currentProject.value = project
      registerToolWindows()
      void maybeAutoFetch(project)
    }
  } catch (e) {
    // R5 M4：开目失败给出可行动文案（后端 NOT_FOUND 文案可能不含动作词）
    console.warn('打开项目失败', e)
    ElMessage.error('打开失败，请检查路径后重试')
  }
}

/**
 * 审计 R2-05：`autoFetch` 设置此前无消费者（改了没效果）。
 * 打开项目后若有远端则静默 fetch 一次；失败不影响打开流程。
 */
async function maybeAutoFetch(project) {
  if (!settingsStore.autoFetch) return
  if (!project?.is_git_repo) return
  try {
    await apiFetchRemote(project.id)
  } catch (e) {
    // 打开项目时的自动 fetch 属增强路径：失败只记录，不打扰用户
    console.warn('auto-fetch 失败', e)
  }
}

function handleCloneDone(project) {
  currentProject.value = project
  registerToolWindows()
  void maybeAutoFetch(project)
}

// ---------------- 状态栏交互（R2 审计 P2：静态 span → 可点击） ----------------
async function copyText(text, label) {
  try {
    await navigator.clipboard.writeText(text)
    ElMessage.success(`已复制${label}：${text}`)
  } catch {
    ElMessage.info(`${label}：${text}`)
  }
}

function onStatusProject() {
  if (currentProjectName.value) copyText(currentProjectName.value, '项目名')
}

function onStatusBranch() {
  if (currentBranch.value) copyText(currentBranch.value, '当前分支')
}

function onStatusStatus() {
  tw.activate('changes')
}

function onStatusOp() {
  tw.activate('changes')
  ElMessage.info(`仓库处于 ${String(opInProgress.value || '未知').toUpperCase()} 状态：请在 Changes 工具窗口处理冲突或继续/中止`)
}

function onStatusSync() {
  // R3 K1：/status 已返回 upstream/ahead/behind，展示真实同步状态（不再声称后端未提供）。
  const s = repo.status || {}
  if (!s.upstream) {
    ElMessage.info('当前分支没有 upstream；可使用 Push 设置上游分支')
    return
  }
  ElMessage.info(`与 ${s.upstream} 同步：领先 ${s.ahead || 0}，落后 ${s.behind || 0}`)
}

function onStatusCursor(pos) {
  if (!pos || !pos.line) {
    ElMessage.info('光标位置：请先在编辑器中点击定位')
    return
  }
  const path = editorStore.activeTab || ''
  copyText(`${path}:${pos.line}:${pos.col}`, '光标位置')
}

function onStatusEncoding() {
  ElMessage.info(`文件编码：${encoding.value}。编码切换需要后端文件读写接口支持（即将支持）`)
}

function onStatusEol() {
  ElMessage.info(`行尾：${eol.value}。CRLF/LF 切换需要后端文件读写接口支持（即将支持）`)
}

// ---------------- Action 上下文（菜单 / 快捷键 / 右键共用） ----------------
function toggleFullscreen() {
  if (document.fullscreenElement) {
    document.exitFullscreen?.().catch(() => {})
  } else {
    document.documentElement.requestFullscreen?.().catch(() => {
      ElMessage.warning('浏览器拒绝了全屏请求（需要用户手势触发）')
    })
  }
}

/** 向 CodeMirror 转发撤销/重做（菜单 / Ctrl+Z 全局入口）。 */
function editorCommand(key) {
  const content = document.querySelector('.cm-content')
  if (!content) {
    ElMessage.info('当前没有打开的编辑器，无法撤销/重做')
    return
  }
  content.focus?.()
  content.dispatchEvent(new KeyboardEvent('keydown', {
    key,
    bubbles: true,
    cancelable: true,
    ctrlKey: true,
  }))
}

function toggleNativeEditor() {
  nativeEditor.value = !nativeEditor.value
  saveUiPrefs({ nativeEditor: nativeEditor.value })
  // 切到原生编辑器时确保工具窗口可见（变更/提交入口在工具窗口内）
  if (nativeEditor.value) {
    tw.activate('changes')
  }
}

async function exitApp() {
  try {
    await ElMessageBox.confirm(
      '将请求后端关闭 Heimdall，需要重新启动才能再次使用。确定退出？',
      '退出 Heimdall',
      { confirmButtonText: '退出', cancelButtonText: '取消', type: 'warning' }
    )
  } catch {
    return
  }
  try {
    const meta = document.querySelector('meta[name="heimdall-csrf"]')
    const token = meta ? meta.getAttribute('content') : ''
    // 直接用 fetch 而非 axios client：后端 graceful shutdown 会断开连接，
    // 走拦截器会弹出"无法连接到服务器"的误导性错误。
    await fetch('/api/system/shutdown', {
      method: 'POST',
      headers: { 'X-Heimdall-CSRF': token },
    })
    ElMessage.info('已请求后端退出 Heimdall。可关闭此页签。')
  } catch {
    ElMessage.info('已请求后端退出 Heimdall（连接已断开属正常现象）。')
  }
}

function showShortcuts() {
  const html = [
    '<div style="line-height:1.9">',
    '<b>Ctrl+Alt+S</b> — 打开设置<br/>',
    '<b>Ctrl+O</b> — 打开项目<br/>',
    '<b>Ctrl+K</b> — 提交（模态对话框 / 聚焦 Changes 工具窗口）<br/>',
    '<b>Ctrl+Shift+K</b> — 推送（Push）<br/>',
    '<b>F11</b> — 切换全屏<br/>',
    '<b>Alt+G</b> — 新建日志 Tab<br/>',
    '<b>Alt+1..9</b> — 切换到第 N 个工具窗口<br/>',
    '<b>Ctrl+Z / Ctrl+Y</b> — 编辑器内撤销 / 重做',
    '</div>',
  ].join('')
  ElMessageBox.alert(html, '键盘快捷键', {
    dangerouslyUseHTMLString: true,
    confirmButtonText: '知道了',
  })
}

async function stageAll() {
  const files = [...(repo.status?.unstaged || []), ...(repo.status?.untracked || [])].map((f) => f.path)
  if (!files.length) {
    ElMessage.info('没有可暂存的变更')
    return
  }
  try {
    await repo.stage(files)
    ElMessage.success(`已暂存 ${files.length} 个文件`)
  } catch (e) {
    ElMessage.error(handleError(e, '暂存失败'))
  }
}

async function unstageAll() {
  const files = (repo.status?.staged || []).map((f) => f.path)
  if (!files.length) {
    ElMessage.info('暂存区为空')
    return
  }
  try {
    await repo.unstage(files)
    ElMessage.success(`已取消暂存 ${files.length} 个文件`)
  } catch (e) {
    ElMessage.error(handleError(e, '取消暂存失败'))
  }
}

async function fetchRemote() {
  const projectId = currentProject.value?.id
  if (!projectId) return
  const remote = repo.remotes?.[0]?.name || 'origin'
  try {
    await apiFetchRemote(projectId, remote)
    ElMessage.success(`Fetch 完成（${remote}）`)
    await repo.loadAll(projectId)
  } catch (e) {
    ElMessage.error(handleError(e, 'Fetch 失败'))
  }
}

async function reopenLastProject() {
  const projects = projectStore.projects || []
  if (!projects.length) {
    ElMessage.info('没有最近项目')
    return
  }
  try {
    const project = await projectStore.open(projects[0].path)
    currentProject.value = project
    registerToolWindows()
  } catch (e) {
    ElMessage.error(handleError(e, '重新打开最近项目失败'))
  }
}

registerBuiltinActions()
setActionContext({
  hasProject: () => !!currentProject.value,
  hasRepo: () => !!currentProject.value && currentProject.value.is_git_repo !== false,
  hasStaged: () => (repo.status?.staged?.length || 0) > 0,
  hasUnstaged: () => ((repo.status?.unstaged?.length || 0) + (repo.status?.untracked?.length || 0)) > 0,
  hasRemote: () => (repo.remotes?.length || 0) > 0,
  openProject: onOpenProject,
  openClone: onCloneRepo,
  openSettings: () => { settingsVisible.value = true },
  closeProject,
  exitApp,
  showAbout: () => { aboutVisible.value = true },
  showShortcuts,
  toggleFullscreen,
  undo: () => editorCommand('z'),
  redo: () => editorCommand('y'),
  openProjectToolWindow: () => tw.activate('project-view'),
  openLogTab: () => {
    const projectId = currentProject.value?.id
    if (projectId) editorStore.openVcsLogTab(projectId)
    else ElMessage.info('需要先打开项目')
  },
  // 3.5.3：Git → 提交按 modal/non-modal 模式路由（M-04：删除已无调用方的 openChangesPanel 死接线）
  openCommit,
  stageAll,
  unstageAll,
  fetchRemote,
  // 3.4.3~3.4.11：Git 菜单动作转发给当前仓库视图（RepoView 监听自定义事件）
  openPush: () => dispatchRepoAction('push'),
  openPull: () => dispatchRepoAction('pull'),
  openBranches: () => dispatchRepoAction('branches'),
  openStash: () => dispatchRepoAction('stash'),
  openMerge: () => dispatchRepoAction('merge'),
  openRebase: () => dispatchRepoAction('rebase'),
  updateProject: () => dispatchRepoAction('update'),
  reopenLastProject,
  nativeEditor: () => nativeEditor.value,
  toggleNativeEditor,
  // View → 工具窗口 子菜单（勾选态 + Alt+N）与 Alt+1..9 共用同一份注册顺序
  toolWindowItems: () => tw.altOrder.map((w) => ({
    id: w.id,
    title: w.title,
    checked: isWindowVisible(tw, w.id),
  })),
  toggleToolWindowById: (id) => tw.toggle(id),
})

// ---------------- 窗口边界（F1-01） ----------------
// Web 页签形态下不存在可编程窗口 API：这些数据**不能**用来"重启还原窗口"，
// 仅作为诊断信息持久化（后端 GET/PUT /api/ui/window-bounds）。浏览器自身恢复
// 页面时与本数据无关——之前"供后端启动时应用"的注释是误导性的。
function currentBounds() {
  return {
    x: window.screenX,
    y: window.screenY,
    width: window.innerWidth,
    height: window.innerHeight,
    maximized: window.outerWidth >= window.screen.availWidth,
  }
}

function persistBoundsForDiagnostics() {
  saveWindowBounds(currentBounds()).catch(() => {
    // 后端不可达时忽略，关闭流程不应阻塞
  })
}

// ---------------- 快捷键 ----------------
// 与 Action 注册表 `shortcut` 字段保持一致（菜单上标注的都必须真的生效）
function onKeydown(e) {
  const tag = e.target?.tagName
  const typing = tag === 'INPUT' || tag === 'TEXTAREA' || e.target?.isContentEditable
  // 文本输入框内的组合键属于输入本身；编辑器正文（contenteditable）仍允许全局提交快捷键
  const isTextField = tag === 'INPUT' || tag === 'TEXTAREA'

  if (e.ctrlKey && e.altKey && (e.key === 's' || e.key === 'S')) {
    if (typing) return
    e.preventDefault()
    settingsVisible.value = true
    return
  }
  // 3.5.3 Modal Commit：Ctrl+K 提交（按模式路由），Ctrl+Shift+K 推送。
  // 注：仅在文本输入框内让行；编辑器正文（contenteditable）仍可触发提交。
  if (e.ctrlKey && !e.altKey && !isTextField && (e.key === 'k' || e.key === 'K')) {
    e.preventDefault()
    // 3.5.3 审查 M-09：设置/提交模态打开时，推送快捷键不得在弹层之上再拉起对话框
    if (settingsVisible.value || modalCommitVisible.value) return
    if (e.shiftKey) dispatchRepoAction('push')
    else openCommit()
    return
  }
  if (e.altKey && !e.ctrlKey && !e.shiftKey && (e.key === 'g' || e.key === 'G')) {
    if (typing) return
    e.preventDefault()
    runAction('navigate.log-tab')
    return
  }
  // Alt+1..9：切换第 N 个工具窗口（顺序与 View 子菜单一致）
  if (e.altKey && !e.ctrlKey && !e.shiftKey && /^[1-9]$/.test(e.key)) {
    if (typing) return
    const win = tw.altOrder[Number(e.key) - 1]
    if (win) {
      e.preventDefault()
      tw.activate(win.id)
    }
    return
  }
  if (!e.ctrlKey && !e.altKey && e.key === 'F11') {
    e.preventDefault()
    runAction('view.toggle-fullscreen')
    return
  }
  if (e.ctrlKey && !e.altKey && !e.shiftKey && (e.key === 'o' || e.key === 'O')) {
    if (typing) return
    e.preventDefault()
    onOpenProject()
    return
  }
  // Ctrl+Z / Ctrl+Y：编辑器内由 CodeMirror 抢先处理（defaultPrevented），
  // 其余场景（焦点在外壳上）由这里转发给当前编辑器。
  if (e.ctrlKey && !e.altKey && !typing && !e.defaultPrevented &&
      (e.key === 'z' || e.key === 'Z' || e.key === 'y' || e.key === 'Y')) {
    if (!document.querySelector('.cm-content')) return
    e.preventDefault()
    runAction(e.key.toLowerCase() === 'z' ? 'edit.undo' : 'edit.redo')
  }
}

// 深链：`#/repo/<project_id>`（router.js 的路径语义）。
// App 未挂 vue-router，但既有 E2E（phase3-ui-smoke）与外部链接按该 hash 访问；
// 此前只改 hash 不会打开项目 → `.repo-view` 永不出现。这里按 hash 打开项目。
async function syncProjectFromHash() {
  const m = (window.location.hash || '').match(/^#\/repo\/([0-9a-f]{16,64})$/i)
  if (!m) return
  const id = m[1]
  if (currentProject.value?.id === id) return
  try {
    const p = await getProject(id)
    if (p?.id) {
      currentProject.value = p
      registerToolWindows()
      await repo.loadAll(p.id)
    }
  } catch {
    // 项目未打开/已关闭：保持欢迎屏（失效深链的降级）
  }
}

onMounted(async () => {
  themeStore.apply()
  // 单一真值源：主题的实际生效值回写设置副本，避免"设置页显示 light、实际是 dark"
  settingsStore.theme = themeStore.theme
  document.addEventListener('keydown', onKeydown)

  // R2 审计 P1「设置三真值源漂移」：启动即从后端拉取通用设置为唯一真值，
  // 而不是等用户打开设置对话框才加载（后者导致新会话里后端设置不生效）。
  const ok = await settingsStore.initFromBackend()
  if (!ok) {
    ElMessage.warning('未能从后端读取通用设置，已回退到本地副本（可能与服务器不一致）')
  }

  // 诊断用窗口边界读取（不用于"恢复窗口大小"）
  try {
    await getWindowBounds()
  } catch {
    // 后端不可达时忽略
  }
  try {
    await projectStore.loadProjects()
  } catch {
    // backend not reachable
  }
  // 深链恢复（#/repo/<id>）——放在项目列表加载之后，避免 getProject 早于注册。
  window.addEventListener('hashchange', syncProjectFromHash)
  // 3.5.4：帮助菜单「Git 交互式教程」触发
  window.addEventListener('heimdall:open-trainer', onOpenTrainer)
  await syncProjectFromHash()
})

function onOpenTrainer() {
  trainerVisible.value = true
}

window.addEventListener('beforeunload', persistBoundsForDiagnostics)

onBeforeUnmount(() => {
  persistBoundsForDiagnostics()
  window.removeEventListener('beforeunload', persistBoundsForDiagnostics)
  document.removeEventListener('keydown', onKeydown)
  window.removeEventListener('hashchange', syncProjectFromHash)
  window.removeEventListener('heimdall:open-trainer', onOpenTrainer)
})
</script>

<style src="./theme/variables.css"></style>
<style>
* {
  margin: 0;
  padding: 0;
  box-sizing: border-box;
}

html,
body,
#app {
  height: 100%;
  font-family: var(--ide-font-family);
  font-size: var(--ide-font-size);
}

.app-root {
  height: 100%;
}

.ide-about-dialog .about-body {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.ide-about-dialog .about-name {
  font-size: 18px;
  font-weight: 600;
}

.ide-about-dialog .about-desc,
.ide-about-dialog .about-meta {
  font-size: 12px;
  color: var(--ide-fg-secondary);
}
</style>