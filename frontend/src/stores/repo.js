import { defineStore } from 'pinia'
import {
  repoStatus, listBranches, currentBranch, checkoutBranch, createBranch,
  stageFiles, unstageFiles, commit, discardFiles, repoLog, repoHead,
  resetRepo, mergeBranch, mergeAbort, listStash, applyStash, dropStash,
  initRepo, listRemotes,
} from '../api'

export const useRepoStore = defineStore('repo', {
  state: () => ({
    id: null,
    status: null,
    branches: [],
    current: '',
    log: [],
    head: null,
    stash: [],
    remotes: [],
    loading: false,
  }),
  actions: {
    async loadAll(id, force = false) {
      this.id = id
      this.loading = true
      try {
        const results = await Promise.allSettled([
          repoStatus(id, force),
          listBranches(id),
          currentBranch(id),
          repoHead(id),
          listStash(id),
          listRemotes(id),
          repoLog(id, 1, 50),
        ])
        this.status = results[0].status === 'fulfilled' ? results[0].value : null
        this.branches = results[1].status === 'fulfilled' ? results[1].value : []
        this.current = results[2].status === 'fulfilled' ? results[2].value?.branch : ''
        this.head = results[3].status === 'fulfilled' ? results[3].value : null
        this.stash = results[4].status === 'fulfilled' ? results[4].value : []
        this.remotes = results[5].status === 'fulfilled' ? results[5].value : []
        this.log = results[6].status === 'fulfilled' ? results[6].value : []
        return this.status
      } finally {
        this.loading = false
      }
    },
    async refreshStatus(force = false) {
      if (!this.id) return null
      this.status = await repoStatus(this.id, force)
      return this.status
    },
    async loadLog(page = 1, perPage = 50, append = false) {
      const entries = await repoLog(this.id, page, perPage)
      this.log = append ? [...this.log, ...entries] : entries
      return entries
    },
    async checkout(branch, strategy = 'smart') {
      const result = await checkoutBranch(this.id, branch, strategy)
      await this.loadAll(this.id)
      return result
    },
    async createBranchAndCheckout(name) {
      const result = await createBranch(this.id, name, null, true)
      await this.loadAll(this.id)
      return result
    },
    async stage(files) {
      const result = await stageFiles(this.id, files)
      await this.refreshStatus()
      return result
    },
    async unstage(files) {
      const result = await unstageFiles(this.id, files)
      await this.refreshStatus()
      return result
    },
    async commitChanges(message, description = '') {
      const result = await commit(this.id, message, description)
      await this.loadAll(this.id)
      return result
    },
    async discard(files, confirm = false) {
      const result = await discardFiles(this.id, files, confirm)
      await this.refreshStatus()
      return result
    },
    async reset(mode, ref = 'HEAD~1') {
      const result = await resetRepo(this.id, mode, ref)
      await this.loadAll(this.id)
      return result
    },
    async merge(branch, mode = 'no_ff') {
      const result = await mergeBranch(this.id, branch, mode)
      await this.loadAll(this.id)
      return result
    },
    async mergeAbort() {
      const result = await mergeAbort(this.id)
      await this.loadAll(this.id)
      return result
    },
    async stashList() {
      this.stash = await listStash(this.id)
      return this.stash
    },
    async applyStash(stashId, drop = false) {
      const result = await applyStash(this.id, stashId, drop)
      await this.loadAll(this.id)
      return result
    },
    async dropStash(stashId) {
      const result = await dropStash(this.id, stashId)
      await this.stashList()
      return result
    },
    async initRepo(path) {
      return await initRepo(path)
    },
  },
})
