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
    async close(id) {
      const res = await closeProject(id)
      this.current = null
      await this.loadProjects()
      return res?.data
    },
    async closeWithCleanupPrompt(id, confirmFn) {
      const data = await this.close(id)
      if (data?.orphaned_config_dir) {
        try {
          await confirmFn(data.orphaned_config_dir)
          await deleteProjectConfig(id)
        } catch {
          // 用户取消清理，保留目录
        }
      }
    },
  },
})
