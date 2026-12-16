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

    <!-- 远程账号绑定管理区 -->
    <div class="gh-bindings-section">
      <div class="gh-section-head">
        <h3>{{ t('github.remoteBindings') }}</h3>
        <el-tag size="small" type="info">{{ t('github.remoteBindingsDesc') }}</el-tag>
      </div>
      <div v-loading="bindingsLoading" class="gh-bindings-list" data-testid="github-bindings-list">
        <div v-for="repo in bindingsData" :key="repo.projectId" class="gh-repo-group">
          <div class="gh-repo-head">📂 {{ repo.projectPath }}</div>
          <div v-for="b in repo.bindings" :key="b.remote" class="gh-bind-row">
            <span class="gh-bind-name">{{ b.remote }}</span>
            <span class="gh-bind-url">{{ b.url }}</span>
            <el-select
              v-model="b.account_id"
              size="small"
              class="gh-bind-select"
              :data-testid="`github-binding-${repo.projectId}-${b.remote}`"
              @change="(val) => onBindingChange(repo, b.remote, val)"
            >
              <el-option v-for="acc in accounts" :key="acc.id" :label="acc.name || acc.login" :value="acc.id" />
              <el-option :label="t('github.remoteBindingsAuto')" value="" />
            </el-select>
            <el-button size="small" text @click="testBinding(repo, b)">{{ t('github.remoteBindingsTest') }}</el-button>
          </div>
        </div>
        <div v-if="!bindingsData.length && !bindingsLoading" class="gh-bindings-empty">
          {{ t('github.remoteBindingsEmpty') }}
        </div>
      </div>
      <div class="gh-suppress-row">
        <el-button size="small" text type="warning" data-testid="github-reset-suppress" @click="resetSuppress">
          {{ t('github.remoteBindingsResetSuppress') }}
        </el-button>
        <span class="gh-suppress-hint">{{ t('github.remoteBindingsResetSuppressHint') }}</span>
      </div>
    </div>

    <GithubLoginDialog v-model="loginVisible" @done="load" />
  </div>
</template>

<script setup>
import { onMounted, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { t } from '../../i18n/index.js'
import { handleError, githubCheckAccount, githubAccountRateLimit, githubAccountMeta, listProjects } from '../../api'
import { useGithubStore } from '../../stores/github'
import GithubLoginDialog from '../../components/github/GithubLoginDialog.vue'

const store = useGithubStore()
const accounts = ref([])
const defaultId = ref(null)
const loading = ref(false)
const loginVisible = ref(false)
const bindingsData = ref([])
const bindingsLoading = ref(false)

async function loadBindings() {
  bindingsLoading.value = true
  try {
    // Load bindings for all projects。
    // 28ba321 断线之二：旧码读 github store 不存在的 store.projects（恒 undefined
    // → 项目列表恒空 → 绑定区即使解包正确也渲染为空），改为直连 listProjects。
    // 断线之一（NEW-MAJOR-1）：client.js 拦截器已解包，res.data 恒 undefined。
    const projects = (await listProjects()) || []
    const results = await Promise.all(
      projects.map(async (p) => {
        try {
          const res = await import('../../api').then(m => m.githubListBindings(p.id))
          return { projectId: p.id, projectPath: p.path || p.name, bindings: res.bindings || [] }
        } catch { return null }
      })
    )
    bindingsData.value = results.filter(Boolean)
  } finally {
    bindingsLoading.value = false
  }
}

async function onBindingChange(repo, remote, accountId) {
  try {
    const { githubSetBinding } = await import('../../api')
    await githubSetBinding(repo.projectId, remote, accountId || null)
    ElMessage.success(t('github.bindingSaved'))
  } catch (e) {
    ElMessage.error(handleError(e, t('github.bindingFailed')))
    await loadBindings()
  }
}

async function testBinding(repo, binding) {
  try {
    const { githubResolveAccount } = await import('../../api')
    const res = await githubResolveAccount(repo.projectId, binding.remote)
    ElMessage.success(res.resolved ? `账号: ${res.account?.login}（${res.level}）` : '未解析到账号')
  } catch (e) {
    ElMessage.error(handleError(e, '测试失败'))
  }
}

async function resetSuppress() {
  try {
    const { githubResetSuppress } = await import('../../api')
    // Reset for all projects（store.projects 断线同 loadBindings，直连 listProjects）
    await Promise.all(((await listProjects()) || []).map(p => githubResetSuppress(p.id)))
    ElMessage.success('已重置所有引导提示')
  } catch (e) {
    ElMessage.error(handleError(e, '重置失败'))
  }
}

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

onMounted(async () => { await load(); await loadBindings() })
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
.gh-bindings-section {
  margin-top: 24px;
  border-top: 1px solid var(--el-border-color);
  padding-top: 16px;
}
.gh-bindings-list {
  margin-top: 12px;
}
.gh-repo-group {
  border: 1px solid var(--el-border-color);
  border-radius: 8px;
  margin-bottom: 10px;
  overflow: hidden;
}
.gh-repo-head {
  background: var(--el-fill-color-light);
  padding: 10px 14px;
  font-weight: 600;
  font-size: 13px;
}
.gh-bind-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 14px;
  border-top: 1px solid var(--el-border-color);
}
.gh-bind-name {
  font-weight: 600;
  min-width: 80px;
  font-size: 13px;
}
.gh-bind-url {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.gh-bind-select {
  min-width: 160px;
}
.gh-bindings-empty {
  padding: 16px;
  text-align: center;
  color: var(--el-text-color-secondary);
  font-size: 13px;
}
.gh-suppress-row {
  margin-top: 12px;
  display: flex;
  align-items: center;
  gap: 8px;
}
.gh-suppress-hint {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
</style>