import { defineStore } from 'pinia'

import {
  trainerCourses,
  trainerAllProgress,
  trainerUpdateProgress,
  trainerCompleteCourse,
  trainerResetCourse,
  trainerResetAllProgress,
  trainerGitAvailable,
  trainerCreateSampleProject,
} from '../api/trainer.js'

/**
 * Git Features Trainer 状态（3.5.4）。
 *
 * 设计要点：
 * - 课程定义由后端静态返回（GET /trainer/courses），前端缓存避免重复请求；
 * - 进度持久化在后端（<config_dir>/trainer-progress.json），前端只读写；
 * - 当前活动课程 + 步骤索引维护在内存中，步骤推进时同步到后端；
 * - UI 高亮由组件层渲染（CSS overlay / border），store 只维护目标 selector。
 */
export const useTrainerStore = defineStore('trainer', {
  state: () => ({
    // 课程列表
    courses: [],
    coursesLoading: false,
    coursesLoaded: false,

    // 进度
    progress: [],
    progressLoading: false,

    // 当前活动课程
    activeCourseId: null,
    activeStep: 0,

    // Git 是否可用
    gitAvailable: null,
    gitChecking: false,

    // 示例项目创建中
    creatingSample: false,
  }),

  getters: {
    activeCourse(state) {
      if (!state.activeCourseId) return null
      return state.courses.find((c) => c.id === state.activeCourseId) || null
    },
    activeCourseProgress(state) {
      if (!state.activeCourseId) return null
      return state.progress.find((p) => p.course_id === state.activeCourseId) || null
    },
    totalSteps(state) {
      const course = state.courses.find((c) => c.id === state.activeCourseId)
      return course ? course.steps.length : 0
    },
    isLastStep(state) {
      return state.activeStep >= this.totalSteps - 1
    },
    completedCount(state) {
      return state.progress.filter((p) => p.completed).length
    },
  },

  actions: {
    async loadCourses() {
      if (this.coursesLoaded) return
      this.coursesLoading = true
      try {
        const res = await trainerCourses()
        this.courses = res
        this.coursesLoaded = true
      } finally {
        this.coursesLoading = false
      }
    },

    async loadProgress() {
      this.progressLoading = true
      try {
        const res = await trainerAllProgress()
        this.progress = res.courses || []
      } finally {
        this.progressLoading = false
      }
    },

    async checkGitAvailable() {
      this.gitChecking = true
      try {
        const res = await trainerGitAvailable()
        this.gitAvailable = res.available
      } finally {
        this.gitChecking = false
      }
    },

    /**
     * 开始课程（W-01 修复：课程准备流程接线）。
     *
     * 对齐提案 §3.2 步骤 2：
     * 1. 检查 Git 可执行文件可用（checkGitAvailable）
     * 2. 如果提供了项目路径，创建/还原示例项目（createSampleProject）
     * 3. 设置活动课程与起始步骤
     *
     * @param {string} courseId - 课程 ID
     * @param {string|null} projectPath - 可选项目路径（用于创建示例项目）
     */
    async startCourse(courseId, projectPath = null) {
      // W-01：课程准备 — 检查 Git 可用性
      await this.checkGitAvailable()
      // W-01 + W-06：课程准备 — 创建/还原示例项目（如果有项目路径）
      if (projectPath) {
        const course = this.courses.find((c) => c.id === courseId)
        // W-05：读取 sample_branch 字段（虽然 createSampleProject 当前不区分分支，
        // 但保留传递以对齐提案"按分支还原"意图，未来 restore 逻辑可使用）
        const _branch = course?.sample_branch || 'main'
        await this.createSampleProject(projectPath)
      }
      this.activeCourseId = courseId
      const prog = this.progress.find((p) => p.course_id === courseId)
      this.activeStep = prog ? prog.current_step : 0
    },

    nextStep() {
      if (this.isLastStep) return
      this.activeStep++
      this.syncProgress()
    },

    prevStep() {
      if (this.activeStep <= 0) return
      this.activeStep--
      this.syncProgress()
    },

    goToStep(step) {
      if (step < 0 || step >= this.totalSteps) return
      this.activeStep = step
      this.syncProgress()
    },

    async syncProgress() {
      if (!this.activeCourseId) return
      try {
        await trainerUpdateProgress(this.activeCourseId, this.activeStep)
        // 同步本地进度
        const prog = this.progress.find((p) => p.course_id === this.activeCourseId)
        if (prog) {
          prog.current_step = this.activeStep
          if (this.activeStep >= this.totalSteps - 1) {
            prog.completed = true
          }
        }
      } catch {
        // 静默失败——进度同步不阻塞用户操作
      }
    },

    async completeCourse() {
      if (!this.activeCourseId) return
      try {
        await trainerCompleteCourse(this.activeCourseId)
        const prog = this.progress.find((p) => p.course_id === this.activeCourseId)
        if (prog) {
          prog.completed = true
        }
      } catch {
        // 静默失败
      }
    },

    async resetCourse(courseId) {
      const id = courseId || this.activeCourseId
      if (!id) return
      try {
        await trainerResetCourse(id)
        const prog = this.progress.find((p) => p.course_id === id)
        if (prog) {
          prog.completed = false
          prog.current_step = 0
        }
        if (this.activeCourseId === id) {
          this.activeStep = 0
        }
      } catch {
        // 静默失败
      }
    },

    async resetAll() {
      try {
        await trainerResetAllProgress()
        this.progress.forEach((p) => {
          p.completed = false
          p.current_step = 0
        })
        this.activeStep = 0
      } catch {
        // 静默失败
      }
    },

    /**
     * 退出课程（W-04 修复：退出前同步进度）。
     *
     * 对齐提案 §3.2 步骤 6 — 课程结束时还原状态。
     * 修复前：exitCourse 直接清空状态，当前步骤未持久化。
     * 修复后：先 syncProgress 持久化当前步骤，再清空活动状态。
     */
    async exitCourse() {
      await this.syncProgress()
      this.activeCourseId = null
      this.activeStep = 0
    },

    async createSampleProject(path) {
      this.creatingSample = true
      try {
        await trainerCreateSampleProject(path)
      } finally {
        this.creatingSample = false
      }
    },
  },
})
