<template>
  <el-dialog :model-value="modelValue" title="合并分支" width="460px" @update:model-value="$emit('update:modelValue', $event)">
    <el-form label-width="100px">
      <el-form-item label="合并来源">
        <el-select v-model="sourceBranch" size="small">
          <el-option v-for="b in branches" :key="b.name" :label="b.name" :value="b.name" :disabled="b.current" />
        </el-select>
      </el-form-item>
      <el-form-item label="合并模式">
        <el-radio-group v-model="mode">
          <el-radio value="no_ff">--no-ff（创建合并提交）</el-radio>
          <el-radio value="ff">Fast-forward</el-radio>
          <el-radio value="ff_only">--ff-only</el-radio>
          <el-radio value="squash">Squash（--squash，改动留在暂存区）</el-radio>
        </el-radio-group>
      </el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">取消</el-button>
      <el-button type="primary" :loading="merging" @click="doMerge">合并</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref } from 'vue'
import { ElMessage } from 'element-plus'

const props = defineProps({
  modelValue: Boolean,
  branches: { type: Array, default: () => [] },
})
const emit = defineEmits(['update:modelValue', 'merge'])

const sourceBranch = ref('')
const mode = ref('no_ff')
const merging = ref(false)

function doMerge() {
  if (!sourceBranch.value) {
    ElMessage.warning('请选择要合并的分支')
    return
  }
  merging.value = true
  try {
    // emit 是同步的，不会返回 Promise；关闭对话框由父组件 handleMerge 成功回调控制
    emit('merge', { branch: sourceBranch.value, mode: mode.value })
  } finally {
    merging.value = false
  }
}
</script>
