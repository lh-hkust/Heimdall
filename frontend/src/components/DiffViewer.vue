<template>
  <div class="diff-viewer">
    <div v-if="!diff" class="empty">{{ emptyText }}</div>
    <div v-else-if="diff.binary" class="binary">
      <el-empty description="二进制文件，无法显示 Diff" />
    </div>
    <div v-else class="diff-body" ref="scrollContainer" @scroll.passive="onScroll">
      <!-- Virtual scroll window: spacer 占位总行高，确保 scrollHeight 正确 -->
      <div
        class="diff-spacer"
        :style="{ paddingTop: startIndex * ROW_HEIGHT + 'px', paddingBottom: (totalRows - endIndex) * ROW_HEIGHT + 'px' }"
      >
        <div
          class="diff-row"
          :class="rowClass(row)"
          v-for="row in visibleRows"
          :key="row.key"
          :data-row-key="row.key"
          @mousedown="onRowMouseDown($event, row)"
          @mouseenter="onRowMouseEnter(row)"
          @mouseup="onRowMouseUp"
        >
          <span class="line-num left" :class="kindClass(row.left?.kind)">{{ row.left?.num ?? '' }}</span>
          <span class="line-content left" :class="kindClass(row.left?.kind)">{{ row.left?.text ?? '' }}</span>
          <span class="line-num right" :class="kindClass(row.right?.kind)">{{ row.right?.num ?? '' }}</span>
          <span class="line-content right" :class="kindClass(row.right?.kind)">{{ row.right?.text ?? '' }}</span>
        </div>
        <div v-if="totalRows === 0" class="no-change">
          <el-empty description="该文件无变更" />
        </div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, onMounted, ref } from 'vue'

const props = defineProps({
  diff: Object,
  emptyText: { type: String, default: '选择一个变更文件查看 Diff' },
  selectable: { type: Boolean, default: false },
  selectedKeys: { type: Array, default: () => [] },
})
const emit = defineEmits(['select'])

// Virtual scroll state.
const scrollContainer = ref(null)
const scrollTop = ref(0)
const ROW_HEIGHT = 22
const VISIBLE_PAD = 40

// Drag-selection state.
const dragging = ref(false)
const dragAnchor = ref(null)
const lastHoverKey = ref(null)

// Combine left/right lines into unified rows.
const rows = computed(() => {
  const d = props.diff
  if (!d || d.binary) return []
  const out = []
  let li = 0
  let ri = 0
  while (li < d.left_lines.length || ri < d.right_lines.length) {
    const l = d.left_lines[li]
    const r = d.right_lines[ri]
    if (!l) {
      out.push({ key: `r${ri}`, left: null, right: { kind: r.kind, num: r.right_number, text: r.text } })
      ri++
    } else if (!r) {
      out.push({ key: `l${li}`, left: { kind: l.kind, num: l.left_number, text: l.text }, right: null })
      li++
    } else if (l.kind === ' ' && r.kind === ' ') {
      out.push({ key: `c${li}-${ri}`, left: { kind: ' ', num: l.left_number, text: l.text }, right: { kind: ' ', num: r.right_number, text: r.text } })
      li++
      ri++
    } else if (l.kind === '-') {
      out.push({ key: `l${li}`, left: { kind: '-', num: l.left_number, text: l.text }, right: null })
      li++
    } else {
      out.push({ key: `r${ri}`, left: null, right: { kind: '+', num: r.right_number, text: r.text } })
      ri++
    }
  }
  return out
})

const totalRows = computed(() => rows.value.length)

// 提取 start/end 为独立 computed，供模板 spacer 占位使用
const startIndex = computed(() => Math.max(0, Math.floor(scrollTop.value / ROW_HEIGHT) - VISIBLE_PAD))
const endIndex = computed(() => Math.min(totalRows.value, startIndex.value + VISIBLE_PAD * 2 + Math.ceil((scrollContainer.value?.clientHeight || 600) / ROW_HEIGHT) + VISIBLE_PAD))
const visibleRows = computed(() => rows.value.slice(startIndex.value, endIndex.value))

function kindClass(kind) {
  if (kind === '+') return 'plus'
  if (kind === '-') return 'minus'
  return 'context'
}

function onScroll() {
  scrollTop.value = scrollContainer.value?.scrollTop || 0
}

// ---- line selection ----

// A row is "selectable" when it carries a change line (+ or -).
function rowSelectable(row) {
  if (!props.selectable) return false
  return !!(row.left && row.left.kind === '-') || !!(row.right && row.right.kind === '+')
}

function rowClass(row) {
  if (props.selectable && props.selectedKeys.includes(row.key)) return 'selected'
  return ''
}

function rowKeyFromEvent(event) {
  // Find the row element under the pointer.
  const el = event.target.closest('.diff-row')
  if (!el) return null
  return el.dataset.rowKey || null
}

function onRowMouseDown(event, row) {
  if (!props.selectable || !rowSelectable(row)) return
  // 仅当点击发生在行号（选择操作区）时阻止默认行为，行内容区允许选择/复制文本
  if (event.target.closest('.line-num')) {
    event.preventDefault()
  }
  dragging.value = true
  dragAnchor.value = row.key
  lastHoverKey.value = row.key
  if (event.shiftKey) {
    // Range extend from anchor: caller handles via select event.
    emit('select', { key: row.key, mode: 'range', anchor: dragAnchor.value })
  } else if (event.ctrlKey || event.metaKey) {
    emit('select', { key: row.key, mode: 'toggle' })
  } else {
    emit('select', { key: row.key, mode: 'replace', anchor: row.key })
  }
}

function onRowMouseEnter(row) {
  if (!dragging.value || !rowSelectable(row)) return
  if (lastHoverKey.value !== row.key) {
    lastHoverKey.value = row.key
    emit('select', { key: row.key, mode: 'drag', anchor: dragAnchor.value })
  }
}

function onRowMouseUp() {
  dragging.value = false
}

onMounted(() => {
  scrollTop.value = 0
})
</script>

<style scoped>
.diff-viewer { height: 100%; display: flex; flex-direction: column; }
.diff-body { flex: 1; overflow: auto; font-family: 'Cascadia Mono', Consolas, monospace; font-size: 12px; }
.diff-spacer { min-width: max-content; }
.diff-row { display: flex; min-height: 22px; line-height: 22px; min-width: max-content; }
.line-num { width: 48px; text-align: right; padding-right: 6px; color: var(--el-text-color-secondary); user-select: none; flex-shrink: 0; }
.line-content { flex: 1; min-width: 0; white-space: pre; }
.line-content.left { border-right: 1px solid var(--el-border-color-lighter); }
.line-num.left { border-right: 1px solid var(--el-border-color-lighter); }
.line-content.left.plus, .line-content.right.plus { background: var(--el-color-success-light-8); }
.line-content.left.minus, .line-content.right.minus { background: var(--el-color-danger-light-9); }
.line-content.left.context, .line-content.right.context { background: var(--el-bg-color); }
.line-num.left.plus { background: var(--el-color-success-light-7); }
.line-num.left.minus { background: var(--el-color-danger-light-7); }
.diff-row.selected .line-content { background: var(--el-color-warning-light-9) !important; }
.diff-row.selected .line-num { background: var(--el-color-warning-light-8) !important; }
.diff-row.selected { box-shadow: inset 3px 0 0 var(--el-color-warning); }
.empty, .binary { height: 100%; display: flex; align-items: center; justify-content: center; color: var(--el-text-color-secondary); }
.no-change { padding: 20px; }
</style>
