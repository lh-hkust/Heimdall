/**
 * A21 折叠逻辑单元测试（纯函数，无需浏览器）。
 *
 * 覆盖审计 R3 指出的「A21 零覆盖」：
 * - 连续未变更 > 阈值 → 折叠为单行 + 保留首尾
 * - 折叠行 startIdx 与展开集合键一致（历史 bug：i+1 导致展开失效）
 * - expanded 命中后恢复中间行
 * - 未达阈值不折叠
 */
import { buildCollapsedRows } from '../src/components/diff/collapse.js'

let passed = 0
let failed = 0
const check = (name, cond, detail = '') => {
  if (cond) { passed++; console.log(`  OK ${name}`) }
  else { failed++; console.log(`  FAIL ${name} ${detail}`) }
}

const ctx = (n) => Array.from({ length: n }, (_, i) => ({
  key: `c${i}`, idx: i, left: { kind: ' ' }, right: { kind: ' ' },
}))
const change = (k) => ({ key: k, idx: 0, left: { kind: '-' }, right: { kind: '+' } })

// 1) 40 行上下文 + 阈值 6 → 折叠
{
  const rows = [...ctx(40)]
  const out = buildCollapsedRows(rows, 6, new Set())
  const collapsed = out.find((r) => r.collapsed)
  check('A21u: long unchanged run collapses', !!collapsed, `out.len=${out.length}`)
  check('A21u: collapsed row hiddenCount = 40-2', collapsed?.hiddenCount === 38,
    `actual=${collapsed?.hiddenCount}`)
  check('A21u: collapsed row startIdx is the block start (0)', collapsed?.startIdx === 0,
    `actual=${collapsed?.startIdx}`)
  check('A21u: first and last context rows kept', out[0]?.key === 'c0' && out[out.length - 1]?.key === 'c39',
    `first=${out[0]?.key} last=${out[out.length - 1]?.key}`)
}

// 2) startIdx 键与 expanded 一致 → 展开恢复
{
  const rows = [...ctx(40)]
  const first = buildCollapsedRows(rows, 6, new Set())
  const collapsed = first.find((r) => r.collapsed)
  const expanded = new Set([collapsed.startIdx])
  const out2 = buildCollapsedRows(rows, 6, expanded)
  check('A21u: expanded set removes collapsed row',
    !out2.some((r) => r.collapsed), `still collapsed`)
  check('A21u: expanded restores inner rows', out2.length === 40, `len=${out2.length}`)
}

// 3) 未达阈值不折叠（恰好 6 行 = 阈值，不折叠）
{
  const rows = [...ctx(6)]
  const out = buildCollapsedRows(rows, 6, new Set())
  check('A21u: block length == threshold not collapsed', !out.some((r) => r.collapsed))
}

// 4) 变更行打断上下文块（两段独立未变更各自判断）
{
  const rows = [...ctx(5), change('x'), ...ctx(10)]
  const out = buildCollapsedRows(rows, 6, new Set())
  const collapsedCount = out.filter((r) => r.collapsed).length
  check('A21u: only the long run collapses', collapsedCount === 1, `count=${collapsedCount}`)
}

// 5) threshold <= 0 关闭折叠
{
  const rows = [...ctx(40)]
  const out = buildCollapsedRows(rows, 0, new Set())
  check('A21u: threshold 0 disables collapsing', out.length === 40 && !out.some((r) => r.collapsed))
}

console.log(`\n===== A21 折叠单测: ${passed} passed, ${failed} failed =====`)
process.exit(failed > 0 ? 1 : 0)