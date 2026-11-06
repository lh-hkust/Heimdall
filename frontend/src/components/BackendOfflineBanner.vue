<template>
  <div v-if="offline" class="backend-offline-banner" data-testid="backend-offline-banner" role="alert">
    <span class="offline-dot" aria-hidden="true" />
    <span class="offline-text">后端服务已断开：界面仍在，但操作不会生效。</span>
    <button class="offline-btn" data-testid="backend-offline-retry" @click="retry">重试连接</button>
    <button class="offline-btn" data-testid="backend-offline-reload" @click="reload">刷新页面</button>
  </div>
</template>

<script setup>
// R4 P2-1：后端进程退出/重启时，UI 必须有显式离线状态与恢复入口，
// 而不是所有操作静默失败、只在 console 里报错。
import { onBeforeUnmount, onMounted, ref } from 'vue'

const offline = ref(false)
let timer = null

async function check() {
  try {
    const res = await fetch('/api/health', { cache: 'no-store' })
    if (res.ok) {
      if (offline.value) offline.value = false
      return true
    }
  } catch { /* 连接失败 */ }
  offline.value = true
  return false
}

async function retry() {
  const ok = await check()
  if (ok) offline.value = false
}

function reload() {
  window.location.reload()
}

function markOffline() {
  offline.value = true
}

onMounted(() => {
  check()
  timer = setInterval(check, 5000)
  window.addEventListener('heimdall:backend-offline', markOffline)
})

onBeforeUnmount(() => {
  if (timer) clearInterval(timer)
  window.removeEventListener('heimdall:backend-offline', markOffline)
})
</script>

<style scoped>
.backend-offline-banner {
  position: fixed;
  top: 0;
  left: 0;
  right: 0;
  z-index: 20000;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 12px;
  font-size: 12px;
  color: #fff;
  background: #b3261e;
}
.offline-dot { width: 8px; height: 8px; border-radius: 50%; background: #fff; }
.offline-text { flex: 1; }
.offline-btn {
  border: 1px solid rgba(255, 255, 255, 0.7);
  background: transparent;
  color: inherit;
  border-radius: 3px;
  padding: 1px 8px;
  cursor: pointer;
}
</style>
