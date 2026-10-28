<template>
  <div class="diff-viewer">
    <div v-if="!diff" class="empty">{{ emptyText }}</div>
    <div v-else-if="diff.binary" class="binary">
      <el-empty description="二进制文件，无法显示 Diff" />
    </div>
    <div v-else class="diff-body" ref="scrollContainer" @scroll.passive="onScroll">
      <div
        class="diff-spacer"
        :style="{ paddingTop: startIndex * ROW_HEIGHT + 'px', paddingBottom: (totalRows - endIndex) * ROW_HEIGHT + 'px' }"
      >
        <template v-for="(row, idx) in visibleRows" :key="row.key">
          <!-- 折叠未变更区域：连续 N+ 行未变更折叠为单行省略 -->
          <div
            v-if="row.collapsed"
            class="diff-row collapsed-row"
            :data-row-key="row.key"
            @click="expandCollapsed(row.startIdx, row.endIdx)"
          >
            <span class="collapsed-label">… {{ row.endIdx - row.startIdx }} 行未变更 …</span>
          </div>
          <div
            v-else
            class="diff-row"
            :class="rowClass(row)"
            :data-row-key="row.key"
            @mousedown="onRowMouseDown($event, row)"
            @mouseenter="onRowMouseEnter(row)"
            @mouseup="onRowMouseUp"
          >
            <span class="line-num left" :class="kindClass(row.left?.kind)">{{ row.left?.num ?? '' }}</span>
            <span class="line-content left" :class="kindClass(row.left?.kind)">
              <template v-if="showInner && row.left && row.left.inner && row.left.inner.length">
                <template v-for="(seg, i) in renderFragments(row.left.text, row.left.inner, 'left')" :key="i">
                  <span v-if="seg.kind === 'minus'" class="word-frag minus">{{ seg.text }}</span>
                  <span v-else>{{ seg.text }}</span>
                </template>
              </template>
              <template v-else>{{ row.left?.text ?? '' }}</template>
            </span>
            <span class="line-num right" :class="kindClass(row.right?.kind)">{{ row.right?.num ?? '' }}</span>
            <span class="line-content right" :class="kindClass(row.right?.kind)">
              <template v-if="showInner && row.right && row.right.inner && row.right.inner.length">
                <template v-for="(seg, i) in renderFragments(row.right.text, row.right.inner, 'right')" :key="i">
                  <span v-if="seg.kind === 'plus'" class="word-frag plus">{{ seg.text }}</span>
                  <span v-else>{{ seg.text }}</span>
                </template>
              </template>
              <template v-else>{{ row.right?.text ?? '' }}</template>
            </span>
          </div>
        </template>
        <div v-if="totalRows === 0" class="no-change">
          <el-empty description="该文件无变更" />
        </div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, ref } from 'vue'

const props = defineProps({
  diff: Object,
  emptyText: { type: String, default: '选择一个变更文件查看 Diff' },
  selectable: { type: Boolean, default: false },
  selectedKeys: { type: Array, default: () => [] },
  // HighlightPolicy: 'by_line' | 'by_word' | 'by_char' | 'none'
  // by_word/by_char 需后端填充 inner_fragments，by_line/none 仅整行背景色
  highlight: { type: String, default: 'by_word' },
  // 折叠阈值：连续 N+ 行未变更折叠为单行省略（0 表示不折叠）
  collapseThreshold: { type: Number, default: 6 },
})
const emit = defineEmits(['select'])

// 虚拟滚动状态
const scrollContainer = ref(null)
const scrollTop = ref(0)
const ROW_HEIGHT = 22
const VISIBLE_PAD = 40

// 拖拽选择状态
const dragging = ref(false)
const dragAnchor = ref(null)
const lastHoverKey = ref(null)

// 折叠展开状态：已展开的折叠块（按起始 index）
const expandedBlocks = ref(new Set())

// UTF-8 字节解码器（后端 inner_fragments 的 start/end offset 是字节偏移）
const decoder = new TextDecoder('utf-8')

// 把 left_lines / right_lines 对齐为统一行
// 同时计算连续未变更行块（kind === ' '）的折叠
const rows = computed(() => {
  const d = props.diff
  if (!d || d.binary) return []
  const out = []
  let li = 0
  let ri = 0
  let rowIdx = 0
  while (li < d.left_lines.length || ri < d.right_lines.length) {
    const l = d.left_lines[li]
    const r = d.right_lines[ri]
    if (!l) {
      out.push(buildRow(`r${ri}`, null, r, rowIdx++))
      ri++
    } else if (!r) {
      out.push(buildRow(`l${li}`, l, null, rowIdx++))
      li++
    } else if (l.kind === ' ' && r.kind === ' ') {
      out.push(buildRow(`c${li}-${ri}`, l, r, rowIdx++))
      li++
      ri++
    } else if (l.kind === '-') {
      out.push(buildRow(`l${li}`, l, null, rowIdx++))
      li++
    } else {
      out.push(buildRow(`r${ri}`, null, r, rowIdx++))
      ri++
    }
  }
  return out
})

function buildRow(key, l, r, idx) {
  return {
    key,
    idx,
    left: l ? {
      kind: l.kind,
      num: l.left_number,
      text: l.text,
      inner: l.inner_fragments || [],
    } : null,
    right: r ? {
      kind: r.kind,
      num: r.right_number,
      text: r.text,
      inner: r.inner_fragments || [],
    } : null,
    collapsed: false,
    startIdx: idx,
    endIdx: idx,
  }
}

// 折叠连续未变更行：把连续 N+ 行的未变更合并为 1 个 collapsed row
const collapsedRows = computed(() => {
  if (props.collapseThreshold <= 0) return rows.value
  const result = []
  let i = 0
  while (i < rows.value.length) {
    const r = rows.value[i]
    const isUnchanged = r.left?.kind === ' ' && r.right?.kind === ' '
    if (isUnchanged) {
      // 计算连续未变更块
      let j = i
      while (j < rows.value.length) {
        const rr = rows.value[j]
        if (!(rr.left?.kind === ' ' && rr.right?.kind === ' ')) break
        j++
      }
      const blockLen = j - i
      if (blockLen > props.collapseThreshold) {
        // 首行保留作为上下文
        result.push(rows.value[i])
        const isExpanded = expandedBlocks.value.has(i)
        if (!isExpanded) {
          // 中间折叠为 1 行
          result.push({
            key: `collapsed-${i}-${j}`,
            idx: i + 1,
            left: null,
            right: null,
            collapsed: true,
            startIdx: i + 1,
            endIdx: j - 1,
          })
        } else {
          // 已展开：原样插入中间所有行
          for (let k = i + 1; k < j - 1; k++) {
            result.push(rows.value[k])
          }
        }
        // 尾行保留
        if (j - 1 > i) {
          result.push(rows.value[j - 1])
        }
        i = j
      } else {
        result.push(r)
        i++
      }
    } else {
      result.push(r)
      i++
    }
  }
  return result
})

// P2-E：highlight prop 真正生效——仅 by_word / by_char 渲染行内片段；
// by_line / none 只保留整行背景色（后端也不会填充 inner_fragments）。
const showInner = computed(() => props.highlight === 'by_word' || props.highlight === 'by_char')

const totalRows = computed(() => collapsedRows.value.length)

const startIndex = computed(() => Math.max(0, Math.floor(scrollTop.value / ROW_HEIGHT) - VISIBLE_PAD))
const endIndex = computed(() => Math.min(totalRows.value, startIndex.value + VISIBLE_PAD * 2 + Math.ceil((scrollContainer.value?.clientHeight || 600) / ROW_HEIGHT) + VISIBLE_PAD))
const visibleRows = computed(() => collapsedRows.value.slice(startIndex.value, endIndex.value))

function kindClass(kind) {
  if (kind === '+') return 'plus'
  if (kind === '-') return 'minus'
  return 'context'
}

function onScroll() {
  scrollTop.value = scrollContainer.value?.scrollTop || 0
}

// 把 inner_fragments 渲染为分段 span
// 返回 [{text, kind: 'plus' | 'minus' | 'context'}] 数组
// 后端 inner_fragments 的 start_offset/end_offset 是字节偏移，需按 UTF-8 字节切片。
function renderFragments(text, fragments, side) {
  if (!text || !fragments || !fragments.length) return [{ text, kind: 'context' }]
  const result = []
  const bytes = new TextEncoder().encode(text)
  let cursor = 0
  for (const f of fragments) {
    const start = side === 'left' ? f.start_offset1 : f.start_offset2
    const end = side === 'left' ? f.end_offset1 : f.end_offset2
    // 防止越界（后端 offset 基于原文本字节长度，安全钳制）
    const s = Math.max(0, Math.min(start, bytes.length))
    const e = Math.max(s, Math.min(end, bytes.length))
    if (s > cursor) {
      result.push({ text: sliceBytes(bytes, cursor, s), kind: 'context' })
    }
    result.push({ text: sliceBytes(bytes, s, e), kind: side === 'left' ? 'minus' : 'plus' })
    cursor = e
  }
  if (cursor < bytes.length) {
    result.push({ text: sliceBytes(bytes, cursor, bytes.length), kind: 'context' })
  }
  return result
}

function sliceBytes(bytes, start, end) {
  const sub = bytes.subarray(start, end)
  try {
    return decoder.decode(sub)
  } catch (_) {
    return ''
  }
}

function rowClass(row) {
  if (props.selectable && props.selectedKeys.includes(row.key)) return 'selected'
  return ''
}

function rowSelectable(row) {
  if (!props.selectable) return false
  return !!(row.left && row.left.kind === '-') || !!(row.right && row.right.kind === '+')
}

function onRowMouseDown(event, row) {
  if (!props.selectable || !rowSelectable(row)) return
  if (event.target.closest('.line-num')) {
    event.preventDefault()
  }
  dragging.value = true
  dragAnchor.value = row.key
  lastHoverKey.value = row.key
  if (event.shiftKey) {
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

function expandCollapsed(startIdx, endIdx) {
  expandedBlocks.value.add(startIdx)
}
</script>

<style scoped>
.diff-viewer { height: 100%; display: flex; flex-direction: column; }
.diff-body { flex: 1; overflow: auto; font-family: 'Cascadia Mono', Consolas, monospace; font-size: 12px; }
.diff-spacer { min-width: max-content; }
.diff-row { display: flex; min-height: 22px; line-height: 22px; min-width: max-content; cursor: default; }
/* P2 修复：collapsed row 必须与 ROW_HEIGHT(22px) 等高，否则虚拟滚动 spacer 定位错位。
   使用固定 height + line-height 而非 padding，避免撑高行。 */
.diff-row.collapsed-row { justify-content: center; background: var(--ide-diff-collapsed-bg); color: var(--ide-diff-text-secondary); cursor: pointer; min-width: 100%; height: 22px; line-height: 22px; padding: 0 8px; box-sizing: border-box; }
.collapsed-label { font-style: italic; font-size: 11px; }
.line-num { width: 48px; text-align: right; padding-right: 6px; color: var(--ide-diff-text-secondary); user-select: none; flex-shrink: 0; }
.line-content { flex: 1; min-width: 0; white-space: pre; }
.line-content.left { border-right: 1px solid var(--ide-diff-border); }
.line-num.left { border-right: 1px solid var(--ide-diff-border); }
.line-content.left.plus, .line-content.right.plus { background: var(--ide-diff-add-bg); }
.line-content.left.minus, .line-content.right.minus { background: var(--ide-diff-del-bg); }
.line-content.left.context, .line-content.right.context { background: var(--ide-diff-context-bg); }
.line-num.left.plus { background: var(--ide-diff-add-bg); }
.line-num.left.minus { background: var(--ide-diff-del-bg); }
.diff-row.selected .line-content { background: var(--ide-diff-selected-bg) !important; }
.diff-row.selected .line-num { background: var(--ide-diff-selected-bg) !important; }
.diff-row.selected { box-shadow: inset 3px 0 0 var(--ide-diff-selected-border); }
.empty, .binary { height: 100%; display: flex; align-items: center; justify-content: center; color: var(--ide-diff-text-secondary); }
.no-change { padding: 20px; }
/* word/char 级变更片段高亮 */
.word-frag.minus { background: var(--ide-diff-del-strong); border-radius: 2px; }
.word-frag.plus { background: var(--ide-diff-add-strong); border-radius: 2px; }
</style>
