<template>
  <div class="project-list">
    <el-container>
      <el-header class="header">
        <h1><el-icon><Lock /></el-icon> Heimdall</h1>
        <div class="header-actions">
          <el-button type="primary" @click="pickerVisible = true">打开项目</el-button>
          <el-button @click="cloneVisible = true">克隆仓库</el-button>
          <el-button @click="$router.push('/settings')">设置</el-button>
        </div>
      </el-header>
      <el-main>
        <el-card v-if="projects.length" class="recent">
          <template #header><span>最近项目</span></template>
          <el-table :data="projects" @row-click="openRecent" style="cursor: pointer">
            <el-table-column prop="name" label="名称" />
            <el-table-column prop="path" label="路径" show-overflow-tooltip />
            <el-table-column prop="branch" label="分支" width="120">
              <template #default="{ row }">
                <el-tag v-if="row.branch" size="small">{{ row.branch }}</el-tag>
                <el-tag v-else size="small" type="info">无分支</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="操作" width="100">
              <template #default="{ row }">
                <el-button size="small" type="danger" text @click.stop="handleRemove(row)">移除</el-button>
              </template>
            </el-table-column>
          </el-table>
        </el-card>
        <el-empty v-else description="还没有打开过项目，点击「打开项目」开始" />
      </el-main>
    </el-container>

    <FolderPickerModal v-model="pickerVisible" @select="handleOpen" />
    <CloneDialog v-model="cloneVisible" @done="handleCloneDone" />
  </div>
</template>

<script setup>
import { onMounted, ref } from 'vue'
import { storeToRefs } from 'pinia'
import { useRouter } from 'vue-router'
import { ElMessage, ElMessageBox } from 'element-plus'
import { Lock } from '@element-plus/icons-vue'
import { useProjectStore } from '../stores/project'
import { initRepo, handleError } from '../api'
import FolderPickerModal from '../components/FolderPickerModal.vue'
import CloneDialog from '../components/CloneDialog.vue'

const router = useRouter()
const projectStore = useProjectStore()
// storeToRefs 保持响应性：store 的 projects 数组替换引用时模板自动更新。
const { projects } = storeToRefs(projectStore)
const pickerVisible = ref(false)
const cloneVisible = ref(false)

onMounted(async () => {
  try {
    await projectStore.loadProjects()
  } catch (e) {
    // backend not reachable yet
  }
})

async function handleOpen(path) {
  try {
    const project = await projectStore.open(path)
    // D2: 基于返回的 is_git_repo 判断（非 Git 目录 POST 不再报错）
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
        router.push(`/repo/${reopened.id}`)
      } catch (confirmErr) {
        if (confirmErr === 'cancel' || confirmErr === 'close') {
          pickerVisible.value = true // re-open picker
        } else {
          ElMessage.error(confirmErr?.response?.data?.error?.message || '初始化失败')
        }
      }
    } else {
      ElMessage.success(`已打开 ${project.name}`)
      router.push(`/repo/${project.id}`)
    }
  } catch (e) {
    const msg = handleError(e, '打开失败')
    ElMessage.error(msg)
  }
}

function openRecent(row) {
  router.push(`/repo/${row.id}`)
}

async function handleRemove(row) {
  try {
    await ElMessageBox.confirm(
      `确认从最近列表移除「${row.name}」？`,
      '移除项目',
      { confirmButtonText: '移除', cancelButtonText: '取消', type: 'warning' }
    )
    await projectStore.closeWithCleanupPrompt(row.id, async (orphanedConfigDir) => {
      await ElMessageBox.confirm(
        `是否清理全局配置目录 ${orphanedConfigDir}？`,
        '清理配置目录',
        {
          confirmButtonText: '清理',
          cancelButtonText: '保留',
          type: 'warning',
          customClass: 'cleanup-config-dialog',
        }
      )
    })
    ElMessage.success('项目已移除')
  } catch (e) {
    // R4 audit-sweep 模式 L 修复：区分用户取消与真实错误——
    // ElMessageBox.confirm 用户取消 reject 'cancel'/'close'，预期行为静默；
    // closeWithCleanupPrompt 内部已区分用户取消与 DELETE 失败，DELETE 失败会向上抛。
    // 真实错误（如 DELETE 500）补 ElMessage.error 提示，不静默吞。
    const userCancelled = e === 'cancel' || e === 'close'
    if (!userCancelled) {
      ElMessage.error(`移除项目失败：${e?.response?.data?.error?.message || e?.message || e}`)
    }
  }
}

function handleCloneDone(project) {
  router.push(`/repo/${project.id}`)
}
</script>

<style scoped>
.header { display: flex; justify-content: space-between; align-items: center; border-bottom: 1px solid var(--el-border-color-lighter); }
.header h1 { font-size: 22px; }
.recent { max-width: 900px; margin: 24px auto; }
</style>
