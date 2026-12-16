import client, { handleError, reportError } from './client'

// ---- projects ----
export const listProjects = () => client.get('/projects')
export const openProject = (path) => client.post('/projects', { path })
export const getProject = (id) => client.get(`/projects/${id}`)
export const closeProject = (id, keepRecent = false) =>
  client.delete(`/projects/${id}`, { params: keepRecent ? { keep_recent: 1 } : {} })
// 后端 DeleteConfigQuery 只接受 path 查询参数（close 后凭 path 清理，避免 404）
export const deleteProjectConfig = (id, dotIdeaPath) =>
  client.delete(`/projects/${id}/config`, { params: { path: dotIdeaPath } })
export const getProjectTree = (id, path = '.') =>
  client.get(`/projects/${id}/tree`, { params: { path } })

// ---- ui ----
export const getWindowBounds = () => client.get('/ui/window-bounds')
export const saveWindowBounds = (bounds) => client.put('/ui/window-bounds', bounds)

// ---- error helpers ----
export { handleError, reportError }

// ---- fs ----
export const browseDir = (path, files = false) => client.get('/fs/browse', { params: { path, files: files ? '1' : '0' } })
export const listDrives = () => client.get('/fs/drives')
export const canonicalPath = (path) => client.get('/fs/canonical', { params: { path } })

// ---- repos ----
export const repoStatus = (id, force = false) => client.get(`/repos/${id}/status`, { params: force ? { force: 'true' } : {} })
// 3.3.2 git-change-track：Editor Gutter 行级状态跟踪（GitStageLineStatusTracker 三方投影）
export const lineStatus = (id, path) => client.get(`/repos/${id}/line-status`, { params: { path } })
export const listBranches = (id, scope = 'local') =>
  client.get(`/repos/${id}/branches`, { params: scope === 'local' ? {} : { scope } })
export const renameBranch = (id, oldName, newName) =>
  client.post(`/repos/${id}/branches/rename`, { old: oldName, new: newName })
export const currentBranch = (id) => client.get(`/repos/${id}/branches/current`)
export const checkoutBranch = (id, branch, strategy = 'smart', on_conflict = 'keep_stashed') =>
  client.post(`/repos/${id}/branches/checkout`, { branch, strategy, on_conflict })
export const createBranch = (id, name, start_point = null, checkout = false, track = null) =>
  client.post(`/repos/${id}/branches`, { name, start_point, checkout, track })
export const stageFiles = (id, files) => client.post(`/repos/${id}/stage`, { files })
export const unstageFiles = (id, files) => client.post(`/repos/${id}/unstage`, { files })
export const commit = (id, message, description = '', options = {}) =>
  client.post(`/repos/${id}/commit`, { message, description, ...options })
export const diffUnstaged = (id, path, highlight = 'by_word', mode = '') => client.get(`/repos/${id}/diff`, { params: { path, highlight, ...(mode ? { mode } : {}) } })
export const diffStaged = (id, path, highlight = 'by_word', mode = '') => client.get(`/repos/${id}/diff/staged`, { params: { path, highlight, ...(mode ? { mode } : {}) } })
// R5 U3：每文件 +/- 统计
export const diffStat = (id) => client.get(`/repos/${id}/diff/stat`)
// 3.3.3 DiffRequestChain 多文件浏览 + commit vs parent Diff
export const diffChain = (id, paths, mode = 'unstaged', highlight = 'by_word') =>
  client.post(`/repos/${id}/diff/chain`, { paths, mode, highlight })
export const diffCommit = (id, sha, parent = null, highlight = 'by_word') =>
  client.get(`/repos/${id}/diff/commit/${sha}`, { params: { ...(parent ? { parent } : {}), highlight } })
export const discardFiles = (id, files, confirm = false) => client.post(`/repos/${id}/discard`, { files, confirm })
export const repoLog = (id, page = 1, per_page = 50) => client.get(`/repos/${id}/log`, { params: { page, per_page } })
export const repoHead = (id) => client.get(`/repos/${id}/head`)
export const fileContent = (id, path, ref = 'HEAD') => client.get(`/repos/${id}/file`, { params: { path, ref } })
export const fileRaw = (id, path, ref = 'HEAD') => client.get(`/repos/${id}/file/raw`, { params: { path, ref }, responseType: 'blob' })
export const listRemotes = (id) => client.get(`/repos/${id}/remotes`)
// 3.4.13：fetch 增强（all/prune/refspec）+ 认证重试标记
export const fetchRemote = (id, remote = 'origin', opts = {}) =>
  client.post(`/repos/${id}/fetch`, {
    remote: opts.all ? undefined : remote,
    all: !!opts.all,
    prune: !!opts.prune,
    refspec: opts.refspec || undefined,
    auth_retry: !!opts.auth_retry,
  })
export const pullRemote = (id, remote = 'origin', branch = 'HEAD', strategy = undefined, opts = {}) =>
  client.post(`/repos/${id}/pull`, { remote, branch, strategy, auth_retry: !!opts.auth_retry })
export const pushRemote = (
  id, remote = 'origin', branch = '', force = false, force_with_lease = false, opts = {},
) =>
  client.post(`/repos/${id}/push`, {
    remote, branch, force, force_with_lease,
    auth_retry: !!opts.auth_retry,
    confirm_force: !!opts.confirm_force,
  })
// 3.4.13：Push 预检 / 认证凭证
export const pushPreview = (id, remote = 'origin', branch = '') =>
  client.get(`/repos/${id}/push/preview`, { params: { remote, branch } })
export const storeHttpCredential = (id, remote, username, password) =>
  client.post(`/repos/${id}/auth/http-credential`, { remote, username, password })
export const storeSshPassphrase = (id, key_path, passphrase) =>
  client.post(`/repos/${id}/auth/ssh-passphrase`, { key_path, passphrase })
// 3.4.12：签名配置
export const getSigningConfig = (id) => client.get(`/repos/${id}/signing-config`)

// ---- 3.4.12 提交签名 / Hook 输出（commit 响应含 hooks / message / signed） ----
export const mergeBranch = (id, branch, mode = 'no_ff') => client.post(`/repos/${id}/merge`, { branch, mode })
export const mergeContinue = (id) => client.post(`/repos/${id}/merge/continue`)
export const rebaseSkip = (id) => client.post(`/repos/${id}/rebase/skip`)
export const updateProject = (id) => client.post(`/projects/${id}/update`)
export const mergeAbort = (id) => client.post(`/repos/${id}/merge/abort`)
export const resetRepo = (id, mode, ref = 'HEAD~1') => client.post(`/repos/${id}/reset`, { mode, ref })
export const initRepo = (path) => client.post('/git/init', { path })
export const listStash = (id) => client.get(`/repos/${id}/stash`)
export const clearStash = (id) => client.post(`/repos/${id}/stash/clear`)
export const fileHistory = (id, path, follow = true, limit = 100) =>
  client.get(`/repos/${id}/file/history`, { params: { path, follow: follow ? 1 : 0, limit } })
// 3.4.19：批量 check-ignore 改走 POST（1000 路径会超出 URL 长度；GET 仍保留兼容）
export const checkIgnore = (id, paths) =>
  client.post(`/repos/${id}/gitignore/check`, { paths })
export const createStash = (id, message = '', include_untracked = true, keep_index = false) =>
  client.post(`/repos/${id}/stash`, { message, include_untracked, keep_index })
export const applyStash = (id, stashId, drop = false) => client.post(`/repos/${id}/stash/${stashId}`, { drop })
export const dropStash = (id, stashId) => client.delete(`/repos/${id}/stash/${stashId}`)
export const showStash = (id, stashId) => client.get(`/repos/${id}/stash-show/${stashId}`)
export const cloneRepo = (url, path) => client.post('/repos/clone', { url, path })

// ---- Phase 2 ----
export const lineStage = (id, path, action, ranges) =>
  client.post(`/repos/${id}/diff/lines`, { path, action, ranges })
export const repoGraph = (id, page = 1, per_page = 100) =>
  client.get(`/repos/${id}/graph`, { params: { page, per_page } })
// 3.4.18：持久化 Log 索引状态 / 重建
export const vcslogIndexStatus = (id) => client.get(`/vcslog/${id}/index-status`)
export const vcslogIndexRebuild = (id) => client.post(`/vcslog/${id}/index/rebuild`)

export const repoBlame = (id, path, from, to) =>
  client.get(`/repos/${id}/blame`, { params: { path, from, to } })
// 3.4.17：Revision 四态内容 + 子模块 Diff
export const revisionContent = (id, path, revision = 'worktree') =>
  client.get(`/repos/${id}/revision-content`, { params: { path, revision } })
export const submoduleDiff = (id, path, from = '', to = '') =>
  client.get(`/repos/${id}/submodule-diff`, { params: { path, ...(from ? { from } : {}), ...(to ? { to } : {}) } })
export const listTags = (id) => client.get(`/repos/${id}/tags`)
export const createTag = (id, name, ref = 'HEAD', annotated = false, message = null) =>
  client.post(`/repos/${id}/tags`, { name, ref, annotated, message })
export const deleteTag = (id, name) => client.delete(`/repos/${id}/tags/${name}`)
export const pushTag = (id, name) => client.post(`/repos/${id}/tags/${name}/push`, {}, { timeout: 120000 })
export const getConflict = (id, path) => client.get(`/repos/${id}/conflict`, { params: { path } })
export const resolveConflict = (id, path, body) =>
  client.post(`/repos/${id}/conflict/resolve`, body, { params: { path } })
export const rebaseAbort = (id) => client.post(`/repos/${id}/rebase/abort`)
export const rebaseContinue = (id) => client.post(`/repos/${id}/rebase/continue`)
export const deleteBranch = (id, name, force = false) => client.post(`/repos/${id}/branches/delete`, { name, force })
export const getViewState = (id) => client.get(`/projects/${id}/view-state`)
export const putViewState = (id, state) => client.put(`/projects/${id}/view-state`, state)

// ---- credentials ----
export const getCredentials = () => client.get('/git/credentials')

// ---- T0: 3.1.5 凭证存储管理 ----
export const listStoredCredentials = () => client.get('/git/credentials/stored')
export const storeCredential = (account, username, password) =>
  client.post('/git/credentials/store', { account, username, password })
export const deleteCredential = (account) =>
  client.delete(`/git/credentials/stored/${encodeURIComponent(account)}`)
export const getCredential = (account) =>
  client.get(`/git/credentials/stored/${encodeURIComponent(account)}`)

// ---- Phase 3 ----
export const cherryPick = (id, commits) => client.post(`/repos/${id}/cherry-pick`, { commits }, { timeout: 120000 })
export const cherryPickAbort = (id) => client.post(`/repos/${id}/cherry-pick/abort`)
export const cherryPickContinue = (id) => client.post(`/repos/${id}/cherry-pick/continue`)
export const cherryPickSkip = (id) => client.post(`/repos/${id}/cherry-pick/skip`)
export const revertCommits = (id, commits) => client.post(`/repos/${id}/revert`, { commits })
export const revertAbort = (id) => client.post(`/repos/${id}/revert/abort`)
export const revertContinue = (id) => client.post(`/repos/${id}/revert/continue`)
export const revertSkip = (id) => client.post(`/repos/${id}/revert/skip`)
export const rebaseTodo = (id, upstream) => client.get(`/repos/${id}/rebase/todo`, { params: { upstream } })
export const rebaseInteractive = (id, upstream, entries) =>
  client.post(`/repos/${id}/rebase`, { upstream, entries }, { timeout: 120000 })
// 3.4.14：普通 rebase（自动 stash）与内存内预览
export const rebasePlain = (id, upstream) =>
  client.post(`/repos/${id}/rebase`, { upstream, mode: 'plain', entries: [] }, { timeout: 180000 })
export const rebasePreview = (id, upstream) =>
  client.post(`/repos/${id}/rebase/preview`, { upstream }, { timeout: 60000 })
// 3.4.15：三栏冲突保存 / 校验 / Skip 预览
export const saveConflictContent = (id, path, content) =>
  client.put(`/repos/${id}/conflict/content`, { path, content })
export const validateConflictContent = (id, path, content) =>
  client.post(`/repos/${id}/conflict/validate`, { path, content })
export const operationSkipPreview = (id) => client.get(`/repos/${id}/operation/skip-preview`)
export const listWorktrees = (id) => client.get(`/repos/${id}/worktrees`)
export const createWorktree = (id, path, ref, new_branch = false, branch_name = null) =>
  client.post(`/repos/${id}/worktrees`, { path, ref, new_branch, branch_name }, { timeout: 120000 })
export const deleteWorktree = (id, path, force = false) =>
  client.delete(`/repos/${id}/worktrees`, { params: { path }, data: { force } })
export const lockWorktree = (id, path) => client.post(`/repos/${id}/worktrees/lock`, { path })
export const unlockWorktree = (id, path) => client.post(`/repos/${id}/worktrees/unlock`, { path })
export const listSubmodules = (id) => client.get(`/repos/${id}/submodules`)
export const updateSubmodules = (id) => client.post(`/repos/${id}/submodules/update`, {}, { timeout: 120000 })
export const addSubmodule = (id, url, path) =>
  client.post(`/repos/${id}/submodules`, { url, path }, { timeout: 120000 })
export const addRemote = (id, name, url) => client.post(`/repos/${id}/remotes`, { name, url })
export const patchRemote = (id, name, new_name = null, url = null) =>
  client.patch(`/repos/${id}/remotes/${name}`, { new_name, url })
export const removeRemote = (id, name) => client.delete(`/repos/${id}/remotes/${name}`)
export const deleteRemoteTag = (id, name, remote = 'origin') =>
  client.post(`/repos/${id}/tags/${name}/delete-remote`, { remote }, { timeout: 120000 })
export const getGitignore = (id, target = '') => client.get(`/repos/${id}/gitignore`, { params: { target } })
export const putGitignore = (id, content, target = '') =>
  client.put(`/repos/${id}/gitignore`, { content }, { params: { target } })
export const addGitignoreRules = (id, rules, target = 'root') =>
  client.post(`/repos/${id}/gitignore/add`, { rules, target })
// 3.4.19：Store Dir ignore + 全局 ignore（core.excludesFile）
export const setStoreDirGitignore = (id, enabled = true) =>
  client.post(`/repos/${id}/gitignore/store-dir`, { enabled })
export const getGlobalGitignore = (id) => client.get(`/repos/${id}/gitignore/global`)
export const putGlobalGitignore = (id, content) =>
  client.put(`/repos/${id}/gitignore/global`, { content })
export const getGlobalGitignoreStandalone = () => client.get('/gitignore/global')
export const putGlobalGitignoreStandalone = (content) =>
  client.put('/gitignore/global', { content })
export const searchCommits = (id, q, type = 'message', page = 1, per_page = 50) =>
  client.get(`/repos/${id}/search`, { params: { q, type, page, per_page } })

// VFS（3.2.3）—— 文件树 / 文件内容 / 缓存刷新
export const getVfsTree = (projectId, depth = 1) =>
  client.get(`/vfs/${projectId}/tree`, { params: { depth } })
export const getVfsFile = (projectId, path) =>
  client.get(`/vfs/${projectId}/file`, { params: { path } })
export const vfsFile = getVfsFile  // editor.js alias
export const vfsSaveFile = (projectId, path, content) =>
  client.put(`/vfs/${projectId}/file`, { content }, { params: { path } })

// 文件操作（editor-framework 接线：项目树右键菜单）
export const createFile = (projectId, path, isDir = false) =>
  client.post(`/projects/${projectId}/file`, { path, is_dir: isDir })
// 后端 delete_file 从 JSON body 读取 { path }（非查询参数）
export const deleteFile = (projectId, path) =>
  client.delete(`/projects/${projectId}/file`, { data: { path } })
export const renameFile = (projectId, oldPath, newName) =>
  client.post(`/projects/${projectId}/file/rename`, { old_path: oldPath, new_name: newName })
export const refreshVfs = (projectId, path = null) =>
  client.post(`/vfs/${projectId}/refresh`, {}, { params: path ? { path } : {} })

// 文件索引 / 搜索（3.2.3）
export const getIndexingProgress = (projectId) =>
  client.get('/indexing/progress', { params: { project_id: projectId } })
export const searchFilename = (projectId, q) =>
  client.get('/search/filename', { params: { project_id: projectId, q } })
export const searchContent = (projectId, q) =>
  client.get('/search/content', { params: { project_id: projectId, q } })

// 设置（3.2.3）—— 运行时可改设置（indexing 开关）
export const getSettings = () => client.get('/settings')
export const updateSettings = (settings) => client.put('/settings', settings)

// ---- VcsLog 框架（3.3.4-a）----
// commits 端点返回 commits + refs + VisibleGraph 打印元素（node_elements/edge_elements）
export const vcslogCommits = (projectId, { page = 1, perPage = 100, filter = null } = {}) =>
  client.get(`/vcslog/${projectId}/commits`, {
    params: {
      page,
      per_page: perPage,
      ...(filter ? { filter: JSON.stringify(filter) } : {}),
    },
  })
export const vcslogRefs = (projectId) => client.get(`/vcslog/${projectId}/refs`)
export const vcslogCommitDetail = (projectId, hash) =>
  client.get(`/vcslog/${projectId}/commit/${hash}`)
export const vcslogCommitChanges = (projectId, hash) =>
  client.get(`/vcslog/${projectId}/commit/${hash}/changes`)
// 3.4.2 Git Log 集成：commit GPG 签名状态（D5 决策，异步加载）
// 返回 { status: "Verified"|"Unverified"|"Unknown"|"None", hash }
export const vcslogCommitSignature = (projectId, hash) =>
  client.get(`/vcslog/${projectId}/commit/${hash}/signature`)
// 3.4.2 Git Log 集成：commit 完整 Diff（D8 决策，复用 DiffManager::diff_commit）
// 返回 Vec<DiffResponse>（{ path, binary, left_lines, right_lines }），
// 与既有 /repos/:id/diff/commit/:sha 一致——作为其 alias。
export const vcslogCommitDiff = (projectId, hash, parent = null, highlight = 'by_word') =>
  client.get(`/vcslog/${projectId}/commit/${hash}/diff`, {
    params: { ...(parent ? { parent } : {}), highlight },
  })
export const vcslogContainingBranches = (projectId, hash) =>
  client.get(`/vcslog/${projectId}/containing-branches/${hash}`)
export const vcslogCacheInvalidate = () => client.post('/vcslog/cache/invalidate')

// 设置（3.3.4-a D12）—— vcslog_show_in_editor
export const getGeneralSettings = () => client.get('/settings/general')
export const updateGeneralSettings = (settings) => client.put('/settings/general', settings)

// ---- 3.5.1 GitHub 集成 ----
// 账户：令牌只经后端写入 OS keychain，前端不持久化明文；OAuth 设备码由后端代理。
export const githubAccounts = () => client.get('/github/accounts')
export const githubLoginToken = (server, token, login = null) =>
  client.post('/github/accounts/token', { server, token, login })
export const githubOAuthStart = (server = null) =>
  client.post('/github/accounts/oauth/start', { server })
export const githubOAuthPoll = (server, deviceCode, interval = 5) =>
  client.post('/github/accounts/oauth/poll', { server, device_code: deviceCode, interval })
export const githubLogout = (accountId) =>
  client.delete(`/github/accounts/${encodeURIComponent(accountId)}`)
export const githubSetDefaultAccount = (accountId) =>
  client.post(`/github/accounts/${encodeURIComponent(accountId)}/default`)
export const githubCheckAccount = (accountId) =>
  client.get(`/github/accounts/${encodeURIComponent(accountId)}/check`)
export const githubAccountRateLimit = (accountId) =>
  client.get(`/github/accounts/${encodeURIComponent(accountId)}/rate-limit`)
export const githubDefaultRateLimit = () => client.get('/github/rate-limit')
// 克隆对话框：仓库列表 / 搜索（account_id 为空时用默认账户）
export const githubRepos = ({ page = 1, perPage = 50, search = '', accountId = null } = {}) =>
  client.get('/github/repos', {
    params: {
      page,
      per_page: perPage,
      ...(search ? { search } : {}),
      ...(accountId ? { account_id: accountId } : {}),
    },
  })
// 项目上下文：识别远程仓库与可用账户
export const githubRepoContext = (id) => client.get(`/repos/${id}/github/context`)
export const githubSetProjectAccount = (id, accountId) =>
  client.put(`/repos/${id}/github/account`, { account_id: accountId })
// PR
export const githubPulls = (id, params = {}) =>
  client.get(`/repos/${id}/github/pulls`, { params })
export const githubCreatePull = (id, payload) =>
  client.post(`/repos/${id}/github/pulls`, payload)
export const githubPull = (id, number) => client.get(`/repos/${id}/github/pulls/${number}`)
export const githubSetPullState = (id, number, state) =>
  client.post(`/repos/${id}/github/pulls/${number}/state`, { state })
export const githubMergePull = (id, number, payload = {}) =>
  client.post(`/repos/${id}/github/pulls/${number}/merge`, payload)
export const githubCreateReview = (id, number, payload) =>
  client.post(`/repos/${id}/github/pulls/${number}/reviews`, payload)
export const githubCreatePullComment = (id, number, payload) =>
  client.post(`/repos/${id}/github/pulls/${number}/comments`, payload)
export const githubReplyPullComment = (id, number, commentId, body) =>
  client.post(`/repos/${id}/github/pulls/${number}/comments/${commentId}/replies`, { body })
export const githubResolvePullComment = (id, number, commentId, resolved = true) =>
  client.post(`/repos/${id}/github/pulls/${number}/comments/${commentId}/resolve`, { resolved })
export const githubDeleteBranch = (id, branch) =>
  client.post(`/repos/${id}/github/branches/delete`, { branch })
// Reactions / Pending review / Compare / Suggested Change / Remote / Meta
export const githubPullReactions = (id, number) =>
  client.get(`/repos/${id}/github/pulls/${number}/reactions`)
export const githubTogglePullReaction = (id, number, content) =>
  client.post(`/repos/${id}/github/pulls/${number}/reactions/toggle`, { content })
export const githubToggleCommentReaction = (id, number, commentId, content) =>
  client.post(`/repos/${id}/github/pulls/${number}/comments/${commentId}/reactions/toggle`, { content })
export const githubPendingReview = (id, number) =>
  client.get(`/repos/${id}/github/pulls/${number}/pending-review`)
export const githubDeletePendingReview = (id, number, reviewId) =>
  client.delete(`/repos/${id}/github/pulls/${number}/reviews/${reviewId}`)
export const githubCompare = (id, base, head) =>
  client.get(`/repos/${id}/github/compare`, { params: { base, head } })
export const githubApplySuggestion = (id, number, commentId, blockIndex = 0) =>
  client.post(`/repos/${id}/github/pulls/${number}/comments/${commentId}/apply-suggestion`, {
    block_index: blockIndex,
  })
export const githubSetProjectRemote = (id, name) =>
  client.put(`/repos/${id}/github/remote`, { name })

// ---- remote 级账号绑定（多账户鉴权） ----
export const githubListBindings = (id) =>
  client.get(`/repos/${id}/github/bindings`)
export const githubSetBinding = (id, remote, accountId = null) =>
  client.put(`/repos/${id}/github/bindings`, { remote, account_id: accountId })
export const githubDeleteBinding = (id, remote) =>
  client.delete(`/repos/${id}/github/bindings/${encodeURIComponent(remote)}`)
export const githubResolveAccount = (id, remote = null) =>
  client.get(`/repos/${id}/github/resolve`, { params: { remote } })
export const githubGetSuppress = (id) =>
  client.get(`/repos/${id}/github/suppress`)
export const githubSetSuppress = (id, scope, remote = null) =>
  client.put(`/repos/${id}/github/suppress`, { scope, remote })
export const githubResetSuppress = (id) =>
  client.post(`/repos/${id}/github/suppress/reset`)
export const githubAccountMeta = (accountId) =>
  client.get(`/github/accounts/${encodeURIComponent(accountId)}/meta`)
export const githubValidateActions = (id, path, content = null) =>
  client.post(`/repos/${id}/github/actions/validate`, { path, content })
// Issues
export const githubIssues = (id, params = {}) =>
  client.get(`/repos/${id}/github/issues`, { params })
export const githubIssueDetail = (id, number) =>
  client.get(`/repos/${id}/github/issues/${number}`)
export const githubCreateIssueComment = (id, number, body) =>
  client.post(`/repos/${id}/github/issues/${number}/comments`, { body })
// Share Project / Actions schema
export const githubShareProject = (id, payload) =>
  client.post(`/repos/${id}/github/share`, payload)
export const githubActionsSchema = (id) => client.get(`/repos/${id}/github/actions/schema`)

// ==================== GitLab 集成（3.5.2）====================

// ---- 账户 ----
export const gitlabAccounts = () => client.get('/gitlab/accounts')
export const gitlabLoginToken = (server, token, login = null) =>
  client.post('/gitlab/accounts/token', { server, token, login })
export const gitlabOAuthAuthorize = (server = null) =>
  client.post('/gitlab/accounts/oauth/authorize', { server })
export const gitlabOAuthCallback = (server, code, codeVerifier) =>
  client.post('/gitlab/accounts/oauth/callback', { server, code, code_verifier: codeVerifier })
export const gitlabLogout = (accountId) =>
  client.delete(`/gitlab/accounts/${encodeURIComponent(accountId)}`)
export const gitlabSetDefaultAccount = (accountId) =>
  client.post(`/gitlab/accounts/${encodeURIComponent(accountId)}/default`)
export const gitlabCheckAccount = (accountId) =>
  client.get(`/gitlab/accounts/${encodeURIComponent(accountId)}/check`)
export const gitlabAccountRateLimit = (accountId) =>
  client.get(`/gitlab/accounts/${encodeURIComponent(accountId)}/rate-limit`)
export const gitlabDefaultRateLimit = () => client.get('/gitlab/rate-limit')
export const gitlabServerVersion = () => client.get('/gitlab/version')

// ---- 项目列表（克隆对话框）----
export const gitlabProjects = ({ page = 1, perPage = 20, search = '', membership = true } = {}) =>
  client.get('/gitlab/projects', { params: { page, per_page: perPage, search, membership } })

// ---- 项目上下文 ----
export const gitlabRepoContext = (id) => client.get(`/repos/${id}/gitlab/context`)
export const gitlabSetProjectAccount = (id, accountId) =>
  client.put(`/repos/${id}/gitlab/account`, { account_id: accountId })
export const gitlabSetProjectRemote = (id, name) =>
  client.put(`/repos/${id}/gitlab/remote`, { name })

// ---- Merge Request ----
export const gitlabMrs = (id, params = {}) =>
  client.get(`/repos/${id}/gitlab/mrs`, { params })
export const gitlabCreateMr = (id, payload) =>
  client.post(`/repos/${id}/gitlab/mrs`, payload)
export const gitlabMr = (id, iid) => client.get(`/repos/${id}/gitlab/mrs/${iid}`)
export const gitlabSetMrState = (id, iid, stateEvent) =>
  client.post(`/repos/${id}/gitlab/mrs/${iid}/state`, { state_event: stateEvent })
export const gitlabMergeMr = (id, iid, payload = {}) =>
  client.post(`/repos/${id}/gitlab/mrs/${iid}/merge`, payload)
export const gitlabMrChanges = (id, iid) =>
  client.get(`/repos/${id}/gitlab/mrs/${iid}/changes`)
export const gitlabMrDiscussions = (id, iid) =>
  client.get(`/repos/${id}/gitlab/mrs/${iid}/discussions`)
export const gitlabCreateMrNote = (id, iid, body) =>
  client.post(`/repos/${id}/gitlab/mrs/${iid}/notes`, { body })
export const gitlabResolveDiscussion = (id, iid, discussionId, resolved) =>
  client.post(`/repos/${id}/gitlab/mrs/${iid}/discussions/${discussionId}/resolve`, { resolved })

// ---- Issues ----
export const gitlabIssues = (id, params = {}) =>
  client.get(`/repos/${id}/gitlab/issues`, { params })
export const gitlabIssueDetail = (id, iid) =>
  client.get(`/repos/${id}/gitlab/issues/${iid}`)
export const gitlabCreateIssueNote = (id, iid, body) =>
  client.post(`/repos/${id}/gitlab/issues/${iid}/notes`, { body })

// ---- Branches ----
export const gitlabBranches = (id, { page = 1, perPage = 20 } = {}) =>
  client.get(`/repos/${id}/gitlab/branches`, { params: { page, per_page: perPage } })
export const gitlabDeleteBranch = (id, branch) =>
  client.post(`/repos/${id}/gitlab/branches/delete`, { branch })

// ---- CI Pipelines ----
export const gitlabPipelines = (id, { page = 1, perPage = 20 } = {}) =>
  client.get(`/repos/${id}/gitlab/pipelines`, { params: { page, per_page: perPage } })
export const gitlabPipelineJobs = (id, pipelineId) =>
  client.get(`/repos/${id}/gitlab/pipelines/${pipelineId}/jobs`)

// ---- Snippets ----
export const gitlabCreateSnippet = (id, payload) =>
  client.post(`/repos/${id}/gitlab/snippets`, payload)

// ---- Share Project ----
export const gitlabShareProject = (id, payload) =>
  client.post(`/repos/${id}/gitlab/share`, payload)

// ---- GitLab MR Review（审核/批准/讨论回复/审查者）----
export const gitlabApproveMr = (id, iid) =>
  client.post(`/repos/${id}/gitlab/mrs/${iid}/approve`)
export const gitlabUnapproveMr = (id, iid) =>
  client.post(`/repos/${id}/gitlab/mrs/${iid}/unapprove`)
export const gitlabUpdateMrReviewers = (id, iid, reviewerIds) =>
  client.post(`/repos/${id}/gitlab/mrs/${iid}/reviewers`, { reviewer_ids: reviewerIds })
export const gitlabReplyDiscussion = (id, iid, discussionId, body) =>
  client.post(`/repos/${id}/gitlab/mrs/${iid}/discussions/${discussionId}/reply`, { body })
export const gitlabRefreshToken = (accountId) =>
  client.post(`/gitlab/accounts/${encodeURIComponent(accountId)}/refresh`, {})

