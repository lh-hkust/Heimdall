<template>
  <div class="project-list">
    <el-container>
      <el-header class="header">
        <h1><el-icon><Lock /></el-icon> Heimdall</h1>
        <div class="header-actions">
          <el-button type="primary" @click="pickerVisible = true">{{ t('projectList.openProject') }}</el-button>
          <el-button @click="cloneVisible = true">{{ t('projectList.cloneRepo') }}</el-button>
          <el-button @click="$router.push('/settings')">{{ t('projectList.settings') }}</el-button>
        </div>
      </el-header>
      <el-main>
        <el-card v-if="projects.length" class="recent">
          <template #header><span>{{ t('projectList.recentProjects') }}</span></template>
          <el-table :data="projects" @row-click="openRecent" style="cursor: pointer">
            <el-table-column prop="name" :label="t('projectList.name')" />
            <el-table-column prop="path" :label="t('projectList.path')" show-overflow-tooltip />
            <el-table-column prop="branch" :label="t('projectList.branch')" width="120">
              <template #default="{ row }">
                <el-tag v-if="row.branch" size="small">{{ row.branch }}</el-tag>
                <el-tag v-else size="small" type="info">{{ t('projectList.noBranch') }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column :label="t('projectList.actions')" width="100">
              <template #default="{ row }">
                <el-button size="small" type="danger" text @click.stop="handleRemove(row)">{{ t('projectList.remove') }}</el-button>
              </template>
            </el-table-column>
          </el-table>
        </el-card>
        <el-empty v-else :description="t('projectList.empty')" />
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
import { initRepo, reportError } from '../api'
import { t } from '../i18n/index.js'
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
          t('projectList.gitInitMessage', { path }),
          t('projectList.gitInitTitle'),
          {
            confirmButtonText: t('projectList.gitInitConfirm'),
            cancelButtonText: t('projectList.gitInitCancel'),
            type: 'warning',
          }
        )
        await initRepo(path)
        ElMessage.success(t('projectList.gitInitDone'))
        const reopened = await projectStore.open(path)
        router.push(`/repo/${reopened.id}`)
      } catch (confirmErr) {
        if (confirmErr === 'cancel' || confirmErr === 'close') {
          pickerVisible.value = true // re-open picker
        } else {
          reportError(confirmErr, t('errors.initialiseFailed'))
        }
      }
    } else {
      ElMessage.success(t('projectList.openDone', { name: project.name }))
      router.push(`/repo/${project.id}`)
    }
  } catch (e) {
    reportError(e, t('errors.openFailed'))
  }
}

function openRecent(row) {
  router.push(`/repo/${row.id}`)
}

async function handleRemove(row) {
  try {
    await ElMessageBox.confirm(
      t('projectList.removeConfirm', { name: row.name }),
      t('projectList.removeTitle'),
      {
        confirmButtonText: t('projectList.removeConfirmButton'),
        cancelButtonText: t('common.cancel'),
        type: 'warning',
      }
    )
    await projectStore.closeWithCleanupPrompt(row.id, async (orphanedConfigDir) => {
      await ElMessageBox.confirm(
        t('projectList.cleanupMessage', { path: orphanedConfigDir }),
        t('projectList.cleanupTitle'),
        {
          confirmButtonText: t('projectList.cleanupConfirm'),
          cancelButtonText: t('projectList.cleanupCancel'),
          type: 'warning',
          customClass: 'cleanup-config-dialog',
        }
      )
    })
    ElMessage.success(t('projectList.removed'))
  } catch (e) {
    // R4 audit-sweep 模式 L 修复：区分用户取消与真实错误——
    // ElMessageBox.confirm 用户取消 reject 'cancel'/'close'，预期行为静默；
    // closeWithCleanupPrompt 内部已区分用户取消与 DELETE 失败，DELETE 失败会向上抛。
    // 真实错误（如 DELETE 500）补 ElMessage.error 提示，不静默吞。
    const userCancelled = e === 'cancel' || e === 'close'
    if (!userCancelled) {
      reportError(e, t('projectList.removeFailed'))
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
