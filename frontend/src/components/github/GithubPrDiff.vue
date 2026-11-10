<template>
  <div class="gh-pr-diff" data-testid="github-pr-diff">
    <div v-if="!files.length" class="gh-empty">{{ t('github.filesEmpty') }}</div>
    <div v-for="file in files" :key="file.filename" class="gh-file-block">
      <div class="gh-file-head">
        <span class="gh-file-name">{{ file.filename }}</span>
        <span class="gh-add">+{{ file.additions }}</span>
        <span class="gh-del">-{{ file.deletions }}</span>
      </div>
      <div v-if="!file.patch" class="gh-empty">{{ t('github.diffUnavailable') }}</div>
      <div v-else class="gh-diff-lines">
        <div
          v-for="(line, index) in parsePatch(file.patch)"
          :key="index"
          class="gh-diff-line"
          :class="`gh-diff-${line.type}`"
        >
          <span class="gh-diff-no">{{ line.new ?? '' }}</span>
          <span class="gh-diff-text">{{ line.text }}</span>
          <button
            v-if="line.new"
            class="gh-diff-comment-btn"
            :title="t('github.addComment')"
            @click="startAddComment(file.filename, line.new)"
          >
            +
          </button>
        </div>
        <div
          v-for="thread in threadsForFile(file.filename)"
          :key="thread.key"
          class="gh-thread"
          :data-testid="`github-diff-thread-${thread.anchor}`"
          :style="{ marginLeft: '48px' }"
        >
          <div v-for="comment in thread.comments" :key="comment.id" class="gh-thread-comment">
            <div class="gh-thread-head">
              <span class="gh-comment-author">{{ comment.user?.login }}</span>
              <span class="gh-file-name">{{ file.filename }}:{{ comment.line || comment.original_line }}</span>
              <el-tag
                v-if="threadOf(comment)"
                size="small"
                :type="threadOf(comment).is_resolved ? 'success' : 'warning'"
              >
                {{ threadOf(comment).is_resolved ? t('github.resolved') : t('github.unresolved') }}
              </el-tag>
              <el-button link size="small" @click="startReply(comment.id)">{{ t('github.reply') }}</el-button>
              <el-button
                v-if="threadOf(comment)"
                link
                size="small"
                type="primary"
                @click="toggleThread(comment)"
              >
                {{ threadOf(comment).is_resolved ? t('github.unresolve') : t('github.resolve') }}
              </el-button>
              <el-button
                v-if="suggestionCount(comment.body) > 0"
                link
                size="small"
                type="success"
                data-testid="github-apply-suggestion"
                @click="applySuggestion(comment.id)"
              >
                {{ t('github.applySuggestion') }}
              </el-button>
              <span
                v-for="group in commentReactions(comment.id)"
                :key="group.content"
                class="gh-reaction-chip"
                :class="{ active: group.viewer_has_reacted }"
                @click="toggleReaction(comment.id, group.content)"
              >
                {{ emoji(group.content) }} {{ group.count }}
              </span>
            </div>
            <div class="gh-thread-body">{{ comment.body }}</div>
            <div v-if="replyTo === comment.id" class="gh-thread-box">
              <el-input v-model="replyBody" type="textarea" :rows="2" :placeholder="t('github.replyPlaceholder')" />
              <el-button size="small" type="primary" :loading="replySaving" @click="submitReply(comment.id)">
                {{ t('github.reply') }}
              </el-button>
            </div>
          </div>
        </div>
        <div v-if="pendingLine && pendingLine.path === file.filename" class="gh-thread-box">
          <el-input v-model="commentBody" type="textarea" :rows="2" :placeholder="t('github.replyPlaceholder')" />
          <el-button size="small" type="primary" :loading="commentSaving" @click="submitComment">
            {{ t('github.commentSubmit') }}
          </el-button>
          <el-button size="small" text @click="pendingLine = null">{{ t('common.cancel') }}</el-button>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { t } from '../../i18n/index.js'
import { handleError } from '../../api'
import { useGithubStore } from '../../stores/github'

const props = defineProps({
  projectId: { type: String, required: true },
  pull: { type: Object, default: null },
  files: { type: Array, default: () => [] },
  comments: { type: Array, default: () => [] },
  threads: { type: Array, default: () => [] },
  reactions: { type: Object, default: () => ({}) },
})
const emit = defineEmits(['refresh'])

const store = useGithubStore()
const commentBody = ref('')
const commentSaving = ref(false)
const pendingLine = ref(null)
const replyTo = ref(null)
const replyBody = ref('')
const replySaving = ref(false)

/** 解析 unified diff 的 hunk 行，返回带新/旧行号的展示行。 */
function parsePatch(patch) {
  const result = []
  if (!patch) return result
  let newLine = 0
  let oldLine = 0
  for (const raw of patch.split('\n')) {
    if (raw.startsWith('+++') || raw.startsWith('---')) continue
    if (raw.startsWith('@@')) {
      const match = raw.match(/\+(\d+)(?:,\d+)?/)
      if (match) newLine = Number(match[1])
      const oldMatch = raw.match(/-(\d+)(?:,\d+)?/)
      if (oldMatch) oldLine = Number(oldMatch[1])
      result.push({ type: 'hunk', text: raw })
      continue
    }
    if (raw.startsWith('+')) {
      newLine += 1
      result.push({ type: 'add', text: raw, new: newLine })
    } else if (raw.startsWith('-')) {
      oldLine += 1
      result.push({ type: 'del', text: raw, old: oldLine })
    } else if (raw.startsWith(' ')) {
      newLine += 1
      oldLine += 1
      result.push({ type: 'ctx', text: raw, new: newLine, old: oldLine })
    } else if (raw.length) {
      result.push({ type: 'ctx', text: raw })
    }
  }
  return result
}

const commentsByFile = computed(() => {
  const map = new Map()
  for (const comment of props.comments) {
    const path = comment.path || ''
    if (!map.has(path)) map.set(path, [])
    map.get(path).push(comment)
  }
  return map
})

/** 把同一文件的评论按行号聚成线程（顶层评论 + 其回复）。 */
function threadsForFile(path) {
  const comments = commentsByFile.value.get(path) || []
  const topLevel = comments.filter((comment) => !comment.in_reply_to_id)
  const groups = topLevel.map((comment) => {
    const replies = comments.filter((item) => item.in_reply_to_id === comment.id)
    const line = comment.line || comment.original_line || 0
    return {
      key: `${path}:${line}:${comment.id}`,
      anchor: line || comment.path,
      comments: [comment, ...replies],
    }
  })
  // 只有回复、没有顶层评论的异常数据也展示出来，避免静默丢失。
  const orphanReplies = comments.filter(
    (comment) =>
      comment.in_reply_to_id &&
      !comments.some((parent) => parent.id === comment.in_reply_to_id),
  )
  if (orphanReplies.length) {
    groups.push({
      key: `${path}:orphan`,
      anchor: orphanReplies[0].line || path,
      comments: orphanReplies,
    })
  }
  return groups
}

function threadOf(comment) {
  return (props.threads || []).find((thread) =>
    (thread.comment_ids || []).includes(comment.id),
  ) || null
}

function startAddComment(path, line) {
  pendingLine.value = { path, line }
  commentBody.value = ''
}

async function submitComment() {
  if (!commentBody.value.trim()) return
  commentSaving.value = true
  try {
    await store.addComment(props.projectId, props.pull.number, {
      body: commentBody.value.trim(),
      path: pendingLine.value.path,
      line: pendingLine.value.line,
      side: 'RIGHT',
      commit_id: props.pull.head?.sha || null,
    })
    commentBody.value = ''
    pendingLine.value = null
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
    await store.replyComment(props.projectId, props.pull.number, commentId, replyBody.value.trim())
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

async function toggleThread(comment) {
  const thread = threadOf(comment)
  if (!thread) return
  try {
    await store.resolveComment(props.projectId, props.pull.number, comment.id, !thread.is_resolved)
    ElMessage.success(thread.is_resolved ? t('github.unresolved') : t('github.resolved'))
    emit('refresh')
  } catch (e) {
    ElMessage.error(handleError(e, t('github.commentFailed')))
  }
}

const REACTION_EMOJI = {
  '+1': '👍',
  '-1': '👎',
  laugh: '😄',
  hooray: '🎉',
  confused: '😕',
  heart: '❤️',
  rocket: '🚀',
  eyes: '👀',
}
function emoji(content) {
  return REACTION_EMOJI[content] || content
}

function commentReactions(commentId) {
  return (props.reactions && props.reactions[commentId]) || []
}

async function toggleReaction(commentId, content) {
  try {
    await store.toggleCommentReaction(props.projectId, props.pull.number, commentId, content)
    emit('refresh')
  } catch (e) {
    ElMessage.error(handleError(e, t('github.reactionFailed')))
  }
}

/** 评论中的 suggestion 代码块数量。 */
function suggestionCount(body) {
  return (String(body || '').match(/```suggestion/g) || []).length
}

async function applySuggestion(commentId) {
  try {
    await ElMessageBox.confirm(
      t('github.applySuggestionConfirm'),
      t('github.applySuggestion'),
      { type: 'warning' },
    )
  } catch {
    return
  }
  try {
    const result = await store.applySuggestion(props.projectId, props.pull.number, commentId, 0)
    ElMessage.success(
      t('github.applySuggestionDone', { path: result.path, lines: result.applied_lines }),
    )
    emit('refresh')
  } catch (e) {
    ElMessage.error(handleError(e, t('github.applySuggestionFailed')))
  }
}
</script>

<style scoped>
.gh-pr-diff {
  font-size: 12px;
}
.gh-file-block {
  margin-bottom: 12px;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 4px;
  overflow: hidden;
}
.gh-file-head {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 4px 8px;
  background: var(--el-fill-color-light);
  font-family: monospace;
}
.gh-diff-lines {
  max-height: 360px;
  overflow: auto;
  font-family: monospace;
}
.gh-diff-line {
  display: flex;
  gap: 8px;
  white-space: pre;
  line-height: 1.55;
  padding: 0 8px;
}
.gh-diff-add {
  background: rgba(46, 160, 67, 0.15);
}
.gh-diff-del {
  background: rgba(248, 81, 73, 0.15);
}
.gh-diff-hunk {
  background: var(--el-fill-color);
  color: var(--el-text-color-secondary);
}
.gh-diff-no {
  width: 36px;
  text-align: right;
  color: var(--el-text-color-secondary);
  flex: none;
}
.gh-diff-text {
  flex: 1;
}
.gh-diff-comment-btn {
  border: none;
  background: transparent;
  color: var(--el-color-primary);
  cursor: pointer;
  opacity: 0.4;
}
.gh-diff-line:hover .gh-diff-comment-btn {
  opacity: 1;
}
.gh-thread {
  padding: 4px 8px;
  border-left: 2px solid var(--el-color-primary);
  margin: 4px 0;
}
.gh-thread-comment {
  margin-bottom: 4px;
}
.gh-thread-head {
  display: flex;
  gap: 8px;
  align-items: center;
  flex-wrap: wrap;
}
.gh-thread-body {
  white-space: pre-wrap;
}
.gh-thread-box {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  margin-top: 4px;
}
.gh-add {
  color: #2da44e;
}
.gh-del {
  color: #cf222e;
}
.gh-comment-author {
  font-weight: 600;
}
.gh-file-name {
  font-family: monospace;
}
.gh-empty {
  color: var(--el-text-color-secondary);
  padding: 8px;
}
.gh-reaction-chip {
  font-size: 11px;
  padding: 0 6px;
  border: 1px solid var(--el-border-color);
  border-radius: 10px;
  cursor: pointer;
  user-select: none;
}
.gh-reaction-chip.active {
  border-color: var(--el-color-primary);
  color: var(--el-color-primary);
}
</style>