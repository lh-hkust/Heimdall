<template>
  <transition name="bind-toast-slide">
    <div v-if="visible" class="bind-toast" data-testid="bind-guide-toast">
      <div class="toast-head">
        <span class="toast-icon">🔗</span>
        <span class="toast-title">{{ t('github.bindGuideTitle', { remote }) }}</span>
        <el-button class="toast-close" text size="small" @click="dismiss">×</el-button>
      </div>
      <div class="toast-body">
        {{ t('github.bindGuideBody', { account: accountName, remote }) }}
      </div>
      <div class="toast-actions">
        <el-button size="small" type="primary" data-testid="bind-guide-confirm" @click="bind">{{ t('github.bindGuideBind') }}</el-button>
        <el-button size="small" @click="dismiss">{{ t('github.bindGuideLater') }}</el-button>
        <el-button size="small" text data-testid="bind-guide-suppress-remote" @click="suppressRemote">{{ t('github.bindGuideSuppressRemote', { remote }) }}</el-button>
        <el-button size="small" text @click="suppressRepo">{{ t('github.bindGuideSuppressRepo') }}</el-button>
      </div>
    </div>
  </transition>
</template>

<script setup>
import { t } from '../i18n/index.js'

const props = defineProps({
  visible: { type: Boolean, default: false },
  remote: { type: String, default: 'origin' },
  accountName: { type: String, default: '' },
  projectId: { type: String, default: '' },
})
const emit = defineEmits(['bind', 'suppress', 'dismiss'])

function bind() {
  emit('bind', { remote: props.remote })
}

function dismiss() {
  emit('dismiss')
}

function suppressRemote() {
  emit('suppress', { scope: 'remote', remote: props.remote })
}

function suppressRepo() {
  emit('suppress', { scope: 'repo' })
}
</script>

<style scoped>
.bind-toast {
  background: var(--el-color-success-light-9);
  border: 1px solid var(--el-color-success-light-5);
  border-left: 4px solid var(--el-color-success);
  border-radius: 8px;
  padding: 14px 16px;
  margin-bottom: 12px;
}
.toast-head { display: flex; align-items: center; gap: 8px; margin-bottom: 6px; }
.toast-icon { font-size: 14px; }
.toast-title { font-weight: 600; font-size: 13px; flex: 1; }
.toast-close { color: var(--el-text-color-secondary); }
.toast-body { font-size: 13px; color: var(--el-text-color-regular); line-height: 1.6; margin-bottom: 10px; }
.toast-body b { color: var(--el-color-primary); }
.toast-actions { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
.bind-toast-slide-enter-active, .bind-toast-slide-leave-active { transition: all .3s ease; }
.bind-toast-slide-enter-from, .bind-toast-slide-leave-to { opacity: 0; transform: translateY(-10px); }
</style>
