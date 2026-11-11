import { defineStore } from 'pinia'

import {
  gitlabAccounts,
  gitlabRepoContext,
  gitlabMrs,
  gitlabMr,
  gitlabIssues,
  gitlabDefaultRateLimit,
  gitlabSetProjectAccount,
  gitlabLoginToken,
  gitlabOAuthAuthorize,
  gitlabOAuthCallback,
  gitlabLogout,
  gitlabSetDefaultAccount,
  gitlabCreateMr,
  gitlabMergeMr,
  gitlabSetMrState,
  gitlabCreateMrNote,
  gitlabResolveDiscussion,
  gitlabIssueDetail,
  gitlabCreateIssueNote,
  gitlabDeleteBranch,
  gitlabSetProjectRemote,
  gitlabPipelines,
  gitlabApproveMr,
  gitlabUnapproveMr,
  gitlabUpdateMrReviewers,
  gitlabReplyDiscussion,
  gitlabRefreshToken,
} from '../api'

/**
 * GitLab 集成状态（3.5.2）。
 *
 * 设计要点：
 * - **令牌不进前端状态**：登录只把令牌交给后端一次，后端写 keychain；
 *   本 store 只持有账户元数据（login/name/avatar/can_write）。
 * - **账户解析在后端**：项目级默认 → 全局默认 → 唯一账户的优先级由后端决定，
 *   前端只展示 `context.account`，避免两套规则漂移。
 * - **列表分页用后端 has_next**：GitLab `x-next-page` 头在客户端解析（`Page::has_next`），
 *   前端不再猜 page 大小。
 */
export const useGitlabStore = defineStore('gitlab', {
  state: () => ({
    accounts: [],
    defaultId: null,
    oauthAvailable: false,
    accountsLoading: false,

    context: null,
    contextLoading: false,

    rate: null,

    mrs: [],
    mrsLoading: false,
    mrsPage: 1,
    mrsHasNext: false,
    filters: { state: 'opened', author: '', labels: '', assignee: '', reviewer: '' },

    issues: [],
    issuesLoading: false,
    issuesPage: 1,
    issuesHasNext: false,
    issueState: 'opened',
    issueSearch: '',

    selectedIid: null,
    detail: null,
    detailLoading: false,

    selectedIssueIid: null,
    issueDetail: null,
    issueLoading: false,

    pipelines: [],
    pipelinesLoading: false,

    lastError: '',
  }),

  getters: {
    remote: (state) => state.context?.remote || null,
    isGitlabRepo: (state) => !!state.context?.remote,
    projectAccount: (state) => state.context?.account || null,
    /**
     * 是否提供「分享到 GitLab」入口：
     * 目标场景是**还没有 origin** 的项目；已有 origin 时后端会拒绝。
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
      this.mrs = []
      this.issues = []
      this.selectedIid = null
      this.detail = null
    },

    async loadAccounts() {
      this.accountsLoading = true
      try {
        const data = await gitlabAccounts()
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
        this.context = await gitlabRepoContext(projectId)
      } finally {
        this.contextLoading = false
      }
      return this.context
    },

    async setProjectAccount(projectId, accountId) {
      await gitlabSetProjectAccount(projectId, accountId || null)
      await this.loadContext(projectId)
    },

    async loginWithToken(server, token, login) {
      const account = await gitlabLoginToken(server || 'gitlab.com', token, login || null)
      await this.loadAccounts()
      return account
    },

    async startOAuth(server) {
      return gitlabOAuthAuthorize(server || 'gitlab.com')
    },

    async completeOAuth(server, code, codeVerifier) {
      const result = await gitlabOAuthCallback(server || 'gitlab.com', code, codeVerifier)
      await this.loadAccounts()
      return result
    },

    async logout(accountId) {
      await gitlabLogout(accountId)
      await this.loadAccounts()
    },

    async setDefaultAccount(accountId) {
      await gitlabSetDefaultAccount(accountId)
      await this.loadAccounts()
    },

    async loadMrs(projectId, page = 1) {
      this.mrsLoading = true
      try {
        const params = {
          state: this.filters.state,
          page,
          per_page: 20,
        }
        if (this.filters.author) params.author = this.filters.author
        if (this.filters.labels) params.labels = this.filters.labels
        if (this.filters.assignee) params.assignee = this.filters.assignee
        if (this.filters.reviewer) params.reviewer = this.filters.reviewer
        const data = await gitlabMrs(projectId, params)
        this.mrs = data.items || []
        this.mrsPage = data.page || 1
        this.mrsHasNext = !!data.has_next
      } finally {
        this.mrsLoading = false
      }
    },

    async loadMr(projectId, iid) {
      this.detailLoading = true
      this.selectedIid = iid
      try {
        this.detail = await gitlabMr(projectId, iid)
      } finally {
        this.detailLoading = false
      }
      return this.detail
    },

    async createMr(projectId, payload) {
      const result = await gitlabCreateMr(projectId, payload)
      await this.loadMrs(projectId)
      return result
    },

    async setMrState(projectId, iid, stateEvent) {
      const result = await gitlabSetMrState(projectId, iid, stateEvent)
      if (this.detail?.mr?.iid === iid) {
        this.detail.mr = result.mr
      }
      return result
    },

    async mergeMr(projectId, iid, payload = {}) {
      const result = await gitlabMergeMr(projectId, iid, payload)
      await this.loadMr(projectId, iid)
      return result
    },

    async createNote(projectId, iid, body) {
      const result = await gitlabCreateMrNote(projectId, iid, body)
      if (this.detail?.mr?.iid === iid) {
        if (!this.detail.discussions) this.detail.discussions = []
        this.detail.discussions.push({ id: 'temp-' + Date.now(), individual_note: true, notes: [result.item] })
      }
      return result
    },

    async resolveDiscussion(projectId, iid, discussionId, resolved) {
      await gitlabResolveDiscussion(projectId, iid, discussionId, resolved)
      if (this.detail?.discussions) {
        const d = this.detail.discussions.find((d) => d.id === discussionId)
        if (d) {
          d.notes.forEach((n) => { n.resolved = resolved })
        }
      }
    },

    async loadIssues(projectId, page = 1) {
      this.issuesLoading = true
      try {
        const data = await gitlabIssues(projectId, {
          state: this.issueState,
          page,
          per_page: 20,
        })
        this.issues = data.items || []
        this.issuesPage = data.page || 1
        this.issuesHasNext = !!data.has_next
      } finally {
        this.issuesLoading = false
      }
    },

    async loadIssue(projectId, iid) {
      this.issueLoading = true
      this.selectedIssueIid = iid
      try {
        this.issueDetail = await gitlabIssueDetail(projectId, iid)
      } finally {
        this.issueLoading = false
      }
      return this.issueDetail
    },

    async loadPipelines(projectId) {
      this.pipelinesLoading = true
      try {
        const data = await gitlabPipelines(projectId, { page: 1, perPage: 10 })
        this.pipelines = data.items || []
      } finally {
        this.pipelinesLoading = false
      }
    },

    async setProjectRemote(projectId, name) {
      await gitlabSetProjectRemote(projectId, name)
      await this.loadContext(projectId)
    },

    async deleteBranch(projectId, branch) {
      await gitlabDeleteBranch(projectId, branch)
    },

    async loadRate() {
      this.rate = await gitlabDefaultRateLimit()
    },

    // P0-1: OAuth Token 自动刷新
    async refreshToken(accountId) {
      const result = await gitlabRefreshToken(accountId)
      return result
    },

    // P1-2: MR 讨论内回复评论
    async replyDiscussion(projectId, iid, discussionId, body) {
      const result = await gitlabReplyDiscussion(projectId, iid, discussionId, body)
      if (this.detail?.mr?.iid === iid) {
        await this.loadMr(projectId, iid)
      }
      return result
    },

    // P1-3: MR approve（提交 Review）
    async approveMr(projectId, iid) {
      const result = await gitlabApproveMr(projectId, iid)
      if (this.detail?.mr?.iid === iid) {
        await this.loadMr(projectId, iid)
      }
      return result
    },

    // P1-3: MR unapprove
    async unapproveMr(projectId, iid) {
      await gitlabUnapproveMr(projectId, iid)
      if (this.detail?.mr?.iid === iid) {
        await this.loadMr(projectId, iid)
      }
    },

    // P1-4: MR 请求/移除 reviewer
    async updateReviewers(projectId, iid, reviewerIds) {
      const result = await gitlabUpdateMrReviewers(projectId, iid, reviewerIds)
      if (this.detail?.mr?.iid === iid) {
        await this.loadMr(projectId, iid)
      }
      return result
    },
  },
})
