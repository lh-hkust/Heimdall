<template>
  <div ref="panelEl" class="changes-panel" data-test="changes-toolwindow">
    <OperationBanner
      :op="opInProgress"
      :conflicted-count="conflicted.length"
      :loading="opLoading"
      @abort="handleOpAbort"
      @continue="handleOpContinue"
      @skip="handleOpSkip"
    />

    <ChangeFileList
      :staged="staged"
      :unstaged="unstaged"
      :untracked="untracked"
      :conflicted="conflicted"
      :stats="repo.fileStats || {}"
      @open-file="openFile"
      @open-editor="openInEditor"
      @selection="onSelection"
      @stage-all="stageAll"
      @unstage-all="unstageAll"
    />

    <div class="cp-ops">
      <el-button size="small" :disabled="!selected.length" @click="stageSelected">暂存选中</el-button>
      <el-button size="small" :disabled="!selected.length" @click="unstageSelected">取消暂存</el-button>
      <el-button size="small" text @click="refresh">刷新</el-button>
    </div>

    <el-divider class="cp-divider" />

    <CommitEditor
      :staged-count="staged.length"
      :can-commit="canCommit"
      :merge-in-progress="opInProgress === 'merge'"
      :detached="head?.detached"
      :signing-config="signingConfig"
      :recent-commits="repo.log || []"
      @commit="handleCommit"
    />
    <!-- 3.5.3 审查 M-11：工具窗（non-modal 模式）与编辑器区共用同一套 Hook 输出展示 -->
    <CommitHooksPanel
      v-if="showCommitHooks"
      :hooks="commitHooks"
      :skipped="commitHooksSkipped"
      :signed="commitSigned"
      :original-message="commitOriginalMessage"
      :final-message="commitFinalMessage"
    />

    <!-- R3 E1：工具窗冲突双击 → 三栏 Merge UI（与编辑器区同一数据/组件） -->
    <el-drawer
      v-model="conflictVisible"
      :title="`解决冲突：${conflictPath}`"
      size="85%"
      data-testid="changes-conflict-drawer"
    >
      <ConflictViewer
        v-if="repo.conflict"
        :conflict="repo.conflict"
        @save="handleConflictSave"
        @save-content="handleConflictSaveContent"
        @resolve-binary="handleResolveBinary"
      />
      <el-empty v-else description="正在加载冲突内容…" />
    </el-drawer>
  </div>
</template>

<script setup>
/**
 * `changes` 工具窗口的真实内容（R3 审计 P1：此前注册时没有 component，
 * 点开左栏只剩标题 "Changes"、项目树消失）。
 *
 * 复用既有 `ChangeFileList` + `CommitEditor` + `OperationBanner`（**只读导入**，
 * 不修改 components/ 下的任何文件），数据源统一走 repo store，因此与编辑器区的
 * RepoView 变更面板是同一份数据（不产生第二套变更语义）。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { useRepoStore } from '../stores/repo'
import { useEditorStore } from '../stores/editor'
import { useProjectStore } from '../stores/project'
import { useSettingsStore } from '../stores/settings'
import { subscribeProjectEvents } from '../stores/events'
import { getSigningConfig, handleError } from '../api'
import { normalizeError } from '../api/error.js'
import { t } from '../i18n/index.js'
import CommitHooksPanel from '../components/CommitHooksPanel.vue'
import ChangeFileList from '../components/ChangeFileList.vue'
import CommitEditor from '../components/CommitEditor.vue'
import ConflictViewer from '../components/ConflictViewer.vue'
import OperationBanner from '../components/OperationBanner.vue'

const props = defineProps({
  projectId: { type: String, default: '' },
  projectName: { type: String, default: '' },
  // R2 N2-03：用于按 project_key 过滤 SSE 事件（后端 payload 的 project_key 是仓库路径）
  projectPath: { type: String, default: '' },
})

const repo = useRepoStore()
const editorStore = useEditorStore()
const projectStore = useProjectStore()
const settingsStore = useSettingsStore()

const panelEl = ref(null)
const selected = ref([])
const opLoading = ref(false)
// 3.5.3 审查 M-11：non-modal 模式（本工具窗）此前未加载签名配置、也不展示 Hook 输出，
// 与编辑器区 RepoView 行为不一致。这里补齐同一套接线（同一 API、同一组件）。
const signingConfig = ref(null)
const commitHooks = ref([])
const commitHooksSkipped = ref(false)
const commitSigned = ref(false)
const commitOriginalMessage = ref('')
const commitFinalMessage = ref('')
const showCommitHooks = computed(
  () => commitHooks.value.length > 0 || commitHooksSkipped.value || commitSigned.value,
)

async function loadSigningConfig() {
  if (!repo.id) return
  try {
    signingConfig.value = await getSigningConfig(repo.id)
  } catch {
    signingConfig.value = null
  }
}

const staged = computed(() => repo.status?.staged || [])
const unstaged = computed(() => repo.status?.unstaged || [])
const untracked = computed(() => repo.status?.untracked || [])
const conflicted = computed(() => repo.status?.conflicted || [])
const opInProgress = computed(() => repo.status?.op_in_progress || null)
const head = computed(() => repo.head)
const canCommit = computed(() => staged.value.length > 0 && !opInProgress.value)

async function load() {
  const id = props.projectId || repo.id
  if (!id) return
  try {
    if (repo.id !== id) {
      await repo.loadAll(id)
      return
    }
    // 工具窗每次激活都强制刷新（force 绕过后端 2s 状态缓存）。
    // 不在已加载时提前 return：否则展示的是项目打开时的陈旧快照——
    // 审计 R6 / F2-07「变更不自动刷新」会让用户以为 Changes 面板坏了。
    await repo.refreshStatus(true)
  } catch (e) {
    ElMessage.error(handleError(e, '加载变更失败'))
  }
}

async function refresh() {
  if (!repo.id) return
  try {
    await repo.refreshStatus()
  } catch (e) {
    ElMessage.error(handleError(e, '刷新失败'))
  }
}

function onSelection(sel) {
  selected.value = [...(sel.staged || []), ...(sel.unstaged || []), ...(sel.untracked || [])]
}

const conflictVisible = ref(false)
const conflictPath = ref('')

async function openFile(path) {
  // R3 E1：冲突文件必须在工具窗内进入三栏 Merge UI，而不是当普通文本打开。
  if ((conflicted.value || []).some((f) => f.path === path)) {
    conflictPath.value = path
    conflictVisible.value = true
    try {
      await repo.loadConflict(path)
    } catch (e) {
      ElMessage.error(handleError(e, '加载冲突失败'))
    }
    return
  }
  openInEditor(path)
}

async function handleConflictSave(payload) {
  const path = repo.conflict?.path || conflictPath.value
  if (!path) return
  try {
    if (payload?.choices?.length) await repo.resolveConflict(path, { choices: payload.choices })
    else if (payload?.choice) await repo.resolveConflict(path, { choices: [{ choice: payload.choice }] })
    else return
    ElMessage.success('冲突已解决并标记')
    conflictVisible.value = false
    await repo.refreshStatus(true)
  } catch (e) {
    ElMessage.error(handleError(e, '保存冲突解决失败'))
  }
}

async function handleConflictSaveContent({ content }) {
  const path = repo.conflict?.path || conflictPath.value
  if (!path) return
  try {
    const result = await repo.doSaveConflictContent(path, content)
    if (result?.markers_remaining) {
      ElMessage.warning(`仍有冲突标记（剩余 ${result.conflicts_left ?? 0} 个冲突文件）`)
      await repo.loadConflict(path)
      return
    }
    ElMessage.success('冲突已解决并标记')
    conflictVisible.value = false
    await repo.refreshStatus(true)
  } catch (e) {
    ElMessage.error(handleError(e, '保存冲突解决失败'))
  }
}

async function handleResolveBinary(side) {
  const path = repo.conflict?.path || conflictPath.value
  if (!path) return
  try {
    await repo.resolveConflict(path, { choices: [{ choice: side }] })
    ElMessage.success('冲突已解决并标记')
    conflictVisible.value = false
    await repo.refreshStatus(true)
  } catch (e) {
    ElMessage.error(handleError(e, '保存冲突解决失败'))
  }
}

async function openInEditor(path) {
  const id = props.projectId || repo.id
  if (!id || !path) return
  await editorStore.openFile(id, path)
}

async function stageSelected() {
  if (!selected.value.length) return
  try {
    await repo.stage(selected.value)
    ElMessage.success(`已暂存 ${selected.value.length} 个文件`)
    selected.value = []
  } catch (e) {
    ElMessage.error(handleError(e, '暂存失败'))
  }
}

async function unstageSelected() {
  if (!selected.value.length) return
  try {
    await repo.unstage(selected.value)
    ElMessage.success(`已取消暂存 ${selected.value.length} 个文件`)
    selected.value = []
  } catch (e) {
    ElMessage.error(handleError(e, '取消暂存失败'))
  }
}

async function stageAll() {
  const files = [...unstaged.value, ...untracked.value].map((f) => f.path)
  if (!files.length) {
    ElMessage.info('没有可暂存的变更')
    return
  }
  try {
    await repo.stage(files)
    ElMessage.success(`已暂存 ${files.length} 个文件`)
  } catch (e) {
    ElMessage.error(handleError(e, '暂存失败'))
  }
}

async function unstageAll() {
  const files = staged.value.map((f) => f.path)
  if (!files.length) return
  try {
    await repo.unstage(files)
    ElMessage.success(`已取消暂存 ${files.length} 个文件`)
  } catch (e) {
    ElMessage.error(handleError(e, '取消暂存失败'))
  }
}

async function handleCommit({ message, description, amend, sign, signoff, no_verify, signing_key, fixup }) {
  if (!repo.id) return
  // 审计 R2-05：`maxCommitLength` 设置此前无消费者（改了没效果）。
  const limit = Number(settingsStore.maxCommitLength) || 72
  const firstLine = String(message || '').split('\n')[0]
  if (!amend && !fixup && firstLine.length > limit) {
    ElMessage.warning(`提交消息首行超过 ${limit} 个字符（当前 ${firstLine.length}），请精简后再提交`)
    return
  }
  commitOriginalMessage.value = message
  commitHooks.value = []
  commitHooksSkipped.value = false
  commitSigned.value = false
  commitFinalMessage.value = ''
  try {
    // R3 A1：工具窗与编辑器区必须使用同一组提交选项，禁止只转发 message/description。
    const result = await repo.commitChanges(message, description, {
      amend: !!amend,
      sign: !!sign,
      signoff: !!signoff,
      no_verify: !!no_verify,
      signing_key: signing_key || undefined,
      fixup: fixup || undefined,
    })
    commitHooks.value = Array.isArray(result?.hooks) ? result.hooks : []
    commitHooksSkipped.value = !!result?.hooks_skipped
    commitSigned.value = !!result?.signed
    commitFinalMessage.value = result?.message || message
    ElMessage.success('提交成功')
    // 签名配置可能在本次提交后仍保持；刷新以反映 commit.gpgsign 等变化（缓存 5s）。
    loadSigningConfig()
  } catch (e) {
    // 3.5.3 审查 M-11：与 RepoView 同语义——Hook 拒绝必须给出 stderr（before-checkin 证据）
    const err = normalizeError(e, '提交失败')
    if (Array.isArray(err.hooks) && err.hooks.length) {
      commitHooks.value = err.hooks
      commitHooksSkipped.value = false
      commitSigned.value = false
      commitFinalMessage.value = ''
    }
    if (err.code === 'HOOK_FAILED' || err.code === 'HOOK_TIMEOUT'
        || err.code === 'HOOK_INTERPRETER_MISSING') {
      ElMessageBox.alert(err.detail || err.message, t('repo.hookRejectedTitle'), { type: 'error' })
      return
    }
    if (String(err.code || '').startsWith('SIGNING_')) {
      ElMessageBox.alert(
        `${err.message}\n\n${signingConfig.value?.config_hint || ''}`,
        t('repo.signingFailedTitle'),
        { type: 'error' },
      )
      return
    }
    ElMessage.error(err.message || '提交失败')
  }
}

async function handleOpAbort() {
  opLoading.value = true
  try {
    const op = opInProgress.value
    if (op === 'merge') await repo.mergeAbort()
    else if (op === 'rebase') await repo.rebaseAbort()
    else ElMessage.warning(`暂不支持中止 ${op} 操作`)
    await refresh()
  } catch (e) {
    ElMessage.error(handleError(e, '中止操作失败'))
  } finally {
    opLoading.value = false
  }
}

async function handleOpContinue() {
  opLoading.value = true
  try {
    const op = opInProgress.value
    if (op === 'rebase') await repo.rebaseContinue()
    else ElMessage.warning(`暂不支持继续 ${op} 操作`)
    await refresh()
  } catch (e) {
    ElMessage.error(handleError(e, '继续操作失败'))
  } finally {
    opLoading.value = false
  }
}

function handleOpSkip() {
  // 跳过当前 patch（仅 rebase 语义）；repo store 暂无 skip 封装，显式提示
  ElMessage.info('跳过当前补丁：请在中止/继续入口中选择，或使用交互式 Rebase')
}

let changeTimer = null
let unsubscribeEvents = null

function scheduleRefresh() {
  if (changeTimer) clearTimeout(changeTimer)
  // 去抖 400ms：编辑器保存会连续触发 modify/rename 多个事件
  changeTimer = setTimeout(() => {
    changeTimer = null
    refresh().catch(() => { /* 下一轮事件/轮询重试 */ })
  }, 400)
}

/** 归一化仓库路径：分隔符统一 `/`、去掉尾部 `/`、Windows 大小写不敏感。 */
function normalizePath(p) {
  let s = String(p || '').replace(/\\/g, '/')
  // 后端 project_key（config::project_key）把盘符冒号换成反斜杠并去分隔符：
  // `D:\Temp\repo` → `D\Temp\repo`。这里做同样归一化后再比较。
  s = s.replace(/^([a-zA-Z]):\//, '$1/')
  return s.replace(/\/+$/, '').toLowerCase()
}

/**
 * 事件归属判断（审计 N2-03）：后端 `project_key` 为仓库路径；
 * 仅本项目的改动才触发本面板刷新，避免多项目/多仓库互相打扰。
 * - 轮询兜底事件（kind=poll）无法判断归属 → 保守刷新；
 * - 任一侧路径缺失 → 保守刷新。
 */
function isRelevantEvent(payload) {
  if (!payload || payload.kind === 'poll') return true
  const key = normalizePath(payload.project_key)
  const mine = normalizePath(props.projectPath || projectStore.current?.path || '')
  if (!key || !mine) return true
  return key === mine
}

/**
 * 3.5.3 Modal Commit（non-modal 分支）：Ctrl+K 激活 Changes 工具窗口后，
 * App 通过 `heimdall:commit-focus` 事件请求把焦点送进提交消息输入框。
 *
 * 工具窗内容按需挂载，事件可能早于 DOM 就绪：短轮询重试（≤500ms），
 * 避免用固定 sleep 掩盖时序问题（也便于 E2E 断言“焦点真的在输入框”）。
 */
function onCommitFocus() {
  let attempts = 0
  const tryFocus = () => {
    // Element Plus 的 ElInput 会把 data-testid 透传到内层 input 元素，
    // 因此既可能是「本身即输入框」，也可能是「容器内含输入框」——两种都处理。
    const box = panelEl.value?.querySelector('[data-testid="commit-message"]')
    const el = box && (box.tagName === 'INPUT' || box.tagName === 'TEXTAREA')
      ? box
      : box?.querySelector('input, textarea')
    if (el) {
      el.focus()
      return
    }
    if (++attempts < 10) window.setTimeout(tryFocus, 50)
  }
  nextTick(tryFocus)
}

onMounted(() => {
  load()
  loadSigningConfig()
  // 审计 N2-03：使用全局单例订阅（不再每条面板各建一条 EventSource）
  unsubscribeEvents = subscribeProjectEvents((payload) => {
    if (isRelevantEvent(payload)) scheduleRefresh()
  })
  window.addEventListener('heimdall:commit-focus', onCommitFocus)
})
onUnmounted(() => {
  if (changeTimer) { clearTimeout(changeTimer); changeTimer = null }
  unsubscribeEvents?.()
  unsubscribeEvents = null
  window.removeEventListener('heimdall:commit-focus', onCommitFocus)
})
watch(() => props.projectId, load)
// 项目切换后 repo.id 异步写入，签名配置需随之刷新
watch(() => repo.id, (v) => { if (v) loadSigningConfig() })

</script>

<style scoped>
.changes-panel {
  display: flex;
  flex-direction: column;
  overflow: auto;
  height: 100%;
}

.cp-ops {
  display: flex;
  gap: 4px;
  padding: 4px 8px;
  flex-wrap: wrap;
}

.cp-divider {
  margin: 4px 0;
}
</style>