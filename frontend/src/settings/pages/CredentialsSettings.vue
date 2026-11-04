<template>
  <div class="settings-page">
    <h3>{{ t('credentials.management') }}</h3>
    <div class="settings-row">
      <label>{{ t('credentials.credentialStatus') }}</label>
      <span>{{ configured ? t('common.configured') : t('common.notConfigured') }}</span>
    </div>
    <div class="settings-actions">
      <button class="settings-btn" data-test="settings-add-credential" @click="showAdd = true">
        {{ t('credentials.add') }}
      </button>
      <button class="settings-btn" data-test="settings-refresh-credentials" @click="loadCredentials">
        {{ t('common.refresh') }}
      </button>
    </div>
    <div v-if="credentials.length" class="cred-list">
      <div v-for="cred in credentials" :key="cred.account" class="cred-item">
        <span class="cred-account">{{ cred.account }}</span>
        <span class="cred-user">{{ cred.username || '-' }}</span>
        <button class="settings-btn" @click="removeCredential(cred)">{{ t('credentials.delete') }}</button>
      </div>
    </div>
    <div v-else class="settings-note">{{ t('credentials.empty') }}</div>

    <div v-if="showAdd" class="cred-add">
      <input v-model="form.account" :placeholder="t('credentials.accountPlaceholder')" />
      <input v-model="form.username" :placeholder="t('credentials.usernamePlaceholder')" />
      <input v-model="form.password" type="password" :placeholder="t('credentials.passwordPlaceholder')" />
      <button class="settings-btn" :disabled="saving" @click="saveCredential">{{ t('credentials.save') }}</button>
      <button class="settings-btn" @click="showAdd = false">{{ t('common.cancel') }}</button>
    </div>
  </div>
</template>

<script setup>
/**
 * F3-06：凭证管理此前只存在于不可达路由页 views/Settings.vue。
 * 此页在可达的 SettingsDialog 内复用既有凭证 API（list/store/delete）。
 */
import { computed, onMounted, ref } from 'vue'
import { ElMessage } from 'element-plus'
import {
  listStoredCredentials,
  storeCredential,
  deleteCredential,
  reportError,
} from '../../api'
import { useRemoteStore } from '../../stores/remote'
import { t } from '../../i18n/index.js'

const remote = useRemoteStore()
const credentials = ref([])
const showAdd = ref(false)
const saving = ref(false)
const form = ref({ account: '', username: '', password: '' })
const configured = computed(() => remote.credentials?.configured === true)

async function loadCredentials() {
  try {
    const res = await listStoredCredentials()
    credentials.value = Array.isArray(res) ? res : []
    await remote.loadCredentials()
  } catch (e) {
    credentials.value = []
    reportError(e, t('settings.indexingLoadFailed'))
  }
}

async function saveCredential() {
  if (!form.value.account || !form.value.password) {
    ElMessage.warning(t('credentials.accountPasswordRequired'))
    return
  }
  saving.value = true
  try {
    await storeCredential(form.value.account, form.value.username, form.value.password)
    ElMessage.success(t('credentials.stored'))
    showAdd.value = false
    form.value = { account: '', username: '', password: '' }
    await loadCredentials()
  } catch (e) {
    reportError(e, t('credentials.storeFailed'))
  } finally {
    saving.value = false
  }
}

async function removeCredential(cred) {
  try {
    await deleteCredential(cred.account)
    ElMessage.success(t('credentials.deleted'))
    await loadCredentials()
  } catch (e) {
    reportError(e, t('credentials.deleteFailed'))
  }
}

onMounted(loadCredentials)
</script>

<style scoped>
.settings-page h3 {
  margin: 0 0 16px 0;
  font-size: 14px;
  color: var(--ide-fg);
}

.settings-row {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 12px;
  font-size: var(--ide-font-size);
  color: var(--ide-fg);
}

.settings-row label {
  min-width: 200px;
}

.settings-actions {
  display: flex;
  gap: 8px;
  margin-bottom: 12px;
}

.settings-btn {
  padding: 3px 10px;
  border: 1px solid var(--ide-border);
  background: var(--ide-bg-input);
  color: var(--ide-fg);
  cursor: pointer;
  border-radius: 2px;
}

.cred-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.cred-item {
  display: flex;
  align-items: center;
  gap: 12px;
  font-size: var(--ide-font-size-small);
  color: var(--ide-fg);
}

.cred-account {
  min-width: 240px;
}

.cred-user {
  min-width: 100px;
  color: var(--ide-fg-secondary);
}

.cred-add {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 12px;
}

.cred-add input {
  padding: 2px 6px;
  border: 1px solid var(--ide-border);
  background: var(--ide-bg-input);
  color: var(--ide-fg);
}

.settings-note {
  font-size: 11px;
  color: var(--ide-fg-secondary);
}
</style>