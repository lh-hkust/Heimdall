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
          <el-input
            v-model="search"
            size="small"
            :placeholder="t('repo.clone.searchPlaceholder')"
            data-testid="clone-github-search"
            @keyup.enter="loadRepos"
          />
          <el-button size="small" :loading="reposLoading" @click="loadRepos">{{ t('github.refresh') }}</el-button>
        </div>
        <div v-if="!accounts.length" class="gh-empty">{{ t('github.accountsEmpty') }}</div>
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
        <el-form label-width="90px" style="margin-top: 8px">
          <el-form-item :label="t('repo.clone.url')">
            <el-input v-model="url" size="small" data-testid="clone-github-url" />
          </el-form-item>
          <el-form-item :label="t('repo.clone.target')" required>
            <el-input v-model="path" size="small" data-testid="clone-github-path" />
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
</template>

<script setup>
import { ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { cloneRepo, reportError, githubAccounts, githubRepos } from '../api'
import { t } from '../i18n/index.js'
import { useProjectStore } from '../stores/project'

const props = defineProps({ modelValue: Boolean })
const emit = defineEmits(['update:modelValue', 'done'])

const source = ref('url')
const url = ref('')
const path = ref('')
const cloning = ref(false)
const projectStore = useProjectStore()

// GitHub 仓库列表（克隆对话框的 GitHub 标签页，3.5.1）
const accounts = ref([])
const repos = ref([])
const reposLoading = ref(false)
const search = ref('')
const selectedRepo = ref('')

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
    if (accounts.value.length) await loadRepos()
  } catch {
    accounts.value = []
  }
}

async function loadRepos() {
  reposLoading.value = true
  try {
    const data = await githubRepos({ page: 1, perPage: 50, search: search.value.trim() })
    repos.value = data.items || []
  } catch (e) {
    reportError(e, t('github.loadFailed'))
  } finally {
    reposLoading.value = false
  }
}

function selectRepo(repo) {
  selectedRepo.value = repo.full_name
  url.value = repo.clone_url || `https://github.com/${repo.full_name}.git`
  const name = repo.name || repo.full_name.split('/').pop()
  if (!path.value) path.value = `${defaultParent()}${name}`
}

/** 用 URL 里的仓库名推断一个默认目标路径（仅首次选择仓库时填充）。 */
function defaultParent() {
  const last = path.value.replace(/[\\/]+$/, '')
  const index = Math.max(last.lastIndexOf('/'), last.lastIndexOf('\\'))
  return index >= 0 ? last.slice(0, index + 1) : ''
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