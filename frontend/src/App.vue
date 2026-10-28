<template>
  <div class="app-root">
    <IdeFrame
      :project-id="currentProject?.id || ''"
      :project-name="currentProjectName"
      :branch="currentBranch"
      :git-status="gitStatusSummary"
      @open-project="onOpenProject"
      @open-settings="settingsVisible = true"
      @refresh="onRefresh"
      @toggle-theme="onToggleTheme"
      @delete-file="onDeleteFile"
      @rename-file="onRenameFile"
      @create-file="onCreateFile"
      @select-file="onSelectFile"
    >
      <template #editor>
        <GitWorkspace
          v-if="currentProject"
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
    <FolderPickerModal v-model="pickerVisible" @select="handleOpen" />
    <CloneDialog v-model="cloneVisible" @done="handleCloneDone" />
  </div>
</template>

<script setup>
import { computed, onBeforeUnmount, onMounted, provide, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { useThemeStore } from './stores/theme'
import { useProjectStore } from './stores/project'
import { useToolWindowStore } from './stores/toolwindow'
import { useRepoStore } from './stores/repo'
import IdeFrame from './layout/IdeFrame.vue'
import WelcomeTab from './welcome/WelcomeTab.vue'
import SettingsDialog from './settings/SettingsDialog.vue'
import GitWorkspace from './toolwindow/GitWorkspace.vue'
import ProjectTreeView from './projecttree/ProjectTreeView.vue'
// R4 P2-6（A33/A39）：showLogInEditor=false 时 Log 显示在工具窗口
import VcsLogToolWindow from './components/vcs-log/VcsLogToolWindow.vue'
import { useSettingsStore } from './stores/settings'
import FolderPickerModal from './components/FolderPickerModal.vue'
import CloneDialog from './components/CloneDialog.vue'
import { ProjectViewIcon, ChangesIcon } from './icons'
import { initRepo, handleError, getWindowBounds, saveWindowBounds, deleteFile, renameFile, createFile } from './api'
import { useEditorStore } from './stores/editor'

const themeStore = useThemeStore()
const projectStore = useProjectStore()
const tw = useToolWindowStore()
const repo = useRepoStore()
const editorStore = useEditorStore()
const settingsStore = useSettingsStore()

const currentProject = ref(null)
const settingsVisible = ref(false)
const pickerVisible = ref(false)
const cloneVisible = ref(false)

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
// 状态栏 Git 状态摘要——从 repo store 读取 status，反映 staged/unstaged/conflicted
// repo store 在 GitWorkspace 挂载后加载数据，App.vue 响应式引用自动更新
const gitStatusSummary = computed(() => {
  if (!currentProject.value) return ''
  if (currentProject.value.is_git_repo === false) return '非 Git 目录'
  const s = repo.status
  if (!s) return ''
  if (s.conflicted?.length) return '有冲突'
  if (s.clean) return '干净'
  return '有变更'
})

function onToggleTheme() {
  themeStore.next()
}

function onOpenProject() {
  pickerVisible.value = true
}

function onOpenRecent(project) {
  currentProject.value = project
  registerToolWindows()
}

function onDropFolder(path) {
  handleOpen(path)
}

function onCloneRepo() {
  cloneVisible.value = true
}

async function onRefresh() {
  if (!currentProject.value) return
  try {
    // 仅调用 loadAll（内部已包含 status 请求）——避免重复请求 + 乱序覆盖
    // loadAll 内的重入保护会自动拦截快速连点
    await repo.loadAll(currentProject.value.id, true)
  } catch {
    // 静默失败——刷新不应阻塞用户
  }
}

function onSelectFile(path) {
  // 项目树点击文件 → editorStore.openFile 设置 activeTab →
  // RepoView watch(editorStore.activeTab) 自动切换 mainView='editor'（3.2.2 编辑器框架协同）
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

function onLeaveRepo() {
  // 返回 Welcome 屏：关闭当前项目，显示 Welcome Tab
  currentProject.value = null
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
      } catch (confirmErr) {
        if (confirmErr === 'cancel' || confirmErr === 'close') {
          pickerVisible.value = true
        }
      }
    } else {
      ElMessage.success(`已打开 ${project.name}`)
      currentProject.value = project
      registerToolWindows()
    }
  } catch (e) {
    ElMessage.error(handleError(e, '打开失败'))
  }
}

function handleCloneDone(project) {
  currentProject.value = project
  registerToolWindows()
}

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
  tw.register({
    id: 'changes',
    title: 'Changes',
    icon: ChangesIcon,
    side: 'left',
    order: 2,
  })
  // R4 P2-6（A33/A39）：`Show the log in the editor window` 关闭时，
  // Log 作为工具窗口注册（与编辑器 Tab 互斥，切换设置后不重启应用即可生效）。
  registerVcsLogToolWindow()
}

/**
 * 按 settings.showLogInEditor 决定是否把 Log 注册为底部工具窗口。
 *
 * - true（默认）→ 不注册工具窗口，Log 走编辑器 Tab（openVcsLogTab）
 * - false → 注册 `vcs-log` 底部工具窗口，Log Tab 不再 push 到编辑器区
 *
 * R4 P2-6 修复：此前该设置只落盘、生产端零消费方（A33/A39 语义未实现）。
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
  }
})

function currentBounds() {
  return {
    x: window.screenX,
    y: window.screenY,
    width: window.innerWidth,
    height: window.innerHeight,
    maximized: window.outerWidth >= window.screen.availWidth,
  }
}

function persistBounds() {
  saveWindowBounds(currentBounds()).catch(() => {
    // 后端不可达时忽略，关闭流程不应阻塞
  })
}

// Ctrl+Alt+S 打开设置对话框（与菜单项 "Settings... Ctrl+Alt+S" 对应）
// 3.3.4-a VcsLog 框架——Alt+G 新开 Log Tab（对齐 D28 决策）
function onKeydown(e) {
  if (e.ctrlKey && e.altKey && (e.key === 's' || e.key === 'S')) {
    // 输入框/文本域/可编辑元素中不触发快捷键，避免影响用户编辑
    const tag = e.target?.tagName
    if (tag === 'INPUT' || tag === 'TEXTAREA' || e.target?.isContentEditable) return
    e.preventDefault()
    settingsVisible.value = true
  } else if (e.altKey && !e.ctrlKey && !e.shiftKey && (e.key === 'g' || e.key === 'G')) {
    // 3.3.4-a VcsLog 框架——Alt+G 新开 Log Tab（对齐 D28 决策）
    // 应用级 keydown 注册（对齐 Ctrl+Alt+S 模式）
    const tag = e.target?.tagName
    if (tag === 'INPUT' || tag === 'TEXTAREA' || e.target?.isContentEditable) return
    e.preventDefault()
    // 通过当前激活的 project 路由 Alt+G 到对应 RepoView.openVcsLogTab
    // 无项目（Welcome Tab）时 Alt+G 禁用（无 project_key 无法开 Log Tab）
    const projectId = currentProject.value?.id
    if (projectId) {
      editorStore.openVcsLogTab(projectId)
    }
  }
}

onMounted(async () => {
  themeStore.apply()
  document.addEventListener('keydown', onKeydown)
  // 恢复窗口边界：前端无法直接控制窗口大小（由 Rust 后端管理），
  // 此处仅调用 API 验证可达性并读取已存储数据，供后端启动时应用。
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
})

window.addEventListener('beforeunload', persistBounds)

onBeforeUnmount(() => {
  persistBounds()
  window.removeEventListener('beforeunload', persistBounds)
  document.removeEventListener('keydown', onKeydown)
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
</style>
