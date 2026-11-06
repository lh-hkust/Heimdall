<template>
  <el-dialog
    :model-value="modelValue"
    title="分支管理"
    width="880px"
    top="6vh"
    class="branch-manager"
    data-testid="branch-manager"
    @update:model-value="$emit('update:modelValue', $event)"
    @opened="onOpened"
    @closed="onClosed"
  >
    <div class="bm-body">
      <div class="bm-left">
        <el-input
          ref="searchRef"
          v-model="query"
          size="small"
          clearable
          placeholder="搜索分支 / Tag（支持简写，如 frt）"
          data-testid="branch-manager-search"
          @keydown.down.prevent="move(1)"
          @keydown.up.prevent="move(-1)"
          @keydown.enter.prevent="activateSelected"
          @keydown.esc.stop.prevent="close"
        />
        <div ref="listRef" class="bm-groups" data-testid="branch-manager-list" @scroll="onScroll">
          <div v-if="!rows.length" class="bm-empty" data-testid="branch-manager-empty">
            无匹配结果
          </div>
          <template v-else>
            <div class="bm-spacer" :style="{ height: topPad + 'px' }"></div>
            <div
              v-for="row in visibleRows"
              :key="row.key"
              class="bm-row"
              :class="rowClass(row)"
              :style="{ height: ROW_H + 'px' }"
              :data-testid="row.type === 'branch' ? 'branch-row' : row.type === 'tag' ? 'tag-row' : 'branch-group'"
              :data-name="row.name || ''"
              :data-kind="row.kind || ''"
              @click="selectRow(row)"
              @dblclick="activateRow(row)"
              @contextmenu.prevent="openContextMenu($event, row)"
            >
              <template v-if="row.type === 'group'">
                <span class="bm-group-title">{{ row.title }} ({{ row.count }})</span>
              </template>
              <template v-else>
                <span class="bm-icon">{{ row.type === 'tag' ? '🏷' : row.kind === 'remote' ? '☁' : '⑂' }}</span>
                <span class="bm-name">
                  <template v-for="(seg, i) in row.segments" :key="i">
                    <mark v-if="seg.hit" class="bm-hit">{{ seg.text }}</mark>
                    <span v-else>{{ seg.text }}</span>
                  </template>
                </span>
                <el-tag v-if="row.current" size="small" type="success" class="bm-badge">当前</el-tag>
                <span v-if="row.type === 'branch' && row.remote" class="bm-upstream">{{ row.remote }}</span>
                <span v-if="row.type === 'branch'" class="bm-meta">
                  {{ row.last_commit }} · {{ row.last_author }} · {{ row.last_date }}
                </span>
                <span v-if="row.type === 'tag' && row.annotated" class="bm-meta">annotated</span>
              </template>
            </div>
            <div class="bm-spacer" :style="{ height: bottomPad + 'px' }"></div>
          </template>
        </div>
        <div class="bm-tip">双击切换 / 从远程创建跟踪分支；↑↓ 选择，Enter 执行，Ctrl+F 搜索，Esc 关闭</div>
      </div>

      <div
        v-if="ctx.visible"
        class="bm-context"
        data-testid="branch-context-menu"
        :style="{ left: ctx.x + 'px', top: ctx.y + 'px' }"
        @click.stop
      >
        <button
          v-if="ctx.row && ctx.row.type === 'branch' && !ctx.row.current"
          class="bm-ctx-item"
          @click="ctxAction('activate')"
        >
{{ ctx.row.kind === 'remote' ? '创建跟踪分支' : '切换到此分支' }}
</button>
        <button
          v-if="ctx.row && ctx.row.type === 'branch' && ctx.row.kind === 'local'"
          class="bm-ctx-item"
          @click="ctxAction('rename')"
        >
重命名
</button>
        <button
          v-if="ctx.row && ctx.row.type === 'branch' && ctx.row.kind === 'local' && !ctx.row.current"
          class="bm-ctx-item danger"
          @click="ctxAction('delete')"
        >
删除
</button>
        <button
          v-if="ctx.row && ctx.row.type === 'branch'"
          class="bm-ctx-item"
          @click="ctxAction('compare')"
        >
对比
</button>
        <button
          v-if="ctx.row && ctx.row.type === 'tag'"
          class="bm-ctx-item"
          @click="ctxAction('open-tags')"
        >
Tag 管理
</button>
      </div>

      <div class="bm-right" data-testid="branch-manager-detail">
        <template v-if="selected">
          <h4 class="bm-detail-title">{{ selected.name }}</h4>
          <div class="bm-detail-row"><span>类型</span><b>{{ typeLabel(selected) }}</b></div>
          <div v-if="selected.type === 'branch'" class="bm-detail-row"><span>当前分支</span><b>{{ selected.current ? '是' : '否' }}</b></div>
          <div v-if="selected.type === 'branch'" class="bm-detail-row"><span>Upstream</span><b>{{ selected.remote || '（未设置）' }}</b></div>
          <div v-if="selected.type === 'branch'" class="bm-detail-row"><span>最近提交</span><b>{{ selected.last_commit || '—' }}</b></div>
          <div v-if="selected.type === 'branch'" class="bm-detail-row"><span>作者</span><b>{{ selected.last_author || '—' }}</b></div>
          <div v-if="selected.type === 'branch'" class="bm-detail-row"><span>时间</span><b>{{ selected.last_date || '—' }}</b></div>
          <div v-if="selected.type === 'tag'" class="bm-detail-row"><span>目标</span><b>{{ selected.target }}</b></div>
          <div v-if="selected.type === 'tag'" class="bm-detail-row"><span>annotated</span><b>{{ selected.annotated ? '是' : '否' }}</b></div>
          <div v-if="selected.type === 'tag'" class="bm-detail-row"><span>已推送</span><b>{{ selected.pushed ? '是' : '否' }}</b></div>
          <div class="bm-detail-actions">
            <el-button
              v-if="selected.type === 'branch' && !selected.current"
              size="small"
              type="primary"
              data-testid="branch-manager-checkout"
              @click="activateRow(selected)"
            >
{{ selected.kind === 'remote' ? '创建本地分支' : '切换到此分支' }}
</el-button>
            <el-button
              v-if="selected.type === 'branch' && selected.kind === 'local'"
              size="small"
              data-testid="branch-manager-rename"
              @click="renameSelected"
            >
重命名
</el-button>
            <el-button
              v-if="selected.type === 'branch' && selected.kind === 'local' && !selected.current"
              size="small"
              type="danger"
              data-testid="branch-manager-delete"
              @click="deleteSelected"
            >
删除
</el-button>
            <el-button
              v-if="selected.type === 'branch'"
              size="small"
              data-testid="branch-manager-compare"
              @click="$emit('compare', selected.name)"
            >
对比
</el-button>
            <el-button size="small" data-testid="branch-manager-open-tags" @click="$emit('open-tags')">Tag 管理</el-button>
          </div>
        </template>
        <div v-else class="bm-detail-empty">选择左侧分支查看详情</div>
      </div>
    </div>

    <template #footer>
      <el-button @click="close">关闭</el-button>
      <el-button data-testid="branch-manager-new" @click="openCreate">新建分支</el-button>
    </template>
  </el-dialog>

  <!-- 新建分支（可选远程起点 + 显式跟踪） -->
  <el-dialog v-model="createVisible" title="新建分支" width="480px" append-to-body>
    <el-form label-width="90px">
      <el-form-item label="分支名" required>
        <el-input v-model="createName" data-testid="branch-manager-create-name" placeholder="feature/my-branch" />
      </el-form-item>
      <el-form-item label="起点">
        <el-select v-model="createStart" clearable filterable style="width: 100%" data-testid="branch-manager-create-start">
          <el-option label="HEAD（当前提交）" value="HEAD" />
          <el-option v-for="b in startChoices" :key="b.key" :label="b.label" :value="b.value" />
        </el-select>
      </el-form-item>
      <el-form-item label="跟踪远程">
        <el-switch v-model="createTrack" :disabled="!isRemoteStart" />
        <span v-if="isRemoteStart" class="bm-hint">显式 --track（不依赖 autoSetupMerge）</span>
        <span v-else class="bm-hint">仅远程分支起点可建立跟踪</span>
      </el-form-item>
      <el-form-item label="创建后切换">
        <el-switch v-model="createCheckout" />
      </el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="createVisible = false">取消</el-button>
      <el-button type="primary" :loading="creating" data-testid="branch-manager-create-confirm" @click="doCreate">创建</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { useRepoStore } from '../stores/repo'

const props = defineProps({ modelValue: { type: Boolean, default: false } })
const emit = defineEmits(['update:modelValue', 'changed', 'compare', 'open-tags'])

const repo = useRepoStore()
const ROW_H = 30
const LIST_H = 430
const OVERSCAN = 6

const query = ref('')
const rows = ref([])
const selectedKey = ref('')
const scrollTop = ref(0)
const listRef = ref(null)
const searchRef = ref(null)
const loading = ref(false)
const createVisible = ref(false)
const createName = ref('')
const createStart = ref('HEAD')
const createTrack = ref(false)
const createCheckout = ref(true)
const creating = ref(false)
const ctx = ref({ visible: false, x: 0, y: 0, row: null })

const selected = computed(() => rows.value.find((r) => r.key === selectedKey.value && r.type !== 'group') || null)
const isRemoteStart = computed(() => {
  const b = rows.value.find((r) => r.key === `branch:${createStart.value}`)
  return !!b && b.kind === 'remote'
})

function fuzzyIndexes(name, q) {
  if (!q) return []
  const lower = name.toLowerCase()
  const needle = q.toLowerCase()
  const hits = []
  let i = 0
  for (let j = 0; j < lower.length && i < needle.length; j++) {
    if (lower[j] === needle[i]) {
      hits.push(j)
      i++
    }
  }
  return i === needle.length ? hits : null
}

function segmentsOf(name, q, hits) {
  if (!hits || !hits.length) return [{ text: name, hit: false }]
  const out = []
  let cursor = 0
  for (const idx of hits) {
    if (idx > cursor) out.push({ text: name.slice(cursor, idx), hit: false })
    out.push({ text: name[idx], hit: true })
    cursor = idx + 1
  }
  if (cursor < name.length) out.push({ text: name.slice(cursor), hit: false })
  return out
}

function buildRows() {
  const q = query.value.trim()
  const groups = [
    { key: 'g:local', title: '本地分支', type: 'local' },
    { key: 'g:remote', title: '远程分支', type: 'remote' },
    { key: 'g:tags', title: 'Tags', type: 'tag' },
  ]
  const next = []
  for (const g of groups) {
    let items = []
    if (g.type === 'tag') {
      items = (repo.tags || []).map((t) => ({
        key: `tag:${t.name}`,
        type: 'tag',
        name: t.name,
        target: t.target,
        annotated: !!t.annotated,
        pushed: !!t.pushed,
        segments: segmentsOf(t.name, q, fuzzyIndexes(t.name, q)),
      }))
      if (q) items = items.filter((i) => fuzzyIndexes(i.name, q))
    } else {
      items = (repo.branches || [])
        .filter((b) => (b.kind || 'local') === g.type)
        .map((b) => ({
          key: `branch:${b.name}`,
          type: 'branch',
          kind: g.type,
          name: b.name,
          current: !!b.current,
          remote: b.remote || '',
          last_commit: b.last_commit || '',
          last_author: b.last_author || '',
          last_date: b.last_date || '',
          segments: segmentsOf(b.name, q, fuzzyIndexes(b.name, q)),
        }))
      if (q) items = items.filter((i) => fuzzyIndexes(i.name, q))
    }
    if (!items.length) continue
    next.push({ key: g.key, type: 'group', title: g.title, count: items.length })
    next.push(...items)
  }
  // 保持选中项存在；搜索过滤后若选中项消失，选中首个可执行项
  if (!next.some((r) => r.key === selectedKey.value)) {
    selectedKey.value = (next.find((r) => r.type !== 'group') || {}).key || ''
  }
  rows.value = next
}

const visibleRange = computed(() => {
  const total = rows.value.length
  if (total <= 120) return [0, total]
  const start = Math.max(0, Math.floor(scrollTop.value / ROW_H) - OVERSCAN)
  const count = Math.ceil(LIST_H / ROW_H) + OVERSCAN * 2
  return [start, Math.min(total, start + count)]
})
const visibleRows = computed(() => rows.value.slice(visibleRange.value[0], visibleRange.value[1]))
const topPad = computed(() => (rows.value.length <= 120 ? 0 : visibleRange.value[0] * ROW_H))
const bottomPad = computed(() =>
  rows.value.length <= 120 ? 0 : Math.max(0, (rows.value.length - visibleRange.value[1]) * ROW_H),
)

function onScroll(e) {
  scrollTop.value = e.target.scrollTop
}

function rowClass(row) {
  return {
    'bm-row-group': row.type === 'group',
    'bm-row-selected': row.key === selectedKey.value && row.type !== 'group',
    'bm-row-current': row.current,
    'bm-row-tag': row.type === 'tag',
  }
}

function typeLabel(row) {
  if (row.type === 'tag') return 'Tag'
  return row.kind === 'remote' ? '远程分支' : '本地分支'
}

function selectRow(row) {
  if (row.type === 'group') return
  selectedKey.value = row.key
}

/** 3.4.20：右键菜单（checkout / rename / delete / compare）。 */
function openContextMenu(event, row) {
  if (!row || row.type === 'group') return
  selectedKey.value = row.key
  ctx.value = { visible: true, x: event.clientX, y: event.clientY, row }
}

function closeContextMenu() {
  ctx.value = { visible: false, x: 0, y: 0, row: null }
}

async function ctxAction(kind) {
  const row = ctx.value.row
  closeContextMenu()
  if (!row) return
  if (kind === 'activate') await activateRow(row)
  else if (kind === 'rename') await renameSelected()
  else if (kind === 'delete') await deleteSelected()
  else if (kind === 'compare') emit('compare', row.name)
  else if (kind === 'open-tags') emit('open-tags')
}

function move(delta) {
  const selectable = rows.value.filter((r) => r.type !== 'group')
  if (!selectable.length) return
  const idx = selectable.findIndex((r) => r.key === selectedKey.value)
  const next = idx < 0 ? 0 : Math.min(selectable.length - 1, Math.max(0, idx + delta))
  selectedKey.value = selectable[next].key
  scrollToSelected()
}

function scrollToSelected() {
  const el = listRef.value
  if (!el) return
  const idx = rows.value.findIndex((r) => r.key === selectedKey.value)
  if (idx < 0) return
  const top = idx * ROW_H
  if (top < el.scrollTop) el.scrollTop = top
  else if (top + ROW_H > el.scrollTop + LIST_H) el.scrollTop = top + ROW_H - LIST_H
}

function activateSelected() {
  const row = selected.value
  if (row) activateRow(row)
}

async function activateRow(row) {
  if (!row || row.type === 'group') return
  selectedKey.value = row.key
  if (row.type === 'tag') return
  if (row.kind === 'remote') return createFromRemote(row.name)
  if (row.current) return
  return checkoutLocal(row.name)
}

function hasChanges() {
  const s = repo.status
  return !!(s && (s.staged?.length || s.unstaged?.length || s.untracked?.length || s.conflicted?.length))
}

async function checkoutLocal(name) {
  let strategy = 'none'
  if (hasChanges()) {
    try {
      await ElMessageBox.confirm(
        `工作区有未提交变更，切换到 ${name} 需要选择处理方式。`,
        '切换分支',
        {
          distinguishCancelAndClose: true,
          confirmButtonText: '智能切换（暂存 → 切换 → 恢复）',
          cancelButtonText: '强制切换（丢弃变更）',
          type: 'warning',
        },
      )
      strategy = 'smart'
    } catch (e) {
      if (e !== 'cancel') return
      strategy = 'force'
    }
  }
  try {
    const result = await repo.checkout(name, strategy)
    if (result?.final_state === 'kept_stashed') ElMessage.warning('已切换，变更保留在 stash 中')
    else ElMessage.success(`已切换到 ${name}`)
    await refreshLists()
    emit('changed')
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '切换分支失败')
  }
}

async function createFromRemote(remoteName) {
  const local = remoteName.replace(/^[^/]+\//, '')
  if (!local) return
  if ((repo.branches || []).some((b) => (b.kind || 'local') === 'local' && b.name === local)) {
    ElMessage.warning(`本地已存在分支 ${local}，不会覆盖`)
    return
  }
  try {
    await repo.doCreateBranchTracked(local, remoteName, true, true)
    ElMessage.success(`已从 ${remoteName} 创建 ${local} 并设置跟踪`)
    await refreshLists()
    emit('changed')
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '创建跟踪分支失败')
  }
}

async function renameSelected() {
  const row = selected.value
  if (!row || row.kind !== 'local') return
  try {
    const { value } = await ElMessageBox.prompt('新分支名', '重命名分支', {
      inputValue: row.name,
      confirmButtonText: '重命名',
      cancelButtonText: '取消',
    })
    const next = (value || '').trim()
    if (!next || next === row.name) return
    await repo.renameBranch(row.name, next)
    ElMessage.success(`已重命名为 ${next}`)
    selectedKey.value = `branch:${next}`
    await refreshLists()
    emit('changed')
  } catch (e) {
    if (e !== 'cancel' && e !== 'close') {
      ElMessage.error(e?.response?.data?.error?.message || '重命名失败')
    }
  }
}

async function deleteSelected() {
  const row = selected.value
  if (!row || row.kind !== 'local' || row.current) return
  try {
    await ElMessageBox.confirm(`确定删除分支 ${row.name}？`, '删除分支', {
      type: 'warning',
      confirmButtonText: '删除',
      cancelButtonText: '取消',
    })
    await repo.deleteBranch(row.name, false)
    ElMessage.success('分支已删除')
  } catch (e) {
    if (e === 'cancel' || e === 'close') return
    if (e?.response?.data?.error?.code === 'BRANCH_UNMERGED') {
      try {
        await ElMessageBox.confirm(
          `分支 ${row.name} 尚未合并，强制删除将丢失这些提交，确认继续？`,
          '强制删除分支',
          { type: 'warning', confirmButtonText: '强制删除', cancelButtonText: '取消' },
        )
        await repo.deleteBranch(row.name, true)
        ElMessage.success('分支已强制删除')
      } catch (e2) {
        if (e2 !== 'cancel' && e2 !== 'close') ElMessage.error('强制删除失败')
        return
      }
    } else {
      ElMessage.error(e?.response?.data?.error?.message || '删除分支失败')
      return
    }
  }
  await refreshLists()
  emit('changed')
}

function openCreate() {
  createName.value = ''
  createStart.value = 'HEAD'
  createTrack.value = false
  createCheckout.value = true
  createVisible.value = true
}

const startChoices = computed(() =>
  (repo.branches || [])
    .filter((b) => (b.kind || 'local') === 'remote')
    .map((b) => ({ key: `branch:${b.name}`, label: b.name, value: b.name }))
    .concat(
      (repo.branches || [])
        .filter((b) => (b.kind || 'local') === 'local')
        .map((b) => ({ key: `branch:${b.name}`, label: `${b.name}（本地）`, value: b.name })),
    ),
)

watch(createStart, (v) => {
  if (!v || v === 'HEAD' || !(repo.branches || []).some((b) => b.name === v && b.kind === 'remote')) {
    createTrack.value = false
  } else {
    createTrack.value = true
    if (!createName.value) createName.value = v.replace(/^[^/]+\//, '')
  }
})

async function doCreate() {
  const name = createName.value.trim()
  if (!name) {
    ElMessage.warning('请输入分支名')
    return
  }
  const start = createStart.value && createStart.value !== 'HEAD' ? createStart.value : null
  const track = createTrack.value && start ? true : null
  creating.value = true
  try {
    await repo.doCreateBranchTracked(name, start, createCheckout.value, track)
    ElMessage.success(`分支 ${name} 已创建`)
    createVisible.value = false
    selectedKey.value = `branch:${name}`
    await refreshLists()
    emit('changed')
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '创建分支失败')
  } finally {
    creating.value = false
  }
}

async function refreshLists() {
  const t0 = performance.now()
  // 首屏：先用 store 中已有数据立即构建（打开 < 200ms 的关键路径），
  // 再后台拉取全量（scope=all）+ tags 并重建；避免对话框空白等待网络。
  buildRows()
  if (import.meta.env.VITE_E2E === '1' && typeof window !== 'undefined') {
    window.__bmOpenMs = performance.now() - t0
  }
  loading.value = true
  try {
    await Promise.allSettled([repo.loadBranchesAll(), repo.loadTags()])
    buildRows()
  } finally {
    loading.value = false
  }
}

function close() {
  emit('update:modelValue', false)
}

function onKeydown(e) {
  if (!props.modelValue) return
  if (e.key === 'ArrowDown') {
    e.preventDefault()
    move(1)
  } else if (e.key === 'ArrowUp') {
    e.preventDefault()
    move(-1)
  } else if (e.key === 'Enter') {
    e.preventDefault()
    activateSelected()
  } else if (e.key === 'Escape') {
    e.preventDefault()
    close()
  } else if ((e.ctrlKey || e.metaKey) && (e.key === 'f' || e.key === 'F')) {
    e.preventDefault()
    searchRef.value?.focus()
  }
}

function onOpened() {
  document.addEventListener('keydown', onKeydown)
  document.addEventListener('click', closeContextMenu)
  refreshLists().then(() => nextTick(() => listRef.value?.focus?.()))
}

function onClosed() {
  document.removeEventListener('keydown', onKeydown)
  document.removeEventListener('click', closeContextMenu)
  closeContextMenu()
  query.value = ''
  scrollTop.value = 0
}

onBeforeUnmount(() => {
  document.removeEventListener('keydown', onKeydown)
  document.removeEventListener('click', closeContextMenu)
})

watch(query, () => {
  const t0 = performance.now()
  buildRows()
  // VITE_E2E 测试构建暴露过滤耗时（与 main.js 的 `__pinia` 同属测试观测钩子；
  // 生产 dist 不含该分支），供 3.4.20「搜索响应 < 50ms（1000 分支）」断言使用。
  if (import.meta.env.VITE_E2E === '1' && typeof window !== 'undefined') {
    window.__bmFilterMs = performance.now() - t0
  }
})
watch(() => props.modelValue, (v) => {
  if (v) buildRows()
})
</script>

<style scoped>
.bm-body {
  display: flex;
  gap: 16px;
  min-height: 460px;
}
.bm-left {
  flex: 1 1 62%;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.bm-groups {
  flex: 1;
  overflow: auto;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 4px;
  height: 430px;
  outline: none;
}
.bm-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px;
  cursor: pointer;
  font-size: 13px;
  white-space: nowrap;
  overflow: hidden;
}
.bm-row:hover {
  background: var(--el-fill-color-light);
}
.bm-row-group {
  background: var(--el-fill-color-lighter);
  font-weight: 600;
  color: var(--el-text-color-secondary);
  cursor: default;
  position: sticky;
  top: 0;
  z-index: 1;
}
.bm-row-selected {
  background: var(--el-color-primary-light-9);
}
.bm-row-current .bm-name {
  color: var(--el-color-success);
  font-weight: 600;
}
.bm-icon {
  width: 16px;
  flex-shrink: 0;
}
.bm-name {
  font-family: monospace;
  overflow: hidden;
  text-overflow: ellipsis;
}
.bm-hit {
  background: var(--el-color-warning-light-7);
  color: inherit;
  padding: 0;
}
.bm-badge {
  margin-left: 4px;
}
.bm-upstream,
.bm-meta {
  margin-left: auto;
  color: var(--el-text-color-secondary);
  font-size: 12px;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 45%;
}
.bm-meta {
  margin-left: 12px;
  color: var(--el-text-color-placeholder);
}
.bm-empty {
  padding: 24px;
  text-align: center;
  color: var(--el-text-color-secondary);
}
.bm-spacer {
  width: 100%;
}
.bm-tip {
  font-size: 12px;
  color: var(--el-text-color-placeholder);
}
.bm-right {
  flex: 1 1 38%;
  border-left: 1px solid var(--el-border-color-lighter);
  padding-left: 16px;
  min-width: 0;
}
.bm-detail-title {
  margin: 0 0 12px;
  font-family: monospace;
  word-break: break-all;
}
.bm-detail-row {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  font-size: 12px;
  padding: 6px 0;
  border-bottom: 1px dashed var(--el-border-color-lighter);
}
.bm-detail-row span {
  color: var(--el-text-color-secondary);
}
.bm-detail-row b {
  font-weight: 500;
  word-break: break-all;
  text-align: right;
}
.bm-detail-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 16px;
}
.bm-detail-empty {
  color: var(--el-text-color-secondary);
  font-size: 13px;
  padding-top: 24px;
}
.bm-context {
  position: fixed;
  z-index: 3000;
  background: var(--el-bg-color-overlay);
  border: 1px solid var(--el-border-color-light);
  border-radius: 4px;
  box-shadow: var(--el-box-shadow-light);
  padding: 4px;
  min-width: 150px;
}
.bm-ctx-item {
  display: block;
  width: 100%;
  text-align: left;
  border: none;
  background: transparent;
  color: var(--el-text-color-regular);
  padding: 6px 10px;
  font-size: 13px;
  cursor: pointer;
  border-radius: 3px;
}
.bm-ctx-item:hover {
  background: var(--el-fill-color-light);
}
.bm-ctx-item.danger {
  color: var(--el-color-danger);
}
.bm-hint {
  margin-left: 8px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
</style>