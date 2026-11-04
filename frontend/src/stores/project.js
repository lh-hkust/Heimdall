import { defineStore } from 'pinia'
import { listProjects, openProject, closeProject, deleteProjectConfig } from '../api'

export const useProjectStore = defineStore('project', {
  state: () => ({
    projects: [],
    current: null,
    loading: false,
  }),
  actions: {
    async loadProjects() {
      // 审计 N2-03：项目 store 不再自建 EventSource（与 ChangesPanel 重复连接且
      // changeSeq 无消费者）。变更订阅统一由 `stores/events.js` 单例提供。
      this.projects = await listProjects()
    },

    async open(path) {
      this.loading = true
      try {
        const project = await openProject(path)
        this.current = project
        await this.loadProjects()
        return project
      } finally {
        this.loading = false
      }
    },
    async close(id, opts = {}) {
      // client.js 响应拦截器已返回 response.data，无需再取 res.data
      // R2-01：keepRecent=true 时后端只释放运行时资源，保留最近项目列表条目。
      const data = await closeProject(id, !!opts.keepRecent)
      this.current = null
      await this.loadProjects()
      return data
    },
    async closeWithCleanupPrompt(id, confirmFn, opts = {}) {
      const data = await this.close(id, opts)
      // P0-2 修复：后端仅配置中心化模式返回非 null orphaned_config_dir，
      // 默认模式返回 null（不弹清理对话框，避免误删项目根 .idea）
      if (data?.orphaned_config_dir) {
        try {
          await confirmFn(data.orphaned_config_dir)
          // P0-1 修复：传递 path 查询参数，避免 close 后再查列表必 404
          await deleteProjectConfig(id, data.orphaned_config_dir)
        } catch (e) {
          // R3 修复：区分用户取消（confirmFn reject：'cancel'/'close'）与清理失败——
          // 用户取消保留目录是预期行为；DELETE 失败是真实错误，向上抛出让调用方提示
          const userCancelled = e === 'cancel' || e === 'close'
          if (!userCancelled) {
            throw e
          }
        }
      }
    },
  },
})
