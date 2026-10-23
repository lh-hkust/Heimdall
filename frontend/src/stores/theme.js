import { defineStore } from 'pinia'

const STORAGE_KEY = 'heimdall-theme'

const THEMES = ['light', 'dark', 'github']

const THEME_LABELS = {
  light: '经典亮色',
  dark: 'Darcula',
  github: 'GitHub',
}

export const useThemeStore = defineStore('theme', {
  state: () => ({
    theme: localStorage.getItem(STORAGE_KEY) || 'light',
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
      localStorage.setItem(STORAGE_KEY, theme)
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
