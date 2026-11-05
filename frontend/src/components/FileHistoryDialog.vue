<template>
  <el-dialog
    :model-value="modelValue"
    title="文件历史"
    width="780px"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <div class="fh-path">{{ path }}</div>
    <el-table
      v-if="entries.length"
      :data="entries"
      size="small"
      height="420"
      data-testid="file-history-table"
      @row-dblclick="(row) => $emit('open-diff', row)"
    >
      <el-table-column prop="short_hash" label="Commit" width="90" />
      <el-table-column prop="change_type" label="类型" width="70" />
      <el-table-column prop="author" label="作者" width="140" />
      <el-table-column prop="date" label="时间" width="140" />
      <el-table-column prop="message" label="消息" min-width="240" show-overflow-tooltip />
      <el-table-column label="" width="90">
        <template #default="{ row }">
          <el-button size="small" text @click="$emit('open-diff', row)">查看 Diff</el-button>
        </template>
      </el-table-column>
    </el-table>
    <el-empty v-else description="该文件没有提交历史" :image-size="60" />
    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">关闭</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
defineProps({
  modelValue: { type: Boolean, default: false },
  path: { type: String, default: '' },
  entries: { type: Array, default: () => [] },
})
defineEmits(['update:modelValue', 'open-diff'])
</script>

<style scoped>
.fh-path {
  font-family: monospace;
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-bottom: 8px;
  word-break: break-all;
}
</style>