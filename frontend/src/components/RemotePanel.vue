<template>
  <div class="remote-panel">
    <div class="toolbar">
      <el-select v-model="remote" size="small" style="width: 120px" :disabled="!remotes.length">
        <el-option v-for="r in remotes" :key="r.name" :label="r.name" :value="r.name" />
      </el-select>
      <el-tooltip :disabled="remotes.length > 0" content="请先添加远程" placement="top">
        <span style="display: inline-block;">
          <el-button size="small" :loading="operating" :disabled="!remotes.length" @click="doFetch">Fetch</el-button>
        </span>
      </el-tooltip>
      <el-popover placement="bottom" width="260" trigger="click" :disabled="!remotes.length">
        <template #reference>
          <el-button size="small" :loading="operating" :disabled="!remotes.length">Pull ▾</el-button>
        </template>
        <el-radio-group v-model="pullStrategy">
          <el-radio value="merge">Merge 合并</el-radio>
          <el-radio value="rebase">Rebase 变基</el-radio>
          <el-radio value="ff_only">Fast-forward only</el-radio>
        </el-radio-group>
        <div style="margin-top: 8px">
          <el-button size="small" type="primary" @click="doPull">执行 Pull</el-button>
        </div>
      </el-popover>
      <el-popover placement="bottom" width="280" trigger="click" :disabled="!remotes.length">
        <template #reference>
          <el-button size="small" :loading="operating" :disabled="!remotes.length">Push ▾</el-button>
        </template>
        <el-checkbox v-model="force">强制推送 (--force)</el-checkbox>
        <el-checkbox v-model="forceWithLease" style="margin-left: 8px">--force-with-lease</el-checkbox>
        <div style="margin-top: 8px">
          <el-button size="small" type="primary" @click="doPush">执行 Push</el-button>
        </div>
      </el-popover>
      <el-button size="small" text @click="$emit('manage')">管理远程</el-button>
    </div>
    <el-alert
      v-if="credentials && !credentials.configured"
      title="未检测到 Git 凭证配置"
      type="warning"
      show-icon
      :closable="false"
      style="margin-top: 8px"
    >
      push/pull 可能失败。请配置 SSH key 或 credential helper。
    </el-alert>
    <el-alert
      v-if="credentials && credentials.configured"
      title="Git 凭证已配置"
      type="success"
      show-icon
      :closable="false"
      style="margin-top: 8px"
    />
    <div v-if="!remotes.length" class="no-remote" style="margin-top: 8px; color: var(--el-text-color-secondary); font-size: 12px">
      未配置远程仓库
    </div>
  </div>
</template>

<script setup>
import { ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'

const props = defineProps({
  remotes: { type: Array, default: () => [] },
  credentials: { type: Object, default: null },
  operating: { type: Boolean, default: false },
})
const emit = defineEmits(['fetch', 'pull', 'push', 'manage'])

const remote = ref('origin')
const pullStrategy = ref('merge')
const force = ref(false)
const forceWithLease = ref(false)

function doFetch() {
  emit('fetch', { remote: remote.value })
}
function doPull() {
  emit('pull', { remote: remote.value, strategy: pullStrategy.value })
}
async function doPush() {
  if (force.value && forceWithLease.value) {
    ElMessage.warning('force 与 force-with-lease 不能同时启用')
    return
  }
  // Force push is destructive: require a second strong confirmation.
  if (force.value) {
    try {
      await ElMessageBox.confirm(
        '强制推送将覆盖远程历史，此操作不可恢复！确认继续？',
        '确认强制推送',
        { type: 'warning', confirmButtonText: '强制推送', cancelButtonText: '取消' },
      )
    } catch {
      force.value = false
      return
    }
  }
  emit('push', { remote: remote.value, force: force.value, force_with_lease: forceWithLease.value })
  force.value = false
  forceWithLease.value = false
}
</script>

<style scoped>
.toolbar { display: flex; gap: 8px; align-items: center; }
</style>
