<template>
  <div v-if="op" class="operation-banner conflict-banner">
    <el-alert
      :type="alertType"
      :title="title"
      show-icon
      :closable="false"
    >
      <template #default>
        <span class="banner-actions">
          <el-button size="small" type="danger" text :loading="loading" data-testid="op-abort" @click="$emit('abort')">
            中止{{ opLabel }}
          </el-button>
          <el-button
            v-if="showSkip"
            size="small"
            text
            :loading="loading"
            data-testid="op-skip"
            @click="$emit('skip')"
          >
            跳过
          </el-button>
          <el-button
            size="small"
            type="primary"
            :disabled="conflictedCount > 0"
            :loading="loading"
            data-testid="op-continue"
            @click="$emit('continue')"
          >
            继续{{ opLabel }}
          </el-button>
          <span v-if="conflictedCount > 0" class="conflict-hint">还有 {{ conflictedCount }} 个冲突文件未解决</span>
        </span>
      </template>
    </el-alert>
  </div>
</template>

<script setup>
import { computed } from 'vue'

const props = defineProps({
  op: { type: String, default: null }, // merge | rebase | cherry-pick | revert | null
  conflictedCount: { type: Number, default: 0 },
  loading: { type: Boolean, default: false },
})
defineEmits(['abort', 'continue', 'skip'])

const TITLES = {
  merge: 'Merge 冲突',
  rebase: '变基冲突',
  'cherry-pick': 'Cherry-pick 冲突',
  revert: 'Revert 冲突',
}
const TYPES = {
  merge: 'warning',
  rebase: 'warning',
  'cherry-pick': 'error',
  revert: 'error',
}
const OP_LABEL = {
  merge: '合并',
  rebase: '变基',
  'cherry-pick': 'Cherry-pick',
  revert: 'Revert',
}

const title = computed(() => TITLES[props.op] || '')
const alertType = computed(() => TYPES[props.op] || 'warning')
const opLabel = computed(() => OP_LABEL[props.op] || '操作')
// 3.4.6: rebase 也支持 skip（git rebase --skip）
const showSkip = computed(
  () => props.op === 'cherry-pick' || props.op === 'revert' || props.op === 'rebase',
)
</script>

<style scoped>
.operation-banner {
  margin-bottom: 8px;
}
.banner-actions {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  margin-left: 8px;
}
.conflict-hint {
  margin-left: 8px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
</style>
