<template>
  <el-drawer
    :model-value="modelValue"
    :title="commit?.short_hash || '提交详情'"
    size="480px"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <template v-if="commit">
      <div class="commit-detail">
        <div class="detail-section">
          <div class="detail-row">
            <span class="label">提交哈希</span>
            <span class="value hash">{{ commit.hash }}</span>
          </div>
          <div class="detail-row">
            <span class="label">作者</span>
            <span class="value">{{ commit.author }}</span>
          </div>
          <div class="detail-row">
            <span class="label">时间</span>
            <span class="value">{{ commit.relative_date }}</span>
          </div>
          <div class="detail-row">
            <span class="label">父提交</span>
            <span class="value">{{ (commit.parents || []).join(', ') || '（无）' }}</span>
          </div>
          <div v-if="isMerge" class="detail-row">
            <span class="label">类型</span>
            <el-tag size="small" type="warning">合并提交</el-tag>
          </div>
        </div>

        <el-divider />

        <div class="message-section">
          <div class="section-title">提交信息</div>
          <pre class="message-body">{{ commit.message }}</pre>
        </div>

        <el-divider />

        <div class="actions-section">
          <el-tooltip
            :disabled="!busy && !isMerge"
            :content="isMerge ? '合并提交不支持 Cherry-pick' : '有操作进行中'"
            placement="top"
          >
            <span style="display: inline-block;">
              <el-button
                size="small"
                type="primary"
                :disabled="busy || isMerge"
                @click="$emit('cherry-pick', commit)"
              >Cherry-pick</el-button>
            </span>
          </el-tooltip>
          <el-tooltip
            :disabled="!busy && !isMerge"
            :content="isMerge ? '合并提交不支持 Revert' : '有操作进行中'"
            placement="top"
          >
            <span style="display: inline-block;">
              <el-button
                size="small"
                :disabled="busy || isMerge"
                @click="$emit('revert', commit)"
              >Revert</el-button>
            </span>
          </el-tooltip>
        </div>
      </div>
    </template>
  </el-drawer>
</template>

<script setup>
import { computed } from 'vue'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  commit: { type: Object, default: null },
  busy: { type: Boolean, default: false },
})
defineEmits(['update:modelValue', 'cherry-pick', 'revert'])

const isMerge = computed(() => (props.commit?.parents?.length || 0) > 1)
</script>

<style scoped>
.commit-detail { padding: 0 4px; }
.detail-section { display: flex; flex-direction: column; gap: 12px; }
.detail-row { display: flex; align-items: center; gap: 12px; }
.label { width: 80px; flex-shrink: 0; color: var(--el-text-color-secondary); font-size: 13px; }
.value { flex: 1; word-break: break-all; font-size: 13px; }
.value.hash { font-family: 'Cascadia Mono', Consolas, monospace; color: var(--el-color-primary); }
.message-section { display: flex; flex-direction: column; gap: 8px; }
.section-title { font-size: 13px; color: var(--el-text-color-secondary); }
.message-body {
  margin: 0;
  padding: 12px;
  background: var(--el-fill-color-light);
  border-radius: 4px;
  font-family: 'Cascadia Mono', Consolas, monospace;
  font-size: 13px;
  white-space: pre-wrap;
  word-break: break-word;
  max-height: 240px;
  overflow-y: auto;
}
.actions-section { display: flex; gap: 12px; }
</style>
