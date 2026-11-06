<!--
  Copyright (c) 2026 Heimdall Project.
  SPDX-License-Identifier: MIT


  3.3.4-a VcsLog 框架——VcsLogPanel.vue 主面板

  组合 VcsLogGraphTable + VcsLogFilterBar + VcsLogDetailPanel。

  关键决策（对齐 D5 决策）：
  - props: { logId, logProjectId, logFilter }（不传整个 tab 对象）
  - emits: ['close', 'activate', 'filter-change', 'refresh']
  - CSS 变量用 var(--ide-*)（ui-framework variables.css），禁用 var(--el-*)
  - 选择器用 vcslog- 前缀（避免与旧 LogGraph.vue 冲突）

  接入 ui-framework 成果（对齐 D11 决策）：
  - IntelliJ 经典 UI 风格（A17）：行高 28px、节点圆点 r=4、分支线粗细 1.5px
  - CSS 变量复用：--ide-bg、--ide-border、--ide-accent 等
  - 主题切换用 CSS 变量自动响应（对齐 D29 决策）

  R2 P1-2 接线：VcsLogGraphTable 通过 context-menu / hover / hover-end 事件
  驱动 VcsLogContextMenu（右键）与 VcsLogTooltip（hover 500ms 延迟显示）。
-->
<template>
  <div class="vcslog-panel" data-testid="vcslog-panel">
    <!-- 工具栏（R3 P2-12：清除缓存，消费 clearAllCaches 返回的 staleLogIds） -->
    <div class="vcslog-toolbar">
      <button
        class="vcslog-toolbar-btn"
        data-testid="vcslog-clear-cache"
        :disabled="isClearingCache"
        @click="onClearCaches"
      >
        {{ isClearingCache ? t('vcsLog.panel.clearing') : t('vcsLog.panel.clearCache') }}
      </button>
      <span
        v-if="indexStatus"
        class="vcslog-index-status"
        :class="`vcslog-index-${indexStatus}`"
        data-testid="vcslog-index-status"
        :title="t('vcsLog.panel.indexHint', { count: indexedCommits })"
      >{{ indexStatusText }}</span>
    </div>

    <!-- 过滤栏 -->
    <VcsLogFilterBar
      :filter="currentFilter"
      @filter-change="onFilterChange"
    />

    <!-- 主内容区：图表 + 详情面板 -->
    <div class="vcslog-content">
      <!-- 图表区 -->
      <div class="vcslog-graph-area" data-testid="vcslog-graph-area">
        <VcsLogGraphTable
          :log-id="logId"
          :visible-graph="visibleGraph"
          :is-loading="isLoading"
          :load-error="loadError"
          @select-commit="onSelectCommit"
          @load-more="onLoadMore"
          @context-menu="onContextMenu"
          @selection-change="onSelectionChange"
          @hover="onHover"
          @hover-end="onHoverEnd"
        />
      </div>

      <!-- 详情面板 -->
      <div class="vcslog-detail-area" data-testid="vcslog-detail-area">
        <VcsLogDetailPanel
          :commit-hash="selectedCommitHash"
          :project-id="logProjectId"
          :refs="logRefs"
        />
      </div>
    </div>

    <!-- 右键菜单（自定义绝对定位 div，对齐 A17） -->
    <VcsLogContextMenu
      :visible="ctxMenu.visible"
      :x="ctxMenu.x"
      :y="ctxMenu.y"
      :is-merge-commit="ctxMenu.isMerge"
      :selection-count="selectedHashes.length"
      @action="onContextAction"
      @close="closeContextMenu"
    />

    <!-- Hover tooltip（延迟 500ms 显示） -->
    <VcsLogTooltip
      :visible="tooltip.visible"
      :x="tooltip.x"
      :y="tooltip.y"
      :commit-hash="tooltip.hash"
      :author="tooltip.author"
      :date="tooltip.date"
      :subject="tooltip.subject"
    />
  </div>
</template>

<script setup>
import { computed, reactive, ref, watch, onMounted, onBeforeUnmount } from 'vue'
import { ElMessage } from 'element-plus'
import { useVcsLogStore } from '../../stores/vcsLog'
import { useEditorStore } from '../../stores/editor'
// R2 接线：Panel 主动拉取 commits（含 VisibleGraph）+ refs
// R3 P2-12：vcslogCacheInvalidate 用于「清除缓存」同时清空后端三层缓存
import { vcslogCommits, vcslogRefs, vcslogCacheInvalidate, vcslogIndexStatus } from '../../api'
import { t } from '../../i18n/index.js'
import { useVcsLogContextActions } from '../../composables/useVcsLogContextActions'
import VcsLogGraphTable from './VcsLogGraphTable.vue'
import VcsLogFilterBar from './VcsLogFilterBar.vue'
import VcsLogDetailPanel from './VcsLogDetailPanel.vue'
import VcsLogContextMenu from './VcsLogContextMenu.vue'
import VcsLogTooltip from './VcsLogTooltip.vue'

const props = defineProps({
  /** Log Tab 的 UUID（不传整个 tab 对象，对齐 D5 决策） */
  logId: {
    type: String,
    required: true,
  },
  /** 项目 ID（用于 API 调用） */
  logProjectId: {
    type: String,
    required: true,
  },
  /** VcsLogFilter 快照（初始过滤条件） */
  logFilter: {
    type: Object,
    default: null,
  },
  /** 当前 commit 的 refs（父层可传入初始值；未传时 Panel 自行从 refs 端点加载） */
  logRefs: {
    type: Array,
    default: () => [],
  },
})

// R2 接线：refs 由 Panel 自行拉取（props 仅作初始值，避免父层层层透传）
const logRefs = ref(props.logRefs || [])

// emit 事件名用 kebab-case（前端规范）
const { handle: handleVcsLogAction } = useVcsLogContextActions(() => props.logProjectId)

const emit = defineEmits([
  'close',
  'activate',
  'filter-change',
  'refresh',
  'context-action',
])

const vcsLogStore = useVcsLogStore()

// 当前过滤条件（从 store 读取，fallback 到 props.logFilter）
const currentFilter = computed(
  () => vcsLogStore.logTabs.get(props.logId)?.filter || props.logFilter || defaultFilter()
)

// VisibleGraph（从 store 读取）
const visibleGraph = computed(
  () => vcsLogStore.logTabs.get(props.logId)?.visibleGraph || null
)

// 加载状态
const isLoading = computed(
  () => vcsLogStore.logTabs.get(props.logId)?.isLoading || false
)

// 加载错误
const loadError = computed(
  () => vcsLogStore.logTabs.get(props.logId)?.loadError || null
)

// 选中的 commit hash
const selectedCommitHash = ref(null)

// 默认过滤条件
function defaultFilter() {
  return {
    branch: [],
    author: [],
    date_after: null,
    date_before: null,
    text: null,
    structure: [],
    parent: null,
    range: null,
    hash: [],
  }
}

// 过滤变更处理
// R4 N-2 修复：原实现只 setFilter + emit，不触发任何加载 → 用户输入过滤词界面无反应
// （过滤功能实际不可用）。现在过滤变更后从第 1 页重新加载。
function onFilterChange(newFilter) {
  vcsLogStore.setFilter(props.logId, newFilter)
  emit('filter-change', props.logId, newFilter)
  loadLogData({ reset: true })
}

// 选中 commit 处理
// VcsLogGraphTable 现在 emit commit 对象（与 CommitHistory 对齐），
// 这里兼容旧的字符串载荷，统一取 hash 写入 store / 详情面板。
function onSelectCommit(payload) {
  const commitHash = typeof payload === 'string' ? payload : (payload?.hash || null)
  selectedCommitHash.value = commitHash
  vcsLogStore.setSelectedCommit(props.logId, commitHash)
}

// ---- 右键菜单（VcsLogContextMenu 接线，对齐 D23 决策）----
const ctxMenu = reactive({
  visible: false,
  x: 0,
  y: 0,
  hash: null,
  isMerge: false,
})
// 3.4.14：多选（旧→新顺序由 GraphTable 归一化）
const selectedHashes = ref([])

function onSelectionChange(hashes) {
  selectedHashes.value = Array.isArray(hashes) ? hashes : []
}

function onContextMenu(payload) {
  // 右键时关闭 tooltip，避免两个浮层重叠
  onHoverEnd()
  ctxMenu.x = payload.x
  ctxMenu.y = payload.y
  ctxMenu.hash = payload.hash
  ctxMenu.isMerge = payload.isMerge === true
  if (Array.isArray(payload.hashes) && payload.hashes.length) {
    selectedHashes.value = payload.hashes
  }
  ctxMenu.visible = true
}

function closeContextMenu() {
  ctxMenu.visible = false
}

// 菜单动作：Panel 内直接消费（R3 H2），编辑器 Tab 与工具窗共享同一实现
function onContextAction(action) {
  // R3 H2：动作在 Panel 内消费，编辑器 Tab 与工具窗两个宿主共享同一实现。
  const hash = ctxMenu.hash
  closeContextMenu()
  handleVcsLogAction(action, hash, [...selectedHashes.value])
}

// ---- Hover tooltip（VcsLogTooltip 接线，500ms 延迟显示 / 200ms 延迟隐藏）----
const TOOLTIP_SHOW_DELAY = 500
const TOOLTIP_HIDE_DELAY = 200

const tooltip = reactive({
  visible: false,
  x: 0,
  y: 0,
  hash: '',
  author: '',
  date: '',
  subject: '',
})

let tooltipShowTimer = null
let tooltipHideTimer = null

function clearTooltipTimers() {
  if (tooltipShowTimer !== null) {
    clearTimeout(tooltipShowTimer)
    tooltipShowTimer = null
  }
  if (tooltipHideTimer !== null) {
    clearTimeout(tooltipHideTimer)
    tooltipHideTimer = null
  }
}

function onHover(payload) {
  clearTooltipTimers()
  // 延迟显示，避免快速划过时闪烁
  tooltipShowTimer = setTimeout(function () {
    tooltipShowTimer = null
    tooltip.x = payload.x
    tooltip.y = payload.y
    tooltip.hash = payload.hash || ''
    tooltip.author = payload.author || ''
    tooltip.date = payload.date || ''
    tooltip.subject = payload.subject || ''
    tooltip.visible = true
  }, TOOLTIP_SHOW_DELAY)
}

function onHoverEnd() {
  clearTooltipTimers()
  if (!tooltip.visible) return
  // 延迟隐藏，避免鼠标在行间移动时闪烁
  tooltipHideTimer = setTimeout(function () {
    tooltipHideTimer = null
    tooltip.visible = false
  }, TOOLTIP_HIDE_DELAY)
}

// 左键点击菜单外 / Esc 关闭右键菜单（自定义浮层无全局点击拦截）
// 注意：右键触发的 mousedown 为 button=2，直接跳过，交由 contextmenu 事件打开菜单；
// 菜单内部点击不关闭，否则 v-if 移除节点会导致 click 动作丢失。
function onDocumentMouseDown(event) {
  if (!ctxMenu.visible) return
  if (event.button !== 0) return
  if (event.target instanceof Element && event.target.closest('.vcslog-ctx-menu')) return
  closeContextMenu()
}

function onDocumentKeyDown(event) {
  if (event.key === 'Escape' && ctxMenu.visible) closeContextMenu()
}

// 分页状态（R4 N-2 修复）：
// - page：当前已加载到第几页（1 起）
// - hasMore：后端 has_more（还有下一页）
// - perPage：每页条数（后端 per_page 上限 1000）
// 原实现固定 page=1 + perPage=200 且忽略 has_more → 超过 200 条 commit 无法翻页。
const PAGE_SIZE = 200
const page = ref(1)
const hasMore = ref(false)
// 请求序号：快速切换过滤/翻页时丢弃过期响应，避免旧响应覆盖新 state（R3 审计 §5 潜在竞态）
let requestSeq = 0

// R2 接线：Log Tab 挂载时主动拉取 commits（含 VisibleGraph 打印元素）+ refs，
// 写入 vcsLog store 供 VcsLogGraphTable / VcsLogDetailPanel 消费。
// 职责内聚在 Panel（Log 容器），避免 EditorPane/RepoView 层层透传。
//
// R4 N-2 修复：支持翻页累积（`reset=false` 时请求下一页）与过滤重载（`reset=true`
// 时回到第 1 页）。后端 node_elements 始终覆盖「第 1 页到当前页」的累积窗口，
// 因此翻页只更新请求页号即可，无需前端拼接图数据。
async function loadLogData({ reset = false } = {}) {
  if (reset) {
    page.value = 1
    hasMore.value = false
  }
  const seq = ++requestSeq
  vcsLogStore.setLoading(props.logId, true)
  vcsLogStore.setLoadError(props.logId, null)
  try {
    const [commitsRes, refsRes] = await Promise.all([
      vcslogCommits(props.logProjectId, {
        page: page.value,
        perPage: PAGE_SIZE,
        filter: currentFilter.value,
      }),
      vcslogRefs(props.logProjectId).catch(() => null),
    ])
    // 过期响应（期间又发起了新请求）直接丢弃，不写入 store
    if (seq !== requestSeq) return
    const payload = commitsRes?.data || commitsRes || {}
    // 后端返回 node_elements / edge_elements（VisibleGraph 打印元素）
    const visibleGraph =
      Array.isArray(payload.node_elements) && payload.node_elements.length > 0
        ? {
            node_elements: payload.node_elements,
            edge_elements: payload.edge_elements || [],
          }
        : null
    vcsLogStore.setVisibleGraph(props.logId, visibleGraph)
    hasMore.value = payload.has_more === true
    const refs = refsRes?.data || refsRes
    if (Array.isArray(refs)) {
      logRefs.value = refs
    }
  } catch (e) {
    if (seq !== requestSeq) return
    vcsLogStore.setLoadError(props.logId, e?.message || t('vcsLog.panel.loadFailed'))
  } finally {
    if (seq === requestSeq) vcsLogStore.setLoading(props.logId, false)
  }
}

onMounted(function () {
  refreshIndexStatus()
  document.addEventListener('mousedown', onDocumentMouseDown)
  document.addEventListener('keydown', onDocumentKeyDown)
  // 兜底自建（双保险）：正常路径由 editor.openVcsLogTab 调 createLogTab，
  // 但 Panel 可能被单独挂载（如恢复的 Tab / 测试直挂）。createLogTab 幂等，
  // 已存在时不重置已加载的图表状态。
  if (!vcsLogStore.logTabs.get(props.logId)) {
    vcsLogStore.createLogTab(props.logProjectId, props.logFilter, props.logId)
  }
  loadLogData()
})

// 组件卸载时清理定时器与全局监听（前端规范 G.MEM.01：先注销监听/定时器再销毁）
onBeforeUnmount(function () {
  if (indexPollTimer) clearTimeout(indexPollTimer)
  clearTooltipTimers()
  document.removeEventListener('mousedown', onDocumentMouseDown)
  document.removeEventListener('keydown', onDocumentKeyDown)
})

// 加载更多（R4 N-2 修复）
// 原实现仅 emit('refresh')，而 EditorPane/RepoView 均无该事件监听 → 死链，
// 超过 PAGE_SIZE 的 commit 永远无法加载。现在 Panel 自行推进页号并拉取，
// 同时保留 emit 供父层感知（不再依赖父层实现加载逻辑）。
function onLoadMore() {
  if (!hasMore.value || isLoading.value) return
  page.value += 1
  emit('refresh', props.logId)
  loadLogData()
}

// 监听 logFilter 变化，初始化 store 中的 filter
watch(
  () => props.logFilter,
  function (newFilter) {
    if (newFilter && !vcsLogStore.logTabs.get(props.logId)?.filter) {
      vcsLogStore.setFilter(props.logId, newFilter)
    }
  },
  { immediate: true }
)

// ---- R3 P2-12：清除 VcsLog 缓存（clearAllCaches 返回的 staleLogIds 消费者）----
// 职责：先调后端 POST /vcslog/cache/invalidate 清空服务端三层缓存，
// 再清空前端 store（logTabs + PermanentGraph），最后关闭所有 stale 的 VcsLog Tab，
// 避免"缓存已清但 UI 仍展示 stale 数据"。
const isClearingCache = ref(false)
// 3.4.18：持久化索引状态（building 时轮询，避免 UI 显示"空 Log"误解）
const indexStatus = ref('')
const indexedCommits = ref(0)
let indexPollTimer = null

const indexStatusText = computed(() => {
  if (indexStatus.value === 'building') return t('vcsLog.panel.indexBuilding')
  if (indexStatus.value === 'ready') return t('vcsLog.panel.indexReady', { count: indexedCommits.value })
  if (indexStatus.value === 'error') return t('vcsLog.panel.indexDegraded')
  return ''
})

async function refreshIndexStatus() {
  try {
    const snapshot = await vcslogIndexStatus(props.logProjectId)
    indexStatus.value = snapshot?.status || ''
    indexedCommits.value = snapshot?.indexed_commits || 0
    if (indexStatus.value === 'building' || indexStatus.value === 'missing') {
      if (indexPollTimer) clearTimeout(indexPollTimer)
      indexPollTimer = setTimeout(refreshIndexStatus, 1000)
    }
  } catch {
    indexStatus.value = ''
  }
}

async function onClearCaches() {
  if (isClearingCache.value) return
  isClearingCache.value = true
  try {
    // 后端缓存清空失败不阻断前端清理（离线时仍可清理本地状态）
    try {
      await vcslogCacheInvalidate()
    } catch {
      // 静默：本地清理照常执行
    }
    const staleLogIds = vcsLogStore.clearAllCaches()
    // 消费 staleLogIds：关闭对应的 editor Tab（vcs-log://<logId> 为 D5 约定路径）
    const editorStore = useEditorStore()
    for (const logId of staleLogIds) {
      try {
        await editorStore.closeTab(`vcs-log://${logId}`)
      } catch {
        // 单个 Tab 关闭失败不影响其余清理
      }
    }
    ElMessage.success(t('vcsLog.panel.cacheCleared', { count: staleLogIds.length }))
  } finally {
    isClearingCache.value = false
  }
}
</script>

<style scoped>
/* VcsLogPanel 主面板样式——IntelliJ 经典 UI 风格（A17） */
.vcslog-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--ide-bg, #f5f5f5);
  color: var(--ide-text, #333);
  font-family: 'Cascadia Mono', 'Consolas', monospace;
  font-size: 13px;
}

/* 工具栏（R3 P2-12：清除缓存按钮） */
.vcslog-toolbar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 2px 8px;
  height: var(--ide-toolbar-height, 28px);
  background: var(--ide-bg-toolbar, #f0f0f0);
  border-bottom: 1px solid var(--ide-border, #d1d5d9);
  flex-shrink: 0;
}

.vcslog-toolbar-btn {
  padding: 2px 8px;
  border: 1px solid var(--ide-border, #d1d5d9);
  background: var(--ide-bg-panel, #fff);
  color: var(--ide-fg, #333);
  cursor: pointer;
  font-size: var(--ide-font-size-small, 12px);
  border-radius: 2px;
  font-family: inherit;
}

.vcslog-toolbar-btn:hover:not(:disabled) {
  background: var(--ide-bg-stripe-hover, #e0e0e0);
}

.vcslog-toolbar-btn:disabled {
  color: var(--ide-fg-secondary, #999);
  cursor: default;
}

.vcslog-content {
  display: flex;
  flex: 1;
  overflow: hidden;
}

.vcslog-graph-area {
  flex: 1;
  overflow: hidden;
  border-right: 1px solid var(--ide-border, #d1d5d9);
}

.vcslog-detail-area {
  width: 400px;
  overflow: auto;
  background: var(--ide-bg, #fff);
}

/* 3.4.18 索引状态 */
.vcslog-index-status {
  margin-left: auto;
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 8px;
  border: 1px solid var(--ide-border);
  color: var(--ide-fg-secondary, #888);
}
.vcslog-index-ready { color: var(--ide-success, #2e7d32); border-color: currentColor; }
.vcslog-index-building { color: var(--ide-warning, #b26a00); border-color: currentColor; }
.vcslog-index-error { color: var(--ide-error, #c62828); border-color: currentColor; }
</style>
