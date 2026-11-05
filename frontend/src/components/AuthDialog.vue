<template>
  <el-dialog
    :model-value="modelValue"
    title="需要认证"
    width="460px"
    data-testid="auth-dialog"
    @update:model-value="$emit('update:modelValue', $event)"
    @opened="focusFirst"
  >
    <div class="auth-box">
      <el-alert
        type="warning"
        :closable="false"
        show-icon
        :title="`远程仓库 ${challenge?.host || ''} 拒绝了当前凭证`"
      />
      <div class="auth-row">
        <span class="auth-label">Host</span>
        <el-input :model-value="challenge?.host || ''" size="small" readonly data-testid="auth-host" />
      </div>
      <template v-if="kind === 'http-basic'">
        <div class="auth-row">
          <span class="auth-label">用户名</span>
          <el-input ref="firstRef" v-model="username" size="small" data-testid="auth-username" placeholder="用户名 / token 账号" />
        </div>
        <div class="auth-row">
          <span class="auth-label">密码/令牌</span>
          <el-input v-model="password" size="small" type="password" show-password data-testid="auth-password" placeholder="密码或个人访问令牌" @keyup.enter="submit" />
        </div>
        <div class="auth-hint">凭证保存到系统 keychain（Heimdall 凭证库），不会回显。</div>
      </template>
      <template v-else>
        <div class="auth-row">
          <span class="auth-label">Key</span>
          <el-input :model-value="challenge?.key_path || '（未识别到 SSH key 路径）'" size="small" readonly data-testid="auth-key-path" />
        </div>
        <div class="auth-row">
          <span class="auth-label">Passphrase</span>
          <el-input ref="firstRef" v-model="passphrase" size="small" type="password" show-password data-testid="auth-passphrase" @keyup.enter="submit" />
        </div>
        <div class="auth-hint">passphrase 保存到系统 keychain，后续 push/fetch 自动通过 SSH_ASKPASS 使用。</div>
      </template>
    </div>
    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">取消</el-button>
      <el-button type="primary" :loading="submitting" data-testid="auth-submit" @click="submit">保存并重试</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { computed, nextTick, ref } from 'vue'
import { ElMessage } from 'element-plus'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  challenge: { type: Object, default: null },
  submitting: { type: Boolean, default: false },
})
const emit = defineEmits(['update:modelValue', 'submit'])

const username = ref('')
const password = ref('')
const passphrase = ref('')
const firstRef = ref(null)
const kind = computed(() => props.challenge?.kind || 'http-basic')

function focusFirst() {
  nextTick(() => {
    const el = firstRef.value?.$el?.querySelector?.('input') || firstRef.value?.$el
    el?.focus?.()
  })
}

function submit() {
  if (kind.value === 'http-basic') {
    if (!username.value.trim() || !password.value) {
      ElMessage.warning('请输入用户名与密码/令牌')
      return
    }
    emit('submit', { kind: 'http-basic', username: username.value.trim(), password: password.value })
  } else {
    if (!passphrase.value) {
      ElMessage.warning('请输入 SSH key passphrase')
      return
    }
    emit('submit', {
      kind: 'ssh-passphrase',
      key_path: props.challenge?.key_path || '',
      passphrase: passphrase.value,
    })
  }
}
</script>

<style scoped>
.auth-box { display: flex; flex-direction: column; gap: 10px; }
.auth-row { display: flex; align-items: center; gap: 10px; }
.auth-label { width: 90px; font-size: 12px; color: var(--el-text-color-secondary); flex-shrink: 0; }
.auth-hint { font-size: 12px; color: var(--el-text-color-secondary); }
</style>