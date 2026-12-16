<template>
  <transition name="bind-toast-slide">
    <div v-if="visible" class="bind-toast" data-testid="bind-guide-toast">
      <div class="toast-head">
        <span class="toast-icon">🔗</span>
        <span class="toast-title">将此账号绑定到 {{ remote }}？</span>
        <el-button class="toast-close" text size="small" @click="dismiss">×</el-button>
      </div>
      <div class="toast-body">
        当前使用账号 <b>{{ accountName }}</b> 操作了 <b>{{ remote }}</b>。
        绑定后该 remote 操作将自动使用此账号。
      </div>
      <div class="toast-actions">
        <el-button size="small" type="primary" data-testid="bind-guide-confirm" @click="bind">绑定</el-button>
        <el-button size="small" @click="dismiss">稍后</el-button>
        <el-button size="small" text data-testid="bind-guide-suppress-remote" @click="suppressRemote">不再提醒 {{ remote }}</el-button>
        <el-button size="small" text @click="suppressRepo">不再提醒此仓库</el-button>
      </div>
    </div>
  </transition>
</template>

<script setup>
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
