<template>
  <div class="settings-page">
    <h3>{{ t('settings.system.title') }}</h3>
    <div class="settings-row">
      <label for="store-project-settings-in-project-root">
        {{ t('settings.system.storeInProjectRoot') }}
      </label>
      <input
        id="store-project-settings-in-project-root"
        v-model="storeInProjectRoot"
        type="checkbox"
        data-test="store-project-settings-in-project-root"
      />
      <span class="settings-rebased-hint">{{ t('settings.system.rebasedHint') }}</span>
      <span class="settings-reload-hint">{{ t('settings.system.reloadHint') }}</span>
      <span
        class="settings-help"
        :title="t('settings.system.helpTitle')"
      >?</span>
    </div>
    <div class="settings-note">
      {{ t('settings.system.note') }}
    </div>
  </div>
</template>

<script setup>
import { onMounted, ref } from 'vue'
import { getGeneralSettings } from '../../api'
import { t } from '../../i18n/index.js'

// 配置中心化开关（3.2.4）——后端权威端点为 /settings/general，读取失败回退默认 true。
// 切换只改本地状态，由 SettingsDialog 的 Apply（调用本组件的 commit）统一提交后端。
const storeInProjectRoot = ref(true)
const originalValue = ref(true)

async function loadGeneralSettings() {
  try {
    const res = await getGeneralSettings()
    storeInProjectRoot.value = res?.store_project_settings_in_project_root ?? true
  } catch {
    storeInProjectRoot.value = true
  }
  originalValue.value = storeInProjectRoot.value
}

/**
 * 提交本页设置到后端（由 SettingsDialog 的 Apply/OK 调用）。
 *
 * 值未变化时不发请求；提交成功返回 true，失败回滚本地状态并返回 false。
 * 返回 true 且值确有变化时，调用方负责展示"需重新加载"提示。
 */
async function commit(updateGeneralSettings) {
  if (storeInProjectRoot.value === originalValue.value) {
    return { changed: false, ok: true }
  }
  try {
    await updateGeneralSettings({ store_project_settings_in_project_root: storeInProjectRoot.value })
    originalValue.value = storeInProjectRoot.value
    return { changed: true, ok: true }
  } catch {
    storeInProjectRoot.value = originalValue.value
    return { changed: false, ok: false }
  }
}

// 取消时回滚到打开设置时的值
function restore() {
  storeInProjectRoot.value = originalValue.value
}

onMounted(loadGeneralSettings)

defineExpose({ commit, restore })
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
  min-width: 280px;
}

.settings-row input[type="checkbox"] {
  cursor: pointer;
}

.settings-rebased-hint {
  font-size: 10px;
  background: var(--ide-fg-secondary);
  color: var(--ide-bg-panel);
  padding: 1px 4px;
  border-radius: 2px;
}

.settings-reload-hint {
  font-size: 10px;
  color: var(--ide-fg-secondary);
}

.settings-help {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 14px;
  height: 14px;
  border: 1px solid var(--ide-fg-secondary);
  border-radius: 50%;
  font-size: 10px;
  color: var(--ide-fg-secondary);
  cursor: help;
}

.settings-note {
  margin-top: 4px;
  font-size: 11px;
  color: var(--ide-fg-secondary);
}
</style>