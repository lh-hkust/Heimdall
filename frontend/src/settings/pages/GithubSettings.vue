<template>
  <div class="gh-settings" data-testid="github-settings">
    <div class="gh-section-head">
      <h3>{{ t('github.accounts') }}</h3>
      <el-button type="primary" size="small" data-testid="github-settings-login" @click="loginVisible = true">
        {{ t('github.login') }}
      </el-button>
    </div>
    <el-table :data="accounts" v-loading="loading" style="width: 100%" data-testid="github-accounts-table">
      <el-table-column prop="login" :label="t('github.accounts')" min-width="160">
        <template #default="{ row }">
          <span>{{ row.login }}</span>
          <el-tag v-if="row.id === defaultId" size="small" type="success" style="margin-left: 8px">
            {{ t('github.defaultBadge') }}
          </el-tag>
          <el-tag v-if="row.can_write === false" size="small" type="warning" style="margin-left: 8px">
            {{ t('github.readOnly') }}
          </el-tag>
        </template>
      </el-table-column>
      <el-table-column prop="server" :label="t('github.server')" min-width="160" />
      <el-table-column prop="name" :label="t('github.loginName')" min-width="140">
        <template #default="{ row }">{{ row.name || '-' }}</template>
      </el-table-column>
      <el-table-column :label="t('github.actions')" width="260">
        <template #default="{ row }">
          <el-button
            size="small"
            text
            type="primary"
            :data-testid="`github-check-${row.login}`"
            @click="check(row)"
          >
            {{ t('github.check') }}
          </el-button>
          <el-button
            size="small"
            text
            type="primary"
            :disabled="row.id === defaultId"
            :data-testid="`github-default-${row.login}`"
            @click="setDefault(row.id)"
          >
            {{ t('github.setDefault') }}
          </el-button>
          <el-button
            size="small"
            text
            type="danger"
            :data-testid="`github-logout-${row.login}`"
            @click="logout(row)"
          >
            {{ t('github.logout') }}
          </el-button>
        </template>
      </el-table-column>
      <template #empty>
        <span>{{ t('github.accountsEmpty') }}</span>
      </template>
    </el-table>
    <p class="gh-hint">{{ t('github.tokenHelp') }}</p>

    <GithubLoginDialog v-model="loginVisible" @done="load" />
  </div>
</template>

<script setup>
import { onMounted, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { t } from '../../i18n/index.js'
import { handleError, githubCheckAccount, githubAccountRateLimit, githubAccountMeta } from '../../api'
import { useGithubStore } from '../../stores/github'
import GithubLoginDialog from '../../components/github/GithubLoginDialog.vue'

const store = useGithubStore()
const accounts = ref([])
const defaultId = ref(null)
const loading = ref(false)
const loginVisible = ref(false)

async function load() {
  loading.value = true
  try {
    await store.loadAccounts()
    accounts.value = store.accounts
    defaultId.value = store.defaultId
  } catch (e) {
    ElMessage.error(handleError(e, t('github.loadFailed')))
  } finally {
    loading.value = false
  }
}

async function setDefault(accountId) {
  try {
    await store.setDefault(accountId)
    defaultId.value = store.defaultId
    ElMessage.success(t('github.bindingSaved'))
  } catch (e) {
    ElMessage.error(handleError(e, t('github.bindingFailed')))
  }
}

/** 「测试连接」：校验令牌 + 查询剩余额度（W-21：接线 check / rate-limit 端点）。 */
async function check(row) {
  try {
    const isEnterprise = row.server && row.server !== 'github.com'
    const [info, rate, meta] = await Promise.all([
      githubCheckAccount(row.id),
      githubAccountRateLimit(row.id),
      isEnterprise ? githubAccountMeta(row.id).catch(() => null) : Promise.resolve(null),
    ])
    ElMessage.success(
      t('github.checkResult', {
        login: info.login,
        remaining: rate.remaining,
        limit: rate.limit,
      }),
    )
    if (info.missing_scopes?.length) {
      ElMessage.warning(
        t('github.missingScopes', { scopes: info.missing_scopes.join(', ') }),
      )
    }
    if (meta?.installed_version) {
      ElMessage.info(t('github.enterpriseVersion', { version: meta.installed_version }))
    }
  } catch (e) {
    ElMessage.error(handleError(e, t('github.checkFailed')))
  }
}

async function logout(row) {
  try {
    await ElMessageBox.confirm(
      t('github.logoutConfirm', { login: row.login }),
      t('github.logout'),
      { type: 'warning' },
    )
  } catch {
    return
  }
  try {
    await store.logout(row.id)
    await load()
    ElMessage.success(t('github.logoutDone'))
  } catch (e) {
    ElMessage.error(handleError(e, t('github.loginFailed')))
  }
}

onMounted(load)
</script>

<style scoped>
.gh-settings {
  padding: 12px;
}
.gh-section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
}
.gh-section-head h3 {
  margin: 0;
  font-size: 14px;
}
.gh-hint {
  margin-top: 12px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
</style>