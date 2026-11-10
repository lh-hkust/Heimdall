<template>
  <div class="gh-panel" data-testid="github-panel">
    <header class="gh-head">
      <span class="gh-head-title">{{ t('github.panelTitle') }}</span>
      <el-select
        v-if="accounts.length > 1"
        v-model="accountId"
        size="small"
        style="width: 180px"
        data-testid="github-account-select"
        @change="onAccountChange"
      >
        <el-option
          v-for="account in accounts"
          :key="account.id"
          :label="account.name ? `${account.name}（${account.login}）` : account.login"
          :value="account.id"
        />
      </el-select>
      <el-select
        v-if="store.context?.remotes?.length > 1"
        v-model="activeRemote"
        size="small"
        style="width: 150px"
        data-testid="github-remote-select"
        @change="onRemoteChange"
      >
        <el-option
          v-for="remote in store.context.remotes"
          :key="remote.name"
          :label="remote.name"
          :value="remote.name"
        />
      </el-select>
      <el-tag v-if="rate" size="small" type="info" data-testid="github-rate-limit">
        {{ t('github.rateLimit', { remaining: rate.remaining, limit: rate.limit }) }}
      </el-tag>
      <el-button size="small" @click="refresh">{{ t('github.refresh') }}</el-button>
      <el-button
        v-if="!accounts.length"
        size="small"
        type="primary"
        data-testid="github-login-button"
        @click="loginVisible = true"
      >
        {{ t('github.login') }}
      </el-button>
      <el-button
        v-if="store.canShare"
        size="small"
        data-testid="github-share-button"
        @click="openShare"
      >
        {{ t('github.shareProject') }}
      </el-button>
      <el-button
        v-if="store.isGithubRepo"
        size="small"
        data-testid="github-actions-validate-button"
        @click="validateCurrentActions"
      >
        {{ t('github.validateActions') }}
      </el-button>
      <el-button
        v-if="store.isGithubRepo"
        size="small"
        data-testid="github-actions-schema-button"
        @click="openSchema"
      >
        {{ t('github.actionsSchema') }}
      </el-button>
    </header>

    <el-alert v-if="error" :title="error" type="error" :closable="false" show-icon class="gh-alert" />

    <div v-if="!accounts.length" class="gh-empty" data-testid="github-empty-accounts">
      {{ t('github.accountsEmpty') }}
    </div>
    <div v-else-if="!store.isGithubRepo" class="gh-empty" data-testid="github-no-remote">
      <p>{{ t('github.notGithubRepo') }}</p>
      <!-- W-01：Share Project 的目标场景就是“还没有 GitHub 远程”，入口必须在此可见 -->
      <el-button
        v-if="store.canShare"
        size="small"
        type="primary"
        data-testid="github-share-from-empty"
        @click="openShare"
      >
        {{ t('github.shareProject') }}
      </el-button>
    </div>
    <template v-else>
      <div class="gh-toolbar">
        <el-radio-group v-model="tab" size="small">
          <el-radio-button value="pulls" data-testid="github-tab-pulls">
            {{ t('github.pulls') }}
          </el-radio-button>
          <el-radio-button value="issues" data-testid="github-tab-issues">
            {{ t('github.issues') }}
          </el-radio-button>
        </el-radio-group>
        <el-button
          v-if="tab === 'pulls'"
          size="small"
          type="primary"
          data-testid="github-create-pull-button"
          @click="createVisible = true"
        >
          {{ t('github.createPull') }}
        </el-button>
      </div>

      <template v-if="tab === 'pulls'">
        <div class="gh-filters">
          <el-select v-model="store.filters.state" size="small" style="width: 120px" @change="reloadPulls">
            <el-option :label="t('github.stateOpen')" value="open" />
            <el-option :label="t('github.stateClosed')" value="closed" />
            <el-option :label="t('github.allStates')" value="all" />
          </el-select>
          <el-input
            v-model="store.filters.author"
            size="small"
            :placeholder="t('github.filterAuthor')"
            @keyup.enter="reloadPulls"
          />
          <el-input
            v-model="store.filters.label"
            size="small"
            :placeholder="t('github.filterLabel')"
            @keyup.enter="reloadPulls"
          />
          <el-input
            v-model="store.filters.assignee"
            size="small"
            :placeholder="t('github.filterAssignee')"
            @keyup.enter="reloadPulls"
          />
          <el-input
            v-model="store.filters.reviewer"
            size="small"
            :placeholder="t('github.filterReviewer')"
            @keyup.enter="reloadPulls"
          />
          <el-button size="small" @click="reloadPulls">{{ t('github.refresh') }}</el-button>
        </div>
        <ul v-loading="store.pullsLoading" class="gh-pull-list" data-testid="github-pr-list">
          <li
            v-for="pull in store.pulls"
            :key="pull.number"
            class="gh-pull-row"
            :data-testid="`github-pr-row-${pull.number}`"
            @click="openDetail(pull.number)"
          >
            <span class="gh-number">#{{ pull.number }}</span>
            <span class="gh-pull-title">{{ pull.title }}</span>
            <el-tag v-if="pull.merged" size="small" type="success">{{ t('github.merged') }}</el-tag>
            <el-tag v-else-if="pull.state === 'open'" size="small" type="success">
              {{ t('github.stateOpen') }}
            </el-tag>
            <el-tag v-else size="small" type="info">{{ t('github.stateClosed') }}</el-tag>
            <el-tag v-for="label in pull.labels" :key="label.name" size="small" effect="plain">
              {{ label.name }}
            </el-tag>
            <span class="gh-muted">{{ pull.user?.login }}</span>
          </li>
          <li v-if="!store.pulls.length && !store.pullsLoading" class="gh-empty">
            {{ t('github.emptyPulls') }}
          </li>
        </ul>
        <el-button v-if="store.pullsHasNext" size="small" class="gh-more" @click="loadMorePulls">
          {{ t('github.loadMore') }}
        </el-button>
      </template>

      <template v-else>
        <div class="gh-filters">
          <el-select v-model="store.issueState" size="small" style="width: 120px" @change="reloadIssues">
            <el-option :label="t('github.stateOpen')" value="open" />
            <el-option :label="t('github.stateClosed')" value="closed" />
          </el-select>
          <el-input
            v-model="store.issueSearch"
            size="small"
            :placeholder="t('github.searchIssues')"
            @keyup.enter="reloadIssues"
          />
          <el-button size="small" @click="reloadIssues">{{ t('github.refresh') }}</el-button>
        </div>
        <ul v-loading="store.issuesLoading" class="gh-issue-list" data-testid="github-issues-list">
          <li
            v-for="issue in store.issues"
            :key="issue.number"
            class="gh-issue-row"
            :data-testid="`github-issue-row-${issue.number}`"
            @click="openIssue(issue.number)"
          >
            <span class="gh-number">#{{ issue.number }}</span>
            <span class="gh-pull-title">{{ issue.title }}</span>
            <el-tag size="small" :type="issue.state === 'open' ? 'success' : 'info'">
              {{ issue.state === 'open' ? t('github.stateOpen') : t('github.stateClosed') }}
            </el-tag>
            <el-tag v-for="label in issue.labels" :key="label.name" size="small" effect="plain">
              {{ label.name }}
            </el-tag>
          </li>
          <li v-if="!store.issues.length && !store.issuesLoading" class="gh-empty">
            {{ t('github.emptyIssues') }}
          </li>
        </ul>
        <el-button v-if="store.issuesHasNext" size="small" class="gh-more" @click="loadMoreIssues">
          {{ t('github.loadMore') }}
        </el-button>
      </template>
    </template>

    <el-drawer v-model="drawerVisible" :title="t('github.detail')" size="60%" @closed="store.clearDetail()">
      <GithubPrDetail
        :project-id="projectId"
        :detail="store.detail"
        :loading="store.detailLoading"
        @refresh="refreshDetail"
        @close="drawerVisible = false"
      />
    </el-drawer>

    <GithubPrCreateDialog
      v-model="createVisible"
      :project-id="projectId"
      :default-base="defaultBase"
      @done="onCreated"
    />

    <GithubLoginDialog v-model="loginVisible" @done="onLoggedIn" />

    <el-drawer
      v-model="issueDrawerVisible"
      :title="t('github.issueDetail')"
      size="55%"
      @closed="store.clearIssue()"
    >
      <GithubIssueDetail
        :project-id="projectId"
        :detail="store.issueDetail"
        :loading="store.issueLoading"
        @refresh="refreshIssue"
      />
    </el-drawer>

    <el-dialog v-model="schemaVisible" :title="t('github.actionsSchema')" width="560px">
      <el-alert type="info" :closable="false" :title="t('github.actionsSchemaHint')" />
      <div v-if="schemaInfo" class="gh-schema" data-testid="github-actions-schema">
        <p><strong>workflow</strong>：{{ (schemaInfo.workflow?.globs || []).join(', ') }}</p>
        <p class="gh-muted">{{ schemaInfo.workflow?.schema_url }}</p>
        <p><strong>action</strong>：{{ (schemaInfo.action?.globs || []).join(', ') }}</p>
        <p class="gh-muted">{{ schemaInfo.action?.schema_url }}</p>
      </div>
    </el-dialog>

    <el-dialog v-model="validateVisible" :title="t('github.validateActions')" width="560px">
      <div v-if="validateResult" v-loading="validateLoading" data-testid="github-actions-validation">
        <el-alert
          :type="validateResult.valid ? 'success' : 'error'"
          :closable="false"
          :title="validateResult.valid ? t('github.actionsValid') : t('github.actionsInvalid')"
        />
        <p v-if="validateResult.kind" class="gh-muted">{{ validateResult.kind }}</p>
        <ul v-if="validateResult.errors?.length" class="gh-validation-errors">
          <li v-for="(item, index) in validateResult.errors" :key="index">{{ item }}</li>
        </ul>
      </div>
    </el-dialog>

    <el-dialog v-model="shareVisible" :title="t('github.shareProject')" width="460px">
      <el-alert type="warning" :closable="false" :title="t('github.shareOriginHint')" />
      <el-form label-width="100px">
        <el-form-item :label="t('github.shareName')">
          <el-input v-model="shareName" data-testid="github-share-name" />
        </el-form-item>
        <el-form-item :label="t('github.sharePrivate')">
          <el-switch v-model="sharePrivate" />
        </el-form-item>
        <el-form-item :label="t('github.shareDescription')">
          <el-input v-model="shareDescription" type="textarea" :rows="2" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="shareVisible = false">{{ t('common.cancel') }}</el-button>
        <el-button type="primary" :loading="sharing" data-testid="github-share-submit" @click="submitShare">
          {{ t('github.shareSubmit') }}
        </el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup>
import { computed, onMounted, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { t } from '../../i18n/index.js'
import { handleError, githubShareProject, githubActionsSchema } from '../../api'
import { useGithubStore } from '../../stores/github'
import { useRepoStore } from '../../stores/repo'
import { useEditorStore } from '../../stores/editor'
import GithubPrDetail from './GithubPrDetail.vue'
import GithubPrCreateDialog from './GithubPrCreateDialog.vue'
import GithubLoginDialog from './GithubLoginDialog.vue'
import GithubIssueDetail from './GithubIssueDetail.vue'

const props = defineProps({
  projectId: { type: String, required: true },
})

const store = useGithubStore()
const repo = useRepoStore()
const editor = useEditorStore()
const tab = ref('pulls')
const error = ref('')
const drawerVisible = ref(false)
const issueDrawerVisible = ref(false)
const createVisible = ref(false)
const loginVisible = ref(false)
const shareVisible = ref(false)
const schemaVisible = ref(false)
const schemaInfo = ref(null)
const validateVisible = ref(false)
const validateResult = ref(null)
const validateLoading = ref(false)
const activeRemote = ref('')
const shareName = ref('')
const sharePrivate = ref(false)
const shareDescription = ref('')
const sharing = ref(false)
const accountId = ref('')

const accounts = computed(() => store.accounts)
const rate = computed(() => store.rate)
const defaultBase = computed(() => {
  const names = (repo.branches || []).map((branch) => branch.name || branch)
  return names.includes('main') ? 'main' : names.includes('master') ? 'master' : names[0] || 'main'
})

async function refresh() {
  error.value = ''
  try {
    await store.loadAccounts()
    // W-18：先刷新 context 再取项目账户，避免用上一个项目的旧账户初始化下拉。
    await store.loadContext(props.projectId)
    accountId.value = store.projectAccount?.id || ''
    activeRemote.value = store.context?.active_remote || ''
    if (store.isGithubRepo) {
      await Promise.all([store.loadPulls(props.projectId), store.loadRateLimit()])
    }
  } catch (e) {
    error.value = handleError(e, t('github.loadFailed'))
  }
}

async function reloadPulls() {
  try {
    await store.loadPulls(props.projectId)
  } catch (e) {
    error.value = handleError(e, t('github.loadFailed'))
  }
}

async function loadMorePulls() {
  try {
    await store.loadPulls(props.projectId, { append: true })
  } catch (e) {
    error.value = handleError(e, t('github.loadFailed'))
  }
}

async function reloadIssues() {
  try {
    await store.loadIssues(props.projectId)
  } catch (e) {
    error.value = handleError(e, t('github.loadFailed'))
  }
}

async function loadMoreIssues() {
  try {
    await store.loadIssues(props.projectId, { append: true })
  } catch (e) {
    error.value = handleError(e, t('github.loadFailed'))
  }
}

async function openIssue(number) {
  issueDrawerVisible.value = true
  try {
    await store.loadIssue(props.projectId, number)
  } catch (e) {
    error.value = handleError(e, t('github.loadFailed'))
  }
}

async function refreshIssue() {
  if (store.selectedIssueNumber != null) {
    await store.loadIssue(props.projectId, store.selectedIssueNumber)
  }
}

async function openSchema() {
  schemaVisible.value = true
  try {
    schemaInfo.value = await githubActionsSchema(props.projectId)
  } catch (e) {
    ElMessage.error(handleError(e, t('github.actionsSchemaFailed')))
  }
}

async function onRemoteChange(name) {
  try {
    await store.setProjectRemote(props.projectId, name)
    activeRemote.value = store.context?.active_remote || ''
    await reloadPulls()
  } catch (e) {
    error.value = handleError(e, t('github.remoteSwitchFailed'))
  }
}

function isActionsPath(path) {
  const normalized = String(path || '').replace(/\\/g, '/')
  const name = normalized.split('/').pop()
  return (
    name === 'action.yml' ||
    name === 'action.yaml' ||
    (normalized.includes('.github/workflows/') &&
      (normalized.endsWith('.yml') || normalized.endsWith('.yaml')))
  )
}

/** 校验当前编辑器打开的 Actions 文件（使用未保存内容）。 */
async function validateCurrentActions() {
  const current = editor.activeTabObj
  if (!current?.path || !isActionsPath(current.path)) {
    ElMessage.warning(t('github.validateActionsNeedsFile'))
    return
  }
  validateVisible.value = true
  validateLoading.value = true
  validateResult.value = null
  try {
    validateResult.value = await store.validateActions(
      props.projectId,
      current.path,
      current.content,
    )
  } catch (e) {
    ElMessage.error(handleError(e, t('github.actionsValidateFailed')))
    validateVisible.value = false
  } finally {
    validateLoading.value = false
  }
}

async function openDetail(number) {
  drawerVisible.value = true
  try {
    await store.loadDetail(props.projectId, number)
  } catch (e) {
    error.value = handleError(e, t('github.loadFailed'))
  }
}

async function refreshDetail() {
  if (store.selectedNumber != null) {
    await store.loadDetail(props.projectId, store.selectedNumber)
  }
}

async function onCreated(pull) {
  // W-05：reviewers/labels/assignees 若未生效，后端以 warnings 透传，这里必须提示用户。
  const warnings = pull?.warnings || []
  for (const warning of warnings) ElMessage.warning(warning)
  await reloadPulls()
  await openDetail(pull.number)
}

async function onLoggedIn() {
  await refresh()
}

async function onAccountChange(value) {
  try {
    await store.setProjectAccount(props.projectId, value)
    await reloadPulls()
  } catch (e) {
    error.value = handleError(e, t('github.bindingFailed'))
  }
}

function openShare() {
  // 留空时后端用项目目录名作为仓库名（避免前端猜错目录含义）。
  shareName.value = ''
  sharePrivate.value = false
  shareDescription.value = ''
  shareVisible.value = true
}

async function submitShare() {
  sharing.value = true
  try {
    const result = await githubShareProject(props.projectId, {
      name: shareName.value || null,
      private: sharePrivate.value,
      description: shareDescription.value || null,
    })
    ElMessage.success(t('github.shareSuccess', { name: result.repo?.full_name || shareName.value }))
    shareVisible.value = false
    await refresh()
  } catch (e) {
    ElMessage.error(handleError(e, t('github.shareFailed')))
  } finally {
    sharing.value = false
  }
}

watch(tab, (value) => {
  if (value === 'issues' && !store.issues.length) reloadIssues()
})

watch(
  () => props.projectId,
  async () => {
    store.resetProject()
    await refresh()
  },
)

onMounted(refresh)
</script>

<style scoped>
.gh-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  padding: 8px;
  overflow: hidden;
}
.gh-head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  margin-bottom: 8px;
}
.gh-head-title {
  font-weight: 600;
}
.gh-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 8px;
}
.gh-filters {
  display: flex;
  gap: 8px;
  margin-bottom: 8px;
}
.gh-pull-list,
.gh-issue-list {
  list-style: none;
  margin: 0;
  padding: 0;
  overflow: auto;
  flex: 1;
}
.gh-pull-row,
.gh-issue-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-bottom: 1px solid var(--el-border-color-lighter);
  cursor: pointer;
  font-size: 13px;
}
.gh-pull-row:hover,
.gh-issue-row:hover {
  background: var(--el-fill-color-light);
}
.gh-pull-title {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.gh-number {
  color: var(--el-text-color-secondary);
  font-variant-numeric: tabular-nums;
}
.gh-muted {
  color: var(--el-text-color-secondary);
}
.gh-empty {
  padding: 16px;
  color: var(--el-text-color-secondary);
  font-size: 13px;
}
.gh-alert {
  margin-bottom: 8px;
}
.gh-more {
  margin-top: 8px;
}
</style>