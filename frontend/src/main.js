import { createApp } from 'vue'
import { createPinia } from 'pinia'
import ElementPlus from 'element-plus'
import zhCn from 'element-plus/es/locale/lang/zh-cn'
import 'element-plus/dist/index.css'
import 'element-plus/theme-chalk/dark/css-vars.css'
import { ArrowDown, Plus, Delete } from '@element-plus/icons-vue'
import App from './App.vue'

const app = createApp(App)
const pinia = createPinia()
app.use(pinia)
app.use(ElementPlus, { locale: zhCn })
// P2-6：仅在开发构建或显式 E2E 标记下暴露 pinia（供 E2E 驱动 store action）。
// 生产发行版（build-dist）不携带该标记，故不暴露任何内部引用。
if (import.meta.env.DEV || import.meta.env.VITE_E2E === '1') {
  window.__pinia = pinia
}
for (const [key, component] of Object.entries({ ArrowDown, Plus, Delete })) {
  app.component(key, component)
}
app.mount('#app')
