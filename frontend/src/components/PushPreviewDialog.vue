<template>
  <el-dialog
    :model-value="modelValue"
    title="推送预检"
    width="680px"
    top="8vh"
    data-testid="push-preview-dialog"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <div v-if="preview" class="pp-body">
      <div class="pp-summary">
        <el-tag type="info">领先 {{ preview.ahead_count }} 个提交</el-tag>
        <el-tag v-if="preview.remote_branch_exists" type="success">远程分支已存在</el-tag>
        <el-tag v-else type="warning">远程尚无该分支（首次推送）</el-tag>
        <el-tag v-if="preview.large_files?.length" type="danger">
          {{ preview.large_files.length }} 个大文件
        </el-tag>
      </div>

      <el-alert
        v-if="preview.protected_branch"
        type="warning"
        show-icon
        :closable="false"
        data-testid="push-preview-protected"
        :title="`分支 ${branch} 受保护：推送前请确认目标与影响范围`"
      />

      <div class="pp-section-title">待推送提交（最多展示 50 条）</div>
      <el-table :data="preview.ahead_commits || []" size="small" height="220" data-testid="push-preview-commits">
        <el-table-column prop="short_hash" label="提交" width="90" />
        <el-table-column prop="subject" label="说明" min-width="240" show-overflow-tooltip />
        <el-table-column prop="author" label="作者" width="120" show-overflow-tooltip />
        <el-table-column prop="relative_date" label="时间" width="110" />
      </el-table>
      <el-empty v-if="!preview.ahead_count" description="没有待推送提交" :image-size="40" />

      <template v-if="preview.large_files?.length">
        <div class="pp-section-title">大文件（&gt; 50MB，可能被服务端拒绝）</div>
        <el-table :data="preview.large_files" size="small" height="140" data-testid="push-preview-large-files">
          <el-table-column prop="path" label="路径" min-width="300" show-overflow-tooltip />
          <el-table-column label="大小" width="120">
            <template #default="{ row }">{{ formatSize(row.size) }}</template>
          </el-table-column>
        </el-table>
      </template>

      <div class="pp-actions">
        <el-checkbox v-model="forceLease" :disabled="!preview.force_allowed" data-testid="push-preview-force">
          安全强制推送（--force-with-lease）
        </el-checkbox>
        <el-checkbox
          v-if="preview.protected_branch"
          v-model="confirmProtected"
          data-testid="push-preview-confirm-protected"
        >
          我确认向受保护分支 {{ branch }} 推送
        </el-checkbox>
      </div>
      <div v-if="preview.large_files?.length" class="pp-hint">
        大文件可能被远程拒绝；建议先使用 Git LFS 或从提交中移除。
      </div>
    </div>
    <el-empty v-else description="正在生成推送预检..." :image-size="40" />

    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">取消</el-button>
      <el-button
        type="primary"
        :loading="pushing"
        :disabled="preview?.protected_branch && !confirmProtected"
        data-testid="push-preview-confirm"
        @click="confirm"
      >
        执行推送
      </el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref, watch } from 'vue'
import { ElMessage } from 'element-plus'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  preview: { type: Object, default: null },
  branch: { type: String, default: '' },
  pushing: { type: Boolean, default: false },
})
const emit = defineEmits(['update:modelValue', 'confirm'])

const forceLease = ref(false)
const confirmProtected = ref(false)

watch(() => props.modelValue, (v) => {
  if (v) {
    forceLease.value = false
    confirmProtected.value = false
  }
})

function formatSize(bytes) {
  if (!bytes) return '0 B'
  const mb = bytes / (1024 * 1024)
  return `${mb.toFixed(1)} MB`
}

function confirm() {
  if (props.preview?.protected_branch && !confirmProtected.value) {
    ElMessage.warning('受保护分支需要显式确认')
    return
  }
  emit('confirm', {
    force_with_lease: forceLease.value,
    confirm_force: confirmProtected.value,
  })
}
</script>

<style scoped>
.pp-body { display: flex; flex-direction: column; gap: 8px; }
.pp-summary { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
.pp-section-title { font-size: 12px; color: var(--el-text-color-secondary); margin-top: 6px; }
.pp-actions { display: flex; gap: 16px; align-items: center; flex-wrap: wrap; margin-top: 6px; }
.pp-hint { font-size: 12px; color: var(--el-text-color-secondary); }
</style>