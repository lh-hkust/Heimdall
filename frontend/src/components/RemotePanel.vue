<template>
  <div class="remote-panel">
    <div class="toolbar">
      <el-select v-model="remote" size="small" style="width: 120px">
        <el-option v-for="r in remotes" :key="r.name" :label="r.name" :value="r.name" />
      </el-select>
      <el-button size="small" :loading="operating" @click="doFetch">Fetch</el-button>
      <el-popover placement="bottom" width="260" trigger="click">
        <template #reference>
          <el-button size="small" :loading="operating">Pull ▾</el-button>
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
      <el-popover placement="bottom" width="280" trigger="click">
        <template #reference>
          <el-button size="small" :loading="operating">Push ▾</el-button>
        </template>
        <el-checkbox v-model="force">强制推送 (--force)</el-checkbox>
        <el-checkbox v-model="forceWithLease" style="margin-left: 8px">--force-with-lease</el-checkbox>
        <div style="margin-top: 8px">
          <el-button size="small" type="primary" @click="doPush">执行 Push</el-button>
        </div>
      </el-popover>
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
    <div v-if="!remotes.length" class="no-remote" style="margin-top: 8px; color: #909399; font-size: 12px">
      未配置远程仓库
    </div>
  </div>
</template>

<script setup>
import { ref } from 'vue'
import { ElMessage } from 'element-plus'

const props = defineProps({
  remotes: { type: Array, default: () => [] },
  credentials: { type: Object, default: null },
  operating: { type: Boolean, default: false },
  repoId: { type: String, default: '' },
  branch: { type: String, default: '' },
})
const emit = defineEmits(['fetch', 'pull', 'push'])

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
function doPush() {
  if (force.value && forceWithLease.value) {
    ElMessage.warning('force 与 force-with-lease 不能同时启用')
    return
  }
  emit('push', { remote: remote.value, force: force.value, force_with_lease: forceWithLease.value })
}
</script>

<style scoped>
.toolbar { display: flex; gap: 8px; align-items: center; }
</style>
