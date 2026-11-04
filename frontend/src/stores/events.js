/**
 * 后端变更事件单例订阅（审计 R2 N2-03）。
 *
 * 背景：`stores/project.js` 与 `toolwindow/ChangesPanel.vue` 曾各自
 * `new EventSource('/api/events')`，实测后端 `subscribers: 2`，且事件不按项目过滤
 * （任一仓库的改动都会触发当前 Changes 面板刷新）。
 *
 * 设计：
 * - 模块级单例（不是 Pinia state）：全应用最多一条 SSE 连接；
 * - `subscribeProjectEvents(fn)` 返回退订函数；内部维护订阅者集合；
 * - SSE 断开/不可用时自动降级为 5s 轮询（`kind: 'poll'`，订阅者需按“可能已变”处理）；
 * - `changeSeq` 为响应式 ref，供需要展示/调试的组件读取。
 */
import { ref } from 'vue'

/** 最近一次事件序号（单调递增，来自后端 `seq`）。 */
export const changeSeq = ref(null)

const subscribers = new Set()
let source = null
let pollTimer = null
let started = false
let usingPolling = false

function dispatch(payload) {
  if (typeof payload?.seq === 'number') changeSeq.value = payload.seq
  for (const fn of [...subscribers]) {
    try {
      fn(payload)
    } catch (e) {
      // 单个订阅者异常不得中断其它订阅者
      console.warn('project event subscriber failed', e)
    }
  }
}

function startPolling() {
  if (pollTimer) return
  usingPolling = true
  pollTimer = window.setInterval(() => dispatch({ kind: 'poll' }), 5000)
}

function stopPolling() {
  if (pollTimer) {
    window.clearInterval(pollTimer)
    pollTimer = null
  }
  usingPolling = false
}

function ensureStarted() {
  if (started || typeof window === 'undefined') return
  started = true
  if (typeof window.EventSource !== 'function') {
    startPolling()
    return
  }
  try {
    source = new window.EventSource('/api/events')
    const onEvent = (event) => {
      try {
        dispatch(JSON.parse(event.data))
      } catch {
        // 心跳/注释帧：忽略
      }
    }
    // 后端契约：具名事件 `change` / `lagged`（SSE 规范下 onmessage 不会收到具名事件）
    source.addEventListener('change', onEvent)
    source.addEventListener('lagged', onEvent)
    source.onmessage = onEvent
    source.onerror = () => {
      // 端点缺失/代理不支持流式：关闭并降级轮询（轮询本身是降级路径，不重复提示）
      try {
        source?.close()
      } catch {
        /* ignore */
      }
      source = null
      startPolling()
    }
  } catch {
    startPolling()
  }
}

/**
 * 订阅项目变更事件。返回退订函数（组件 `onUnmounted` 必须调用）。
 *
 * @param {(payload: {seq?: number, project_key?: string, kind?: string, path?: string}) => void} fn
 * @returns {() => void}
 */
export function subscribeProjectEvents(fn) {
  if (typeof fn !== 'function') return () => {}
  subscribers.add(fn)
  ensureStarted()
  return () => {
    subscribers.delete(fn)
    if (subscribers.size === 0) stopProjectEvents()
  }
}

/** 停止单例连接与轮询（测试/页面卸载用）。 */
export function stopProjectEvents() {
  if (source) {
    try {
      source.close()
    } catch {
      /* ignore */
    }
    source = null
  }
  stopPolling()
  started = false
}

/** 是否处于轮询降级（诊断用）。 */
export function isPollingFallback() {
  return usingPolling
}