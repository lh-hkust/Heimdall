<template>
  <div class="git-workspace">
    <!-- 非 Git 目录降级提示 -->
    <div v-if="isNonGit" class="gw-non-git">
      <el-alert title="非 Git 目录" type="warning" show-icon :closable="false">
        <template #default>
          <span>当前目录不是 Git 仓库，Git 功能不可用。</span>
          <el-button
            size="small"
            type="primary"
            :loading="initLoading"
            style="margin-left: 12px;"
            @click="initCurrentProject"
          >
            初始化 Git 仓库
          </el-button>
        </template>
      </el-alert>
    </div>
    <!-- Git 仓库：嵌入 RepoView 恢复全部 Git 功能可达性（A16） -->
    <RepoView
      v-else
      :project-id="projectId"
      @select-file="onSelectFile"
      @leave-repo="$emit('leave-repo')"
      @open-settings="$emit('open-settings')"
    />
  </div>
</template>

<script setup>
import { onMounted, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useRepoStore } from '../stores/repo'
import { getProject, initRepo, handleError } from '../api'
import RepoView from '../views/RepoView.vue'

const props = defineProps({
  projectId: { type: String, required: true },
  isGitRepo: { type: Boolean, default: true },
})
const emit = defineEmits(['select-file', 'leave-repo', 'open-settings'])

const repo = useRepoStore()
const isNonGit = ref(false)
const projectPath = ref('')
const initLoading = ref(false)

function onSelectFile(path) {
  emit('select-file', path)
}

async function initCurrentProject() {
  initLoading.value = true
  try {
    await initRepo(projectPath.value)
    ElMessage.success('Git 仓库初始化完成')
    isNonGit.value = false
    await repo.loadAll(props.projectId)
  } catch (e) {
    ElMessage.error(handleError(e, '初始化失败'))
  } finally {
    initLoading.value = false
  }
}

onMounted(async () => {
  try {
    const project = await getProject(props.projectId)
    isNonGit.value = project.is_git_repo === false
    projectPath.value = project.path || ''
  } catch {
    isNonGit.value = false
  }
})
</script>

<style scoped>
.git-workspace {
  height: 100%;
  background: var(--ide-bg-editor);
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

.gw-non-git {
  padding: 16px;
}
</style>
