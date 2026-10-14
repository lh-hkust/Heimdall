import { defineStore } from 'pinia'
import { diffUnstaged, diffStaged } from '../api'

export const useDiffStore = defineStore('diff', {
  state: () => ({
    currentPath: null,
    mode: 'unstaged', // unstaged | staged | untracked
    unstaged: null,
    staged: null,
    loading: false,
  }),
  actions: {
    async loadUnstaged(id, path) {
      this.loading = true
      this.currentPath = path
      this.mode = 'unstaged'
      try {
        this.unstaged = await diffUnstaged(id, path)
        return this.unstaged
      } finally {
        this.loading = false
      }
    },
    async loadStaged(id, path) {
      this.loading = true
      this.currentPath = path
      this.mode = 'staged'
      try {
        this.staged = await diffStaged(id, path)
        return this.staged
      } finally {
        this.loading = false
      }
    },
    setUntracked(path) {
      this.currentPath = path
      this.mode = 'untracked'
      this.unstaged = null
      this.staged = null
    },
    clear() {
      this.currentPath = null
      this.mode = 'unstaged'
      this.unstaged = null
      this.staged = null
    },
  },
})
