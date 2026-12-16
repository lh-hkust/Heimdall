<template>
  <div v-if="store.activeCourse" class="trainer-panel" data-testid="trainer-panel">
    <!-- 顶部：课程标题 + 进度条 -->
    <div class="trainer-header">
      <div class="trainer-title-row">
        <h3 class="trainer-course-title">{{ store.activeCourse.title }}</h3>
        <button
          class="trainer-close-btn"
          data-testid="trainer-close-btn"
          @click="onCloseBtn"
        >
          ✕
        </button>
      </div>
      <div class="trainer-progress-bar">
        <div
          class="trainer-progress-fill"
          :style="{ width: progressPercent + '%' }"
          data-testid="trainer-progress-fill"
        ></div>
      </div>
      <div class="trainer-progress-text">
        步骤 {{ store.activeStep + 1 }} / {{ store.totalSteps }}
      </div>
    </div>

    <!-- 中间：当前步骤内容 -->
    <div class="trainer-step-content" data-testid="trainer-step-content">
      <TrainerStepView
        v-if="currentStepData"
        :step="currentStepData"
        :step-index="store.activeStep"
      />
    </div>

    <!-- 底部：导航按钮 -->
    <div class="trainer-nav">
      <button
        class="trainer-btn-secondary"
        data-testid="trainer-prev-btn"
        :disabled="store.activeStep <= 0"
        @click="store.prevStep()"
      >
        上一步
      </button>
      <button
        v-if="!store.isLastStep"
        class="trainer-btn-primary"
        data-testid="trainer-next-btn"
        @click="store.nextStep()"
      >
        下一步
      </button>
      <button
        v-else
        class="trainer-btn-primary"
        data-testid="trainer-complete-btn"
        @click="onComplete"
      >
        完成课程
      </button>
    </div>

    <!-- 帮助链接 -->
    <div class="trainer-help">
      <a
        :href="store.activeCourse.help_link"
        target="_blank"
        rel="noopener noreferrer"
        class="trainer-help-link"
      >
        查看官方文档 ↗
      </a>
    </div>
  </div>

  <!-- 课程选择列表 -->
  <div v-else class="trainer-course-list" data-testid="trainer-course-list">
    <div class="trainer-list-header">
      <h3 class="trainer-list-title">Git 交互式教程</h3>
      <button
        class="trainer-close-btn"
        data-testid="trainer-close-btn"
        @click="$emit('close')"
      >
        ✕
      </button>
    </div>
    <div class="trainer-git-status" v-if="store.gitAvailable !== null">
      <span :class="['trainer-git-dot', store.gitAvailable ? 'ok' : 'fail']"></span>
      Git: {{ store.gitAvailable ? '可用' : '未检测到' }}
    </div>
    <div class="trainer-courses">
      <div
        v-for="course in store.courses"
        :key="course.id"
        class="trainer-course-card"
        :class="{ completed: isCompleted(course.id) }"
        data-testid="trainer-course-card"
        @click="onSelectCourse(course.id)"
      >
        <div class="trainer-course-card-header">
          <span class="trainer-course-name">{{ course.title }}</span>
          <span v-if="isCompleted(course.id)" class="trainer-check">✓</span>
        </div>
        <p class="trainer-course-desc">{{ course.description }}</p>
        <div class="trainer-course-meta">
          <span class="trainer-step-count">{{ course.steps.length }} 步</span>
          <span v-if="courseProgress(course.id)" class="trainer-course-progress-text">
            进度: {{ courseProgress(course.id).current_step }} / {{ courseProgress(course.id).total_steps }}
          </span>
        </div>
      </div>
    </div>
    <div class="trainer-reset-all">
      <button
        class="trainer-btn-text"
        data-testid="trainer-reset-all-btn"
        @click="onResetAll"
      >
        重置所有进度
      </button>
    </div>
  </div>
</template>

<script setup>
import { computed, onMounted } from 'vue'
import { useTrainerStore } from '../stores/trainer'
import { useProjectStore } from '../stores/project'
import TrainerStepView from './TrainerStepView.vue'

const emit = defineEmits(['close'])

const store = useTrainerStore()
const projectStore = useProjectStore()

const currentStepData = computed(() => {
  if (!store.activeCourse || !store.activeCourse.steps) return null
  return store.activeCourse.steps[store.activeStep] || null
})

const progressPercent = computed(() => {
  if (store.totalSteps <= 0) return 0
  return Math.round(((store.activeStep + 1) / store.totalSteps) * 100)
})

function isCompleted(courseId) {
  const p = store.progress.find((p) => p.course_id === courseId)
  return p ? p.completed : false
}

function courseProgress(courseId) {
  return store.progress.find((p) => p.course_id === courseId) || null
}

// W-01 修复：startCourse 改为 async，传递当前项目路径用于课程准备
async function onSelectCourse(courseId) {
  // 从 project store 获取当前打开的项目路径（可能为 null）
  const projectPath = projectStore.current?.path || null
  await store.startCourse(courseId, projectPath)
}

// W-04 修复：exitCourse 改为 async，等待进度同步完成
async function onComplete() {
  await store.completeCourse()
  await store.exitCourse()
  emit('close')
}

async function onCloseBtn() {
  await store.exitCourse()
  emit('close')
}

function onResetAll() {
  store.resetAll()
}

onMounted(async () => {
  await store.loadCourses()
  await store.loadProgress()
  await store.checkGitAvailable()
})
</script>

<style scoped>
.trainer-panel,
.trainer-course-list {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--el-bg-color);
  color: var(--el-text-color-primary);
  font-size: 13px;
  overflow-y: auto;
}

.trainer-header {
  padding: 12px 16px;
  border-bottom: 1px solid var(--el-border-color-lighter);
}

.trainer-title-row {
  display: flex;
  justify-content: space-between;
  align-items: center;
}

.trainer-course-title,
.trainer-list-title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
}

.trainer-close-btn {
  background: none;
  border: none;
  color: var(--el-text-color-secondary);
  cursor: pointer;
  font-size: 14px;
  padding: 2px 6px;
  border-radius: 4px;
}

.trainer-close-btn:hover {
  background: var(--el-fill-color-light);
}

.trainer-progress-bar {
  height: 4px;
  background: var(--el-fill-color);
  border-radius: 2px;
  margin-top: 8px;
  overflow: hidden;
}

.trainer-progress-fill {
  height: 100%;
  background: var(--el-color-primary);
  transition: width 0.3s ease;
}

.trainer-progress-text {
  font-size: 11px;
  color: var(--el-text-color-secondary);
  margin-top: 4px;
}

.trainer-step-content {
  flex: 1;
  padding: 16px;
  overflow-y: auto;
}

.trainer-nav {
  display: flex;
  gap: 8px;
  padding: 12px 16px;
  border-top: 1px solid var(--el-border-color-lighter);
}

.trainer-btn-primary,
.trainer-btn-secondary {
  flex: 1;
  padding: 6px 16px;
  border-radius: 4px;
  font-size: 13px;
  cursor: pointer;
  transition: background 0.2s;
}

.trainer-btn-primary {
  background: var(--el-color-primary);
  color: #fff;
  border: none;
}

.trainer-btn-primary:hover {
  background: var(--el-color-primary-light-3);
}

.trainer-btn-primary:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.trainer-btn-secondary {
  background: var(--el-fill-color-light);
  color: var(--el-text-color-primary);
  border: 1px solid var(--el-border-color);
}

.trainer-btn-secondary:hover:not(:disabled) {
  background: var(--el-fill-color);
}

.trainer-btn-secondary:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.trainer-help {
  padding: 8px 16px 12px;
}

.trainer-help-link {
  font-size: 12px;
  color: var(--el-color-primary);
  text-decoration: none;
}

.trainer-help-link:hover {
  text-decoration: underline;
}

/* 课程列表样式 */
.trainer-list-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 12px 16px;
  border-bottom: 1px solid var(--el-border-color-lighter);
}

.trainer-git-status {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 16px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.trainer-git-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
}

.trainer-git-dot.ok {
  background: #4caf50;
}

.trainer-git-dot.fail {
  background: #f44336;
}

.trainer-courses {
  flex: 1;
  padding: 8px;
  overflow-y: auto;
}

.trainer-course-card {
  padding: 12px;
  margin-bottom: 8px;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 6px;
  cursor: pointer;
  transition: border-color 0.2s, background 0.2s;
}

.trainer-course-card:hover {
  border-color: var(--el-color-primary);
  background: var(--el-fill-color-light);
}

.trainer-course-card.completed {
  border-color: #4caf50;
}

.trainer-course-card-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
}

.trainer-course-name {
  font-weight: 600;
  font-size: 13px;
}

.trainer-check {
  color: #4caf50;
  font-size: 14px;
}

.trainer-course-desc {
  margin: 6px 0 8px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
  line-height: 1.4;
}

.trainer-course-meta {
  display: flex;
  gap: 12px;
  font-size: 11px;
  color: var(--el-text-color-placeholder);
}

.trainer-reset-all {
  padding: 8px 16px;
  border-top: 1px solid var(--el-border-color-lighter);
}

.trainer-btn-text {
  background: none;
  border: none;
  color: var(--el-text-color-secondary);
  font-size: 12px;
  cursor: pointer;
  padding: 4px 8px;
}

.trainer-btn-text:hover {
  color: var(--el-color-danger);
}
</style>
