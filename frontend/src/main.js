import { createApp } from 'vue'
import { createPinia } from 'pinia'
import ElementPlus from 'element-plus'
import zhCn from 'element-plus/es/locale/lang/zh-cn'
import 'element-plus/dist/index.css'
import 'element-plus/theme-chalk/dark/css-vars.css'
// 按需全局注册模板中使用的图标（命名导入可被 tree-shaking，
// 避免全量注册导致内嵌前端包膨胀、后端基线 RSS 超限）。
import { ArrowDown, Plus, Delete } from '@element-plus/icons-vue'
import App from './App.vue'
import router from './router'

const app = createApp(App)
app.use(createPinia())
app.use(router)
app.use(ElementPlus, { locale: zhCn })
for (const [key, component] of Object.entries({ ArrowDown, Plus, Delete })) {
  app.component(key, component)
}
app.mount('#app')
