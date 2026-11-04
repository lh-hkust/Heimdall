import { createApp } from 'vue'
import { createPinia } from 'pinia'
import ElementPlus from 'element-plus'
import zhCn from 'element-plus/es/locale/lang/zh-cn'
import 'element-plus/dist/index.css'
import 'element-plus/theme-chalk/dark/css-vars.css'
import { ArrowDown, Plus, Delete } from '@element-plus/icons-vue'
import App from './App.vue'
import { bootstrapTheme } from './stores/theme'
import { currentLocale } from './i18n/index.js'

// R2 审计 P1：Element Plus 暗色依赖 `html.dark`，而主题 store 只写 `data-theme`，
// 两者从不重叠 → 暗色下所有 Element Plus 组件仍是亮色。
// 在创建应用**之前**把持久化主题同步到 <html>（data-theme + class="dark"），
// 保证首帧即正确主题（否则暗色用户会先看到一帧亮色）。
bootstrapTheme()

/**
 * Element Plus 内置文案（日期选择、分页、MessageBox 按钮等）的语言包映射。
 * R2-03：此前写死 `{ locale: zhCn }`，应用语言变化时 Element 组件文案不跟随。
 * 目前仅注册 zh-CN（i18n 目录唯一语言），未知语言回退 zh-CN，保持既有行为不变。
 */
const ELEMENT_LOCALES = {
  'zh-CN': zhCn,
}

/**
 * 取当前应用语言对应的 Element Plus 语言包。
 * @returns {object} Element Plus locale 对象（未知语言回退 zh-CN）
 */
export function getElementLocale() {
  return ELEMENT_LOCALES[currentLocale()] || zhCn
}

const app = createApp(App)
const pinia = createPinia()
app.use(pinia)
app.use(ElementPlus, { locale: getElementLocale() })
// P2-6：仅在开发构建或显式 E2E 标记下暴露 pinia（供 E2E 驱动 store action）。
// 生产发行版（build-dist）不携带该标记，故不暴露任何内部引用。
if (import.meta.env.DEV || import.meta.env.VITE_E2E === '1') {
  window.__pinia = pinia
}
for (const [key, component] of Object.entries({ ArrowDown, Plus, Delete })) {
  app.component(key, component)
}
app.mount('#app')
