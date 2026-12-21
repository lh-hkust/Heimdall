<template>
  <div class="remote-panel">
    <div class="toolbar">
      <!-- D-20261216-03：三个 el-popover（trigger=click）显式开启 Escape 关闭。
           根因：EP el-popover 无 Esc 处理，Escape 后弹层滞留；flex-wrap 布局下
           Push 换行到 Fetch 弹层（placement=bottom, 240px 宽）展开区内，点击被
           滞留弹层拦截（TimeoutError）。通过 triggerKeys 扩展（官方 prop 通道）
           恢复「Esc 关闭弹层」标准交互，三个弹层同模式统一修复。 -->
      <el-select v-model="remote" size="small" style="width: 120px" :disabled="!remotes.length">
        <el-option v-for="r in remotes" :key="r.name" :label="r.name" :value="r.name" />
      </el-select>
      <el-popover
        placement="bottom" width="240" trigger="click" :disabled="!remotes.length"
        :trigger-keys="['Enter', 'NumpadEnter', 'Space', 'Escape']">
        <template #reference>
          <el-button size="small" :loading="operating" :disabled="!remotes.length" data-testid="remote-fetch">Fetch ▾</el-button>
        </template>
        <el-checkbox v-model="fetchAll" data-testid="remote-fetch-all">{{ t('repo.remotePanel.fetchAll') }}</el-checkbox>
        <el-checkbox v-model="fetchPrune" data-testid="remote-fetch-prune">{{ t('repo.remotePanel.fetchPrune') }}</el-checkbox>
        <div style="margin-top: 8px">
          <el-button size="small" type="primary" data-testid="remote-fetch-run" @click="doFetch">{{ t('repo.remotePanel.fetchRun') }}</el-button>
        </div>
      </el-popover>
      <el-popover
        placement="bottom" width="260" trigger="click" :disabled="!remotes.length"
        :trigger-keys="['Enter', 'NumpadEnter', 'Space', 'Escape']">
        <template #reference>
          <el-button size="small" :loading="operating" :disabled="!remotes.length">Pull ▾</el-button>
        </template>
        <el-radio-group v-model="pullStrategy">
          <el-radio value="merge">{{ t('repo.remotePanel.pullMerge') }}</el-radio>
          <el-radio value="rebase">{{ t('repo.remotePanel.pullRebase') }}</el-radio>
          <el-radio value="ff_only">Fast-forward only</el-radio>
        </el-radio-group>
        <div style="margin-top: 8px">
          <el-button size="small" type="primary" @click="doPull">{{ t('repo.remotePanel.pullRun') }}</el-button>
        </div>
      </el-popover>
      <el-popover
        placement="bottom" width="280" trigger="click" :disabled="!remotes.length"
        :trigger-keys="['Enter', 'NumpadEnter', 'Space', 'Escape']">
        <template #reference>
          <el-button size="small" :loading="operating" :disabled="!remotes.length" data-testid="remote-push">Push ▾</el-button>
        </template>
        <el-checkbox v-model="forceWithLease" data-testid="remote-push-lease">
          {{ t('repo.remotePanel.pushLease') }}
        </el-checkbox>
        <div style="margin-top: 8px">
          <el-button size="small" type="primary" data-testid="remote-push-run" @click="doPush">{{ t('repo.remotePanel.pushRun') }}</el-button>
        </div>
      </el-popover>
      <span style="margin-left:auto"></span>
      <div
        v-if="boundAccountName"
        class="acc-indicator"
        data-testid="remote-acc-indicator"
        @click="openPicker"
      >
        <span class="dot" :style="{ background: avatarColor, color: '#1e1e2e' }">{{ boundAccountName.charAt(0).toUpperCase() }}</span>
        <span>{{ t('github.accIndicatorBound', { login: boundAccountName }) }}</span>
      </div>
      <div
        v-else-if="autoAccountName"
        class="acc-indicator unbound"
        data-testid="remote-acc-indicator"
        @click="openPicker"
      >
        <span class="dot">?</span>
        <span>{{ t('github.accIndicatorAuto', { login: autoAccountName }) }}</span>
      </div>
      <el-button size="small" text @click="$emit('manage')">{{ t('repo.remotePanel.manage') }}</el-button>
    </div>

    <!-- 绑定引导 toast（M-1 前置条件：BindGuideToast 内部 v-if="visible" 默认
         false，此前父组件从未传 :visible 导致 toast 永不渲染，一并修复） -->
    <BindGuideToast
      v-if="bindGuideVisible"
      :visible="bindGuideVisible"
      :remote="remote"
      :account-name="lastUsedAccountName"
      @bind="onBindGuideConfirm"
      @suppress="onBindGuideSuppress"
      @dismiss="bindGuideVisible = false"
    />

    <!-- 账号选择器（懒挂载：打开时才拉取 chunk，对齐 ModalCommitDialog 先例） -->
    <AccountPicker
      v-if="pickerVisible"
      v-model="pickerVisible"
      :repo-name="repoName"
      :remote="remote"
      :accounts="githubAccounts"
      :is-retry="pickerIsRetry"
      :tried-account-id="pickerTriedId"
      :tried-account="pickerTriedName"
      @select="onPickerSelect"
      @add-account="onAddAccount"
    />
  </div>
</template>

<script setup>
import { ref, watch, computed, defineAsyncComponent } from 'vue'
import { ElMessage } from 'element-plus'
import { t } from '../i18n/index.js'
import {
  handleError,
  githubResolveAccount,
  githubSetBinding,
  githubSetSuppress,
  githubGetSuppress,
  githubAccounts as fetchGithubAccounts,
} from '../api'

// D-20261216-01（bundle 超预算修复）：账号选择器与绑定引导 toast 改按需 chunk。
// 理由：与 TrainerPanel / ModalCommitDialog 一致——均为交互触发组件（鉴权失败或
// 手动打开选择器、操作成功后的绑定引导）而非首屏路径，拆出独立 chunk 降低
// 首屏 bundle；模板侧用 v-if 门控，首次触发时才拉取该 chunk。
const AccountPicker = defineAsyncComponent(() => import('./AccountPicker.vue'))
const BindGuideToast = defineAsyncComponent(() => import('./BindGuideToast.vue'))

const props = defineProps({
  remotes: { type: Array, default: () => [] },
  operating: { type: Boolean, default: false },
  projectId: { type: String, default: '' },
  repoName: { type: String, default: '' },
})
// M-2（D-20261216-04）：专用 add-account 事件（路由到 GitHub 登录入口）
const emit = defineEmits(['fetch', 'pull', 'push', 'manage', 'add-account'])

const remote = ref('origin')
const pullStrategy = ref('merge')
const forceWithLease = ref(false)
const fetchAll = ref(false)
const fetchPrune = ref(false)

// 多账户鉴权状态
const githubAccounts = ref([])
const boundAccountName = ref('')
const autoAccountName = ref('')
const lastUsedAccountName = ref('')
const pickerVisible = ref(false)
const pickerIsRetry = ref(false)
const pickerTriedId = ref('')
const pickerTriedName = ref('')
const pickerAction = ref(null) // 'fetch' | 'pull' | 'push'
const bindGuideVisible = ref(false)
// M-1（D-20261216-04）：引导静默快照——loadAccountInfo 并行拉取，
// isSuppressed 在 shouldShowBindGuide 前置短路，对齐后端
// SuppressConfig::is_suppressed 三级判定（global → repo 行 → remote 行）。
const suppressedGlobal = ref(false)
const suppressedRemotes = ref([])

const COLORS = ['#89b4fa', '#a6e3a1', '#f9e2af', '#cba6f7', '#f38ba8', '#fab387', '#94e2d5', '#74c7ec']
const avatarColor = computed(() => {
  const name = boundAccountName.value || autoAccountName.value
  if (!name) return COLORS[0]
  let hash = 0
  for (let i = 0; i < name.length; i++) hash = name.charCodeAt(i) + ((hash << 5) - hash)
  return COLORS[Math.abs(hash) % COLORS.length]
})

async function loadAccountInfo() {
  if (!props.projectId) return
  try {
    // M-1：并行拉 suppress 快照（GET /repos/:id/github/suppress）。
    // 注意：client 响应拦截器已解包 body（返回值即 {accounts,...}），
    // 此前 accountsRes.data / resolveRes.data 二次取信封恒为 undefined——
    // 多账户指示器与引导判据链从未生效（M-1 判据链前置条件），一并修复。
    const [accountsRes, resolveRes, suppressRes] = await Promise.all([
      fetchGithubAccounts(),
      githubResolveAccount(props.projectId, remote.value),
      githubGetSuppress(props.projectId),
    ])
    githubAccounts.value = accountsRes?.accounts || []
    const resolved = resolveRes
    suppressedGlobal.value = !!suppressRes?.global
    suppressedRemotes.value = Array.isArray(suppressRes?.remotes) ? suppressRes.remotes : []
    if (resolved?.resolved && resolved?.account) {
      lastUsedAccountName.value = resolved.account.login
      // remote 级绑定 → boundAccountName；否则 → autoAccountName。
      // 后端 ResolveLevel 枚举序列化为 "Remote"（大写驼峰），比较必须
      // 大小写不敏感——此前小写比较恒 false，bound 样式错配且绑定后
      // 仍误弹引导（M-1 判据链前置条件），一并修复。
      if (String(resolved.level).toLowerCase() === 'remote') {
        boundAccountName.value = resolved.account.login
        autoAccountName.value = ''
      } else {
        boundAccountName.value = ''
        autoAccountName.value = resolved.account.login
      }
    } else {
      boundAccountName.value = ''
      autoAccountName.value = ''
    }
  } catch {
    // 静默失败（可能未登录 GitHub）
  }
}

// M-1：静默快照重拉（静默写入成功后即时生效，无需重开仓库）
async function refreshSuppressSnapshot() {
  if (!props.projectId) return
  try {
    const snap = await githubGetSuppress(props.projectId)
    suppressedGlobal.value = !!snap?.global
    suppressedRemotes.value = Array.isArray(snap?.remotes) ? snap.remotes : []
  } catch {
    // 静默失败：保留旧快照
  }
}

// M-1：指定 remote 的引导是否被静默（global / repo / remote 三级，
// 与后端 SuppressSnapshot::is_suppressed 同语义；remotes[].suppressed
// 由后端三级判定聚合返回）
function isSuppressed(remoteName) {
  if (suppressedGlobal.value) return true
  return suppressedRemotes.value.some(
    (row) => row && row.remote === remoteName && !!row.suppressed,
  )
}

// 判断是否需要引导绑定
function shouldShowBindGuide() {
  // M-1：被静默的 remote 不再弹引导（规格 §3.6「弹引导前检查 suppress」/
  // 原则 6「所有引导可静默」）——isSuppressed 前置短路
  if (isSuppressed(remote.value)) return false
  // 仅在未绑定、有多个账户、且上次操作成功时引导
  return !boundAccountName.value &&
    githubAccounts.value.length >= 2 &&
    autoAccountName.value &&
    lastUsedAccountName.value
}

function doFetch() {
  pickerAction.value = 'fetch'
  emit('fetch', { remote: remote.value, all: fetchAll.value, prune: fetchPrune.value })
}
function doPull() {
  pickerAction.value = 'pull'
  emit('pull', { remote: remote.value, strategy: pullStrategy.value })
}
async function doPush() {
  pickerAction.value = 'push'
  emit('push', { remote: remote.value, force: false, force_with_lease: forceWithLease.value })
  forceWithLease.value = false
}

// 操作成功后调用（由父组件或操作回调触发）
function onOperationSuccess() {
  if (shouldShowBindGuide()) {
    bindGuideVisible.value = true
  }
}

// 操作失败（401/403）时调用
function onAuthFailure(triedAccountId, triedAccountName) {
  pickerIsRetry.value = true
  pickerTriedId.value = triedAccountId || ''
  pickerTriedName.value = triedAccountName || ''
  pickerVisible.value = true
}

// 主动打开选择器（点击账号指示器）
function openPicker() {
  pickerIsRetry.value = false
  pickerTriedId.value = ''
  pickerTriedName.value = ''
  pickerVisible.value = true
}

// 选择器确认
async function onPickerSelect({ accountId, remember, suppressRemote }) {
  pickerVisible.value = false
  const account = githubAccounts.value.find(a => a.id === accountId)
  if (!account) return

  // 绑定到 remote（如果用户选择"记住"）
  if (remember && props.projectId) {
    try {
      await githubSetBinding(props.projectId, remote.value, accountId)
      boundAccountName.value = account.login
      autoAccountName.value = ''
      ElMessage.success(t('github.bindGuideDone', { account: account.login, remote: remote.value }))
    } catch (e) {
      ElMessage.error(handleError(e, t('github.bindingFailed')))
    }
  } else {
    lastUsedAccountName.value = account.login
  }

  // 静默
  if (suppressRemote && props.projectId) {
    try {
      await githubSetSuppress(props.projectId, 'remote', remote.value)
      ElMessage.info(t('github.bindGuideSuppressed', { remote: remote.value }))
      // M-1：静默写入成功后重拉快照，短路即时生效
      await refreshSuppressSnapshot()
    } catch {
      // 静默失败
    }
  }

  // 重新执行操作
  if (pickerAction.value === 'fetch') {
    emit('fetch', { remote: remote.value, all: fetchAll.value, prune: fetchPrune.value, auth_retry: true })
  } else if (pickerAction.value === 'pull') {
    emit('pull', { remote: remote.value, strategy: pullStrategy.value, auth_retry: true })
  } else if (pickerAction.value === 'push') {
    emit('push', { remote: remote.value, force: false, force_with_lease: false, auth_retry: true, skip_preview: true })
  }
}

// 绑定引导确认
async function onBindGuideConfirm() {
  bindGuideVisible.value = false
  if (!props.projectId || !lastUsedAccountName.value) return
  const account = githubAccounts.value.find(a => a.login === lastUsedAccountName.value)
  if (account) {
    try {
      await githubSetBinding(props.projectId, remote.value, account.id)
      boundAccountName.value = account.login
      autoAccountName.value = ''
      ElMessage.success(t('github.bindGuideDone', { account: account.login, remote: remote.value }))
    } catch (e) {
      ElMessage.error(handleError(e, t('github.bindingFailed')))
    }
  }
}

// 绑定引导静默
async function onBindGuideSuppress({ scope, remote: rName }) {
  bindGuideVisible.value = false
  if (!props.projectId) return
  try {
    await githubSetSuppress(props.projectId, scope, scope === 'remote' ? rName : null)
    ElMessage.info(t('github.bindGuideSuppressed', { remote: rName }))
    // M-1：静默写入成功后重拉快照，短路即时生效
    await refreshSuppressSnapshot()
  } catch {
    // 静默失败
  }
}

function onAddAccount() {
  // M-2（D-20261216-04）：「+ 添加新账号...」改专用 add-account 事件，
  // 由 RepoView 路由到 GitHub 登录入口（GithubLoginDialog）——此前
  // emit('manage') 误接「管理远程」对话框（git remote 增删管理）。
  emit('add-account')
}

watch(() => remote.value, () => {
  boundAccountName.value = ''
  autoAccountName.value = ''
  loadAccountInfo()
})

watch(() => props.remotes, () => {
  if (props.remotes.length && !props.remotes.find(r => r.name === remote.value)) {
    remote.value = props.remotes[0]?.name || 'origin'
  }
  loadAccountInfo()
}, { immediate: true })

// N-8：暴露账号解析状态与账户列表——RepoView 的 401 重试路径需按 login 匹配
// 账户取 id（AccountPicker 行级「已试过」✕ 徽章）。此前 autoAccountName /
// boundAccountName 不在暴露面内，经 defineExpose 暴露代理读取恒 undefined，
// 名字横幅实际同样从未生效，一并接线。
defineExpose({ onOperationSuccess, onAuthFailure, loadAccountInfo, githubAccounts, autoAccountName, boundAccountName })
</script>

<style scoped>
.toolbar { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
.acc-indicator {
  display: inline-flex; align-items: center; gap: 6px;
  background: rgba(137,180,250,0.1); border: 1px solid rgba(137,180,250,0.3);
  border-radius: 14px; padding: 3px 10px 3px 4px; font-size: 12px; cursor: pointer; transition: all .2s;
}
.acc-indicator:hover { background: rgba(137,180,250,0.2); }
.acc-indicator .dot {
  width: 18px; height: 18px; border-radius: 50%; display: flex; align-items: center; justify-content: center; font-size: 10px; font-weight: 700;
}
.acc-indicator.unbound { background: rgba(108,112,134,0.15); border-color: rgba(108,112,134,0.3); color: var(--el-text-color-secondary); }
.acc-indicator.unbound .dot { background: var(--el-fill-color); color: var(--el-text-color-secondary); }
</style>
