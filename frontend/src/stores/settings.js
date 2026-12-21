/**
 * Copyright (c) 2026 Heimdall Project.
 * SPDX-License-Identifier: MIT
 *
 */

import { defineStore } from 'pinia'
import { getGeneralSettings, updateGeneralSettings } from '../api'

/**
 * 设置 Store
 *
 * 集中管理所有设置项的持久化（localStorage 键 heimdall-settings）。
 * 各设置页（Appearance/Editor/VCS）通过此 store 读写设置值，
 * SettingsDialog 的 Apply 调用 persist() 统一落盘。
 *
 * R3 P1-A：接入后端通用设置端点（GET/PUT /api/settings/general）。
 * - 字段映射：本地 showLogInEditor ↔ 后端 vcslog_show_in_editor
 *   （保持本地字段名不变，避免破坏 VersionControlSettings.vue 的 v-model 绑定）
 * - 后端不可用（离线/旧版本）时静默降级到 localStorage，功能不中断
 */

const STORAGE_KEY = 'heimdall-settings'

function loadSettings() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return null
    return JSON.parse(raw)
  } catch {
    return null
  }
}

function saveSettings(settings) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(settings))
  } catch {
    // ignore quota / security errors
  }
}

export const useSettingsStore = defineStore('settings', {
  state: () => {
    const saved = loadSettings()
    return {
      // Appearance
      theme: saved?.theme ?? 'light',
      nonModalWelcome: saved?.nonModalWelcome ?? true,
      // Editor
      fontSize: saved?.fontSize ?? 13,
      lineNumbers: saved?.lineNumbers ?? true,
      softWrap: saved?.softWrap ?? false,
      // Version Control
      // showLogInEditor 为本地字段名，对应后端 vcslog_show_in_editor（见 loadFromBackend/saveToBackend）
      showLogInEditor: saved?.showLogInEditor ?? true,
      autoFetch: saved?.autoFetch ?? false,
      maxCommitLength: saved?.maxCommitLength ?? 72,
      // 3.5.3 Modal Commit：false = 模态提交对话框（默认，对齐 Rebased）；true = 非模态。
      // 后端字段名 `git_non_modal_commit`，映射在 loadFromBackend/saveToBackend 内完成。
      nonModalCommit: saved?.nonModalCommit ?? false,
      // 索引开关（与后端 /settings/general 的 indexing 字段同名，供 saveToBackend 回传；
      // 独立设置页 views/Settings.vue 走 /settings 端点，两者共享后端同一运行时状态）
      indexing: saved?.indexing ?? true,
      // 后端同步标记：避免重复请求（_ 前缀表示内部状态，不参与 UI 绑定）
      _backendLoaded: false,
      // 后端型设置的最近一次已知值（用于 Cancel 回滚时**不**覆盖后端真值）
      _backendValues: { showLogInEditor: null, indexing: null, nonModalCommit: null },
      // 后端读取失败标记（供 UI 显示"已回退到本地副本"的可见降级提示）
      _backendError: false,
      _backendErrorDetail: '',
    }
  },
  getters: {
    /**
     * 3.5.3 当前提交界面模式：`'modal'` | `'non-modal'`。
     *
     * 语义与后端 `git_non_modal_commit` 严格对应：false → modal（默认）。
     * 所有提交入口（Ctrl+K / Git 菜单）都读这个 getter，禁止各自判断布尔值。
     */
    commitMode: (state) => (state.nonModalCommit ? 'non-modal' : 'modal'),
  },
  actions: {
    // 将当前设置项持久化到 localStorage
    persist() {
      saveSettings({
        theme: this.theme,
        nonModalWelcome: this.nonModalWelcome,
        fontSize: this.fontSize,
        lineNumbers: this.lineNumbers,
        softWrap: this.softWrap,
        showLogInEditor: this.showLogInEditor,
        autoFetch: this.autoFetch,
        maxCommitLength: this.maxCommitLength,
        indexing: this.indexing,
        nonModalCommit: this.nonModalCommit,
      })
    },
    // 保存当前 settings state 的快照——SettingsDialog 打开时调用
    // 用于 Cancel 时回滚已修改但未 Apply 的设置项
    //
    // 注意：只快照**本地型**设置项。后端型设置（showLogInEditor / indexing）由
    // 后端真值决定，Cancel 不能把后端刚加载的值回滚成对话框打开前的陈旧内存值
    // ——这正是审计 §4.2 复现的"关掉设置后 VCS Log 工具窗口消失"的根因。
    snapshot() {
      this._snapshot = JSON.parse(JSON.stringify({
        theme: this.theme,
        nonModalWelcome: this.nonModalWelcome,
        fontSize: this.fontSize,
        lineNumbers: this.lineNumbers,
        softWrap: this.softWrap,
        autoFetch: this.autoFetch,
        maxCommitLength: this.maxCommitLength,
      }))
    },
    // 从快照恢复 settings state——SettingsDialog Cancel 时调用
    // 后端型设置恢复为"后端最近已知值"（若从未成功加载过后端，则保持当前值不动）
    restore() {
      if (!this._snapshot) return
      const backend = this._backendValues || {}
      const patch = { ...this._snapshot }
      if (typeof backend.showLogInEditor === 'boolean') patch.showLogInEditor = backend.showLogInEditor
      if (typeof backend.indexing === 'boolean') patch.indexing = backend.indexing
      // 3.5.3：Modal Commit 同样是后端型设置（Cancel 回滚到后端最近已知值）
      if (typeof backend.nonModalCommit === 'boolean') patch.nonModalCommit = backend.nonModalCommit
      this.$patch(patch)
      this._snapshot = null
    },
    /**
     * 从后端加载通用设置（GET /api/settings/general）。
     *
     * 字段映射：后端 vcslog_show_in_editor → 本地 showLogInEditor。
     * 成功后同步写回 localStorage，保证离线回退值与在线值一致。
     * 失败（离线/端点不可用）时静默降级到 localStorage，不抛出异常。
     *
     * @returns {Promise<boolean>} 是否成功从后端加载
     */
    async loadFromBackend() {
      // 记录请求发出前的值：异步返回时若用户已手动修改，则不覆盖用户输入（避免竞态）
      const beforeShow = this.showLogInEditor
      const beforeIndexing = this.indexing
      const beforeNonModal = this.nonModalCommit
      try {
        const res = await getGeneralSettings()
        // 响应拦截器已解包 response.data，此处兼容未解包场景
        const data = res?.data ?? res
        if (!data || typeof data !== 'object') {
          this._backendError = true
          this._backendErrorDetail = '后端返回了非法设置数据'
          return false
        }
        if (typeof data.vcslog_show_in_editor === 'boolean') {
          this._backendValues.showLogInEditor = data.vcslog_show_in_editor
          if (this.showLogInEditor === beforeShow) {
            this.showLogInEditor = data.vcslog_show_in_editor
          }
        }
        if (typeof data.indexing === 'boolean') {
          this._backendValues.indexing = data.indexing
          if (this.indexing === beforeIndexing) {
            this.indexing = data.indexing
          }
        }
        // 3.5.3 Modal Commit：后端字段 git_non_modal_commit → 本地 nonModalCommit
        if (typeof data.git_non_modal_commit === 'boolean') {
          this._backendValues.nonModalCommit = data.git_non_modal_commit
          if (this.nonModalCommit === beforeNonModal) {
            this.nonModalCommit = data.git_non_modal_commit
          }
        }
        this._backendError = false
        this._backendErrorDetail = ''
        // 后端值回写 localStorage：离线时仍能保持与在线一致
        this.persist()
        return true
      } catch (e) {
        // 显式降级：记录失败原因（App.vue 在启动时给出可见提示），不抛异常
        this._backendError = true
        this._backendErrorDetail = e?.message || '无法连接后端设置接口'
        return false
      }
    },
    /**
     * 将通用设置保存到后端（PUT /api/settings/general）。
     *
     * 字段映射：本地 showLogInEditor → 后端 vcslog_show_in_editor。
     * 失败时抛出异常，由调用方（SettingsDialog）提示用户但不阻止关闭（离线可用）。
     *
     * @returns {Promise<Object>} 后端返回的最新设置
     */
    async saveToBackend() {
      const res = await updateGeneralSettings({
        vcslog_show_in_editor: this.showLogInEditor,
        indexing: this.indexing,
        git_non_modal_commit: this.nonModalCommit,
      })
      const data = res?.data ?? res
      // 三处同步：后端已确认 → 更新"后端已知值"与 localStorage，保证 Cancel/重启后一致
      if (data && typeof data === 'object') {
        if (typeof data.vcslog_show_in_editor === 'boolean') {
          this._backendValues.showLogInEditor = data.vcslog_show_in_editor
          this.showLogInEditor = data.vcslog_show_in_editor
        }
        if (typeof data.indexing === 'boolean') {
          this._backendValues.indexing = data.indexing
          this.indexing = data.indexing
        }
        if (typeof data.git_non_modal_commit === 'boolean') {
          this._backendValues.nonModalCommit = data.git_non_modal_commit
          this.nonModalCommit = data.git_non_modal_commit
        }
      }
      this._backendError = false
      this._backendErrorDetail = ''
      this.persist()
      return data
    },
    /**
     * 初始化后端同步（幂等）——App.vue 启动与 SettingsDialog 打开时调用。
     * 首次调用触发 loadFromBackend()，后续调用直接返回，避免重复请求。
     * D-20261221-01：必须返回 boolean（幂等分支视为已成功；主路径透传
     * loadFromBackend 结果）——App.vue 用返回值判断是否弹「已回退到本地
     * 副本」警告，void 返回恒 undefined 会导致每次启动误弹警告。
     */
    async initFromBackend() {
      if (this._backendLoaded) return true
      this._backendLoaded = true
      return await this.loadFromBackend()
    },
  },
})
