/**
 * vcsLog store 响应式回归测试（R2 P0-6 整改）
 *
 * 背景：R1 审计发现 `permanentGraphs` 用 `ref(new Map())` + 原地 `Map.set`，
 * 且 PermanentGraph 被 `markRaw` 标记——Vue 永远不会感知 Map 内容变化，
 * refresh 后 UI 仍显示 stale 图表（D6 决策要求 shallowRef + 不可变更新）。
 *
 * 本套件直接以 Node ESM 导入 store 源码（无需后端/浏览器），断言：
 *   VSTORE-1 首次 setPermanentGraph 触发 watcher
 *   VSTORE-2 每次 setPermanentGraph 都创建**新 Map 实例**替换
 *            （D6 不可变更新契约；原地 Map.set 时 Map 身份不变——旧实现即如此）
 *   VSTORE-2b 同一 project_key 再次 refresh（新实例）仍触发 watcher
 *            （回归保护：若改成 shallowRef 却忘记不可变替换，watcher 将不触发）
 *   VSTORE-3 存储对象保持 markRaw 原对象（未被转成响应式代理）
 *   VSTORE-4 clearAllCaches 触发 watcher 归 null
 *   VSTORE-5 closeLogTab 释放最后一个引用该 project_key 的 Tab 时清空 PermanentGraph
 *   VSTORE-6 仍有其他 Tab 引用时保留 PermanentGraph
 *   VSTORE-7 最后一个 Tab 关闭后释放 PermanentGraph
 *   VSTORE-8 setVisibleGraph / setFilter 通过 triggerRef 触发 logTabs 依赖更新
 *
 * 运行：cd frontend && node tests/vcslog-store-test.mjs
 * 已接入 run-verification.sh / run-verification.ps1（唯一全量入口）。
 */
import { createPinia, setActivePinia } from 'pinia'
import { watch, nextTick } from 'vue'
import { useVcsLogStore } from '../src/stores/vcsLog.js'

let passed = 0
let failed = 0
const failures = []

function check(name, cond, detail = '') {
  if (cond) {
    passed++
    console.log(`  OK ${name}`)
  } else {
    failed++
    failures.push(`${name}${detail ? ': ' + detail : ''}`)
    console.log(`  FAIL ${name}${detail ? ': ' + detail : ''}`)
  }
}

console.log('===== vcsLog store 响应式回归（R2 P0-6）=====')

setActivePinia(createPinia())
const store = useVcsLogStore()

// ---- VSTORE-1/2/3：PermanentGraph 不可变更新触发响应式 ----
const seen = []
const stop = watch(
  () => store.getPermanentGraph('proj-a'),
  (v) => {
    seen.push(v ? v.version : null)
  },
  { flush: 'sync' }
)

const g1 = { version: 1, nodes: [{ id: 1 }] }
const mapBefore = store.permanentGraphs
store.setPermanentGraph('proj-a', g1)
check('VSTORE-1 首次 setPermanentGraph 触发 watcher', seen.length === 1 && seen[0] === 1, `seen=${JSON.stringify(seen)}`)
check(
  'VSTORE-2 setPermanentGraph 创建新 Map 实例替换（D6 不可变更新）',
  store.permanentGraphs !== mapBefore,
  '原地 Map.set 时 Map 身份不变，违反 D6 不可变更新契约'
)

const mapAfterFirst = store.permanentGraphs
const g2 = { version: 2, nodes: [{ id: 1 }, { id: 2 }] }
store.setPermanentGraph('proj-a', g2)
check(
  'VSTORE-2b 同一 project_key refresh（新实例）仍触发 watcher',
  seen.length === 2 && seen[1] === 2,
  `seen=${JSON.stringify(seen)}`
)
check('VSTORE-2c 每次 refresh 均替换 Map 实例', store.permanentGraphs !== mapAfterFirst)

check('VSTORE-3 存储对象为 markRaw 原对象（非响应式代理）', store.getPermanentGraph('proj-a') === g2)

// ---- VSTORE-4：clearAllCaches 触发 watcher 归 null ----
const mapBeforeClear = store.permanentGraphs
store.clearAllCaches()
check('VSTORE-4 clearAllCaches 触发 watcher 归 null', seen.length === 3 && seen[2] === null, `seen=${JSON.stringify(seen)}`)
check('VSTORE-4b clearAllCaches 替换 Map 实例', store.permanentGraphs !== mapBeforeClear)
stop()

// ---- VSTORE-5：单 Tab 关闭即释放 ----
const logIdB = store.createLogTab('proj-b', null)
check('VSTORE-5a createLogTab 写入 logTabs', store.logTabs.get(logIdB)?.projectKey === 'proj-b')
store.setPermanentGraph('proj-b', { version: 3 })
store.closeLogTab(logIdB)
check('VSTORE-5b 关闭最后一个 Tab 释放 PermanentGraph', store.getPermanentGraph('proj-b') === null)

// ---- VSTORE-6/7：多 Tab 引用计数 ----
const logIdC1 = store.createLogTab('proj-c', null)
const logIdC2 = store.createLogTab('proj-c', null)
store.setPermanentGraph('proj-c', { version: 4 })
store.closeLogTab(logIdC1)
check('VSTORE-6 仍有其他 Tab 引用时保留 PermanentGraph', store.getPermanentGraph('proj-c') !== null)
store.closeLogTab(logIdC2)
check('VSTORE-7 最后一个 Tab 关闭后释放 PermanentGraph', store.getPermanentGraph('proj-c') === null)

// ---- VSTORE-8：logTabs 内容变化触发依赖更新 ----
const logIdD = store.createLogTab('proj-d', null)
const filterSeen = []
const stopFilter = watch(
  () => store.logTabs.get(logIdD)?.filter?.text,
  (v) => filterSeen.push(v),
  { flush: 'sync' }
)
store.setFilter(logIdD, { ...store.logTabs.get(logIdD).filter, text: 'fix' })
check('VSTORE-8 setFilter 触发 logTabs 依赖更新', filterSeen.length === 1 && filterSeen[0] === 'fix', `seen=${JSON.stringify(filterSeen)}`)

const visibleSeen = []
const stopVisible = watch(
  () => store.logTabs.get(logIdD)?.visibleGraph,
  (v) => visibleSeen.push(v ? v.marker : null),
  { flush: 'sync' }
)
store.setVisibleGraph(logIdD, { marker: 'vg-1' })
check('VSTORE-8b setVisibleGraph 触发 logTabs 依赖更新', visibleSeen.length === 1 && visibleSeen[0] === 'vg-1', `seen=${JSON.stringify(visibleSeen)}`)
stopFilter()
stopVisible()

await nextTick()

console.log(`\n${passed} passed, ${failed} failed`)
if (failed > 0) {
  console.log('failures:')
  for (const f of failures) console.log(`  - ${f}`)
  process.exit(1)
}
process.exit(0)