<template>
  <div class="gh-issue-detail" data-testid="github-issue-detail" v-loading="loading">
    <template v-if="issue">
      <header class="gh-issue-head">
        <span class="gh-number">#{{ issue.number }}</span>
        <span class="gh-issue-title" data-testid="github-issue-title">{{ issue.title }}</span>
        <el-tag size="small" :type="issue.state === 'open' ? 'success' : 'info'">
          {{ issue.state === 'open' ? t('github.stateOpen') : t('github.stateClosed') }}
        </el-tag>
        <span class="gh-muted">{{ issue.user?.login }}</span>
      </header>
      <p v-if="issue.body" class="gh-issue-body">{{ issue.body }}</p>
      <el-alert
        v-if="partialErrors.length"
        type="warning"
        :closable="false"
        :title="partialErrors.join('；')"
        class="gh-alert"
      />

      <section class="gh-section">
        <h4>{{ t('github.comments') }}</h4>
        <div v-if="!comments.length" class="gh-empty">{{ t('github.commentsEmpty') }}</div>
        <ul v-else class="gh-comments">
          <li v-for="comment in comments" :key="comment.id">
            <div class="gh-comment-head">
              <span class="gh-comment-author">{{ comment.user?.login }}</span>
              <span class="gh-muted">{{ comment.created_at }}</span>
            </div>
            <div class="gh-comment-body">{{ comment.body }}</div>
          </li>
        </ul>
        <div class="gh-comment-box">
          <el-input v-model="commentBody" type="textarea" :rows="2" :placeholder="t('github.replyPlaceholder')" />
          <el-button size="small" type="primary" :loading="saving" data-testid="github-issue-comment-submit" @click="submitComment">
            {{ t('github.commentSubmit') }}
          </el-button>
        </div>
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
    <div v-else-if="!loading" class="gh-empty">{{ t('github.emptyIssues') }}</div>
  </div>
</template>

<script setup>
import { computed, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { t } from '../../i18n/index.js'
import { handleError } from '../../api'
import { useGithubStore } from '../../stores/github'

const props = defineProps({
  projectId: { type: String, required: true },
  detail: { type: Object, default: null },
  loading: { type: Boolean, default: false },
})
const emit = defineEmits(['refresh'])

const store = useGithubStore()
const commentBody = ref('')
const saving = ref(false)

const issue = computed(() => props.detail?.issue || null)
const comments = computed(() => props.detail?.comments || [])
const timeline = computed(() => props.detail?.timeline || [])
const partialErrors = computed(() => props.detail?.partial_errors || [])

async function submitComment() {
  if (!commentBody.value.trim() || !issue.value) return
  saving.value = true
  try {
    await store.addIssueComment(props.projectId, issue.value.number, commentBody.value.trim())
    commentBody.value = ''
    ElMessage.success(t('github.commentAdded'))
    emit('refresh')
  } catch (e) {
    ElMessage.error(handleError(e, t('github.commentFailed')))
  } finally {
    saving.value = false
  }
}
</script>

<style scoped>
.gh-issue-detail {
  padding: 12px 16px;
  height: 100%;
  overflow: auto;
}
.gh-issue-head {
  display: flex;
  align-items: center;
  gap: 8px;
}
.gh-issue-title {
  font-size: 16px;
  font-weight: 600;
}
.gh-issue-body {
  white-space: pre-wrap;
  margin: 8px 0 16px;
  font-size: 13px;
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
.gh-comments,
.gh-timeline {
  list-style: none;
  margin: 0;
  padding: 0;
  font-size: 12px;
}
.gh-timeline li,
.gh-comment-head {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 2px 0;
}
.gh-comment-body {
  white-space: pre-wrap;
  padding: 4px 0;
}
.gh-comment-box {
  margin-top: 8px;
  display: flex;
  gap: 8px;
  align-items: flex-start;
}
.gh-muted {
  color: var(--el-text-color-secondary);
}
.gh-alert {
  margin-bottom: 12px;
}
</style>