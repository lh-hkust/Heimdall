<template>
  <el-dialog :model-value="modelValue" title="Reset 提交" width="520px" @update:model-value="$emit('update:modelValue', $event)">
    <el-alert type="warning" :closable="false" show-icon style="margin-bottom: 12px;">
      Reset 是破坏性操作，会移动当前分支指针。请谨慎操作。
    </el-alert>
    <el-form label-width="100px">
      <el-form-item label="目标 ref">
        <el-input v-model="resetRef" size="small" placeholder="HEAD~1" />
        <div class="hint">支持 HEAD~1、HEAD~2、提交哈希或分支名</div>
        <div class="quick-chips">
          <el-tag v-for="r in quickRefs" :key="r" size="small" class="chip" @click="resetRef = r">{{ r }}</el-tag>
        </div>
      </el-form-item>
      <el-form-item label="Reset 模式">
        <el-radio-group v-model="mode">
          <el-radio value="soft">--soft（保留暂存区与工作区）</el-radio>
          <el-radio value="mixed">--mixed（保留工作区，重置暂存区）</el-radio>
          <el-radio value="hard">--hard（丢弃工作区与暂存区变更，不可恢复）</el-radio>
        </el-radio-group>
      </el-form-item>
      <template v-if="mode === 'hard'">
        <el-form-item label=" ">
          <el-alert type="error" :closable="false" show-icon title="将移动分支指针并丢弃工作区与暂存区全部已跟踪变更，此操作不可恢复。" />
        </el-form-item>
        <el-form-item label=" ">
          <el-checkbox v-model="hardConfirmed">我已知晓此操作不可恢复</el-checkbox>
        </el-form-item>
      </template>
    </el-form>
    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">取消</el-button>
      <el-button
        type="danger"
        :loading="resetting"
        :disabled="mode === 'hard' && !hardConfirmed"
        @click="doReset"
      >
{{ mode === 'hard' ? '确认 Reset --hard' : '确认 Reset' }}
</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref, watch } from 'vue'
import { ElMessage } from 'element-plus'

const props = defineProps({
  modelValue: Boolean,
})
const emit = defineEmits(['update:modelValue', 'reset'])

const resetRef = ref('HEAD~1')
const mode = ref('soft')
const resetting = ref(false)
const hardConfirmed = ref(false)
const quickRefs = ['HEAD~1', 'HEAD~2', 'HEAD~3']

// 每次打开对话框时重置默认值
watch(() => props.modelValue, (v) => {
  if (v) {
    resetRef.value = 'HEAD~1'
    mode.value = 'soft'
    resetting.value = false
    hardConfirmed.value = false
  }
})

function doReset() {
  if (!resetRef.value) {
    ElMessage.warning('请填写目标 ref')
    return
  }
  if (mode.value === 'hard' && !hardConfirmed.value) {
    ElMessage.warning('请先勾选"我已知晓此操作不可恢复"')
    return
  }
  resetting.value = true
  try {
    emit('reset', { mode: mode.value, ref: resetRef.value })
  } finally {
    resetting.value = false
  }
}
</script>

<style scoped>
.hint { font-size: 12px; color: var(--el-text-color-secondary); margin-top: 4px; }
.quick-chips { margin-top: 6px; display: flex; gap: 4px; }
.chip { cursor: pointer; }
</style>
