<template>
  <div class="commit-editor">
    <el-input
      v-model="message"
      placeholder="提交消息（必填）"
      data-testid="commit-message"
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
      <el-checkbox v-model="amend" size="small" :disabled="!canCommit" data-testid="commit-amend">修正上次提交（amend）</el-checkbox>
      <el-checkbox v-model="sign" size="small" :disabled="!canCommit" data-testid="commit-sign">
        {{ signLabel }}
      </el-checkbox>
      <el-checkbox v-model="signoff" size="small" :disabled="!canCommit">Sign-off</el-checkbox>
      <el-checkbox v-model="noVerify" size="small" :disabled="!canCommit">跳过 Git Hooks</el-checkbox>
      <el-checkbox v-model="fixup" size="small" :disabled="!canCommit" data-testid="commit-fixup">
        Fixup 到…
      </el-checkbox>
      <el-select
        v-if="fixup"
        v-model="fixupTarget"
        size="small"
        style="width: 220px"
        data-testid="commit-fixup-target"
      >
        <el-option label="HEAD（最近一次提交）" value="HEAD" />
        <el-option
          v-for="c in recentCommits"
          :key="c.hash"
          :label="`${c.short_hash || c.hash?.slice(0, 7)} ${c.subject || c.message || ''}`"
          :value="c.hash"
        />
      </el-select>
    </div>
    <div v-if="sign" class="signing-box">
      <el-input
        v-model="signingKey"
        size="small"
        clearable
        data-testid="commit-signing-key"
        placeholder="可选：本次提交覆盖 user.signingkey（不修改配置）"
      />
      <div class="signing-hint" data-testid="commit-signing-hint">
        <template v-if="signingConfig && !signingConfig.configured">
          <el-tag size="small" type="warning">未配置签名</el-tag>
          <span class="signing-text">
            git config user.signingkey &lt;key&gt;
            <template v-if="signingFormat === 'ssh'">；SSH 签名还需 git config gpg.format ssh</template>
          </span>
        </template>
        <template v-else-if="signingConfig">
          <el-tag size="small" type="success">{{ signingFormat }}</el-tag>
          <span class="signing-text">{{ signingConfig.key || '（使用默认 key）' }}</span>
        </template>
      </div>
    </div>
    <el-button
      type="primary"
      size="small"
      :disabled="!canCommit || (!amend && !fixup && !message.trim())"
      :loading="committing"
      data-testid="commit-submit"
      style="margin-top: 6px; width: 100%"
      @click="doCommit"
    >
      {{ fixup ? '创建 Fixup 提交' : (stagedCount ? `提交 ${stagedCount} 个暂存文件` : (amend ? '修正上次提交' : '提交')) }}
    </el-button>
    <div v-if="!canCommit" class="hint">
      <el-tag v-if="mergeInProgress" size="small" type="danger">Merge 进行中，请先解决冲突或中止</el-tag>
      <el-tag v-else-if="detached" size="small" type="warning">当前处于 detached HEAD，提交将不在任何分支上</el-tag>
      <el-tag v-else size="small" type="info">暂存区为空</el-tag>
    </div>
  </div>
</template>

<script setup>
import { computed, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'

const props = defineProps({
  stagedCount: { type: Number, default: 0 },
  canCommit: { type: Boolean, default: false },
  mergeInProgress: { type: Boolean, default: false },
  detached: { type: Boolean, default: false },
  // 3.4.12：签名配置（GET /signing-config）
  signingConfig: { type: Object, default: null },
  /** 3.4.3：fixup 目标候选（最近提交）。 */
  recentCommits: { type: Array, default: () => [] },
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
// 3.4.3：fixup 提交（git commit --fixup <target>），默认关闭、目标默认 HEAD
const fixup = ref(false)
const fixupTarget = ref('HEAD')
const signingKey = ref('')
const signingFormat = computed(() => props.signingConfig?.format || 'openpgp')
const signLabel = computed(() => {
  if (signingFormat.value === 'ssh') return 'SSH 签名（-S）'
  return 'GPG 签名（-S）'
})

watch(() => props.stagedCount, (n) => {
  if (n === 0) message.value = ''
})
// amend 与 fixup 互斥（fixup 也是改写历史，但目标是另一次提交）
watch(amend, (v) => { if (v) fixup.value = false })
watch(fixup, (v) => { if (v) amend.value = false })

async function doCommit() {
  if (!amend.value && !fixup.value && !message.value.trim()) {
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
      fixup: fixup.value ? (fixupTarget.value || 'HEAD') : null,
      signing_key: sign.value && signingKey.value.trim() ? signingKey.value.trim() : null,
    })
    message.value = ''
    description.value = ''
    amend.value = false
    fixup.value = false
    fixupTarget.value = 'HEAD'
  } finally {
    committing.value = false
  }
}
</script>

<style scoped>
.commit-editor { padding: 8px; }
.commit-options { margin-top: 6px; display: flex; flex-wrap: wrap; gap: 4px 10px; }
.hint { margin-top: 8px; }
.signing-box { margin-top: 6px; }
.signing-hint { margin-top: 4px; display: flex; gap: 6px; align-items: center; }
.signing-text { font-size: 12px; color: var(--el-text-color-secondary); word-break: break-all; }
</style>
