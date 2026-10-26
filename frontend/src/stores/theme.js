import { defineStore } from 'pinia'

const STORAGE_KEY = 'heimdall-theme'

const THEMES = ['light', 'dark', 'github']

const THEME_LABELS = {
  light: '经典亮色',
  dark: 'Darcula',
  github: 'GitHub',
}

// 安全读取 localStorage——隐私模式或禁用存储时抛 SecurityError，需降级返回默认值
function loadTheme() {
  try {
    return localStorage.getItem(STORAGE_KEY) || 'light'
  } catch {
    return 'light'
  }
}

// 安全写入 localStorage——隐私模式或配额超限时静默失败
function saveTheme(theme) {
  try {
    localStorage.setItem(STORAGE_KEY, theme)
  } catch {
    // ignore quota / security errors
  }
}

export const useThemeStore = defineStore('theme', {
  state: () => ({
    theme: loadTheme(),
  }),
  getters: {
    themeLabel: (state) => THEME_LABELS[state.theme] || state.theme,
    themes: () => THEMES,
  },
  actions: {
    apply() {
      document.documentElement.dataset.theme = this.theme
    },
    set(theme) {
      if (!THEMES.includes(theme)) return
      this.theme = theme
      saveTheme(theme)
      this.apply()
    },
    next() {
      const idx = THEMES.indexOf(this.theme)
      const nextTheme = THEMES[(idx + 1) % THEMES.length]
      this.set(nextTheme)
      return nextTheme
    },
  },
})
