<template>
  <el-dialog
    :model-value="modelValue"
    :title="t('repo.clone.title')"
    width="620px"
    data-testid="clone-dialog"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <el-tabs v-model="source">
      <el-tab-pane :label="t('repo.clone.urlTab')" name="url">
        <el-form label-width="90px">
          <el-form-item :label="t('repo.clone.url')" required>
            <el-input v-model="url" :placeholder="t('repo.clone.urlPlaceholder')" data-testid="clone-url-input" />
          </el-form-item>
          <el-form-item :label="t('repo.clone.target')" required>
            <el-input v-model="path" :placeholder="t('repo.clone.targetPlaceholder')" data-testid="clone-path-input" />
          </el-form-item>
        </el-form>
      </el-tab-pane>
      <el-tab-pane :label="t('repo.clone.githubTab')" name="github">
        <div class="gh-clone-toolbar">
          <el-select
            v-if="accounts.length > 1"
            v-model="accountId"
            size="small"
            style="width: 170px"
            data-testid="clone-github-account"
            @change="loadRepos()"
          >
            <el-option
              v-for="account in accounts"
              :key="account.id"
              :label="account.name || account.login"
              :value="account.id"
            />
          </el-select>
          <el-input
            v-model="search"
            size="small"
            :placeholder="t('repo.clone.searchPlaceholder')"
            data-testid="clone-github-search"
            @keyup.enter="loadRepos()"
          />
          <el-button size="small" :loading="reposLoading" @click="loadRepos()">{{ t('github.refresh') }}</el-button>
        </div>
        <div v-if="!accounts.length" class="gh-empty">
          <p>{{ t('github.accountsEmpty') }}</p>
          <el-button size="small" type="primary" data-testid="clone-github-login" @click="loginVisible = true">
            {{ t('github.login') }}
          </el-button>
        </div>
        <ul v-else v-loading="reposLoading" class="gh-clone-list" data-testid="clone-github-repos">
          <li
            v-for="repo in repos"
            :key="repo.id || repo.full_name"
            class="gh-clone-row"
            :data-testid="`clone-repo-${repo.name}`"
            :class="{ selected: selectedRepo === repo.full_name }"
            @click="selectRepo(repo)"
          >
            <span class="gh-clone-name">{{ repo.full_name }}</span>
            <el-tag v-if="repo.private" size="small" type="warning">{{ t('github.sharePrivate') }}</el-tag>
            <span class="gh-muted">{{ repo.default_branch || '' }}</span>
          </li>
          <li v-if="!repos.length && !reposLoading" class="gh-empty">{{ t('repo.clone.reposEmpty') }}</li>
        </ul>
        <el-button
          v-if="reposHasNext"
          size="small"
          class="gh-more"
          data-testid="clone-github-load-more"
          @click="loadRepos({ append: true })"
        >
          {{ t('github.loadMore') }}
        </el-button>
        <el-form label-width="90px" style="margin-top: 8px">
          <el-form-item :label="t('repo.clone.url')">
            <el-input v-model="url" size="small" data-testid="clone-github-url" />
          </el-form-item>
          <el-form-item :label="t('repo.clone.target')" required>
            <el-input v-model="path" size="small" data-testid="clone-github-path" />
          </el-form-item>
        </el-form>
      </el-tab-pane>
      <el-tab-pane :label="t('gitlab.tab')" name="gitlab" data-testid="clone-gitlab-tab">
        <div v-if="!gitlabAccountList.length" class="gh-clone-empty">
          <p>{{ t('gitlab.accountsEmpty') }}</p>
          <el-button size="small" type="primary" data-testid="clone-gitlab-login" @click="gitlabLoginVisible = true">
            {{ t('gitlab.login') }}
          </el-button>
        </div>
        <div v-else class="gh-clone-toolbar">
          <el-select v-model="gitlabAccount" size="small" style="width: 160px" data-testid="clone-gitlab-account">
            <el-option v-for="a in gitlabAccountList" :key="a.id" :label="a.login" :value="a.id" />
          </el-select>
          <el-input
v-model="gitlabSearch" size="small" :placeholder="t('gitlab.searchPlaceholder')"
            style="width: 200px" @keyup.enter="loadGitlabRepos()" data-testid="clone-gitlab-search" />
          <el-button size="small" :loading="gitlabLoading" @click="loadGitlabRepos()">{{ t('gitlab.refresh') }}</el-button>
        </div>
        <ul v-if="gitlabProjectList.length" class="gh-clone-list" data-testid="clone-gitlab-repos">
          <li v-for="proj in gitlabProjectList" :key="proj.id" @click="selectGitlabProject(proj)">
            <span class="gh-repo-name">{{ proj.name_with_namespace }}</span>
            <el-tag v-if="proj.visibility === 'private'" size="small" type="warning">{{ t('gitlab.private') }}</el-tag>
          </li>
        </ul>
        <el-button
v-if="gitlabHasNext" size="small" text :loading="gitlabLoading"
          @click="loadGitlabRepos({ append: true })" data-testid="clone-gitlab-load-more">
          {{ t('gitlab.loadMore') }}
        </el-button>
        <el-form v-if="url" label-width="auto" style="margin-top: 12px">
          <el-form-item :label="t('repo.clone.urlLabel')">
            <el-input v-model="url" size="small" data-testid="clone-gitlab-url" />
          </el-form-item>
          <el-form-item :label="t('repo.clone.pathLabel')">
            <el-input v-model="path" size="small" data-testid="clone-gitlab-path" />
          </el-form-item>
        </el-form>
      </el-tab-pane>
    </el-tabs>
    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">{{ t('common.cancel') }}</el-button>
      <el-button type="primary" :loading="cloning" data-testid="clone-submit" @click="doClone">
        {{ t('repo.clone.submit') }}
      </el-button>
    </template>
  </el-dialog>
  <GithubLoginDialog v-model="loginVisible" @done="onLoggedIn" />
  <!-- 3.5.2 修复：GitLab 克隆页的「登录」按钮此前只改 gitlabLoginVisible，
       对话框从未挂载（登录入口点了没反应）。补挂载，与 GitHub 分支对齐。 -->
  <GitlabLoginDialog v-model="gitlabLoginVisible" @done="onGitlabLogin" />
</template>

<script setup>
import { ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { cloneRepo, reportError, githubAccounts, githubRepos, gitlabAccounts, gitlabProjects } from '../api'
import { t } from '../i18n/index.js'
import { useProjectStore } from '../stores/project'
import GithubLoginDialog from './github/GithubLoginDialog.vue'
import GitlabLoginDialog from './gitlab/GitlabLoginDialog.vue'

const props = defineProps({ modelValue: Boolean })
const emit = defineEmits(['update:modelValue', 'done'])

const source = ref('url')
const url = ref('')
const path = ref('')
const cloning = ref(false)
const loginVisible = ref(false)
const projectStore = useProjectStore()

// GitHub 仓库列表（克隆对话框的 GitHub 标签页，3.5.1）
const accounts = ref([])
const repos = ref([])
const reposLoading = ref(false)
const reposPage = ref(1)
const reposHasNext = ref(false)
const search = ref('')
// GitLab 仓库列表（克隆对话框的 GitLab 标签页，3.5.2 P2-1 修复）
const gitlabAccountList = ref([])
const gitlabProjectList = ref([])
const gitlabLoading = ref(false)
const gitlabPage = ref(1)
const gitlabHasNext = ref(false)
const gitlabSearch = ref('')
const gitlabAccount = ref(null)
const gitlabLoginVisible = ref(false)
const selectedRepo = ref('')
const accountId = ref('')

watch(
  () => props.modelValue,
  (visible) => {
    if (!visible) return
    source.value = 'url'
    loadAccounts()
  },
)

async function loadAccounts() {
  try {
    const data = await githubAccounts()
    accounts.value = data.accounts || []
    accountId.value = data.default_id || accounts.value[0]?.id || ''
    if (accounts.value.length) await loadRepos()
    await loadGitlabAccounts()
    if (gitlabAccountList.value.length) await loadGitlabRepos()
  } catch {
    accounts.value = []
  }
}

/** 加载仓库列表；`append` 用于「加载更多」（W-19：不再固定只取 50 条）。 */
async function loadRepos({ append = false } = {}) {
  reposLoading.value = true
  try {
    const page = append ? reposPage.value + 1 : 1
    const data = await githubRepos({
      page,
      perPage: 50,
      search: search.value.trim(),
      accountId: accountId.value || null,
    })
    const items = data.items || []
    repos.value = append ? [...repos.value, ...items] : items
    reposPage.value = data.page || page
    reposHasNext.value = !!data.has_next
  } catch (e) {
    reportError(e, t('github.loadFailed'))
  } finally {
    reposLoading.value = false
  }
}

function onLoggedIn() {
  loadAccounts()
}

function selectRepo(repo) {
  selectedRepo.value = repo.full_name
  url.value = repo.clone_url || `https://github.com/${repo.full_name}.git`
  // W-19：只有已有目录前缀时才自动补全，避免生成相对路径被后端解析到进程目录。
  if (!path.value) {
    const parent = defaultParent()
    if (parent) path.value = `${parent}${repo.name || repo.full_name.split('/').pop()}`
  }
}

/** 用 URL 里的仓库名推断一个默认目标路径（仅首次选择仓库时填充）。 */
function defaultParent() {
  const last = path.value.replace(/[\\/]+$/, '')
  const index = Math.max(last.lastIndexOf('/'), last.lastIndexOf('\\'))
  return index >= 0 ? last.slice(0, index + 1) : ''
}

async function loadGitlabAccounts() {
  try {
    const data = await gitlabAccounts()
    gitlabAccountList.value = data.accounts || []
  } catch { /* ignore */ }
}

async function loadGitlabRepos({ append = false } = {}) {
  if (!append) gitlabPage.value = 1
  gitlabLoading.value = true
  try {
    const data = await gitlabProjects({ page: gitlabPage.value, perPage: 20, search: gitlabSearch.value })
    if (append) {
      gitlabProjectList.value.push(...(data.items || []))
    } else {
      gitlabProjectList.value = data.items || []
    }
    gitlabHasNext.value = !!data.has_next
  } catch (e) {
    reportError(e, t('gitlab.loadFailed'))
  } finally {
    gitlabLoading.value = false
  }
}

function selectGitlabProject(proj) {
  url.value = proj.http_url_to_repo || ''
  if (!path.value && proj.name) {
    path.value = proj.name
  }
}

function onGitlabLogin() {
  gitlabLoginVisible.value = false
  loadGitlabAccounts()
}

async function doClone() {
  if (!url.value || !path.value) {
    ElMessage.warning(t('repo.clone.required'))
    return
  }
  cloning.value = true
  try {
    await cloneRepo(url.value, path.value)
    ElMessage.success(t('repo.clone.done'))
    await projectStore.loadProjects()
    const project = await projectStore.open(path.value)
    emit('update:modelValue', false)
    emit('done', project)
  } catch (e) {
    reportError(e, t('repo.clone.failed'))
  } finally {
    cloning.value = false
  }
}
</script>

<style scoped>
.gh-clone-toolbar {
  display: flex;
  gap: 8px;
  margin-bottom: 8px;
}
.gh-clone-list {
  list-style: none;
  margin: 0;
  padding: 0;
  max-height: 220px;
  overflow: auto;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 4px;
}
.gh-clone-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  cursor: pointer;
  border-bottom: 1px solid var(--el-border-color-lighter);
  font-size: 13px;
}
.gh-clone-row:hover,
.gh-clone-row.selected {
  background: var(--el-fill-color-light);
}
.gh-clone-name {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.gh-muted {
  color: var(--el-text-color-secondary);
}
.gh-empty {
  padding: 12px;
  color: var(--el-text-color-secondary);
  font-size: 12px;
}
</style>