<template>
  <div class="app-root">
    <IdeFrame
      :project-name="currentProjectName"
      :branch="currentBranch"
      :git-status="gitStatusSummary"
      @open-project="onOpenProject"
      @open-settings="settingsVisible = true"
      @refresh="onRefresh"
      @toggle-theme="onToggleTheme"
    >
      <template #editor>
        <GitWorkspace
          v-if="currentProject"
          :project-id="currentProject.id"
          :is-git-repo="currentProject.is_git_repo"
          @select-file="onSelectFile"
        />
        <WelcomeTab
          v-else
          :projects="projectStore.projects"
          @open-project="onOpenProject"
          @open-recent="onOpenRecent"
          @clone-repo="onCloneRepo"
        />
      </template>
    </IdeFrame>

    <SettingsDialog v-model:visible="settingsVisible" />
    <FolderPickerModal v-model="pickerVisible" @select="handleOpen" />
    <CloneDialog v-model="cloneVisible" @done="handleCloneDone" />
  </div>
</template>

<script setup>
import { computed, onMounted, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { useThemeStore } from './stores/theme'
import { useProjectStore } from './stores/project'
import { useToolWindowStore } from './stores/toolwindow'
import IdeFrame from './layout/IdeFrame.vue'
import WelcomeTab from './welcome/WelcomeTab.vue'
import SettingsDialog from './settings/SettingsDialog.vue'
import GitWorkspace from './toolwindow/GitWorkspace.vue'
import FolderPickerModal from './components/FolderPickerModal.vue'
import CloneDialog from './components/CloneDialog.vue'
import { ProjectViewIcon, ChangesIcon } from './icons'
import { initRepo, handleError } from './api'

const themeStore = useThemeStore()
const projectStore = useProjectStore()
const tw = useToolWindowStore()

const currentProject = ref(null)
const settingsVisible = ref(false)
const pickerVisible = ref(false)
const cloneVisible = ref(false)

const currentProjectName = computed(() => currentProject.value?.name || '')
const currentBranch = computed(() => currentProject.value?.branch || '')
const gitStatusSummary = computed(() => {
  if (!currentProject.value) return ''
  if (currentProject.value.is_git_repo === false) return '非 Git 目录'
  return ''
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

function onCloneRepo() {
  cloneVisible.value = true
}

function onRefresh() {
  // GitWorkspace 内部处理刷新
}

function onSelectFile() {
  // 文件选择事件由 GitWorkspace 内部处理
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
  })
  tw.register({
    id: 'changes',
    title: 'Changes',
    icon: ChangesIcon,
    side: 'left',
    order: 2,
  })
}

watch(currentProject, (val) => {
  if (!val) {
    tw.unregister('project-view')
    tw.unregister('changes')
  }
})

onMounted(async () => {
  themeStore.apply()
  try {
    await projectStore.loadProjects()
  } catch {
    // backend not reachable
  }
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
