<template>
  <div class="gh-detail" data-testid="github-pull-detail" v-loading="loading">
    <template v-if="pull">
      <header class="gh-detail-head">
        <div class="gh-title-row">
          <span class="gh-number">{{ t('github.pullNumber', { number: pull.number }) }}</span>
          <span class="gh-title" data-testid="github-pull-title">{{ pull.title }}</span>
          <el-tag v-if="pull.draft" size="small" type="info">{{ t('github.createDraft') }}</el-tag>
          <el-tag size="small" :type="stateType">{{ stateLabel }}</el-tag>
        </div>
        <div class="gh-meta">
          <span v-if="pull.user">{{ pull.user.login }}</span>
          <span>{{ pull.head?.ref }} → {{ pull.base?.ref }}</span>
          <span>{{ t('github.commits', { count: pull.commits || 0 }) }}</span>
          <span>{{ t('github.changedFiles', { count: pull.changed_files || 0 }) }}</span>
          <span class="gh-add">+{{ pull.additions || 0 }}</span>
          <span class="gh-del">-{{ pull.deletions || 0 }}</span>
          <el-button v-if="pull.html_url" link type="primary" size="small" @click="openExternal(pull.html_url)">
            {{ t('github.openOnGithub') }}
          </el-button>
        </div>
        <div class="gh-actions">
          <el-dropdown v-if="canMerge" trigger="click" @command="onMerge">
            <el-button type="success" size="small" data-testid="github-merge">
              {{ t('github.merge') }}
            </el-button>
            <template #dropdown>
              <el-dropdown-menu>
                <el-dropdown-item command="merge">{{ t('github.mergeMethodMerge') }}</el-dropdown-item>
                <el-dropdown-item command="squash">{{ t('github.mergeMethodSquash') }}</el-dropdown-item>
                <el-dropdown-item command="rebase">{{ t('github.mergeMethodRebase') }}</el-dropdown-item>
              </el-dropdown-menu>
            </template>
          </el-dropdown>
          <el-button
            v-if="pull.state === 'open'"
            size="small"
            data-testid="github-close-pull"
            :loading="stateSaving"
            @click="setState('closed')"
          >
            {{ t('github.close') }}
          </el-button>
          <el-button
            v-else-if="pull.state === 'closed'"
            size="small"
            data-testid="github-reopen-pull"
            :loading="stateSaving"
            @click="setState('open')"
          >
            {{ t('github.reopen') }}
          </el-button>
          <el-button size="small" :loading="checkoutLoading" @click="checkoutBranch">
            {{ t('github.checkoutPull') }}
          </el-button>
          <el-button size="small" :loading="worktreeLoading" data-testid="github-open-worktree" @click="openInWorktree">
            {{ t('github.openWorktree') }}
          </el-button>
        </div>
      </header>

      <section class="gh-section">
        <h4>{{ t('github.checks') }}</h4>
        <div v-if="!checks.length" class="gh-empty">{{ t('github.checksEmpty') }}</div>
        <ul v-else class="gh-checks">
          <li v-for="check in checks" :key="check.id" :data-testid="`github-check-${check.summary_state}`">
            <el-tag size="small" :type="checkTagType(check.summary_state)">
              {{ checkLabel(check.summary_state) }}
            </el-tag>
            <span class="gh-check-name">{{ check.name }}</span>
          </li>
        </ul>
      </section>

      <section class="gh-section">
        <h4>{{ t('github.files') }}</h4>
        <div v-if="!files.length" class="gh-empty">{{ t('github.filesEmpty') }}</div>
        <ul v-else class="gh-files">
          <li v-for="file in files" :key="file.filename" class="gh-file">
            <div class="gh-file-row">
              <span class="gh-file-name">{{ file.filename }}</span>
              <span class="gh-add">+{{ file.additions }}</span>
              <span class="gh-del">-{{ file.deletions }}</span>
              <el-button link type="primary" size="small" @click="toggleCommentBox(file.filename)">
                {{ t('github.addComment') }}
              </el-button>
            </div>
            <div v-if="commentPath === file.filename" class="gh-comment-box">
              <el-input v-model.number="commentLine" type="number" min="1" style="width: 120px" />
              <el-input
                v-model="commentBody"
                type="textarea"
                :rows="2"
                :placeholder="t('github.replyPlaceholder')"
              />
              <el-button size="small" type="primary" :loading="commentSaving" @click="submitFileComment">
                {{ t('github.commentSubmit') }}
              </el-button>
            </div>
          </li>
        </ul>
      </section>

      <section class="gh-section">
        <h4>{{ t('github.reviews') }}</h4>
        <div v-if="!reviews.length" class="gh-empty">{{ t('github.reviewsEmpty') }}</div>
        <ul v-else class="gh-reviews">
          <li v-for="review in reviews" :key="review.id">
            <el-tag size="small" :type="reviewTagType(review.state)">{{ review.state }}</el-tag>
            <span>{{ review.user?.login }}</span>
            <span class="gh-muted">{{ review.submitted_at }}</span>
            <div v-if="review.body" class="gh-review-body">{{ review.body }}</div>
          </li>
        </ul>
        <div class="gh-review-form">
          <el-select v-model="reviewEvent" size="small" style="width: 160px">
            <el-option :label="t('github.reviewApprove')" value="APPROVE" />
            <el-option :label="t('github.reviewRequestChanges')" value="REQUEST_CHANGES" />
            <el-option :label="t('github.reviewCommentOnly')" value="COMMENT" />
          </el-select>
          <el-input v-model="reviewBody" type="textarea" :rows="2" :placeholder="t('github.reviewBody')" />
          <el-button size="small" type="primary" :loading="reviewSaving" data-testid="github-review-submit" @click="submitReview">
            {{ t('github.reviewSubmit') }}
          </el-button>
        </div>
      </section>

      <section class="gh-section">
        <h4>{{ t('github.comments') }}</h4>
        <div v-if="!comments.length" class="gh-empty">{{ t('github.commentsEmpty') }}</div>
        <ul v-else class="gh-comments">
          <li v-for="comment in comments" :key="comment.id" :data-testid="`github-comment-${comment.id}`">
            <div class="gh-comment-head">
              <span class="gh-comment-author">{{ comment.user?.login }}</span>
              <span class="gh-file-name">{{ comment.path }}:{{ comment.line || comment.original_line }}</span>
              <el-button link size="small" @click="startReply(comment.id)">{{ t('github.reply') }}</el-button>
              <el-button link size="small" type="primary" @click="resolve(comment.id)">
                {{ t('github.resolve') }}
              </el-button>
            </div>
            <div class="gh-comment-body">{{ comment.body }}</div>
            <div v-if="replyTo === comment.id" class="gh-comment-box">
              <el-input v-model="replyBody" type="textarea" :rows="2" :placeholder="t('github.replyPlaceholder')" />
              <el-button size="small" type="primary" :loading="replySaving" @click="submitReply(comment.id)">
                {{ t('github.reply') }}
              </el-button>
            </div>
          </li>
        </ul>
      </section>

      <section class="gh-section">
        <h4>{{ t('github.timeline') }}</h4>
        <div v-if="!timeline.length" class="gh-empty">{{ t('github.timelineEmpty') }}</div>
        <ul v-else class="gh-timeline">
          <li v-for="(event, index) in timeline" :key="index">
            <span class="gh-muted">{{ event.created_at }}</span>
            <span>{{ event.actor?.login || event.user?.login }}</span>
            <span>{{ event.event }}</span>
          </li>
        </ul>
      </section>
    </template>
    <div v-else-if="!loading" class="gh-empty">{{ t('github.emptyPulls') }}</div>
  </div>
</template>

<script setup>
import { computed, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { t } from '../../i18n/index.js'
import { handleError, createWorktree } from '../../api'
import { useGithubStore } from '../../stores/github'
import { useRepoStore } from '../../stores/repo'

const props = defineProps({
  projectId: { type: String, required: true },
  detail: { type: Object, default: null },
  loading: { type: Boolean, default: false },
})
const emit = defineEmits(['close', 'refresh'])

const store = useGithubStore()
const repo = useRepoStore()

const reviewEvent = ref('COMMENT')
const reviewBody = ref('')
const reviewSaving = ref(false)
const stateSaving = ref(false)
const checkoutLoading = ref(false)
const worktreeLoading = ref(false)
const commentSaving = ref(false)
const replySaving = ref(false)
const commentPath = ref('')
const commentLine = ref(1)
const commentBody = ref('')
const replyTo = ref(null)
const replyBody = ref('')

const pull = computed(() => props.detail?.pull || null)
const files = computed(() => props.detail?.files || [])
const reviews = computed(() => props.detail?.reviews || [])
const comments = computed(() => props.detail?.comments || [])
const checks = computed(() => props.detail?.checks || [])
const timeline = computed(() => props.detail?.timeline || [])
const canMerge = computed(() => pull.value && pull.value.state === 'open' && !pull.value.merged)

const stateType = computed(() => {
  if (!pull.value) return 'info'
  if (pull.value.merged) return 'success'
  return pull.value.state === 'open' ? 'success' : 'info'
})
const stateLabel = computed(() => {
  if (!pull.value) return ''
  if (pull.value.merged) return t('github.merged')
  return pull.value.state === 'open' ? t('github.stateOpen') : t('github.stateClosed')
})

function checkTagType(state) {
  return state === 'success' ? 'success' : state === 'failure' ? 'danger' : 'warning'
}
function checkLabel(state) {
  return state === 'success'
    ? t('github.checkSuccess')
    : state === 'failure'
      ? t('github.checkFailure')
      : t('github.checkPending')
}
function reviewTagType(state) {
  if (state === 'APPROVED') return 'success'
  if (state === 'CHANGES_REQUESTED') return 'danger'
  return 'info'
}
function openExternal(url) {
  window.open(url, '_blank', 'noopener')
}

async function onMerge(method) {
  try {
    await ElMessageBox.confirm(
      t('github.mergeConfirm', { number: pull.value.number }),
      t('github.merge'),
      { type: 'warning' },
    )
  } catch {
    return
  }
  try {
    await store.mergePull(props.projectId, pull.value.number, method)
    ElMessage.success(t('github.mergeSuccess'))
    emit('refresh')
  } catch (e) {
    ElMessage.error(handleError(e, t('github.mergeFailed')))
  }
}

async function setState(next) {
  if (next === 'closed') {
    try {
      await ElMessageBox.confirm(
        t('github.closeConfirm', { number: pull.value.number }),
        t('github.close'),
        { type: 'warning' },
      )
    } catch {
      return
    }
  }
  stateSaving.value = true
  try {
    await store.setPullState(props.projectId, pull.value.number, next)
    ElMessage.success(next === 'closed' ? t('github.closeSuccess') : t('github.reopenSuccess'))
    emit('refresh')
  } catch (e) {
    ElMessage.error(handleError(e, t('github.stateFailed')))
  } finally {
    stateSaving.value = false
  }
}

async function checkoutBranch() {
  checkoutLoading.value = true
  try {
    const branch = pull.value.head?.ref
    await repo.checkout(branch)
    ElMessage.success(t('github.checkoutSuccess', { branch }))
  } catch (e) {
    ElMessage.error(handleError(e, t('github.checkoutFailed')))
  } finally {
    checkoutLoading.value = false
  }
}

async function openInWorktree() {
  const branch = pull.value?.head?.ref
  if (!branch) {
    ElMessage.warning(t('github.branchRequired'))
    return
  }
  let worktreePath = ''
  try {
    const { value } = await ElMessageBox.prompt(
      t('github.worktreePath'),
      t('github.openWorktree'),
      { inputPlaceholder: t('github.worktreePathPlaceholder') },
    )
    worktreePath = String(value || '').trim()
  } catch {
    return
  }
  if (!worktreePath) return
  worktreeLoading.value = true
  try {
    await createWorktree(props.projectId, worktreePath, `origin/${branch}`)
    ElMessage.success(t('github.worktreeCreated', { path: worktreePath }))
  } catch (e) {
    ElMessage.error(handleError(e, t('github.worktreeFailed')))
  } finally {
    worktreeLoading.value = false
  }
}

async function submitReview() {
  reviewSaving.value = true
  try {
    await store.submitReview(props.projectId, pull.value.number, {
      event: reviewEvent.value,
      body: reviewBody.value,
    })
    reviewBody.value = ''
    ElMessage.success(t('github.reviewSuccess'))
    emit('refresh')
  } catch (e) {
    ElMessage.error(handleError(e, t('github.reviewFailed')))
  } finally {
    reviewSaving.value = false
  }
}

function toggleCommentBox(path) {
  commentPath.value = commentPath.value === path ? '' : path
  commentBody.value = ''
}

async function submitFileComment() {
  if (!commentBody.value.trim()) return
  commentSaving.value = true
  try {
    await store.addComment(props.projectId, pull.value.number, {
      body: commentBody.value.trim(),
      path: commentPath.value,
      line: Number(commentLine.value) || 1,
      side: 'RIGHT',
    })
    commentBody.value = ''
    commentPath.value = ''
    ElMessage.success(t('github.commentAdded'))
    emit('refresh')
  } catch (e) {
    ElMessage.error(handleError(e, t('github.commentFailed')))
  } finally {
    commentSaving.value = false
  }
}

function startReply(commentId) {
  replyTo.value = replyTo.value === commentId ? null : commentId
  replyBody.value = ''
}

async function submitReply(commentId) {
  if (!replyBody.value.trim()) return
  replySaving.value = true
  try {
    await store.replyComment(props.projectId, pull.value.number, commentId, replyBody.value.trim())
    replyBody.value = ''
    replyTo.value = null
    ElMessage.success(t('github.commentAdded'))
    emit('refresh')
  } catch (e) {
    ElMessage.error(handleError(e, t('github.commentFailed')))
  } finally {
    replySaving.value = false
  }
}

async function resolve(commentId) {
  try {
    await store.resolveComment(props.projectId, pull.value.number, commentId, true)
    ElMessage.success(t('github.resolved'))
    emit('refresh')
  } catch (e) {
    ElMessage.error(handleError(e, t('github.commentFailed')))
  }
}
</script>

<style scoped>
.gh-detail {
  padding: 12px 16px;
  height: 100%;
  overflow: auto;
}
.gh-title-row {
  display: flex;
  align-items: center;
  gap: 8px;
}
.gh-number {
  color: var(--el-text-color-secondary);
}
.gh-title {
  font-size: 16px;
  font-weight: 600;
}
.gh-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  margin: 8px 0;
  color: var(--el-text-color-secondary);
  font-size: 12px;
}
.gh-actions {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
  margin-bottom: 12px;
}
.gh-section {
  margin-bottom: 16px;
}
.gh-section h4 {
  margin: 0 0 8px;
  font-size: 13px;
}
.gh-empty {
  color: var(--el-text-color-secondary);
  font-size: 12px;
}
.gh-checks,
.gh-files,
.gh-reviews,
.gh-comments,
.gh-timeline {
  list-style: none;
  margin: 0;
  padding: 0;
  font-size: 12px;
}
.gh-checks li,
.gh-reviews li,
.gh-timeline li {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 2px 0;
}
.gh-file {
  padding: 4px 0;
  border-bottom: 1px solid var(--el-border-color-lighter);
}
.gh-file-row {
  display: flex;
  gap: 8px;
  align-items: center;
}
.gh-file-name {
  font-family: monospace;
}
.gh-add {
  color: #2da44e;
}
.gh-del {
  color: #cf222e;
}
.gh-muted {
  color: var(--el-text-color-secondary);
}
.gh-comment-box {
  margin-top: 6px;
  display: flex;
  gap: 8px;
  align-items: flex-start;
}
.gh-review-form {
  margin-top: 8px;
  display: flex;
  gap: 8px;
  align-items: flex-start;
}
.gh-comment-head {
  display: flex;
  gap: 8px;
  align-items: center;
}
.gh-comment-body,
.gh-review-body {
  white-space: pre-wrap;
  padding: 4px 0;
}
</style>