/**
 * Copyright (c) 2024 Heimdall Project
 * All rights reserved.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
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
      // 索引开关（与后端 /settings/general 的 indexing 字段同名，供 saveToBackend 回传；
      // 独立设置页 views/Settings.vue 走 /settings 端点，两者共享后端同一运行时状态）
      indexing: saved?.indexing ?? true,
      // 后端同步标记：避免重复请求（_ 前缀表示内部状态，不参与 UI 绑定）
      _backendLoaded: false,
    }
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
      })
    },
    // 保存当前 settings state 的快照——SettingsDialog 打开时调用
    // 用于 Cancel 时回滚已修改但未 Apply 的设置项
    snapshot() {
      this._snapshot = JSON.parse(JSON.stringify(this.$state))
    },
    // 从快照恢复 settings state——SettingsDialog Cancel 时调用
    // 若无快照（如未调用过 snapshot）则不做任何操作
    restore() {
      if (this._snapshot) {
        this.$patch(this._snapshot)
        this._snapshot = null
      }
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
      try {
        const res = await getGeneralSettings()
        // 响应拦截器已解包 response.data，此处兼容未解包场景
        const data = res?.data ?? res
        if (!data || typeof data !== 'object') return false
        if (
          typeof data.vcslog_show_in_editor === 'boolean' &&
          this.showLogInEditor === beforeShow
        ) {
          this.showLogInEditor = data.vcslog_show_in_editor
        }
        if (typeof data.indexing === 'boolean' && this.indexing === beforeIndexing) {
          this.indexing = data.indexing
        }
        // 后端值回写 localStorage：离线时仍能保持与在线一致
        this.persist()
        return true
      } catch {
        // 静默降级：localStorage 中的值已在 state() 初始化时载入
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
      })
      return res?.data ?? res
    },
    /**
     * 初始化后端同步（幂等）——SettingsDialog 打开时调用。
     * 首次调用触发 loadFromBackend()，后续调用直接返回，避免重复请求。
     */
    async initFromBackend() {
      if (this._backendLoaded) return
      this._backendLoaded = true
      await this.loadFromBackend()
    },
  },
})