<template>
  <div class="commit-editor">
    <el-input
      v-model="message"
      placeholder="提交消息（必填）"
      size="small"
      :disabled="!canCommit"
    />
    <el-input
      v-model="description"
      type="textarea"
      :rows="2"
      placeholder="详细描述（可选）"
      size="small"
      :disabled="!canCommit"
      style="margin-top: 4px"
    />
    <div class="commit-options">
      <el-checkbox v-model="amend" size="small" :disabled="!canCommit">修正上次提交（amend）</el-checkbox>
      <el-checkbox v-model="sign" size="small" :disabled="!canCommit">GPG 签名（-S）</el-checkbox>
      <el-checkbox v-model="signoff" size="small" :disabled="!canCommit">Sign-off</el-checkbox>
      <el-checkbox v-model="noVerify" size="small" :disabled="!canCommit">跳过 Git Hooks</el-checkbox>
    </div>
    <el-button
      type="primary"
      size="small"
      :disabled="!canCommit || (!amend && !message.trim())"
      :loading="committing"
      style="margin-top: 6px; width: 100%"
      @click="doCommit"
    >
      {{ stagedCount ? `提交 ${stagedCount} 个暂存文件` : (amend ? '修正上次提交' : '提交') }}
    </el-button>
    <div v-if="!canCommit" class="hint">
      <el-tag v-if="mergeInProgress" size="small" type="danger">Merge 进行中，请先解决冲突或中止</el-tag>
      <el-tag v-else-if="detached" size="small" type="warning">当前处于 detached HEAD，提交将不在任何分支上</el-tag>
      <el-tag v-else size="small" type="info">暂存区为空</el-tag>
    </div>
  </div>
</template>

<script setup>
import { ref, watch } from 'vue'
import { ElMessage } from 'element-plus'

const props = defineProps({
  stagedCount: { type: Number, default: 0 },
  canCommit: { type: Boolean, default: false },
  mergeInProgress: { type: Boolean, default: false },
  detached: { type: Boolean, default: false },
})
const emit = defineEmits(['commit'])

const message = ref('')
const description = ref('')
const committing = ref(false)
// 3.4.3: amend / sign / signoff / skip hooks
const amend = ref(false)
const sign = ref(false)
const signoff = ref(false)
const noVerify = ref(false)

watch(() => props.stagedCount, (n) => {
  if (n === 0) message.value = ''
})

async function doCommit() {
  if (!amend.value && !message.value.trim()) {
    ElMessage.warning('提交消息不能为空')
    return
  }
  committing.value = true
  try {
    await emit('commit', {
      message: message.value.trim(),
      description: description.value,
      amend: amend.value,
      sign: sign.value,
      signoff: signoff.value,
      no_verify: noVerify.value,
    })
    message.value = ''
    description.value = ''
    amend.value = false
  } finally {
    committing.value = false
  }
}
</script>

<style scoped>
.commit-editor { padding: 8px; }
.commit-options { margin-top: 6px; display: flex; flex-wrap: wrap; gap: 4px 10px; }
.hint { margin-top: 8px; }
</style>
