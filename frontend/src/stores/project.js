import { defineStore } from 'pinia'
import { listProjects, openProject, closeProject, getViewState, saveViewState } from '../api'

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
    async getViewState(id) {
      return await getViewState(id)
    },
    async saveViewState(id, state) {
      return await saveViewState(id, state)
    },
  },
})
