<template>
  <div class="settings-page">
    <h3>{{ t('settings.pages.indexing') }}</h3>
    <div class="settings-row">
      <label>{{ t('credentials.indexing') }}</label>
      <input
        type="checkbox"
        :checked="indexingEnabled"
        :disabled="saving"
        data-test="settings-indexing-toggle"
        @change="toggleIndexing($event.target.checked)"
      />
      <span>{{ indexingEnabled ? t('credentials.indexingEnable') : t('credentials.indexingDisable') }}</span>
    </div>
    <div class="settings-note">{{ t('credentials.indexingHelp') }}</div>
  </div>
</template>

<script setup>
/**
 * F3-03：文件索引开关此前只存在于不可达路由页 views/Settings.vue。
 * 此页把同一 store/API（GET/PUT /api/settings）接入可达的 SettingsDialog。
 */
import { onMounted, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { getSettings, updateSettings, reportError } from '../../api'
import { t } from '../../i18n/index.js'

const indexingEnabled = ref(true)
const saving = ref(false)

async function loadSettings() {
  try {
    const res = await getSettings()
    indexingEnabled.value = res?.indexing ?? true
  } catch (e) {
    reportError(e, t('settings.indexingLoadFailed'))
  }
}

async function toggleIndexing(val) {
  saving.value = true
  try {
    await updateSettings({ indexing: val })
    indexingEnabled.value = val
    ElMessage.success(val ? t('credentials.indexingEnabled') : t('credentials.indexingDisabled'))
  } catch (e) {
    reportError(e, t('credentials.updateFailed'))
  } finally {
    saving.value = false
  }
}

onMounted(loadSettings)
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

.settings-note {
  margin-top: 4px;
  font-size: 11px;
  color: var(--ide-fg-secondary);
}
</style>