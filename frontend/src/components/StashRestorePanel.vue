<template>
  <div class="stash-panel">
    <el-popover placement="left" width="340" trigger="click">
      <template #reference>
        <el-button size="small" text><el-icon><Coin /></el-icon> Stash ({{ stash.length }})</el-button>
      </template>
      <div class="stash-list">
        <div v-for="s in stash" :key="s.id" class="stash-item">
          <span class="msg">{{ s.message || stashLabel(s.id) }}</span>
          <span class="meta">{{ s.date }}</span>
          <el-button size="small" text @click="doApply(s.id, false)">应用</el-button>
          <el-button size="small" text @click="doApply(s.id, true)">应用并删除</el-button>
          <el-button size="small" text type="danger" @click="doDrop(s.id)">删除</el-button>
        </div>
        <el-empty v-if="!stash.length" description="无 stash" :image-size="30" />
      </div>
    </el-popover>
  </div>
</template>

<script setup>
import { ElMessage } from 'element-plus'
import { handleError } from '../api'

defineProps({
  stash: { type: Array, default: () => [] },
})
const emit = defineEmits(['apply', 'drop'])

function stashLabel(id) {
  return `stash@{${id}}`
}

async function doApply(id, drop) {
  try {
    await emit('apply', { stashId: id, drop })
  } catch (e) {
    ElMessage.error(handleError(e, '应用 stash 失败'))
  }
}

async function doDrop(id) {
  try {
    await emit('drop', { stashId: id })
  } catch (e) {
    ElMessage.error(handleError(e, '删除 stash 失败'))
  }
}
</script>

<style scoped>
.stash-item { display: flex; gap: 6px; align-items: center; padding: 4px 0; border-bottom: 1px solid var(--el-border-color-lighter); }
.msg { flex: 1; font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.meta { color: var(--el-text-color-secondary); font-size: 11px; }
</style>
