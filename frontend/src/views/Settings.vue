<template>
  <div class="settings">
    <el-page-header @back="$router.push('/')" :content="t('credentials.settingsTitle')" style="margin-bottom: 20px" />
    <el-card style="margin-bottom: 16px">
      <template #header>{{ t('credentials.basic') }}</template>
      <el-form label-width="140px">
        <el-form-item :label="t('credentials.theme')">
          <el-switch :model-value="ui.theme === 'dark'" @change="ui.toggleTheme" />
          <span style="margin-left: 8px">{{ ui.theme === 'dark' ? t('credentials.themeDark') : t('credentials.themeLight') }}</span>
        </el-form-item>
        <el-form-item :label="t('credentials.backend')">
          <el-tag type="success">{{ t('credentials.running') }}</el-tag>
        </el-form-item>
        <el-form-item :label="t('credentials.credentialStatus')">
          <el-tag v-if="remote.credentials?.configured" type="success">{{ t('common.configured') }}</el-tag>
          <el-tag v-else type="warning">{{ t('common.notConfigured') }}</el-tag>
        </el-form-item>
        <el-form-item :label="t('credentials.indexing')">
          <el-switch :model-value="indexingEnabled" @change="toggleIndexing" :loading="indexingSaving" />
          <span style="margin-left: 8px">{{ indexingEnabled ? t('credentials.indexingEnable') : t('credentials.indexingDisable') }}</span>
          <el-tag size="small" type="info" style="margin-left: 8px">Rebased setting</el-tag>
          <el-tag size="small" type="primary" style="margin-left: 4px">NEW</el-tag>
          <el-tooltip
            :content="t('credentials.indexingHelp')"
            placement="top"
          >
            <el-icon style="margin-left: 8px; cursor: help; color: var(--el-text-color-secondary)"><QuestionFilled /></el-icon>
          </el-tooltip>
        </el-form-item>
      </el-form>
    </el-card>

    <!-- T0: 3.1.5 凭证管理 -->
    <el-card>
      <template #header>
        <div style="display: flex; justify-content: space-between; align-items: center">
          <span>{{ t('credentials.management') }}</span>
          <el-button size="small" type="primary" @click="showAddDialog = true">{{ t('credentials.add') }}</el-button>
        </div>
      </template>
      <el-table :data="storedCredentials" style="width: 100%" v-loading="loadingCreds">
        <el-table-column prop="account" :label="t('credentials.account')" min-width="200" />
        <el-table-column prop="username" :label="t('credentials.username')" min-width="120">
          <template #default="{ row }">{{ row.username || '-' }}</template>
        </el-table-column>
        <el-table-column :label="t('credentials.actions')" width="160">
          <template #default="{ row }">
            <el-button size="small" type="primary" text @click="handleCopy(row)">{{ t('credentials.copy') }}</el-button>
            <el-button size="small" type="danger" text @click="handleDelete(row)">{{ t('credentials.delete') }}</el-button>
          </template>
        </el-table-column>
        <template #empty>
          <span style="color: var(--el-text-color-secondary)">{{ t('credentials.empty') }}</span>
        </template>
      </el-table>
    </el-card>

    <!-- 添加凭证对话框 -->
    <el-dialog v-model="showAddDialog" :title="t('credentials.add')" width="440px">
      <el-form label-width="80px">
        <el-form-item :label="t('credentials.type')">
          <el-radio-group v-model="credType">
            <el-radio value="https">HTTPS</el-radio>
            <el-radio value="ssh">SSH passphrase</el-radio>
          </el-radio-group>
        </el-form-item>
        <template v-if="credType === 'https'">
          <el-form-item :label="t('credentials.accountField')">
            <el-input v-model="newCred.account" :placeholder="t('credentials.accountPlaceholder')" />
          </el-form-item>
          <el-form-item :label="t('credentials.usernameField')">
            <el-input v-model="newCred.username" :placeholder="t('credentials.usernamePlaceholder')" />
          </el-form-item>
          <el-form-item :label="t('credentials.password')">
            <el-input v-model="newCred.password" type="password" show-password :placeholder="t('credentials.passwordPlaceholder')" />
          </el-form-item>
        </template>
        <template v-else>
          <el-form-item :label="t('credentials.keyPath')">
            <el-input v-model="sshKeyPath" placeholder="~/.ssh/id_ed25519" />
          </el-form-item>
          <el-form-item :label="t('credentials.passphrase')">
            <el-input v-model="newCred.password" type="password" show-password :placeholder="t('credentials.passphrasePlaceholder')" />
          </el-form-item>
        </template>
      </el-form>
      <template #footer>
        <el-button @click="showAddDialog = false">{{ t('credentials.cancel') }}</el-button>
        <el-button type="primary" :loading="saving" @click="handleStore">{{ t('credentials.save') }}</el-button>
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
import { listStoredCredentials, storeCredential, deleteCredential, getCredential, getSettings, updateSettings } from '../api'
import { t } from '../i18n/index.js'

const ui = useUiStore()
const remote = useRemoteStore()

const storedCredentials = ref([])
const loadingCreds = ref(false)
const showAddDialog = ref(false)
const credType = ref('https')
const saving = ref(false)
const sshKeyPath = ref('')
const newCred = ref({ account: '', username: '', password: '' })

const indexingEnabled = ref(true)
const indexingSaving = ref(false)

async function loadSettings() {
  try {
    const res = await getSettings()
    indexingEnabled.value = res.indexing ?? true
  } catch {
    indexingEnabled.value = true
  }
}

async function toggleIndexing(val) {
  indexingSaving.value = true
  try {
    await updateSettings({ indexing: val })
    indexingEnabled.value = val
    ElMessage.success(val ? t('credentials.indexingEnabled') : t('credentials.indexingDisabled'))
  } catch {
    ElMessage.error(t('credentials.updateFailed'))
    indexingEnabled.value = !val
  } finally {
    indexingSaving.value = false
  }
}

async function loadStoredCredentials() {
  loadingCreds.value = true
  try {
    const res = await listStoredCredentials()
    // P1-R5-1 修复：client.js 拦截器已解包 response.data，res 已是数组（res.data 恒 undefined）
    storedCredentials.value = res || []
  } catch {
    storedCredentials.value = []
  } finally {
    loadingCreds.value = false
  }
}

async function handleStore() {
  if (credType.value === 'https') {
    if (!newCred.value.account || !newCred.value.password) {
      ElMessage.warning(t('credentials.accountPasswordRequired'))
      return
    }
  } else {
    if (!sshKeyPath.value || !newCred.value.password) {
      ElMessage.warning(t('credentials.keyPassphraseRequired'))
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
    ElMessage.success(t('credentials.stored'))
    showAddDialog.value = false
    newCred.value = { account: '', username: '', password: '' }
    sshKeyPath.value = ''
    await loadStoredCredentials()
  } catch {
    ElMessage.error(t('credentials.storeFailed'))
  } finally {
    saving.value = false
  }
}

async function handleDelete(row) {
  try {
    await ElMessageBox.confirm(t('credentials.deleteConfirm', { account: row.account }), t('credentials.deleteTitle'), {
      type: 'warning',
      confirmButtonText: t('credentials.delete'),
      cancelButtonText: t('credentials.cancel'),
    })
    await deleteCredential(row.account)
    ElMessage.success(t('credentials.deleted'))
    await loadStoredCredentials()
  } catch {
    // 用户取消
  }
}

async function handleCopy(row) {
  try {
    const res = await getCredential(row.account)
    const password = res.password || ''
    if (password) {
      await navigator.clipboard.writeText(password)
      ElMessage.success(t('credentials.copied'))
    } else {
      ElMessage.warning(t('credentials.emptyCredential'))
    }
  } catch {
    ElMessage.error(t('credentials.fetchFailed'))
  }
}

onMounted(async () => {
  await remote.loadCredentials()
  await loadStoredCredentials()
  await loadSettings()
})
</script>

<style scoped>
.settings { max-width: 700px; margin: 24px auto; padding: 0 16px; }
</style>
