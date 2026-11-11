<template>
  <div class="gl-panel" data-testid="gitlab-panel">
    <header class="gl-head">
      <span class="gl-head-title">{{ t('gitlab.panelTitle') }}</span>
      <el-select
        v-if="accounts.length > 1"
        v-model="accountId"
        size="small"
        style="width: 180px"
        data-testid="gitlab-account-select"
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
        data-testid="gitlab-remote-select"
        @change="onRemoteChange"
      >
        <el-option
          v-for="remote in store.context.remotes"
          :key="remote.name"
          :label="remote.name"
          :value="remote.name"
        />
      </el-select>
      <el-tag v-if="rate" size="small" type="info" data-testid="gitlab-rate-limit">
        {{ t('gitlab.rateLimit', { remaining: rate.remaining, limit: rate.limit }) }}
      </el-tag>
      <el-button size="small" @click="refresh" data-testid="gitlab-refresh">{{ t('gitlab.refresh') }}</el-button>
      <el-button
        v-if="!accounts.length"
        size="small"
        type="primary"
        data-testid="gitlab-login-button"
        @click="loginVisible = true"
      >
        {{ t('gitlab.login') }}
      </el-button>
      <el-button
        v-if="store.canShare"
        size="small"
        data-testid="gitlab-share-button"
        @click="shareVisible = true"
      >
        {{ t('gitlab.shareProject') }}
      </el-button>
    </header>

    <el-alert v-if="error" :title="error" type="error" :closable="false" show-icon class="gl-alert" />

    <div v-if="!accounts.length" class="gl-empty" data-testid="gitlab-empty-accounts">
      {{ t('gitlab.accountsEmpty') }}
    </div>
    <div v-else-if="!store.isGitlabRepo" class="gl-empty" data-testid="gitlab-no-remote">
      <p>{{ t('gitlab.notGitlabRepo') }}</p>
    </div>
    <template v-else>
      <!-- MR 列表 -->
      <div class="gl-section" data-testid="gitlab-mr-section">
        <div class="gl-section-head">
          <span class="gl-section-title">{{ t('gitlab.mergeRequests') }}</span>
          <el-select v-model="filterState" size="small" style="width: 110px" @change="loadMrs">
            <el-option label="Open" value="opened" />
            <el-option label="Closed" value="closed" />
            <el-option label="Merged" value="merged" />
            <el-option label="All" value="all" />
          </el-select>
          <el-button size="small" @click="createVisible = true" data-testid="gitlab-create-mr-button">
            {{ t('gitlab.createMr') }}
          </el-button>
        </div>
        <el-table
          v-loading="store.mrsLoading"
          :data="store.mrs"
          size="small"
          @row-click="onMrClick"
          highlight-current-row
          data-testid="gitlab-mr-table"
        >
          <el-table-column prop="iid" label="!" width="60" />
          <el-table-column prop="title" :label="t('gitlab.mrTitle')" min-width="200" />
          <el-table-column prop="state" :label="t('gitlab.mrState')" width="90" />
          <el-table-column prop="source_branch" :label="t('gitlab.sourceBranch')" width="140" />
          <el-table-column prop="target_branch" :label="t('gitlab.targetBranch')" width="120" />
          <el-table-column :label="t('gitlab.mrActions')" width="160">
            <template #default="{ row }">
              <el-button size="small" link @click.stop="openMrUrl(row)">URL</el-button>
              <el-button
                v-if="row.state === 'opened'"
                size="small"
                link
                @click.stop="mergeMr(row)"
              >
{{ t('gitlab.merge') }}
</el-button>
              <el-button
                v-if="row.state === 'opened'"
                size="small"
                link
                @click.stop="closeMr(row)"
              >
{{ t('gitlab.close') }}
</el-button>
            </template>
          </el-table-column>
        </el-table>
        <div v-if="store.mrsHasNext" class="gl-more">
          <el-button size="small" @click="loadMrs(store.mrsPage + 1)">{{ t('gitlab.loadMore') }}</el-button>
        </div>
      </div>

      <!-- MR 详情 -->
      <GitlabMrDetail
        v-if="store.detail"
        :project-id="projectId"
        @close="store.selectedIid = null; store.detail = null"
      />

      <!-- CI 流水线 -->
      <div class="gl-section" data-testid="gitlab-pipeline-section">
        <div class="gl-section-head">
          <span class="gl-section-title">{{ t('gitlab.pipelines') }}</span>
          <el-button size="small" @click="store.loadPipelines(projectId)">{{ t('gitlab.refresh') }}</el-button>
        </div>
        <el-table v-loading="store.pipelinesLoading" :data="store.pipelines" size="small">
          <el-table-column prop="id" label="#" width="80" />
          <el-table-column prop="status" :label="t('gitlab.pipelineStatus')" width="100" />
          <el-table-column prop="ref_name" :label="t('gitlab.pipelineRef')" width="160" />
          <el-table-column prop="sha" label="SHA" width="100" show-overflow-tooltip />
        </el-table>
      </div>
    </template>

    <GitlabLoginDialog v-model:visible="loginVisible" @success="onLoginSuccess" />
    <GitlabMrCreateDialog v-model:visible="createVisible" :project-id="projectId" @created="onMrCreated" />
    <GitlabShareDialog v-model:visible="shareVisible" :project-id="projectId" @shared="refresh" />
  </div>
</template>

<script setup>
import { ref, computed, watch, onMounted } from 'vue'
import { t } from '../../i18n/index.js'
import { useGitlabStore } from '../../stores/gitlab'
import GitlabLoginDialog from './GitlabLoginDialog.vue'
import GitlabMrCreateDialog from './GitlabMrCreateDialog.vue'
import GitlabMrDetail from './GitlabMrDetail.vue'
import GitlabShareDialog from './GitlabShareDialog.vue'

const props = defineProps({
  projectId: { type: String, required: true },
})

const store = useGitlabStore()
const error = ref('')
const loginVisible = ref(false)
const createVisible = ref(false)
const shareVisible = ref(false)
const filterState = ref('opened')
const accountId = ref(null)
const activeRemote = ref(null)

const accounts = computed(() => store.accounts)
const rate = computed(() => store.rate)

async function refresh() {
  error.value = ''
  try {
    await Promise.all([store.loadAccounts(), store.loadContext(props.projectId)])
    if (store.isGitlabRepo) {
      await Promise.all([loadMrs(), store.loadPipelines(props.projectId)])
    }
    await store.loadRate()
  } catch (err) {
    error.value = err?.message || String(err)
  }
}

async function loadMrs(page = 1) {
  try {
    await store.loadMrs(props.projectId, page)
  } catch (err) {
    error.value = err?.message || String(err)
  }
}

function onMrClick(row) {
  store.loadMr(props.projectId, row.iid).catch((err) => {
    error.value = err?.message || String(err)
  })
}

function openMrUrl(row) {
  if (row.web_url) {
    window.open(row.web_url, '_blank')
  }
}

async function mergeMr(row) {
  try {
    await store.mergeMr(props.projectId, row.iid)
    await loadMrs()
  } catch (err) {
    error.value = err?.message || String(err)
  }
}

async function closeMr(row) {
  try {
    await store.setMrState(props.projectId, row.iid, 'close')
    await loadMrs()
  } catch (err) {
    error.value = err?.message || String(err)
  }
}

function onLoginSuccess() {
  loginVisible.value = false
  refresh()
}

function onMrCreated() {
  createVisible.value = false
  loadMrs()
}

function onAccountChange(id) {
  store.setProjectAccount(props.projectId, id)
}

function onRemoteChange(name) {
  store.setProjectRemote(props.projectId, name)
}

watch(
  () => store.defaultId,
  (id) => {
    if (id && !accountId.value) accountId.value = id
  },
)

watch(
  () => store.context?.remote_name,
  (name) => {
    activeRemote.value = name
  },
)

onMounted(refresh)
</script>

<style scoped>
.gl-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 8px;
}
.gl-head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.gl-head-title {
  font-weight: 600;
  font-size: 14px;
}
.gl-alert {
  margin: 0;
}
.gl-empty {
  text-align: center;
  padding: 32px 16px;
  color: var(--el-text-color-secondary);
}
.gl-section {
  border-top: 1px solid var(--el-border-color-lighter);
  padding-top: 8px;
}
.gl-section-head {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 8px;
}
.gl-section-title {
  font-weight: 600;
  font-size: 13px;
}
.gl-more {
  text-align: center;
  margin-top: 8px;
}
</style>
