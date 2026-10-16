<template>
  <div class="main-area-header">
    <div class="left">
      <span v-if="path" class="path">{{ path }}</span>
      <el-tag v-if="modeChip" size="small" :type="modeTagType">{{ modeChip }}</el-tag>
      <el-tag v-if="count" size="small" type="info">{{ count }}</el-tag>
    </div>
    <div class="right">
      <slot name="actions" />
      <el-button v-if="blameable && view === 'diff'" size="small" text @click="$emit('blame')">Blame</el-button>
      <el-button v-if="view === 'blame'" size="small" text @click="$emit('back-diff')">返回 Diff</el-button>
      <el-button v-if="closable" size="small" text @click="$emit('close')">
        <el-icon><Close /></el-icon>
      </el-button>
    </div>
  </div>
</template>

<script setup>
import { computed } from 'vue'
import { Close } from '@element-plus/icons-vue'

const props = defineProps({
  path: { type: String, default: '' },
  mode: { type: String, default: '' }, // unstaged | staged | conflict | graph | blame
  count: { type: String, default: '' },
  blameable: { type: Boolean, default: false },
  view: { type: String, default: 'diff' },
  closable: { type: Boolean, default: true },
})
defineEmits(['blame', 'back-diff', 'close'])

const modeChip = computed(() => {
  const map = { unstaged: '未暂存', staged: '已暂存', untracked: '未跟踪', conflict: '冲突', graph: '日志图', blame: 'Blame' }
  return map[props.mode] || ''
})
const modeTagType = computed(() => {
  const map = { unstaged: 'warning', staged: 'success', untracked: 'info', conflict: 'danger', graph: 'primary', blame: 'info' }
  return map[props.mode] || 'info'
})
</script>

<style scoped>
.main-area-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  height: 40px;
  padding: 0 12px;
  border-bottom: 1px solid var(--el-border-color-lighter);
  background: var(--el-fill-color-light);
  gap: 8px;
  flex-shrink: 0;
}
.left { display: flex; align-items: center; gap: 8px; min-width: 0; }
.right { display: flex; align-items: center; gap: 6px; flex-shrink: 0; }
.path { font-family: monospace; font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
