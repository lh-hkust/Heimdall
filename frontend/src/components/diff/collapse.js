/**
 * Diff 折叠计算（从 SimpleDiffViewer.vue 抽出，便于单测）。
 *
 * A21：连续 N+ 行未变更折叠为单行省略；点击展开后恢复原始行。
 *
 * 修复的两个真实 bug：
 * 1. `startIdx` 曾设为 `i+1`，而展开集合按 `i` 判定 → 点击写入的键与读取键
 *    不一致，展开静默失效。
 * 2. `expandedBlocks.value.add()` 不会触发 Vue 响应式（需替换 Set 实例）。
 *    本模块只做纯计算，响应式由调用方保证。
 */

/**
 * @param {Array<{left:?object,right:?object}>} rows 对齐后的行
 * @param {number} threshold 折叠阈值（连续未变更行数 > threshold 才折叠）
 * @param {Set<number>} expanded 已展开块的起始索引集合
 * @returns {Array<object>} 折叠后的行列表
 */
export function buildCollapsedRows(rows, threshold, expanded) {
  if (threshold <= 0) return rows
  const result = []
  let i = 0
  while (i < rows.length) {
    const r = rows[i]
    const isUnchanged = r.left?.kind === ' ' && r.right?.kind === ' '
    if (!isUnchanged) {
      result.push(r)
      i += 1
      continue
    }
    let j = i
    while (j < rows.length) {
      const rr = rows[j]
      if (!(rr.left?.kind === ' ' && rr.right?.kind === ' ')) break
      j += 1
    }
    const blockLen = j - i
    if (blockLen <= threshold) {
      for (let k = i; k < j; k += 1) result.push(rows[k])
      i = j
      continue
    }
    // 首行保留作为上下文
    result.push(rows[i])
    if (expanded && expanded.has(i)) {
      for (let k = i + 1; k < j - 1; k += 1) result.push(rows[k])
    } else {
      result.push({
        key: `collapsed-${i}-${j}`,
        idx: i + 1,
        left: null,
        right: null,
        collapsed: true,
        startIdx: i, // 与展开集合的键一致（修复前误用 i+1）
        endIdx: j - 1,
        hiddenCount: j - i - 2,
      })
    }
    // 尾行保留
    if (j - 1 > i) result.push(rows[j - 1])
    i = j
  }
  return result
}