// 3.4.2 / R3 H2：VcsLog 右键动作的单一实现。
//
// 修复前逻辑只存在于 EditorPane（编辑器内 VCS Log），工具窗模式
// （VcsLogToolWindow → VcsLogPanel）没有消费者，右键动作全无反应。
// 现在由 VcsLogPanel 直接调用本 composable，两个宿主共享同一实现。
import { ElMessage, ElMessageBox } from 'element-plus'
import { useRepoStore } from '../stores/repo'
import { t } from '../i18n/index.js'
import { cherryPick, revertCommits, resetRepo, createBranch, reportError } from '../api'

/**
 * @param {() => string} getProjectId 返回当前项目/repo id
 */
export function useVcsLogContextActions(getProjectId) {
  const repo = useRepoStore()

  async function handle(action, hash, hashes = []) {
    const projectId = getProjectId()
    if (!projectId) return
    const list = Array.isArray(hashes) && hashes.length ? hashes : (hash ? [hash] : [])
    if (!list.length && action !== 'create-branch') return
    if (repo.status?.op_in_progress) {
      ElMessage.warning(t('repo.ops.otherInProgress'))
      return
    }
    try {
      if (action === 'copy-sha') {
        await navigator.clipboard.writeText(hash)
        ElMessage.success(t('vcsLog.copiedSha'))
        return
      }
      if (action === 'cherry-pick') {
        if (list.length > 1) {
          try {
            await ElMessageBox.confirm(
              t('repo.cherryPick.multiConfirmMessage', { count: list.length }),
              t('repo.cherryPick.multiConfirmTitle'),
              {
                type: 'warning',
                confirmButtonText: t('repo.cherryPick.confirm'),
                cancelButtonText: t('common.cancel'),
              },
            )
          } catch {
            return
          }
        }
        await repo.doCherryPick(list)
        ElMessage.success(t('repo.cherryPick.doneCount', { count: list.length }))
        return
      }
      if (action === 'revert') {
        await repo.doRevert(list)
        ElMessage.success(t('repo.revert.done'))
        return
      }
      if (action === 'reset') {
        const { value } = await ElMessageBox.prompt(
          t('vcsLog.resetPromptMessage'),
          t('vcsLog.resetPromptTitle'),
          {
            inputValue: hash,
            confirmButtonText: t('common.confirm'),
            cancelButtonText: t('common.cancel'),
          },
        )
        if (!value) return
        await repo.reset('hard', value)
        ElMessage.success(t('vcsLog.resetDone'))
        await repo.loadAll(projectId, true)
        return
      }
      if (action === 'create-branch') {
        const { value } = await ElMessageBox.prompt(
          t('vcsLog.branchPromptMessage'),
          t('vcsLog.branchPromptTitle'),
          {
            inputValue: '',
            confirmButtonText: t('common.create'),
            cancelButtonText: t('common.cancel'),
          },
        )
        if (!value) return
        await createBranch(projectId, value, hash, true)
        ElMessage.success(t('vcsLog.branchCreated', { name: value }))
        await repo.loadAll(projectId, true)
        return
      }
      // compare / show-diff / goto-parent / goto-child：无现成后端接口
      ElMessage.info(t('vcsLog.actionUnavailable'))
    } catch (e) {
      if (e === 'cancel' || e === 'close') return
      reportError(e, t('vcsLog.actionFailed'))
    }
  }

  // 兼容旧调用名（单 hash）
  function handleSingle(action, hash) {
    return handle(action, hash, [])
  }

  return { handle, handleSingle }
}