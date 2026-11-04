import { defineStore } from 'pinia'
import { listProjects, openProject, closeProject, deleteProjectConfig } from '../api'

export const useProjectStore = defineStore('project', {
  state: () => ({
    projects: [],
    current: null,
    loading: false,
    // F4-02：后端变更序列（infra 修复员提供 GET /api/events SSE 或 change_seq）。
    // 前端优先进 SSE；端点不可用/断开时自动回退为 5s 轮询，保证跨客户端项目列表刷新。
    changeSeq: null,
    _eventsStarted: false,
    _eventSource: null,
    _pollTimer: null,
  }),
  actions: {
    async loadProjects() {
      this.projects = await listProjects()
      // 首次加载后启动变更订阅（App.vue 不在本次所有权内，无法在挂载钩子接线）
      this.startProjectEvents()
    },

    /**
     * 订阅后端项目变更（F4-02）。
     *
     * 优先 `EventSource('/api/events')`：消息形如 `{ change_seq, ... }`；
     * SSE 不可用（404/网络错误/浏览器不支持）时回退为定时轮询 `loadProjects`。
     * 幂等：重复调用不会叠加连接/定时器。
     */
    startProjectEvents() {
      if (this._eventsStarted || typeof window === 'undefined') return
      this._eventsStarted = true
      if (typeof window.EventSource !== 'function') {
        this.startProjectPolling()
        return
      }
      try {
        const source = new window.EventSource('/api/events')
        // 后端契约（infra 修复员）：具名事件 `change` / `lagged`，
        // payload 形如 `{ seq, project_key, kind, path }` / `{ missed, seq }`。
        // 不能只用 onmessage：具名事件不会触发 onmessage（SSE 规范）。
        const onEvent = (event) => {
          try {
            const payload = JSON.parse(event.data)
            if (typeof payload?.seq === 'number') this.changeSeq = payload.seq
            if (typeof payload?.change_seq === 'number') this.changeSeq = payload.change_seq
            if (payload?.projects && Array.isArray(payload.projects)) this.projects = payload.projects
          } catch {
            // 非 JSON 心跳/注释帧：忽略
          }
        }
        source.addEventListener('change', onEvent)
        source.addEventListener('lagged', onEvent)
        // 兜底：未来若后端改为默认事件名也能工作
        source.onmessage = onEvent
        source.onerror = () => {
          // SSE 不可用（后端未实现该端点 / 代理不支持流式）：关闭并回退轮询
          try { source.close() } catch { /* ignore */ }
          if (this._eventSource === source) this._eventSource = null
          this.startProjectPolling()
        }
        this._eventSource = source
      } catch {
        this.startProjectPolling()
      }
    },

    /** SSE 回退：5s 轮询项目列表（失败静默，下个周期重试）。 */
    startProjectPolling() {
      if (this._pollTimer || typeof window === 'undefined') return
      this._pollTimer = window.setInterval(() => {
        this.loadProjects().catch(() => { /* 离线/后端重启：下个周期重试 */ })
      }, 5000)
    },

    /** 停止订阅（页面卸载/测试清理用）。 */
    stopProjectEvents() {
      if (this._eventSource) {
        try { this._eventSource.close() } catch { /* ignore */ }
        this._eventSource = null
      }
      if (this._pollTimer) {
        window.clearInterval(this._pollTimer)
        this._pollTimer = null
      }
      this._eventsStarted = false
    },
    async open(path) {
      this.loading = true
      try {
        const project = await openProject(path)
        this.current = project
        await this.loadProjects()
        return project
      } finally {
        this.loading = false
      }
    },
    async close(id) {
      // client.js 响应拦截器已返回 response.data，无需再取 res.data
      const data = await closeProject(id)
      this.current = null
      await this.loadProjects()
      return data
    },
    async closeWithCleanupPrompt(id, confirmFn) {
      const data = await this.close(id)
      // P0-2 修复：后端仅配置中心化模式返回非 null orphaned_config_dir，
      // 默认模式返回 null（不弹清理对话框，避免误删项目根 .idea）
      if (data?.orphaned_config_dir) {
        try {
          await confirmFn(data.orphaned_config_dir)
          // P0-1 修复：传递 path 查询参数，避免 close 后再查列表必 404
          await deleteProjectConfig(id, data.orphaned_config_dir)
        } catch (e) {
          // R3 修复：区分用户取消（confirmFn reject：'cancel'/'close'）与清理失败——
          // 用户取消保留目录是预期行为；DELETE 失败是真实错误，向上抛出让调用方提示
          const userCancelled = e === 'cancel' || e === 'close'
          if (!userCancelled) {
            throw e
          }
        }
      }
    },
  },
})
