import { defineStore } from 'pinia'
import { listProjects, openProject, closeProject } from '../api'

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
      await closeProject(id)
      this.current = null
      await this.loadProjects()
    },
  },
})
