<template>
  <div class="gl-settings" data-testid="gitlab-settings">
    <h3>{{ t('gitlab.settingsTitle') }}</h3>

    <!-- 账户列表 -->
    <div class="gl-accounts">
      <div v-for="account in accounts" :key="account.id" class="gl-account-item" data-testid="gitlab-account-item">
        <el-avatar :size="28" :src="account.avatar_url || undefined">{{ account.login[0]?.toUpperCase() }}</el-avatar>
        <div class="gl-account-info">
          <div class="gl-account-name">{{ account.display_name?.() || account.name || account.login }}</div>
          <div class="gl-account-login">@{{ account.login }} · {{ account.server.host || account.server }}</div>
        </div>
        <el-tag v-if="account.id === store.defaultId" size="small" type="success">{{ t('gitlab.default') }}</el-tag>
        <el-button v-else size="small" link @click="setDefault(account.id)">{{ t('gitlab.setDefault') }}</el-button>
        <el-button size="small" link @click="refreshToken(account.id)" data-testid="gitlab-account-refresh">
          {{ t('gitlab.refreshToken') }}
        </el-button>
        <el-button size="small" link type="danger" @click="logout(account.id)" data-testid="gitlab-account-logout">
          {{ t('gitlab.logout') }}
        </el-button>
      </div>
    </div>

    <el-button type="primary" @click="loginVisible = true" data-testid="gitlab-settings-login">
      {{ t('gitlab.addAccount') }}
    </el-button>

    <GitlabLoginDialog v-model:visible="loginVisible" @success="onLoginSuccess" />
  </div>
</template>

<script setup>
import { ref, computed, onMounted } from 'vue'
import { t } from '../../i18n/index.js'
import { useGitlabStore } from '../../stores/gitlab'
import GitlabLoginDialog from '../../components/gitlab/GitlabLoginDialog.vue'

const store = useGitlabStore()
const loginVisible = ref(false)

const accounts = computed(() => store.accounts)

function setDefault(id) {
  store.setDefaultAccount(id)
}

async function refreshToken(id) {
  try {
    await store.refreshToken(id)
  } catch (err) {
    // ignore
  }
}

function logout(id) {
  store.logout(id)
}

function onLoginSuccess() {
  loginVisible.value = false
}

onMounted(() => {
  store.loadAccounts()
})
</script>

<style scoped>
.gl-settings {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.gl-accounts {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.gl-account-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 4px;
}
.gl-account-info {
  flex: 1;
}
.gl-account-name {
  font-weight: 600;
  font-size: 13px;
}
.gl-account-login {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
</style>
