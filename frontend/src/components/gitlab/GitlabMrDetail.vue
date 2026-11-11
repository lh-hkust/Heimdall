<template>
  <div class="gl-mr-detail" data-testid="gitlab-mr-detail">
    <div class="gl-mr-head">
      <span class="gl-mr-iid">!{{ detail.mr.iid }}</span>
      <span class="gl-mr-title">{{ detail.mr.title }}</span>
      <el-tag size="small" :type="stateTagType(detail.mr.state)">{{ detail.mr.state }}</el-tag>
      <el-button size="small" link @click="$emit('close')">{{ t('gitlab.close') }} ✕</el-button>
    </div>
    <div class="gl-mr-meta">
      <span>{{ t('gitlab.sourceBranch') }}: {{ detail.mr.source_branch }}</span>
      <span>→</span>
      <span>{{ t('gitlab.targetBranch') }}: {{ detail.mr.target_branch }}</span>
      <span v-if="detail.mr.author"> {{ detail.mr.author.display_name?.() || detail.mr.author.username }}</span>
      <el-tag v-if="detail.mr.detailed_merge_status" size="small" :type="mergeStatusType(detail.mr.detailed_merge_status)">
        {{ detail.mr.detailed_merge_status }}
      </el-tag>
    </div>
    <div v-if="detail.mr.description" class="gl-mr-desc">{{ detail.mr.description }}</div>

    <!-- 变更文件 -->
    <div class="gl-mr-section" data-testid="gitlab-mr-changes">
      <div class="gl-mr-section-title">{{ t('gitlab.changes') }}（{{ detail.changes?.length || 0 }}）</div>
      <el-table v-if="detail.changes?.length" :data="detail.changes" size="small" max-height="300">
        <el-table-column prop="new_path" :label="t('gitlab.filePath')" min-width="200" />
        <el-table-column prop="diff" label="Diff" show-overflow-tooltip />
      </el-table>
    </div>

    <!-- 讨论/评论 -->
    <div class="gl-mr-section" data-testid="gitlab-mr-discussions">
      <div class="gl-mr-section-title">{{ t('gitlab.discussions') }}</div>
      <div v-for="d in detail.discussions" :key="d.id" class="gl-discussion">
        <div v-for="note in d.notes" :key="note.id" class="gl-note">
          <div class="gl-note-head">
            <strong>{{ note.author?.username || '?' }}</strong>
            <el-tag v-if="note.resolvable" size="small" :type="note.resolved ? 'success' : 'warning'">
              {{ note.resolved ? t('gitlab.resolved') : t('gitlab.unresolved') }}
            </el-tag>
            <el-button
              v-if="note.resolvable && !note.resolved"
              size="small"
              link
              @click="resolve(d.id, true)"
            >
{{ t('gitlab.resolve') }}
</el-button>
            <el-button
              v-if="note.resolvable && note.resolved"
              size="small"
              link
              @click="resolve(d.id, false)"
            >
{{ t('gitlab.unresolve') }}
</el-button>
          </div>
          <div class="gl-note-body">{{ note.body }}</div>
        </div>
      </div>
    </div>

    <!-- CI 流水线状态（P0-2 修复：展示 head_pipeline） -->
    <div v-if="detail.mr.head_pipeline" class="gl-mr-section" data-testid="gitlab-mr-pipeline">
      <div class="gl-mr-section-title">{{ t('gitlab.pipelines') }}</div>
      <el-tag size="small" :type="pipelineTagType(detail.mr.head_pipeline.status)">
        {{ detail.mr.head_pipeline.status }}
      </el-tag>
      <span v-if="detail.mr.head_pipeline.ref_name" class="gl-pipeline-ref">
        {{ detail.mr.head_pipeline.ref_name }}
      </span>
      <el-button v-if="detail.mr.head_pipeline.web_url" size="small" link @click="openPipelineUrl">
        {{ t('gitlab.openInBrowser') }}
      </el-button>
    </div>

    <!-- 新评论 -->
    <div class="gl-mr-section" data-testid="gitlab-mr-new-note">
      <el-input v-model="noteBody" type="textarea" :rows="2" :placeholder="t('gitlab.notePlaceholder')" />
      <el-button size="small" type="primary" :loading="noteLoading" @click="postNote" data-testid="gitlab-mr-post-note">
        {{ t('gitlab.postNote') }}
      </el-button>
    </div>

    <!-- 操作 -->
    <div class="gl-mr-actions" data-testid="gitlab-mr-actions">
      <el-button v-if="detail.mr.state === 'opened'" size="small" type="success" @click="merge" data-testid="gitlab-mr-merge">
        {{ t('gitlab.merge') }}
      </el-button>
      <el-button v-if="detail.mr.state === 'opened'" size="small" @click="approve" data-testid="gitlab-mr-approve">
        {{ t('gitlab.approve') }}
      </el-button>
      <el-button v-if="detail.mr.state === 'opened'" size="small" @click="unapprove" data-testid="gitlab-mr-unapprove">
        {{ t('gitlab.unapprove') }}
      </el-button>
      <el-button v-if="detail.mr.state === 'opened'" size="small" @click="closeMr" data-testid="gitlab-mr-close">
        {{ t('gitlab.closeMr') }}
      </el-button>
      <el-button v-if="detail.mr.state === 'closed'" size="small" @click="reopen" data-testid="gitlab-mr-reopen">
        {{ t('gitlab.reopen') }}
      </el-button>
    </div>

    <!-- 审查人管理（P1-4 接线） -->
    <div class="gl-mr-section" data-testid="gitlab-mr-reviewers">
      <div class="gl-mr-section-title">{{ t('gitlab.mrReviewers') }}</div>
      <span v-for="r in (detail.mr.reviewers || [])" :key="r.id" class="gl-reviewer-tag">
        <el-tag size="small" closable @close="removeReviewer(r.id)">{{ r.username }}</el-tag>
      </span>
      <el-input v-model="newReviewerId" size="small" style="width: 120px" :placeholder="t('gitlab.mrReviewersPlaceholder')" />
      <el-button size="small" @click="addReviewer" data-testid="gitlab-mr-add-reviewer">{{ t('gitlab.addReviewer') }}</el-button>
    </div>

    <!-- 讨论回复输入框 -->
    <div class="gl-mr-section" data-testid="gitlab-mr-reply">
      <el-select v-model="replyDiscussionId" size="small" style="width: 200px" :placeholder="t('gitlab.selectDiscussion')">
        <el-option v-for="d in (detail.discussions || []).filter(d => !d.individual_note)" :key="d.id" :label="d.notes[0]?.body?.slice(0, 30) || d.id" :value="d.id" />
      </el-select>
      <el-input v-model="replyBody" type="textarea" :rows="2" :placeholder="t('gitlab.replyPlaceholder')" />
      <el-button size="small" type="primary" :loading="replyLoading" @click="postReply" data-testid="gitlab-mr-post-reply">
        {{ t('gitlab.reply') }}
      </el-button>
    </div>
  </div>
</template>

<script setup>
import { ref, computed } from 'vue'
import { t } from '../../i18n/index.js'
import { useGitlabStore } from '../../stores/gitlab'

const props = defineProps({
  projectId: { type: String, required: true },
})
defineEmits(['close'])

const store = useGitlabStore()

const detail = computed(() => store.detail || { mr: {}, changes: [], discussions: [] })
const noteBody = ref('')
const noteLoading = ref(false)
const replyBody = ref('')
const replyDiscussionId = ref('')
const replyLoading = ref(false)

function stateTagType(state) {
  if (state === 'merged') return 'success'
  if (state === 'closed') return 'info'
  return 'warning'
}

function pipelineTagType(status) {
  if (status === 'success') return 'success'
  if (status === 'failed') return 'danger'
  if (status === 'running' || status === 'pending') return 'warning'
  return 'info'
}

function openPipelineUrl() {
  if (detail.value.mr?.head_pipeline?.web_url) {
    window.open(detail.value.mr.head_pipeline.web_url, '_blank')
  }
}

function mergeStatusType(status) {
  if (status === 'mergeable') return 'success'
  if (status === 'conflict') return 'danger'
  return 'warning'
}

async function postNote() {
  if (!noteBody.value.trim()) return
  noteLoading.value = true
  try {
    await store.createNote(props.projectId, detail.value.mr.iid, noteBody.value.trim())
    noteBody.value = ''
    await store.loadMr(props.projectId, detail.value.mr.iid)
  } catch (err) {
    // ignore
  } finally {
    noteLoading.value = false
  }
}

async function resolve(discussionId, resolved) {
  try {
    await store.resolveDiscussion(props.projectId, detail.value.mr.iid, discussionId, resolved)
  } catch (err) {
    // ignore
  }
}

async function merge() {
  try {
    await store.mergeMr(props.projectId, detail.value.mr.iid)
  } catch (err) {
    // ignore
  }
}

async function approve() {
  try {
    await store.approveMr(props.projectId, detail.value.mr.iid)
  } catch (err) {
    // ignore
  }
}

async function unapprove() {
  try {
    await store.unapproveMr(props.projectId, detail.value.mr.iid)
  } catch (err) {
    // ignore
  }
}

const newReviewerId = ref('')

async function addReviewer() {
  if (!newReviewerId.value.trim()) return
  const currentIds = (detail.value.mr.reviewers || []).map((r) => r.id)
  const newId = parseInt(newReviewerId.value)
  if (!isNaN(newId)) {
    currentIds.push(newId)
    try {
      await store.updateReviewers(props.projectId, detail.value.mr.iid, currentIds)
    } catch (err) { /* ignore */ }
    newReviewerId.value = ''
  }
}

async function removeReviewer(userId) {
  const currentIds = (detail.value.mr.reviewers || []).map((r) => r.id).filter((id) => id !== userId)
  try {
    await store.updateReviewers(props.projectId, detail.value.mr.iid, currentIds)
  } catch (err) { /* ignore */ }
}

async function postReply() {
  if (!replyBody.value.trim() || !replyDiscussionId.value) return
  replyLoading.value = true
  try {
    await store.replyDiscussion(props.projectId, detail.value.mr.iid, replyDiscussionId.value, replyBody.value.trim())
    replyBody.value = ''
    replyDiscussionId.value = ''
  } catch (err) {
    // ignore
  } finally {
    replyLoading.value = false
  }
}

async function closeMr() {
  try {
    await store.setMrState(props.projectId, detail.value.mr.iid, 'close')
  } catch (err) {
    // ignore
  }
}

async function reopen() {
  try {
    await store.setMrState(props.projectId, detail.value.mr.iid, 'reopen')
  } catch (err) {
    // ignore
  }
}
</script>

<style scoped>
.gl-mr-detail {
  border-top: 1px solid var(--el-border-color-lighter);
  padding-top: 12px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.gl-mr-head {
  display: flex;
  align-items: center;
  gap: 8px;
}
.gl-mr-iid {
  font-weight: 700;
  color: var(--el-color-primary);
}
.gl-mr-title {
  font-weight: 600;
  flex: 1;
}
.gl-mr-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.gl-mr-desc {
  background: var(--el-fill-color-light);
  padding: 8px;
  border-radius: 4px;
  font-size: 13px;
  white-space: pre-wrap;
}
.gl-mr-section {
  border-top: 1px solid var(--el-border-color-lighter);
  padding-top: 8px;
}
.gl-mr-section-title {
  font-weight: 600;
  font-size: 13px;
  margin-bottom: 4px;
}
.gl-discussion {
  margin-bottom: 8px;
}
.gl-note {
  padding: 4px 8px;
  border-left: 2px solid var(--el-border-color);
}
.gl-note-head {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
}
.gl-note-body {
  font-size: 13px;
  margin-top: 2px;
}
.gl-mr-actions {
  display: flex;
  gap: 8px;
}
</style>
