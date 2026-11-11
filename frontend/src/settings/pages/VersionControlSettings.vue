<template>
  <div class="settings-page">
    <h3>{{ t('settings.vcs.title') }}</h3>
    <div class="settings-row">
      <label>{{ t('settings.vcs.showLogInEditor') }}</label>
      <input type="checkbox" v-model="showLogInEditor" />
      <span class="settings-rebased-hint">{{ t('settings.vcs.rebasedHint') }}</span>
    </div>
    <div class="settings-row">
      <label>{{ t('settings.vcs.autoFetch') }}</label>
      <input type="checkbox" v-model="autoFetch" />
    </div>
    <div class="settings-row">
      <label>{{ t('settings.vcs.maxCommitLength') }}</label>
      <input type="number" v-model="maxCommitLength" min="10" max="500" />
    </div>
    <!-- 3.5.3 Modal Commit：对齐 Rebased Advanced Setting `git.non.modal.commit`
         （复选框勾选 = 模态提交；store 里存的是取反后的 nonModalCommit） -->
    <div class="settings-row">
      <label>{{ t('settings.vcs.nonModalCommit') }}</label>
      <input
        type="checkbox"
        v-model="modalCommit"
        data-testid="settings-modal-commit"
      />
      <span class="settings-rebased-hint">{{ t('settings.vcs.rebasedHint') }}</span>
    </div>
    <div class="settings-row settings-row-note">
      <span class="settings-note">{{ t('settings.vcs.modalCommitHint') }}</span>
    </div>
  </div>
</template>

<script setup>
import { computed } from 'vue'
import { storeToRefs } from 'pinia'
import { useSettingsStore } from '../../stores/settings'
import { t } from '../../i18n/index.js'

const settings = useSettingsStore()
// 字段映射说明（R3 P1-A）：
// - 本地 store 字段 showLogInEditor ↔ 后端 GET/PUT /api/settings/general 的 vcslog_show_in_editor
//   映射在 stores/settings.js 的 loadFromBackend()/saveToBackend() 内完成，
//   此处保持 v-model 绑定本地字段名，无需感知后端字段名（避免改动模板绑定）。
// - autoFetch / maxCommitLength 为纯前端设置，仅 localStorage 持久化（后端无对应字段）。
const { showLogInEditor, autoFetch, maxCommitLength, nonModalCommit } = storeToRefs(settings)

// 3.5.3 Modal Commit：复选框语义是「使用模态提交」，而持久化字段是上游命名
// `git.non.modal.commit`（true = 非模态）。此处做一次取反，避免 UI 出现双重否定。
const modalCommit = computed({
  get: () => !nonModalCommit.value,
  set: (v) => { nonModalCommit.value = !v },
})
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
  min-width: 220px;
}

.settings-row input[type="number"] {
  width: 60px;
  padding: 2px 4px;
  border: 1px solid var(--ide-border);
  background: var(--ide-bg-input);
  color: var(--ide-fg);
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

.settings-row-note {
  margin-top: -4px;
}

.settings-note {
  font-size: 12px;
  color: var(--ide-fg-secondary);
  padding-left: 232px;
}
</style>
