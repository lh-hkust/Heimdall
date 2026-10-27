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
// 测试便利：暴露 pinia 实例供 E2E 驱动 store action（与用户点击等价）。
// 仅暴露 store 容器，不写入任何敏感信息；生产构建同样保留以便 E2E 可用。
window.__pinia = pinia
for (const [key, component] of Object.entries({ ArrowDown, Plus, Delete })) {
  app.component(key, component)
}
app.mount('#app')
