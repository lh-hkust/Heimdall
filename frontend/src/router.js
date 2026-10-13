import { createRouter, createWebHashHistory } from 'vue-router'
import ProjectList from './views/ProjectList.vue'
import RepoView from './views/RepoView.vue'
import Settings from './views/Settings.vue'

const router = createRouter({
  // Hash history works when embedded behind rust-embed file serving.
  history: createWebHashHistory(),
  routes: [
    { path: '/', component: ProjectList },
    { path: '/repo/:id', component: RepoView, props: true },
    { path: '/settings', component: Settings },
  ],
})

export default router
