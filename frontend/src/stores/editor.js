/**
 * Copyright (c) 2026 Heimdall Project.
 * All rights reserved.
 *
 * 编辑器 store——管理已打开文件的 Tab 列表、激活 Tab、文件加载/保存。
 * 充当 FileEditorManager 角色（对齐 Rebased FileEditorManager 语义）。
 *
 * 使用 setup store（composition API）——ref/computed 的响应式追踪
 * 比 options store 的 state/getter 更精确，数组元素属性变化能触发 computed。
 */
import { defineStore } from 'pinia'
import { ref, computed } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'

import { vfsFile, vfsSaveFile, handleError, reportError } from '../api'
import { detectFileType, getFileName } from '../editor/fileTypes'
import { t } from '../i18n/index.js'
import { useVcsLogStore } from './vcsLog'
import { useRepoStore } from './repo'
import { useSettingsStore } from './settings'

export const useEditorStore = defineStore('editor', () => {
  /** 已打开文件 Tab 列表 */
  const openTabs = ref([])
  /** 激活 Tab 的路径 */
  const activeTab = ref(null)
  /** 分屏配置：null 单屏；'horizontal' 水平分屏；'vertical' 垂直分屏 */
  const splitMode = ref(null)
  /**
   * 编辑器字体大小（px）——真值源为 settings store（设置页写入同一字段）。
   *
   * 02-Audit P1「编辑器设置不生效」根因之一：editor store 自带 `fontSize=14`
   * 与 settings store 的 `fontSize=13` 形成双真值源，EditorPane 读前者、
   * 设置页改后者，导致字号设置永远不生效。此处改为只读代理，保留
   * `setFontSize()` API 兼容既有调用方。
   */
  const settings = useSettingsStore()
  const fontSize = computed({
    get: () => settings.fontSize,
    set: (value) => {
      settings.fontSize = value
    },
  })
  /** 相对行号模式（true=相对行号） */
  const relativeLineNumbers = ref(false)

  /** 激活 Tab 条目 */
  const activeTabObj = computed(() =>
    openTabs.value.find((t) => t.path === activeTab.value) || null,
  )

  /** 是否无文件打开（空状态） */
  const isEmpty = computed(() => openTabs.value.length === 0)

  /**
   * 打开文件（幂等：已打开则激活）。
   * @param {string} projectId - 项目 ID
   * @param {string} path - 相对路径
   */
  async function openFile(projectId, path) {
    // 已打开则直接激活
    const existing = openTabs.value.find((t) => t.path === path)
    if (existing) {
      activeTab.value = path
      return existing
    }
    const fileType = detectFileType(path)
    const tab = {
      path,
      name: getFileName(path),
      fileType,
      // 3.3.2 git-change-track：记录所属项目 ID（Editor Gutter 行级状态跟踪用）
      repoId: projectId,
      content: '',
      dirty: false,
      loading: true,
      error: null,
      largeFile: false,
      binary: fileType.binary,
    }
    openTabs.value.push(tab)
    activeTab.value = path
    // push 后从数组获取 reactive 代理对象（原始 tab 引用不是代理，属性修改不触发响应式）
    const reactiveTab = openTabs.value.find((t) => t.path === path)
    // 二进制文件不加载内容
    if (fileType.binary) {
      reactiveTab.loading = false
      return reactiveTab
    }
    try {
      const resp = await vfsFile(projectId, path)
      if (resp.encoding === 'hex') {
        // 后端检测为二进制（扩展名未命中但内容非 UTF-8）
        reactiveTab.binary = true
      } else if (resp.encoding === 'gbk') {
        // 后端检测为 GBK 编码（中文编码）——无法编辑，显示占位
        reactiveTab.binary = true
        reactiveTab.error = t('editor.gbkUnsupported')
      } else {
        reactiveTab.content = resp.content || ''
      }
    } catch (e) {
      const status = e?.response?.status
      if (status === 400 || status === 413) {
        reactiveTab.largeFile = true
        reactiveTab.error = t('editor.largeFile')
      } else if (status === 404) {
        reactiveTab.error = t('editor.notFound')
      } else {
        reactiveTab.error = handleError(e, t('editor.loadFailed'))
      }
    } finally {
      reactiveTab.loading = false
    }
    return reactiveTab
  }

  /**
   * 关闭 Tab（有未保存修改时确认）。
   * @param {string} path - 相对路径
   */
  async function closeTab(path) {
    const tab = openTabs.value.find((t) => t.path === path)
    if (!tab) return
    if (tab.dirty) {
      try {
        await ElMessageBox.confirm(
          t('editor.discardConfirm', { name: tab.name }),
          t('editor.discardTitle'),
          { type: 'warning', confirmButtonText: t('common.close'), cancelButtonText: t('common.cancel') },
        )
      } catch {
        return // 用户取消
      }
    }
    const idx = openTabs.value.findIndex((t) => t.path === path)
    // D5 双向同步：VcsLog Tab 关闭时同步清理 vcsLog store 的 Log 状态与
    // PermanentGraph 引用计数，否则 logTabs 只增不减（内存泄漏 + 跨 Tab 串扰）。
    if (tab.tabType === 'vcs-log' && tab.logId) {
      try {
        useVcsLogStore().closeLogTab(tab.logId)
      } catch (e) {
        // 一方失败不阻断另一方（对齐 D5 决策）
      }
    }
    openTabs.value.splice(idx, 1)
    if (activeTab.value === path) {
      // 激活相邻 Tab（优先右侧，其次左侧）
      const next = openTabs.value[Math.min(idx, openTabs.value.length - 1)]
      activeTab.value = next ? next.path : null
    }
  }

  /**
   * 关闭其他 Tab（保留当前 Tab）。
   * @param {string} path - 保留的 Tab 路径
   */
  async function closeOthers(path) {
    const others = openTabs.value.filter((t) => t.path !== path)
    const dirty = others.filter((t) => t.dirty)
    if (dirty.length > 0) {
      try {
        await ElMessageBox.confirm(
          t('editor.discardOthersConfirm', { count: dirty.length }),
          t('editor.discardTitle'),
          { type: 'warning', confirmButtonText: t('common.close'), cancelButtonText: t('common.cancel') },
        )
      } catch {
        return // 用户取消
      }
    }
    // D5 双向同步：被批量关闭的 VcsLog Tab 需同步清理 vcsLog store 状态
    for (const t of others) {
      if (t.tabType === 'vcs-log' && t.logId) {
        try {
          useVcsLogStore().closeLogTab(t.logId)
        } catch (e) {
          // 一方失败不阻断另一方（对齐 D5 决策）
        }
      }
    }
    openTabs.value = openTabs.value.filter((t) => t.path === path)
    activeTab.value = path
  }

  /**
   * 激活 Tab。
   * @param {string} path - 相对路径
   */
  function activateTab(path) {
    activeTab.value = path
  }

  /**
   * 3.3.4-a VcsLog 框架——打开 VcsLog Tab（对齐 D5 决策）。
   *
   * VcsLog Tab 用 tabType === 'vcs-log' 标识，path 设为 vcs-log://<logId>
   * （非 null——path=null 会破坏 editor.js 8 处 t.path === path 索引逻辑；
   * vcs-log://<logId> 不会与文件路径冲突，因文件路径无 :// 协议前缀）。
   *
   * @param {string} projectId - 项目 ID
   * @param {Object|null} filter - 初始过滤条件
   * @returns {string} logId - 新建的 logId
   */
  function openVcsLogTab(projectId, filter = null) {
    const logId = crypto.randomUUID()
    // D5 双向同步：必须在 push Tab 前创建 vcsLog store 的 Log 状态。
    // VcsLogPanel 的全部 computed 读 logTabs.get(logId)，state 不存在时
    // setVisibleGraph/setLoading/setFilter 全部静默 no-op → 图表永久空态。
    useVcsLogStore().createLogTab(projectId, filter, logId)

    // R4 P2-6 修复（A33/A39）：`Show the log in the editor window`
    // （后端 vcslog_show_in_editor）此前只落盘、生产端零消费方 → 切换开关不改变
    // Log 的显示位置。现在按设置分流：
    // - true（默认，Rebased 行为）→ 作为编辑器 Tab（openTabs + EditorArea）
    // - false → 只在工具窗口显示（不 push 编辑器 Tab，仅激活 logId）
    const showInEditor = useSettingsStore().showLogInEditor !== false
    if (!showInEditor) {
      useVcsLogStore().setActiveLogTab(logId)
      return logId
    }

    const tab = {
      path: `vcs-log://${logId}`, // 对齐 D5 决策：path=vcs-log://<logId>
      name: 'VCS Log',
      tabType: 'vcs-log', // 对齐 D5 决策：tabType 判别
      logId,
      logProjectId: projectId,
      logFilter: filter,
      // file Tab 专属字段置为默认值（避免 EditorPane 访问未定义字段 panic）
      content: '',
      dirty: false,
      loading: false,
      error: null,
      largeFile: false,
      binary: false,
      fileType: null,
    }
    openTabs.value.push(tab)
    activeTab.value = tab.path
    return logId
  }

  /**
   * 更新 Tab 内容（编辑器输入时）。
   * @param {string} path - 相对路径
   * @param {string} content - 最新内容
   */
  function updateContent(path, content) {
    const tab = openTabs.value.find((t) => t.path === path)
    if (!tab) return
    tab.content = content
    tab.dirty = true
  }

  /**
   * 保存文件到工作区。
   * @param {string} projectId - 项目 ID
   * @param {string} path - 相对路径
   * @returns {Promise<boolean>} 保存是否成功
   */
  async function saveFile(projectId, path) {
    const tab = openTabs.value.find((t) => t.path === path)
    if (!tab) return false
    if (!tab.dirty) return true
    // 防重入：保存中再 Ctrl+S 忽略
    if (tab.saving) return false
    tab.saving = true
    try {
      await vfsSaveFile(projectId, path, tab.content)
      // 用新对象替换数组元素（而非修改 proxy 属性）——确保 EditorTabBar 的 v-if="tab.dirty" 响应式触发
      // 底层模式：ref([]) 数组元素属性修改不触发依赖于该属性的 v-if 重渲染；
      // 用 map 创建新对象数组强制元素引用变化，触发 prop 变化重渲染
      openTabs.value = openTabs.value.map((t) =>
        t.path === path ? { ...t, dirty: false, saving: false } : t,
      )
      ElMessage.success(t('editor.saved', { name: tab.name }))
      // 02-Audit / 编辑器设置项：保存成功后主动刷新仓库状态（force 绕过后端 2s 缓存），
      // 否则 RepoView 的 Changes 列表要等下一次轮询/手动刷新才出现刚保存的修改。
      // 刷新失败不影响“保存成功”的语义（状态刷新属增强路径）。
      try {
        const repo = useRepoStore()
        if (repo.id === projectId) await repo.refreshStatus(true)
      } catch (e) {
        // 静默：保存本身已成功，状态刷新失败由 RepoView 的下一次刷新兜底
      }
      return true
    } catch (e) {
      reportError(e, t('editor.saveFailed'))
      return false
    } finally {
      // saving 标志已在上面 map 中清除（新对象 saving: false）
      // 但如果 catch 分支执行，tab 仍是旧 proxy，需手动清除
      const currentTab = openTabs.value.find((t) => t.path === path)
      if (currentTab) currentTab.saving = false
    }
  }

  /**
   * 设置分屏模式。
   * @param {string|null} mode - 'horizontal' | 'vertical' | null
   */
  function setSplitMode(mode) {
    splitMode.value = mode
  }

  /**
   * 设置字体大小。
   * @param {number} size - 字体大小（px）
   */
  function setFontSize(size) {
    if (size >= 10 && size <= 32) {
      fontSize.value = size
    }
  }

  /** 切换相对行号模式 */
  function toggleRelativeLineNumbers() {
    relativeLineNumbers.value = !relativeLineNumbers.value
  }

  return {
    openTabs,
    activeTab,
    splitMode,
    fontSize,
    relativeLineNumbers,
    activeTabObj,
    isEmpty,
    openFile,
    closeTab,
    closeOthers,
    activateTab,
    openVcsLogTab,
    updateContent,
    saveFile,
    setSplitMode,
    setFontSize,
    toggleRelativeLineNumbers,
  }
})
