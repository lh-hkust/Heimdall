/**
 * Git Features Trainer API（3.5.4）。
 *
 * 从 api/index.js 拆分——index.js 被 App.vue 等 30+ 文件静态导入，
 * trainer API 函数加入主 chunk 会导致 index.js bundle 超预算。
 * 拆分后只在 TrainerPanel.vue 内按需导入。
 */
import client from './client.js'

export const trainerCourses = () => client.get('/trainer/courses')
export const trainerCourse = (id) => client.get(`/trainer/courses/${id}`)
export const trainerAllProgress = () => client.get('/trainer/progress')
export const trainerProgress = (id) => client.get(`/trainer/progress/${id}`)
export const trainerUpdateProgress = (id, step) =>
  client.put(`/trainer/progress/${id}`, { step })
export const trainerCompleteCourse = (id) =>
  client.post(`/trainer/progress/${id}/complete`)
export const trainerResetCourse = (id) =>
  client.post(`/trainer/progress/${id}/reset`)
export const trainerResetAllProgress = () =>
  client.post('/trainer/progress/reset-all')
export const trainerCreateSampleProject = (path) =>
  client.post('/trainer/sample-project', { path })
export const trainerGitAvailable = () => client.get('/trainer/git-available')
