import client, { handleError } from './client'

// ---- projects ----
export const listProjects = () => client.get('/projects')
export const openProject = (path) => client.post('/projects', { path })
export const getProject = (id) => client.get(`/projects/${id}`)
export const closeProject = (id) => client.delete(`/projects/${id}`)

// ---- error helpers ----
export { handleError }

// ---- fs ----
export const browseDir = (path, files = false) => client.get('/fs/browse', { params: { path, files: files ? '1' : '0' } })
export const listDrives = () => client.get('/fs/drives')
export const canonicalPath = (path) => client.get('/fs/canonical', { params: { path } })

// ---- repos ----
export const repoStatus = (id, force = false) => client.get(`/repos/${id}/status`, { params: force ? { force: 'true' } : {} })
export const listBranches = (id) => client.get(`/repos/${id}/branches`)
export const currentBranch = (id) => client.get(`/repos/${id}/branches/current`)
export const checkoutBranch = (id, branch, strategy = 'smart', on_conflict = 'keep_stashed') =>
  client.post(`/repos/${id}/branches/checkout`, { branch, strategy, on_conflict })
export const createBranch = (id, name, start_point = null, checkout = false) =>
  client.post(`/repos/${id}/branches`, { name, start_point, checkout })
export const stageFiles = (id, files) => client.post(`/repos/${id}/stage`, { files })
export const unstageFiles = (id, files) => client.post(`/repos/${id}/unstage`, { files })
export const commit = (id, message, description = '') => client.post(`/repos/${id}/commit`, { message, description })
export const diffUnstaged = (id, path) => client.get(`/repos/${id}/diff`, { params: { path } })
export const diffStaged = (id, path) => client.get(`/repos/${id}/diff/staged`, { params: { path } })
export const discardFiles = (id, files, confirm = false) => client.post(`/repos/${id}/discard`, { files, confirm })
export const repoLog = (id, page = 1, per_page = 50) => client.get(`/repos/${id}/log`, { params: { page, per_page } })
export const repoHead = (id) => client.get(`/repos/${id}/head`)
export const fileContent = (id, path, ref = 'HEAD') => client.get(`/repos/${id}/file`, { params: { path, ref } })
export const listRemotes = (id) => client.get(`/repos/${id}/remotes`)
export const fetchRemote = (id, remote = 'origin') => client.post(`/repos/${id}/fetch`, { remote })
export const pullRemote = (id, remote = 'origin', branch = 'HEAD', strategy = undefined) =>
  client.post(`/repos/${id}/pull`, { remote, branch, strategy })
export const pushRemote = (id, remote = 'origin', branch = '', force = false, force_with_lease = false) =>
  client.post(`/repos/${id}/push`, { remote, branch, force, force_with_lease })
export const mergeBranch = (id, branch, mode = 'no_ff') => client.post(`/repos/${id}/merge`, { branch, mode })
export const mergeAbort = (id) => client.post(`/repos/${id}/merge/abort`)
export const resetRepo = (id, mode, ref = 'HEAD~1') => client.post(`/repos/${id}/reset`, { mode, ref })
export const initRepo = (path) => client.post('/git/init', { path })
export const listStash = (id) => client.get(`/repos/${id}/stash`)
export const createStash = (id, message = '', include_untracked = true) =>
  client.post(`/repos/${id}/stash`, { message, include_untracked })
export const applyStash = (id, stashId, drop = false) => client.post(`/repos/${id}/stash/${stashId}`, { drop })
export const dropStash = (id, stashId) => client.delete(`/repos/${id}/stash/${stashId}`)
export const showStash = (id, stashId) => client.get(`/repos/${id}/stash-show/${stashId}`)
export const cloneRepo = (url, path) => client.post('/repos/clone', { url, path })

// ---- Phase 2 ----
export const lineStage = (id, path, action, ranges) =>
  client.post(`/repos/${id}/diff/lines`, { path, action, ranges })
export const repoGraph = (id, page = 1, per_page = 100) =>
  client.get(`/repos/${id}/graph`, { params: { page, per_page } })
export const repoBlame = (id, path, from, to) =>
  client.get(`/repos/${id}/blame`, { params: { path, from, to } })
export const listTags = (id) => client.get(`/repos/${id}/tags`)
export const createTag = (id, name, ref = 'HEAD') => client.post(`/repos/${id}/tags`, { name, ref })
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
