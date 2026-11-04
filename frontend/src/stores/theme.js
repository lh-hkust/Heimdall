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

/**
 * 主题 → `<html>` 的唯一写入口。
 *
 * R2 审计 P1「Element Plus 全局未暗色」根因：`data-theme` 与 Element Plus 暗色
 * 依赖的 `html.dark` 从不重叠，因此 `theme-chalk/dark/css-vars.css` 里的 `--el-*`
 * 暗色变量永不生效（弹窗/表格/输入/Toast 全部保持亮色）。
 *
 * 这里同时写两个标记：
 * - `data-theme`：自研 `--ide-*` 主题（light/dark/github）
 * - `class="dark"`：Element Plus 暗色开关（仅 dark 主题开启，github 是亮色主题）
 */
function applyThemeToDocument(theme) {
  const root = document.documentElement
  root.dataset.theme = theme
  root.classList.toggle('dark', theme === 'dark')
}

/**
 * 挂载前同步初始主题——避免首帧先按 Element Plus 默认亮色渲染、再闪成暗色。
 * main.js 在 `app.mount()` 之前调用；此时 Pinia 尚未安装，故做成不依赖 store 的纯函数。
 */
export function bootstrapTheme() {
  const theme = loadTheme()
  applyThemeToDocument(theme)
  return theme
}

export const useThemeStore = defineStore('theme', {
  state: () => ({
    theme: loadTheme(),
  }),
  getters: {
    themeLabel: (state) => THEME_LABELS[state.theme] || state.theme,
    themes: () => THEMES,
    isDark: (state) => state.theme === 'dark',
  },
  actions: {
    apply() {
      applyThemeToDocument(this.theme)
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
