<template>
  <el-dialog
    :model-value="modelValue"
    :title="t('github.login')"
    width="520px"
    data-testid="github-login-dialog"
    @update:model-value="close"
    @closed="stopPolling"
  >
    <el-tabs v-model="mode">
      <el-tab-pane :label="t('github.loginToken')" name="token">
        <el-form label-width="120px">
          <el-form-item :label="t('github.server')">
            <el-input
              v-model="server"
              :placeholder="t('github.serverPlaceholder')"
              data-testid="github-server-input"
            />
          </el-form-item>
          <el-form-item :label="t('github.token')" required>
            <el-input
              v-model="token"
              type="password"
              show-password
              :placeholder="t('github.tokenPlaceholder')"
              data-testid="github-token-input"
            />
            <div class="gh-hint">{{ t('github.tokenHelp') }}</div>
            <el-button link type="primary" size="small" data-testid="github-generate-token" @click="openTokenPage">
              {{ t('github.generateToken') }}
            </el-button>
          </el-form-item>
          <el-form-item :label="t('github.loginName')">
            <el-input v-model="login" placeholder="octocat" data-testid="github-login-name" />
          </el-form-item>
        </el-form>
      </el-tab-pane>
      <el-tab-pane :label="t('github.loginOAuth')" name="oauth">
        <el-alert v-if="!oauthAvailable" type="info" :closable="false" :title="t('github.oauthUnavailable')" />
        <template v-else>
          <el-button :loading="oauthStarting" data-testid="github-oauth-start" @click="startOAuth">
            {{ t('github.loginOAuth') }}
          </el-button>
          <div v-if="oauthCode" class="gh-oauth" data-testid="github-oauth-code">
            <p>{{ t('github.oauthWaiting', { code: oauthCode }) }}</p>
            <el-button link type="primary" @click="openVerification">
              {{ t('github.oauthOpen') }}
            </el-button>
          </div>
        </template>
      </el-tab-pane>
    </el-tabs>
    <template #footer>
      <el-button @click="close(false)">{{ t('common.cancel') }}</el-button>
      <el-button
        v-if="mode === 'token'"
        type="primary"
        :loading="submitting"
        data-testid="github-login-submit"
        @click="submitToken"
      >
        {{ t('github.login') }}
      </el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { t } from '../../i18n/index.js'
import { handleError } from '../../api'
import { useGithubStore } from '../../stores/github'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  defaultServer: { type: String, default: '' },
})
const emit = defineEmits(['update:modelValue', 'done'])

const store = useGithubStore()
// W-02：OAuth 可用性来自后端账户接口（`oauth_available`），此前引用了未定义变量，
// 导致 OAuth 分支永远不渲染。这里显式从 store 取，并在打开时刷新账户信息。
const oauthAvailable = computed(() => store.oauthAvailable)
const mode = ref('token')
const server = ref('')
const token = ref('')
const login = ref('')
const submitting = ref(false)
const oauthStarting = ref(false)
const oauthCode = ref('')
const oauthDeviceCode = ref('')
const oauthVerification = ref('')
const pollTimer = ref(null)

watch(
  () => props.modelValue,
  (visible) => {
    if (visible) {
      server.value = props.defaultServer || 'github.com'
      token.value = ''
      login.value = ''
      oauthCode.value = ''
      oauthDeviceCode.value = ''
      // 刷新账户信息以取得 oauth_available（OAuth 分支是否展示）。
      void store.loadAccounts().catch(() => {})
    } else {
      stopPolling()
    }
  },
)

function close(value) {
  emit('update:modelValue', value === true)
}

async function submitToken() {
  if (!token.value.trim()) {
    ElMessage.warning(t('github.tokenRequired'))
    return
  }
  submitting.value = true
  try {
    const account = await store.loginWithToken(server.value, token.value.trim(), login.value.trim())
    ElMessage.success(t('github.loginSuccess', { login: account.login }))
    emit('done', account)
    close(false)
  } catch (e) {
    ElMessage.error(handleError(e, t('github.loginFailed')))
  } finally {
    submitting.value = false
  }
}

async function startOAuth() {
  oauthStarting.value = true
  try {
    const info = await store.startOAuth(server.value)
    oauthCode.value = info.user_code || ''
    oauthDeviceCode.value = info.device_code || ''
    oauthVerification.value = info.verification_uri || 'https://github.com/login/device'
    schedulePoll(info.interval || 5)
  } catch (e) {
    ElMessage.error(handleError(e, t('github.loginFailed')))
  } finally {
    oauthStarting.value = false
  }
}

function openVerification() {
  if (oauthVerification.value) window.open(oauthVerification.value, '_blank', 'noopener')
}

/** 跳转 GitHub/GHE 的 Token 创建页（带建议 scopes）。 */
function openTokenPage() {
  const host = String(server.value || 'github.com')
    .replace(/^https?:\/\//, '')
    .split('/')[0]
  const base = host.includes('.') ? host : 'github.com'
  window.open(
    `https://${base}/settings/tokens/new?scopes=repo,read:user&description=Heimdall`,
    '_blank',
    'noopener',
  )
}

function schedulePoll(intervalSecs) {
  stopPolling()
  pollTimer.value = setTimeout(() => pollOnce(intervalSecs), Math.max(1, intervalSecs) * 1000)
}

async function pollOnce(intervalSecs) {
  if (!oauthDeviceCode.value) return
  try {
    const result = await store.pollOAuth(server.value, oauthDeviceCode.value, intervalSecs)
    if (result.status === 'authorized') {
      ElMessage.success(t('github.loginSuccess', { login: result.account.login }))
      emit('done', result.account)
      close(false)
      return
    }
    if (result.status === 'expired') {
      ElMessage.warning(t('github.oauthExpired'))
      oauthCode.value = ''
      return
    }
    if (result.status === 'denied') {
      ElMessage.warning(t('github.oauthDenied'))
      oauthCode.value = ''
      return
    }
    schedulePoll(result.interval_secs || intervalSecs)
  } catch (e) {
    ElMessage.error(handleError(e, t('github.loginFailed')))
  }
}

function stopPolling() {
  if (pollTimer.value) {
    clearTimeout(pollTimer.value)
    pollTimer.value = null
  }
}

onBeforeUnmount(stopPolling)
</script>

<style scoped>
.gh-hint {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  line-height: 1.5;
  margin-top: 4px;
}
.gh-oauth {
  margin-top: 12px;
  font-size: 13px;
}
</style>