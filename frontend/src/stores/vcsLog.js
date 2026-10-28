/**
 * Copyright (c) 2024 Heimdall Project
 * All rights reserved.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 *
 * 3.3.4-a VcsLog 框架——前端 vcsLog Pinia store
 *
 * 多 Log Tab 管理 + PermanentGraph 跨 Tab 共享（按 project_key）。
 *
 * 关键决策（对齐 D6 决策）：
 * - logTabs: Map<logId, VcsLogState>（用 Map 而非数组，避免索引漂移）
 * - PermanentGraph 跨 Tab 共享（按 project_key），用 markRaw 标记（跳过深度响应式追踪）
 * - PermanentGraph 用 shallowRef 包裹 + 不可变更新（每次创建新 Map 替换，触发依赖重绘）
 * - VisibleGraph 用 reactive({}) 深度追踪（小数据量）
 * - logTabs Map 响应式策略：ref(new Map()) + triggerRef 强制触发（Vue 3.3+ API）
 * - 后端无状态，前端持有 logId + PermanentGraph 引用
 *
 * 关闭 Tab 双向同步（对齐 D5 决策）：
 * - 先 vcsLog.closeLogTab(logId)（清理 logTabs + PermanentGraph 引用计数）
 * - 后 editor.closeTab(tab.path)（从 openTabs 移除）
 * - try/catch 包裹，一方失败另一方仍执行
 */
import { defineStore } from 'pinia'
import { ref, shallowRef, computed, markRaw, triggerRef } from 'vue'

/**
 * VcsLog Tab 状态（每 Tab 独立 VisibleGraph + filter）。
 * @typedef {Object} VcsLogState
 * @property {string} logId - UUID
 * @property {string} projectKey - 项目 key（用于 PermanentGraph 跨 Tab 共享）
 * @property {Object} filter - VcsLogFilter 快照
 * @property {string|null} selectedCommitHash - 选中的 commit hash
 * @property {number} scrollPosition - 滚动位置
 * @property {boolean} isLoading - 是否正在加载
 * @property {string|null} loadError - 加载错误
 * @property {Object|null} visibleGraph - VisibleGraph（reactive，小数据量深度追踪）
 */

export const useVcsLogStore = defineStore('vcsLog', () => {
  // Map<logId, VcsLogState>（用 Map 而非数组，避免索引漂移）
  const logTabs = ref(new Map())

  // PermanentGraph 跨 Tab 共享（按 project_key）——不可变更新模式
  // shallowRef 包裹 + 每次 refresh 创建新 Map 替换，触发 Vue 依赖重绘
  // permanentGraphs: Map<project_key, PermanentGraph>
  const permanentGraphs = shallowRef(new Map())

  // 当前激活的 logId（由 editor store 同步）
  const activeLogId = ref(null)

  // 当前激活的 VcsLog Tab 状态
  const activeLogTab = computed(() =>
    activeLogId.value ? logTabs.value.get(activeLogId.value) : null
  )

  /**
   * 创建新 Log Tab（返回 logId）。
   *
   * 这是 logTabs 的唯一写入口——editor.js 的 openVcsLogTab 与 VcsLogPanel 的
   * 兜底逻辑都必须经过这里，否则 VcsLogPanel 的所有 computed 恒为 undefined
   * （state 不存在时 setter 全部静默 no-op），图表永久空态。
   *
   * @param {string} projectKey - 项目 key（后端 repo_id 语义）
   * @param {Object|null} initialFilter - 初始过滤条件
   * @param {string|null} logId - 可选：由调用方预先分配的 logId（editor.js 需在 push Tab 前拿到 id）
   * @returns {string} logId
   */
  function createLogTab(projectKey, initialFilter = null, logId = null) {
    const id = logId || crypto.randomUUID()
    // 幂等：同一 logId 已存在时直接返回，避免 Panel 兜底/重复挂载重置已加载的图表状态
    if (logTabs.value.has(id)) return id
    const state = {
      logId: id,
      projectKey,
      filter: initialFilter || defaultFilter(),
      selectedCommitHash: null,
      scrollPosition: 0,
      isLoading: false,
      loadError: null,
      visibleGraph: null,
      // 首次数据加载是否已完成（R4 N-3：E2E 需区分「加载完成但仓库为空」
      // 与「数据链从未接通」——后者 state 根本不存在，前者 loaded=true）。
      loaded: false,
    }
    logTabs.value.set(id, state)
    triggerRef(logTabs) // 强制触发响应式（Vue 3.3+ API）
    return id
  }

  /**
   * 关闭 Log Tab（清理 logTabs + PermanentGraph 引用计数）。
   *
   * 关闭 Tab 双向同步顺序（对齐 D5 决策）：
   * - 先 vcsLog.closeLogTab(logId)（清理 logTabs + PermanentGraph 引用计数）
   * - 后 editor.closeTab(tab.path)（从 openTabs 移除）
   * - try/catch 包裹，一方失败另一方仍执行
   *
   * @param {string} logId - 要关闭的 logId
   */
  function closeLogTab(logId) {
    const state = logTabs.value.get(logId)
    if (!state) return

    // 从 logTabs 移除
    logTabs.value.delete(logId)
    triggerRef(logTabs)

    // 检查 project_key 是否还有其他 Tab 引用，无引用才释放 PermanentGraph
    const projectKey = state.projectKey
    const hasOtherTabs = Array.from(logTabs.value.values()).some(
      (s) => s.projectKey === projectKey
    )
    if (!hasOtherTabs) {
      // 不可变更新：创建新 Map 替换（shallowRef 才能感知 Map 内容变化）
      const next = new Map(permanentGraphs.value)
      next.delete(projectKey)
      permanentGraphs.value = next
    }

    // 如果关闭的是激活的 Tab，清空 activeLogId
    if (activeLogId.value === logId) {
      activeLogId.value = null
    }
  }

  /**
   * 设置激活的 Log Tab。
   * @param {string|null} logId - 要激活的 logId（null 表示无激活）
   */
  function setActiveLogTab(logId) {
    activeLogId.value = logId
  }

  /**
   * 设置 Log Tab 的过滤条件。
   * @param {string} logId
   * @param {Object} filter - VcsLogFilter 快照
   */
  function setFilter(logId, filter) {
    const state = logTabs.value.get(logId)
    if (state) {
      state.filter = filter
      triggerRef(logTabs)
    }
  }

  /**
   * 设置 Log Tab 的选中 commit。
   * @param {string} logId
   * @param {string|null} commitHash
   */
  function setSelectedCommit(logId, commitHash) {
    const state = logTabs.value.get(logId)
    if (state) {
      state.selectedCommitHash = commitHash
      triggerRef(logTabs)
    }
  }

  /**
   * 设置 Log Tab 的加载状态。
   * @param {string} logId
   * @param {boolean} isLoading
   */
  function setLoading(logId, isLoading) {
    const state = logTabs.value.get(logId)
    if (state) {
      state.isLoading = isLoading
      triggerRef(logTabs)
    }
  }

  /**
   * 设置 Log Tab 的加载错误。
   * @param {string} logId
   * @param {string|null} error
   */
  function setLoadError(logId, error) {
    const state = logTabs.value.get(logId)
    if (state) {
      state.loadError = error
      triggerRef(logTabs)
    }
  }

  /**
   * 设置 Log Tab 的 VisibleGraph。
   * @param {string} logId
   * @param {Object|null} visibleGraph - VisibleGraph（reactive，小数据量深度追踪）
   */
  function setVisibleGraph(logId, visibleGraph) {
    const state = logTabs.value.get(logId)
    if (state) {
      state.visibleGraph = visibleGraph
      // R4 N-3：标记数据加载已完成（null 也代表"已加载且为空"，与"从未加载"区分）
      state.loaded = true
      triggerRef(logTabs)
    }
  }

  /**
   * 设置 PermanentGraph（跨 Tab 共享，按 project_key）。
   *
   * PermanentGraph 用 markRaw 标记（跳过深度响应式追踪，避免 1000+ commit 节点拖慢 vdom diff）。
   * 用新 Map 实例替换触发 shallowRef 更新（不可变更新模式，对齐 D6 决策）——
   * 若原地 set 则 shallowRef 不会感知 Map 内容变化，refresh 后 UI 仍显示 stale 图表。
   *
   * @param {string} projectKey
   * @param {Object} permanentGraph - PermanentGraph
   */
  function setPermanentGraph(projectKey, permanentGraph) {
    // markRaw 标记：跳过 Vue 深度响应式追踪（避免 1000+ commit 节点拖慢 vdom diff）
    // 但用新 Map 实例替换触发 shallowRef 更新（不可变更新模式，对齐 D6）
    const next = new Map(permanentGraphs.value)
    next.set(projectKey, markRaw(permanentGraph))
    permanentGraphs.value = next
  }

  /**
   * 获取 PermanentGraph（跨 Tab 共享）。
   * @param {string} projectKey
   * @returns {Object|null}
   */
  function getPermanentGraph(projectKey) {
    return permanentGraphs.value.get(projectKey) || null
  }

  /**
   * 清空所有 VcsLog 缓存（对齐 D26 决策，POST /api/vcslog/cache/invalidate 端点调用）。
   *
   * P2-6：同时清空内存 logTabs/PermanentGraph 与 editor store 中的 vcs-log Tab，
   * 避免缓存已清但 UI 仍展示 stale 数据。
   */
  function clearAllCaches() {
    const staleLogIds = Array.from(logTabs.value.keys())
    logTabs.value.clear()
    // 不可变更新：创建新 Map 替换（shallowRef 才能感知 Map 内容变化）
    permanentGraphs.value = new Map()
    activeLogId.value = null
    triggerRef(logTabs)
    return staleLogIds
  }

  /**
   * 默认过滤条件。
   * @returns {Object} VcsLogFilter 默认值
   */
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

  return {
    logTabs,
    permanentGraphs,
    activeLogId,
    activeLogTab,
    createLogTab,
    closeLogTab,
    setActiveLogTab,
    setFilter,
    setSelectedCommit,
    setLoading,
    setLoadError,
    setVisibleGraph,
    setPermanentGraph,
    getPermanentGraph,
    clearAllCaches,
  }
})
