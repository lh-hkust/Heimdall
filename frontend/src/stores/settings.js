import { defineStore } from 'pinia'

/**
 * 设置 Store
 *
 * 集中管理所有设置项的持久化（localStorage 键 heimdall-settings）。
 * 各设置页（Appearance/Editor/VCS）通过此 store 读写设置值，
 * SettingsDialog 的 Apply 调用 persist() 统一落盘。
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
      showLogInEditor: saved?.showLogInEditor ?? true,
      autoFetch: saved?.autoFetch ?? false,
      maxCommitLength: saved?.maxCommitLength ?? 72,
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
      })
    },
  },
})
