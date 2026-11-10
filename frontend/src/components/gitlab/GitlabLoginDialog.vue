<template>
  <el-dialog
    :model-value="visible"
    :title="t('gitlab.loginTitle')"
    width="500px"
    @update:model-value="$emit('update:visible', $event)"
  >
    <el-tabs v-model="activeTab" data-testid="gitlab-login-tabs">
      <el-tab-pane label="Token" name="token" data-testid="gitlab-login-token-tab">
        <el-form label-width="100px" @submit.prevent="loginToken">
          <el-form-item :label="t('gitlab.server')">
            <el-input v-model="server" :placeholder="t('gitlab.serverPlaceholder')" data-testid="gitlab-login-server" />
          </el-form-item>
          <el-form-item :label="t('gitlab.token')">
            <el-input
              v-model="token"
              type="password"
              show-password
              :placeholder="t('gitlab.tokenPlaceholder')"
              data-testid="gitlab-login-token"
            />
          </el-form-item>
          <el-form-item :label="t('gitlab.loginName')">
            <el-input v-model="login" :placeholder="t('gitlab.loginNamePlaceholder')" data-testid="gitlab-login-username" />
          </el-form-item>
          <el-form-item>
            <el-button type="primary" :loading="loading" @click="loginToken" data-testid="gitlab-login-submit">
              {{ t('gitlab.login') }}
            </el-button>
          </el-form-item>
        </el-form>
      </el-tab-pane>

      <el-tab-pane v-if="oauthAvailable" label="OAuth" name="oauth" data-testid="gitlab-login-oauth-tab">
        <div class="gl-oauth">
          <p>{{ t('gitlab.oauthHint') }}</p>
          <el-button type="primary" :loading="oauthLoading" @click="startOAuth" data-testid="gitlab-oauth-start">
            {{ t('gitlab.oauthStart') }}
          </el-button>
          <div v-if="oauthUrl" class="gl-oauth-url" data-testid="gitlab-oauth-url">
            <p>{{ t('gitlab.oauthUrlLabel') }}</p>
            <el-input :model-value="oauthUrl" readonly>
              <template #append>
                <el-button @click="copyUrl">{{ t('gitlab.copy') }}</el-button>
              </template>
            </el-input>
          </div>
        </div>
      </el-tab-pane>
    </el-tabs>
    <el-alert v-if="error" :title="error" type="error" :closable="false" show-icon />
  </el-dialog>
</template>

<script setup>
import { ref, computed, watch } from 'vue'
import { t } from '../../i18n/index.js'
import { useGitlabStore } from '../../stores/gitlab'

const props = defineProps({
  visible: Boolean,
})
const emit = defineEmits(['update:visible', 'success'])

const store = useGitlabStore()

const activeTab = ref('token')
const server = ref('gitlab.com')
const token = ref('')
const login = ref('')
const loading = ref(false)
const error = ref('')

const oauthAvailable = computed(() => store.oauthAvailable)
const oauthLoading = ref(false)
const oauthUrl = ref('')

async function loginToken() {
  error.value = ''
  if (!token.value.trim()) {
    error.value = t('gitlab.tokenRequired')
    return
  }
  loading.value = true
  try {
    const result = await store.loginWithToken(server.value, token.value, login.value)
    emit('success', result)
    token.value = ''
  } catch (err) {
    error.value = err?.message || String(err)
  } finally {
    loading.value = false
  }
}

async function startOAuth() {
  error.value = ''
  oauthLoading.value = true
  try {
    const data = await store.startOAuth(server.value)
    oauthUrl.value = data.authorize_url
    window.open(data.authorize_url, '_blank')
  } catch (err) {
    error.value = err?.message || String(err)
  } finally {
    oauthLoading.value = false
  }
}

function copyUrl() {
  if (oauthUrl.value) {
    navigator.clipboard.writeText(oauthUrl.value)
  }
}

watch(
  () => props.visible,
  (v) => {
    if (v) {
      store.loadAccounts()
    }
  },
)
</script>

<style scoped>
.gl-oauth {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.gl-oauth-url {
  margin-top: 8px;
}
</style>
