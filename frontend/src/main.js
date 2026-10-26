import { createApp } from 'vue'
import { createPinia } from 'pinia'
import ElementPlus from 'element-plus'
import zhCn from 'element-plus/es/locale/lang/zh-cn'
import 'element-plus/dist/index.css'
import 'element-plus/theme-chalk/dark/css-vars.css'
import { ArrowDown, Plus, Delete } from '@element-plus/icons-vue'
import App from './App.vue'

const app = createApp(App)
app.use(createPinia())
app.use(ElementPlus, { locale: zhCn })
for (const [key, component] of Object.entries({ ArrowDown, Plus, Delete })) {
  app.component(key, component)
}
app.mount('#app')
