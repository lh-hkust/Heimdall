import { defineStore } from 'pinia'

import {
  githubAccounts,
  githubRepoContext,
  githubPulls,
  githubPull,
  githubIssues,
  githubDefaultRateLimit,
  githubSetProjectAccount,
  githubLoginToken,
  githubOAuthStart,
  githubOAuthPoll,
  githubLogout,
  githubSetDefaultAccount,
  githubCreatePull,
  githubMergePull,
  githubSetPullState,
  githubCreateReview,
  githubCreatePullComment,
  githubReplyPullComment,
  githubResolvePullComment,
  githubIssueDetail,
  githubCreateIssueComment,
  githubDeleteBranch,
  githubTogglePullReaction,
  githubToggleCommentReaction,
  githubDeletePendingReview,
  githubApplySuggestion,
  githubCompare,
  githubSetProjectRemote,
  githubValidateActions,
  githubListBindings,
  githubSetBinding,
  githubDeleteBinding,
  githubResolveAccount,
  githubGetSuppress,
  githubSetSuppress,
  githubResetSuppress,
} from '../api'

/**
 * GitHub 集成状态（3.5.1）。
 *
 * 设计要点：
 * - **令牌不进前端状态**：登录只把令牌交给后端一次，后端写 keychain；
 *   本 store 只持有账户元数据（login/name/avatar/can_write）。
 * - **账户解析在后端**：项目级默认 → 全局默认 → 唯一账户的优先级由后端决定，
 *   前端只展示 `context.account`，避免两套规则漂移。
 * - **列表分页用后端 has_next**：GitHub `Link` 头在客户端解析（`Page::has_next`），
 *   前端不再猜 page 大小。
 */
export const useGithubStore = defineStore('github', {
  state: () => ({
    accounts: [],
    defaultId: null,
    oauthAvailable: false,
    accountsLoading: false,

    context: null,
    contextLoading: false,

    rate: null,

    pulls: [],
    pullsLoading: false,
    pullsPage: 1,
    pullsHasNext: false,
    filters: { state: 'open', author: '', label: '', assignee: '', reviewer: '' },

    issues: [],
    issuesLoading: false,
    issuesPage: 1,
    issuesHasNext: false,
    issueState: 'open',
    issueSearch: '',

    selectedNumber: null,
    detail: null,
    detailLoading: false,

    selectedIssueNumber: null,
    issueDetail: null,
    issueLoading: false,

    lastError: '',
  }),

  getters: {
    remote: (state) => state.context?.remote || null,
    isGithubRepo: (state) => !!state.context?.remote,
    projectAccount: (state) => state.context?.account || null,
    /**
     * 是否提供「分享到 GitHub」入口（W-13 UI 侧）：
     * 目标场景是**还没有 origin** 的项目；已有 origin 时后端会 409 保护现有配置，
     * 前端不应展示一个必然失败的入口。
     */
    canShare: (state) => state.accounts.length > 0 && !state.context?.has_origin,
    accountOptions: (state) =>
      state.accounts.map((a) => ({
        id: a.id,
        label: a.name ? `${a.name}（${a.login}）` : a.login,
      })),
  },

  actions: {
    resetProject() {
      this.context = null
      this.pulls = []
      this.issues = []
      this.selectedNumber = null
      this.detail = null
    },

    async loadAccounts() {
      this.accountsLoading = true
      try {
        const data = await githubAccounts()
        this.accounts = data.accounts || []
        this.defaultId = data.default_id || null
        this.oauthAvailable = !!data.oauth_available
      } finally {
        this.accountsLoading = false
      }
    },

    async loadContext(projectId) {
      this.contextLoading = true
      try {
        this.context = await githubRepoContext(projectId)
      } finally {
        this.contextLoading = false
      }
      return this.context
    },

    async setProjectAccount(projectId, accountId) {
      await githubSetProjectAccount(projectId, accountId || null)
      await this.loadContext(projectId)
    },

    async loginWithToken(server, token, login) {
      const account = await githubLoginToken(server, token, login || null)
      await this.loadAccounts()
      return account
    },

    async startOAuth(server) {
      return githubOAuthStart(server || null)
    },

    async pollOAuth(server, deviceCode, interval) {
      return githubOAuthPoll(server || null, deviceCode, interval)
    },

    async logout(accountId) {
      await githubLogout(accountId)
      await this.loadAccounts()
    },

    async setDefault(accountId) {
      await githubSetDefaultAccount(accountId)
      await this.loadAccounts()
    },

    async loadRateLimit() {
      try {
        this.rate = await githubDefaultRateLimit()
      } catch {
        // 未登录 / 限流查询失败不阻断面板
        this.rate = null
      }
    },

    async loadPulls(projectId, { append = false } = {}) {
      this.pullsLoading = true
      try {
        const page = append ? this.pullsPage + 1 : 1
        const data = await githubPulls(projectId, {
          state: this.filters.state || undefined,
          author: this.filters.author || undefined,
          label: this.filters.label || undefined,
          assignee: this.filters.assignee || undefined,
          reviewer: this.filters.reviewer || undefined,
          page,
          per_page: 30,
        })
        const items = data.items || []
        this.pulls = append ? [...this.pulls, ...items] : items
        this.pullsPage = data.page || page
        this.pullsHasNext = !!data.has_next
      } finally {
        this.pullsLoading = false
      }
      return this.pulls
    },

    async loadIssues(projectId, { append = false } = {}) {
      this.issuesLoading = true
      try {
        const page = append ? this.issuesPage + 1 : 1
        const data = await githubIssues(projectId, {
          state: this.issueState,
          search: this.issueSearch || undefined,
          page,
          per_page: 30,
        })
        const items = data.items || []
        this.issues = append ? [...this.issues, ...items] : items
        this.issuesPage = data.page || page
        this.issuesHasNext = !!data.has_next
      } finally {
        this.issuesLoading = false
      }
      return this.issues
    },

    async loadDetail(projectId, number) {
      this.detailLoading = true
      this.selectedNumber = number
      try {
        // 后端详情已聚合 checks/threads/conversation/partial_errors（W-08/W-12），
        // 前端不再二次请求，避免缓存窗口与额外限流消耗。
        this.detail = await githubPull(projectId, number)
      } finally {
        this.detailLoading = false
      }
      return this.detail
    },

    clearDetail() {
      this.selectedNumber = null
      this.detail = null
    },

    async loadIssue(projectId, number) {
      this.issueLoading = true
      this.selectedIssueNumber = number
      try {
        this.issueDetail = await githubIssueDetail(projectId, number)
      } finally {
        this.issueLoading = false
      }
      return this.issueDetail
    },

    clearIssue() {
      this.selectedIssueNumber = null
      this.issueDetail = null
    },

    async addConversationComment(projectId, number, body) {
      const comment = await githubCreateIssueComment(projectId, number, body)
      if (this.selectedNumber === number) await this.loadDetail(projectId, number)
      return comment
    },

    async addIssueComment(projectId, number, body) {
      const comment = await githubCreateIssueComment(projectId, number, body)
      if (this.selectedIssueNumber === number) await this.loadIssue(projectId, number)
      return comment
    },

    async deleteRemoteBranch(projectId, branch) {
      const result = await githubDeleteBranch(projectId, branch)
      if (this.detail?.pull?.merged) {
        await this.loadDetail(projectId, this.detail.pull.number)
      }
      return result
    },

    async togglePullReaction(projectId, number, content) {
      const result = await githubTogglePullReaction(projectId, number, content)
      if (this.selectedNumber === number) await this.loadDetail(projectId, number)
      return result
    },

    async toggleCommentReaction(projectId, number, commentId, content) {
      const result = await githubToggleCommentReaction(projectId, number, commentId, content)
      if (this.selectedNumber === number) await this.loadDetail(projectId, number)
      return result
    },

    async discardPendingReview(projectId, number) {
      const reviewId = this.detail?.pending_review?.id
      if (!reviewId) return null
      const result = await githubDeletePendingReview(projectId, number, reviewId)
      if (this.selectedNumber === number) await this.loadDetail(projectId, number)
      return result
    },

    async applySuggestion(projectId, number, commentId, blockIndex = 0) {
      return githubApplySuggestion(projectId, number, commentId, blockIndex)
    },

    async compareBranches(projectId, base, head) {
      return githubCompare(projectId, base, head)
    },

    async setProjectRemote(projectId, name) {
      await githubSetProjectRemote(projectId, name || null)
      await this.loadContext(projectId)
    },

    async validateActions(projectId, path, content = null) {
      return githubValidateActions(projectId, path, content)
    },

    async createPull(projectId, payload) {
      const pull = await githubCreatePull(projectId, payload)
      await this.loadPulls(projectId)
      return pull
    },

    async mergePull(projectId, number, method) {
      const result = await githubMergePull(projectId, number, { method })
      if (this.selectedNumber === number) await this.loadDetail(projectId, number)
      await this.loadPulls(projectId)
      return result
    },

    async setPullState(projectId, number, state) {
      const pull = await githubSetPullState(projectId, number, state)
      if (this.selectedNumber === number) await this.loadDetail(projectId, number)
      await this.loadPulls(projectId)
      return pull
    },

    async submitReview(projectId, number, { event, body }) {
      const review = await githubCreateReview(projectId, number, {
        event,
        body: body || null,
        comments: [],
      })
      if (this.selectedNumber === number) await this.loadDetail(projectId, number)
      return review
    },

    async addComment(projectId, number, payload) {
      const comment = await githubCreatePullComment(projectId, number, payload)
      if (this.selectedNumber === number) await this.loadDetail(projectId, number)
      return comment
    },

    async replyComment(projectId, number, commentId, body) {
      const reply = await githubReplyPullComment(projectId, number, commentId, body)
      if (this.selectedNumber === number) await this.loadDetail(projectId, number)
      return reply
    },

    async resolveComment(projectId, number, commentId, resolved) {
      const result = await githubResolvePullComment(projectId, number, commentId, resolved)
      if (this.selectedNumber === number) await this.loadDetail(projectId, number)
      return result
    },

    // ---- remote 级账号绑定 ----
    async listBindings(projectId) {
      const res = await githubListBindings(projectId)
      // client.js 拦截器已解包（NEW-MAJOR-1）：res 即 body，再取 .data 恒 undefined
      return res.bindings
    },
    async setBinding(projectId, remote, accountId) {
      await githubSetBinding(projectId, remote, accountId)
    },
    async deleteBinding(projectId, remote) {
      await githubDeleteBinding(projectId, remote)
    },
    async resolveForRemote(projectId, remote) {
      const res = await githubResolveAccount(projectId, remote)
      return res
    },
    async getSuppress(projectId) {
      const res = await githubGetSuppress(projectId)
      return res
    },
    async setSuppress(projectId, scope, remote) {
      await githubSetSuppress(projectId, scope, remote)
    },
    async resetSuppress(projectId) {
      await githubResetSuppress(projectId)
    },
  },
})
