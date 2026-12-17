<template>
  <el-dialog
    :model-value="modelValue"
    :title="title"
    width="460px"
    :close-on-click-modal="false"
    data-testid="account-picker-dialog"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <div class="acc-picker-desc">
      {{ isRetry
        ? t('github.accountPickerDescRetry', { repo: repoName, remote })
        : t('github.accountPickerDesc', { repo: repoName, remote }) }}
    </div>

    <!-- 鉴权失败时标注已试过的账号 -->
    <div v-if="isRetry && triedAccount" class="auth-fail-banner">
      <span class="tried-badge">✕ {{ triedAccount }}</span>
      <span class="tried-hint">{{ t('github.accountPickerTriedHint') }}</span>
    </div>

    <div
      v-for="acc in accounts"
      :key="acc.id"
      class="acc-row"
      :class="{ selected: selectedId === acc.id }"
      :data-testid="`acc-picker-row-${acc.login}`"
      @click="selectedId = acc.id"
      @keydown.enter="confirm"
      tabindex="0"
    >
      <div class="acc-avatar" :style="{ background: avatarColor(acc.login) }">
        {{ acc.login.charAt(0).toUpperCase() }}
      </div>
      <div class="acc-info">
        <div class="acc-login">
          {{ acc.login }}
          <el-tag v-if="acc.can_write === false" size="small" type="warning" class="acc-tag">{{ t('github.accountPickerReadOnlyTag') }}</el-tag>
          <el-tag v-else size="small" type="success" class="acc-tag">{{ t('github.accountPickerWriteTag') }}</el-tag>
          <el-tag v-if="acc.id === triedAccountId" size="small" type="danger" class="acc-tag">{{ t('github.accountPickerTriedTag') }}</el-tag>
        </div>
        <div class="acc-meta">{{ acc.server }} · {{ acc.name || acc.login }}</div>
      </div>
      <el-icon v-if="selectedId === acc.id" class="acc-check"><svg viewBox="0 0 1024 1024" width="18" height="18"><path d="M369.8 847.6 109 586.8l90.5-90.5 170.3 170.3L825.5 311l90.5 90.5z" fill="currentColor" /></svg></el-icon>
    </div>

    <el-button text type="primary" size="small" class="acc-add" data-testid="acc-picker-add" @click="$emit('addAccount')">
      {{ t('github.accountPickerAddNew') }}
    </el-button>

    <!-- 只读账号预警 -->
    <el-alert
      v-if="selectedReadOnly"
      type="warning"
      :closable="false"
      show-icon
      class="acc-warning"
      :title="t('github.accountPickerReadOnlyWarn')"
    />

    <div class="acc-footer-options">
      <el-checkbox v-model="rememberBinding" data-testid="acc-picker-remember">
        {{ t('github.accountPickerRemember', { remote }) }}
      </el-checkbox>
      <div class="acc-suppress-row">
        <el-checkbox v-model="suppressRemote" data-testid="acc-picker-suppress-remote">{{ t('github.accountPickerSuppressRemote', { remote }) }}</el-checkbox>
      </div>
    </div>

    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">{{ t('common.cancel') }}</el-button>
      <el-button v-if="!isRetry" @click="confirmOnce">{{ t('github.accountPickerOnce') }}</el-button>
      <el-button :type="selectedReadOnly ? 'warning' : 'primary'" :disabled="!selectedId" data-testid="acc-picker-confirm" @click="confirm">
        {{ isRetry ? t('github.accountPickerRetry') : t('github.accountPickerConfirm') }}
      </el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref, computed, watch } from 'vue'
import { t } from '../i18n/index.js'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  repoName: { type: String, default: '' },
  remote: { type: String, default: 'origin' },
  accounts: { type: Array, default: () => [] },
  isRetry: { type: Boolean, default: false },
  triedAccountId: { type: String, default: '' },
  triedAccount: { type: String, default: '' },
})
const emit = defineEmits(['update:modelValue', 'select', 'addAccount'])

const selectedId = ref('')
const rememberBinding = ref(true)
const suppressRemote = ref(false)

// N-7：清理内层恒 '' 死三元（外层已判 isRetry，内层永取 ''）——
// 等价文案「选择账号推送 {remote}」与目录 accountPickerTitle 对齐。
const title = computed(() => props.isRetry
  ? t('github.accountPickerTitleRetry')
  : t('github.accountPickerTitle', { remote: props.remote }))

const selectedReadOnly = computed(() => {
  const acc = props.accounts.find(a => a.id === selectedId.value)
  return acc && acc.can_write === false
})

// immediate：父级以 v-if 懒挂载本组件（D-20261216-01 按需 chunk），
// 打开对话框时组件随 modelValue=true 一起挂载，watch 需立即执行以完成默认选中，
// 否则首次打开（挂载即 open）不会触发选中初始化。
watch(() => props.modelValue, (open) => {
  if (open) {
    // 默认选第一个有写权限的（排除已试过的）
    const candidates = props.accounts.filter(a =>
      a.id !== props.triedAccountId && a.can_write !== false
    )
    selectedId.value = (candidates[0] || props.accounts[0])?.id || ''
    rememberBinding.value = true
    suppressRemote.value = false
  }
}, { immediate: true })

function confirm() {
  emit('select', {
    accountId: selectedId.value,
    remember: rememberBinding.value,
    suppressRemote: suppressRemote.value,
  })
}

function confirmOnce() {
  emit('select', {
    accountId: selectedId.value,
    remember: false,
    suppressRemote: false,
  })
}

const COLORS = ['#89b4fa', '#a6e3a1', '#f9e2af', '#cba6f7', '#f38ba8', '#fab387', '#94e2d5', '#74c7ec']
function avatarColor(login) {
  let hash = 0
  for (let i = 0; i < login.length; i++) hash = login.charCodeAt(i) + ((hash << 5) - hash)
  return COLORS[Math.abs(hash) % COLORS.length]
}
</script>

<style scoped>
.acc-picker-desc { font-size: 13px; color: var(--el-text-color-secondary); margin-bottom: 14px; }
.acc-picker-desc b { color: var(--el-text-color-primary); }
.acc-row {
  display: flex; align-items: center; gap: 10px; padding: 10px 12px;
  border: 1px solid var(--el-border-color); border-radius: 8px;
  cursor: pointer; transition: border-color .2s; margin-bottom: 8px; outline: none;
}
.acc-row:hover, .acc-row:focus { border-color: var(--el-color-primary); }
.acc-row.selected { border-color: var(--el-color-success); background: var(--el-color-success-light-9); }
.acc-avatar {
  width: 32px; height: 32px; border-radius: 50%; flex-shrink: 0;
  display: flex; align-items: center; justify-content: center;
  font-weight: 700; font-size: 14px; color: #fff;
}
.acc-info { flex: 1; min-width: 0; }
.acc-login { font-weight: 600; font-size: 14px; }
.acc-meta { font-size: 12px; color: var(--el-text-color-secondary); }
.acc-tag { margin-left: 4px; }
.acc-check { color: var(--el-color-success); font-size: 18px; }
.acc-add { margin-top: 8px; }
.acc-warning { margin-top: 12px; }
.auth-fail-banner { display: flex; align-items: center; gap: 8px; margin-bottom: 14px; padding: 8px 12px; background: var(--el-color-danger-light-9); border: 1px solid var(--el-color-danger-light-5); border-radius: 8px; }
.tried-badge { display: inline-flex; align-items: center; gap: 4px; background: var(--el-color-danger-light-7); border: 1px solid var(--el-color-danger); border-radius: 12px; padding: 2px 8px; font-size: 11px; color: var(--el-color-danger); }
.tried-hint { font-size: 12px; color: var(--el-text-color-secondary); }
.acc-footer-options { margin-top: 16px; border-top: 1px solid var(--el-border-color); padding-top: 14px; }
.acc-suppress-row { margin-top: 8px; }
</style>
