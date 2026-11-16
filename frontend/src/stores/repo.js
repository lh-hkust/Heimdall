import { defineStore } from 'pinia'
import {
  repoStatus, listBranches, currentBranch, checkoutBranch, createBranch,
  stageFiles, unstageFiles, commit, discardFiles, repoLog, repoHead, diffStat,
  resetRepo, mergeBranch, mergeAbort, mergeContinue, rebaseSkip, updateProject,
  listStash, createStash, applyStash, dropStash, clearStash, renameBranch,
  initRepo, listRemotes, lineStage, repoGraph, repoBlame, listTags,
  createTag, deleteTag, pushTag, getConflict, resolveConflict, rebaseAbort,
  rebaseContinue, deleteBranch,
  // Phase 3
  cherryPick, cherryPickAbort, cherryPickContinue, cherryPickSkip,
  revertCommits, revertAbort, revertContinue, revertSkip,
  rebaseTodo, rebaseInteractive, rebasePlain, rebasePreview,
  saveConflictContent, validateConflictContent, operationSkipPreview,
  listWorktrees, createWorktree, deleteWorktree, lockWorktree, unlockWorktree,
  listSubmodules, updateSubmodules, addSubmodule,
  addRemote, patchRemote, removeRemote, deleteRemoteTag,
  getGitignore, putGitignore, addGitignoreRules,
  setStoreDirGitignore, getGlobalGitignore, putGlobalGitignore,
  searchCommits,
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
    tags: [],
    graph: [],
    graphHasMore: false,
    graphPage: 1,
    blame: [],
    blameHasMore: false,
    blameFrom: 0,
    conflict: null,
    loading: false,
    // Phase 3
    worktrees: [],
    submodules: [],
    searchResults: [],
    searchHasMore: false,
    searchPage: 1,
    // R5 U3：每文件 +/-
    fileStats: {},
  }),
  actions: {
    async loadAll(id, force = false) {
      // 重入保护：快速连点刷新会触发并发请求，乱序响应覆盖
      // 仅同一项目的重复 loadAll 被跳过——切换项目时新项目的 loadAll 正常执行，
      // 避免旧项目 loading 标志位静默吞掉新项目的加载请求
      // 返回 this.status（可能是上次结果或 null）让调用方拿到当前可用值
      if (this.loading && this.id === id) return this.status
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
          // R5 U3：每文件 +/- 统计与状态互不依赖，并入同一批并行请求，
          // 避免「先 status 再 diff/stat」串行导致打开/刷新耗时相加。
          diffStat(id),
        ])
        this.status = results[0].status === 'fulfilled' ? results[0].value : null
        this.branches = results[1].status === 'fulfilled' ? results[1].value : []
        this.current = results[2].status === 'fulfilled' ? results[2].value?.branch : ''
        this.head = results[3].status === 'fulfilled' ? results[3].value : null
        this.stash = results[4].status === 'fulfilled' ? results[4].value : []
        this.remotes = results[5].status === 'fulfilled' ? results[5].value : []
        this.log = results[6].status === 'fulfilled' ? results[6].value : []
        // 统计失败不应影响主状态加载（降级为不显示 +/-）。
        this.fileStats = results[7].status === 'fulfilled' ? (results[7].value?.files || {}) : {}
        return this.status
      } finally {
        this.loading = false
      }
    },
    async refreshStatus(force = false) {
      if (!this.id) return null
      // R5 后 /diff/stat 是额外一次 git 子进程请求；await 它会把刷新耗时相加
      // （实测 606ms+，超出 A14「刷新到 DOM <500ms」预算）。+/- 统计是装饰性信息，
      // 因此不阻塞状态刷新：后台补齐后自行触发重渲染；失败仅降级为不显示统计。
      this.status = await repoStatus(this.id, force)
      this.loadDiffStat().catch(() => {})
      return this.status
    },
    async loadDiffStat() {
      if (!this.id) return {}
      const resp = await diffStat(this.id)
      this.fileStats = resp?.files || {}
      return this.fileStats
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
    async commitChanges(message, description = '', options = {}) {
      const result = await commit(this.id, message, description, options)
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
    async mergeContinue() {
      const result = await mergeContinue(this.id)
      await this.loadAll(this.id)
      return result
    },
    async rebaseSkip() {
      const result = await rebaseSkip(this.id)
      await this.loadAll(this.id)
      return result
    },
    async updateProject() {
      const result = await updateProject(this.id)
      await this.loadAll(this.id)
      return result
    },
    async renameBranch(oldName, newName) {
      const result = await renameBranch(this.id, oldName, newName)
      await this.loadAll(this.id)
      return result
    },
    async clearStash() {
      const result = await clearStash(this.id)
      this.stash = []
      return result
    },
    async stashList() {
      this.stash = await listStash(this.id)
      return this.stash
    },
    async createStash(message = '', include_untracked = true, keep_index = false) {
      const result = await createStash(this.id, message, include_untracked, keep_index)
      await this.stashList()
      return result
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
    // ---- Phase 2 ----
    async stageLines(path, action, ranges) {
      const result = await lineStage(this.id, path, action, ranges)
      await this.refreshStatus()
      return result
    },
    async loadGraph(page = 1, perPage = 100, append = false) {
      const resp = await repoGraph(this.id, page, perPage)
      this.graph = append ? [...this.graph, ...resp.nodes] : resp.nodes
      this.graphHasMore = resp.has_more
      this.graphPage = page
      return resp
    },
    async loadBlame(path, from, to) {
      const lines = await repoBlame(this.id, path, from, to)
      this.blame = [...this.blame, ...lines]
      this.blameFrom = (to || 0)
      return lines
    },
    resetBlame() {
      this.blame = []
      this.blameFrom = 0
      this.blameHasMore = true
    },
    async loadTags() {
      this.tags = await listTags(this.id)
      return this.tags
    },
    async createTag(name, ref, annotated = false, message = null) {
      const result = await createTag(this.id, name, ref, annotated, message)
      await this.loadTags()
      return result
    },
    async deleteTag(name) {
      const result = await deleteTag(this.id, name)
      await this.loadTags()
      return result
    },
    async pushTag(name) {
      const result = await pushTag(this.id, name)
      await this.loadTags()
      return result
    },
    async loadConflict(path) {
      const content = await getConflict(this.id, path)
      // Ensure the store records which conflict file is being viewed so save /
      // resolve always target this path (P0 fix), independent of diffStore.
      if (content && !content.path) content.path = path
      this.conflict = content
      return this.conflict
    },
    async resolveConflict(path, body) {
      const result = await resolveConflict(this.id, path, body)
      await this.loadAll(this.id)
      return result
    },
    async rebaseAbort() {
      const result = await rebaseAbort(this.id)
      await this.loadAll(this.id)
      return result
    },
    async rebaseContinue() {
      const result = await rebaseContinue(this.id)
      await this.loadAll(this.id)
      return result
    },
    async deleteBranch(name, force = false) {
      const result = await deleteBranch(this.id, name, force)
      await this.loadAll(this.id)
      return result
    },
    // ---- Phase 3 ----
    async doCherryPick(commits) {
      const result = await cherryPick(this.id, commits)
      await this.loadAll(this.id)
      if (this.graph?.length) await this.loadGraph(1, 100)
      return result
    },
    async doCherryPickAbort() {
      const result = await cherryPickAbort(this.id)
      await this.loadAll(this.id)
      return result
    },
    async doCherryPickContinue() {
      const result = await cherryPickContinue(this.id)
      await this.loadAll(this.id)
      return result
    },
    async doCherryPickSkip() {
      const result = await cherryPickSkip(this.id)
      await this.loadAll(this.id)
      return result
    },
    async doRevert(commits) {
      const result = await revertCommits(this.id, commits)
      await this.loadAll(this.id)
      if (this.graph?.length) await this.loadGraph(1, 100)
      return result
    },
    async doRevertAbort() {
      const result = await revertAbort(this.id)
      await this.loadAll(this.id)
      return result
    },
    async doRevertContinue() {
      const result = await revertContinue(this.id)
      await this.loadAll(this.id)
      return result
    },
    async doRevertSkip() {
      const result = await revertSkip(this.id)
      await this.loadAll(this.id)
      return result
    },
    async loadRebaseTodo(upstream) {
      return await rebaseTodo(this.id, upstream)
    },
    async doRebasePlain(upstream) {
      const result = await rebasePlain(this.id, upstream)
      await this.loadAll(this.id)
      if (this.graph?.length) await this.loadGraph(1, 100)
      return result
    },
    async loadRebasePreview(upstream) {
      return await rebasePreview(this.id, upstream)
    },
    async doSaveConflictContent(path, content) {
      const result = await saveConflictContent(this.id, path, content)
      await this.refreshStatus(true)
      return result
    },
    async doValidateConflictContent(path, content) {
      return await validateConflictContent(this.id, path, content)
    },
    async loadSkipPreview() {
      return await operationSkipPreview(this.id)
    },
    async doRebaseInteractive(upstream, entries) {
      const result = await rebaseInteractive(this.id, upstream, entries)
      await this.loadAll(this.id)
      if (this.graph?.length) await this.loadGraph(1, 100)
      return result
    },
    async loadWorktrees() {
      this.worktrees = await listWorktrees(this.id)
      return this.worktrees
    },
    async doCreateWorktree(path, ref, new_branch = false, branch_name = null) {
      const result = await createWorktree(this.id, path, ref, new_branch, branch_name)
      await this.loadWorktrees()
      await this.loadAll(this.id)
      return result
    },
    async doDeleteWorktree(path, force = false) {
      const result = await deleteWorktree(this.id, path, force)
      await this.loadWorktrees()
      return result
    },
    async doLockWorktree(path) {
      const result = await lockWorktree(this.id, path)
      await this.loadWorktrees()
      return result
    },
    async doUnlockWorktree(path) {
      const result = await unlockWorktree(this.id, path)
      await this.loadWorktrees()
      return result
    },
    async loadSubmodules() {
      this.submodules = await listSubmodules(this.id)
      return this.submodules
    },
    async doUpdateSubmodules() {
      const result = await updateSubmodules(this.id)
      await this.loadSubmodules()
      return result
    },
    async doAddSubmodule(url, path) {
      const result = await addSubmodule(this.id, url, path)
      await this.loadSubmodules()
      await this.loadAll(this.id)
      return result
    },
    async doAddRemote(name, url) {
      const result = await addRemote(this.id, name, url)
      await this.loadAll(this.id)
      return result
    },
    async doPatchRemote(name, new_name = null, url = null) {
      const result = await patchRemote(this.id, name, new_name, url)
      await this.loadAll(this.id)
      return result
    },
    async doRemoveRemote(name) {
      const result = await removeRemote(this.id, name)
      await this.loadAll(this.id)
      return result
    },
    async doDeleteRemoteTag(name, remote = 'origin') {
      const result = await deleteRemoteTag(this.id, name, remote)
      await this.loadTags()
      return result
    },
    /** 3.4.20：分支管理对话框所需的全部 scope（local + remote）列表。 */
    async loadBranchesAll() {
      this.branches = await listBranches(this.id, 'all')
      return this.branches
    },
    /** 3.4.20：显式 --track 创建分支（从远程分支建立本地跟踪）。 */
    async doCreateBranchTracked(name, startPoint, checkout = true, track = true) {
      const result = await createBranch(this.id, name, startPoint, checkout, track)
      await this.loadAll(this.id)
      return result
    },
    /** 3.4.19：Store Dir ignore 生成 / 移除。 */
    async doSetStoreDirGitignore(enabled = true) {
      const result = await setStoreDirGitignore(this.id, enabled)
      await this.refreshStatus(true)
      return result
    },
    /** 3.4.19：全局 ignore（core.excludesFile）。 */
    async loadGlobalGitignore() {
      return await getGlobalGitignore(this.id)
    },
    async saveGlobalGitignore(content) {
      const result = await putGlobalGitignore(this.id, content)
      await this.refreshStatus(true)
      return result
    },
    async loadGitignore(target = '') {
      return await getGitignore(this.id, target)
    },
    async doPutGitignore(content, target = '') {
      const result = await putGitignore(this.id, content, target)
      await this.refreshStatus(true)
      return result
    },
    async doAddGitignoreRules(rules, target = 'root') {
      const result = await addGitignoreRules(this.id, rules, target)
      await this.refreshStatus(true)
      return result
    },
    async doSearch(q, type = 'message', page = 1, perPage = 50, append = false) {
      const resp = await searchCommits(this.id, q, type, page, perPage)
      this.searchResults = append ? [...this.searchResults, ...resp.results] : resp.results
      this.searchHasMore = resp.has_more
      this.searchPage = page
      return resp
    },
  },
})
