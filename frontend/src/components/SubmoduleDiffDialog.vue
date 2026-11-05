<template>
  <el-dialog
    :model-value="modelValue"
    title="子模块 Diff"
    width="720px"
    top="10vh"
    data-testid="submodule-diff-dialog"
    @update:model-value="$emit('update:modelValue', $event)"
    @opened="load"
  >
    <div class="sd-body">
      <div class="sd-path">{{ path }}</div>
      <el-alert
        v-if="!loading && data && data.is_gitlink === false"
        type="info"
        :closable="false"
        show-icon
        title="该路径不是子模块（gitlink）"
      />
      <el-alert
        v-else-if="!loading && data && data.initialized === false"
        type="warning"
        :closable="false"
        show-icon
        data-testid="submodule-uninitialized"
        :title="data.message || '子模块未初始化：请先 git submodule update --init'"
      />
      <template v-else-if="data && data.is_gitlink">
        <div class="sd-range">
          <span class="sd-label">旧</span>
          <code>{{ (data.old_commit || '（无）').slice(0, 12) }}</code>
          <span class="sd-arrow">→</span>
          <span class="sd-label">新</span>
          <code>{{ (data.new_commit || '（无）').slice(0, 12) }}</code>
          <el-tag size="small" type="info">{{ data.commits?.length || 0 }} 个提交</el-tag>
        </div>
        <el-table :data="data.commits || []" size="small" height="320" data-testid="submodule-commits">
          <el-table-column prop="short_hash" label="提交" width="90" />
          <el-table-column prop="subject" label="说明" min-width="300" show-overflow-tooltip />
          <el-table-column prop="author" label="作者" width="140" show-overflow-tooltip />
          <el-table-column prop="relative_date" label="时间" width="120" />
        </el-table>
        <el-empty v-if="!(data.commits || []).length" description="两个 gitlink commit 之间没有提交" :image-size="40" />
      </template>
      <el-skeleton v-if="loading" :rows="4" animated />
      <el-alert v-if="error" type="error" :closable="false" show-icon :title="error" />
    </div>
    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">关闭</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref } from 'vue'
import { submoduleDiff } from '../api'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  path: { type: String, default: '' },
  from: { type: String, default: '' },
  to: { type: String, default: '' },
  repoId: { type: String, default: '' },
})
defineEmits(['update:modelValue'])

const loading = ref(false)
const error = ref('')
const data = ref(null)

async function load() {
  if (!props.path || !props.repoId) return
  loading.value = true
  error.value = ''
  try {
    data.value = await submoduleDiff(props.repoId, props.path, props.from, props.to)
  } catch (e) {
    error.value = e?.response?.data?.error?.message || '读取子模块 Diff 失败'
    data.value = null
  } finally {
    loading.value = false
  }
}
</script>

<style scoped>
.sd-body { display: flex; flex-direction: column; gap: 8px; }
.sd-path { font-family: monospace; font-size: 12px; color: var(--el-text-color-secondary); }
.sd-range { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
.sd-label { font-size: 12px; color: var(--el-text-color-secondary); }
.sd-arrow { color: var(--el-text-color-secondary); }
</style>