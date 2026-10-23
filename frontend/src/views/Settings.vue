<template>
  <div class="settings">
    <el-page-header @back="$router.push('/')" content="设置" style="margin-bottom: 20px" />
    <el-card style="margin-bottom: 16px">
      <template #header>基础设置</template>
      <el-form label-width="140px">
        <el-form-item label="主题">
          <el-switch :model-value="ui.theme === 'dark'" @change="ui.toggleTheme" />
          <span style="margin-left: 8px">{{ ui.theme === 'dark' ? '暗色' : '亮色' }}</span>
        </el-form-item>
        <el-form-item label="后端服务">
          <el-tag type="success">运行中</el-tag>
        </el-form-item>
        <el-form-item label="凭证状态">
          <el-tag v-if="remote.credentials?.configured" type="success">已配置</el-tag>
          <el-tag v-else type="warning">未配置</el-tag>
        </el-form-item>
        <el-form-item label="文件索引">
          <el-switch :model-value="indexingEnabled" @change="toggleIndexing" :loading="indexingSaving" />
          <span style="margin-left: 8px">{{ indexingEnabled ? '启用' : '禁用' }}</span>
          <el-tag size="small" type="info" style="margin-left: 8px">Rebased setting</el-tag>
          <el-tag size="small" type="primary" style="margin-left: 4px">NEW</el-tag>
          <el-tooltip
            content="Disable this if Heimdall is causing performance issues when indexing. Useful if you use a separate IDE and don't need Heimdall's search features."
            placement="top"
          >
            <el-icon style="margin-left: 8px; cursor: help; color: var(--el-text-color-secondary)"><QuestionFilled /></el-icon>
          </el-tooltip>
        </el-form-item>
      </el-form>
    </el-card>

    <!-- 3.2.4 配置中心化 -->
    <el-card style="margin-bottom: 16px">
      <template #header>系统设置</template>
      <el-form label-width="140px">
        <el-form-item label="项目配置存储">
          <el-checkbox
            :model-value="storeInProjectRoot"
            @change="handleToggleStoreInProjectRoot"
            data-test="store-project-settings-in-project-root"
          >
            Store project settings in the project root directory
          </el-checkbox>
          <div style="margin-left: 24px; margin-top: 4px;">
            <el-tag size="small" type="info">Rebased setting</el-tag>
            <span style="margin-left: 8px; color: var(--el-text-color-secondary); font-size: 12px;">
              Requires reload
            </span>
          </div>
          <div style="margin-left: 24px; margin-top: 4px; color: var(--el-text-color-secondary); font-size: 12px;">
            禁用此选项后，项目配置将存储到全局配置目录而非项目根目录的 .idea/
          </div>
        </el-form-item>
      </el-form>
    </el-card>

    <!-- 3.2.4 配置中心化 -->
    <el-card style="margin-bottom: 16px">
      <template #header>系统设置</template>
      <el-form label-width="140px">
        <el-form-item label="项目配置存储">
          <el-checkbox
            :model-value="storeInProjectRoot"
            @change="handleToggleStoreInProjectRoot"
            data-test="store-project-settings-in-project-root"
          >
            Store project settings in the project root directory
          </el-checkbox>
          <div style="margin-left: 24px; margin-top: 4px;">
            <el-tag size="small" type="info">Rebased setting</el-tag>
            <span style="margin-left: 8px; color: var(--el-text-color-secondary); font-size: 12px;">
              Requires reload
            </span>
          </div>
          <div style="margin-left: 24px; margin-top: 4px; color: var(--el-text-color-secondary); font-size: 12px;">
            禁用此选项后，项目配置将存储到全局配置目录而非项目根目录的 .idea/
          </div>
        </el-form-item>
      </el-form>
    </el-card>

    <!-- T0: 3.1.5 凭证管理 -->
    <el-card>
      <template #header>
        <div style="display: flex; justify-content: space-between; align-items: center">
          <span>凭证管理</span>
          <el-button size="small" type="primary" @click="showAddDialog = true">添加凭证</el-button>
        </div>
      </template>
      <el-table :data="storedCredentials" style="width: 100%" v-loading="loadingCreds">
        <el-table-column prop="account" label="账户标识" min-width="200" />
        <el-table-column prop="username" label="用户名" min-width="120">
          <template #default="{ row }">{{ row.username || '-' }}</template>
        </el-table-column>
        <el-table-column label="操作" width="160">
          <template #default="{ row }">
            <el-button size="small" type="primary" text @click="handleCopy(row)">复制</el-button>
            <el-button size="small" type="danger" text @click="handleDelete(row)">删除</el-button>
          </template>
        </el-table-column>
        <template #empty>
          <span style="color: var(--el-text-color-secondary)">暂无已存储的凭证</span>
        </template>
      </el-table>
    </el-card>

    <!-- 添加凭证对话框 -->
    <el-dialog v-model="showAddDialog" title="添加凭证" width="440px">
      <el-form label-width="80px">
        <el-form-item label="类型">
          <el-radio-group v-model="credType">
            <el-radio value="https">HTTPS</el-radio>
            <el-radio value="ssh">SSH passphrase</el-radio>
          </el-radio-group>
        </el-form-item>
        <template v-if="credType === 'https'">
          <el-form-item label="账户">
            <el-input v-model="newCred.account" placeholder="https://user@github.com" />
          </el-form-item>
          <el-form-item label="用户名">
            <el-input v-model="newCred.username" placeholder="git 用户名" />
          </el-form-item>
          <el-form-item label="密码">
            <el-input v-model="newCred.password" type="password" show-password placeholder="密码或 PAT" />
          </el-form-item>
        </template>
        <template v-else>
          <el-form-item label="Key 路径">
            <el-input v-model="sshKeyPath" placeholder="~/.ssh/id_ed25519" />
          </el-form-item>
          <el-form-item label="Passphrase">
            <el-input v-model="newCred.password" type="password" show-password placeholder="SSH key passphrase" />
          </el-form-item>
        </template>
      </el-form>
      <template #footer>
        <el-button @click="showAddDialog = false">取消</el-button>
        <el-button type="primary" :loading="saving" @click="handleStore">保存</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup>
import { ref, onMounted } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { QuestionFilled } from '@element-plus/icons-vue'
import { useUiStore } from '../stores/ui'
import { useRemoteStore } from '../stores/remote'
import { listStoredCredentials, storeCredential, deleteCredential, getCredential, getGeneralSettings, updateGeneralSettings, deleteProjectConfig, getSettings, updateSettings } from '../api'

const ui = useUiStore()
const remote = useRemoteStore()

const storedCredentials = ref([])
const loadingCreds = ref(false)
const showAddDialog = ref(false)
const credType = ref('https')
const saving = ref(false)
const sshKeyPath = ref('')
const newCred = ref({ account: '', username: '', password: '' })

// 3.2.4 配置中心化
const storeInProjectRoot = ref(true)
const loadingSettings = ref(false)

// 3.2.3 文件索引
const indexingEnabled = ref(true)
const indexingSaving = ref(false)

async function loadSettings() {
  try {
    const res = await getSettings()
    indexingEnabled.value = res.data?.indexing ?? true
  } catch {
    indexingEnabled.value = true
  }
}

async function toggleIndexing(val) {
  indexingSaving.value = true
  try {
    await updateSettings({ indexing: val })
    indexingEnabled.value = val
    ElMessage.success(val ? '文件索引已启用' : '文件索引已禁用')
  } catch {
    ElMessage.error('更新设置失败')
    indexingEnabled.value = !val
  } finally {
    indexingSaving.value = false
  }
}

async function loadStoredCredentials() {
  loadingCreds.value = true
  try {
    const res = await listStoredCredentials()
    storedCredentials.value = res.data || []
  } catch {
    storedCredentials.value = []
  } finally {
    loadingCreds.value = false
  }
}

async function handleStore() {
  if (credType.value === 'https') {
    if (!newCred.value.account || !newCred.value.password) {
      ElMessage.warning('请填写账户和密码')
      return
    }
  } else {
    if (!sshKeyPath.value || !newCred.value.password) {
      ElMessage.warning('请填写 key 路径和 passphrase')
      return
    }
  }
  saving.value = true
  try {
    let account = newCred.value.account
    let username = newCred.value.username
    if (credType.value === 'ssh') {
      account = `ssh:key:${sshKeyPath.value}`
      username = ''
    }
    await storeCredential(account, username, newCred.value.password)
    ElMessage.success('凭证已保存')
    showAddDialog.value = false
    newCred.value = { account: '', username: '', password: '' }
    sshKeyPath.value = ''
    await loadStoredCredentials()
  } catch {
    ElMessage.error('保存凭证失败')
  } finally {
    saving.value = false
  }
}

async function handleDelete(row) {
  try {
    await ElMessageBox.confirm(`确认删除凭证 "${row.account}"？`, '删除凭证', {
      type: 'warning',
      confirmButtonText: '删除',
      cancelButtonText: '取消',
    })
    await deleteCredential(row.account)
    ElMessage.success('凭证已删除')
    await loadStoredCredentials()
  } catch {
    // 用户取消
  }
}

async function handleCopy(row) {
  try {
    const res = await getCredential(row.account)
    const password = res.data?.password || ''
    if (password) {
      await navigator.clipboard.writeText(password)
      ElMessage.success('密码已复制到剪贴板')
    } else {
      ElMessage.warning('凭证为空')
    }
  } catch {
    ElMessage.error('获取凭证失败')
  }
}

async function loadGeneralSettings() {
  loadingSettings.value = true
  try {
    const res = await getGeneralSettings()
    storeInProjectRoot.value = res.data?.store_project_settings_in_project_root ?? true
  } catch {
    storeInProjectRoot.value = true
  } finally {
    loadingSettings.value = false
  }
}

async function handleToggleStoreInProjectRoot(val) {
  const oldValue = storeInProjectRoot.value
  try {
    await updateGeneralSettings(val)
    storeInProjectRoot.value = val
    ElMessage({
      type: 'info',
      message: '已打开项目需重新加载以应用新配置',
      customClass: 'el-message--info',
    })
  } catch {
    storeInProjectRoot.value = oldValue
    ElMessage.error('更新设置失败')
  }
}

onMounted(async () => {
  await remote.loadCredentials()
  await loadStoredCredentials()
  await loadGeneralSettings()
  await loadSettings()
})
</script>

<style scoped>
.settings { max-width: 700px; margin: 24px auto; padding: 0 16px; }
</style>
