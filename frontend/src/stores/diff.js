import { defineStore } from 'pinia'
import { diffUnstaged, diffStaged, diffChain, diffCommit } from '../api'

// A19：链式浏览的懒加载去重表。key 为 `${chainToken}:${index}`；
// 链被替换后 token 递增，旧请求的结果会被丢弃，避免覆盖新链数据。
const chainInflight = new Map()

export const useDiffStore = defineStore('diff', {
  state: () => ({
    currentPath: null,
    // unstaged | staged | untracked | commit | chain
    // chain 表示当前处于多文件 DiffRequestChain 浏览态。
    mode: 'unstaged',
    // chain 态下每个文件实际使用的 diff 模式（unstaged | staged | commit）。
    chainMode: 'unstaged',
    unstaged: null,
    staged: null,
    loading: false,
    // 3.3.3 DiffRequestChain 多文件浏览状态
    chainRepoId: '',
    chainHighlight: 'by_word',
    chainToken: 0,
    chainFiles: [],      // [{ path, mode }] —— 链中文件顺序与元信息
    chainDiffs: [],      // 与 chainFiles 一一对齐；null 表示尚未懒加载
    chainFailed: [],     // 与 chainFiles 对齐；true 表示该文件懒加载失败（best-effort）
    chainLoaded: [],     // 与 chainFiles 对齐；true 表示已请求过（含返回空结果的场景）
    chainIndex: 0,
  }),
  actions: {
    async loadUnstaged(id, path, highlight = 'by_word') {
      this.loading = true
      this.currentPath = path
      this.mode = 'unstaged'
      try {
        this.unstaged = await diffUnstaged(id, path, highlight)
        return this.unstaged
      } finally {
        this.loading = false
      }
    },
    async loadStaged(id, path, highlight = 'by_word') {
      this.loading = true
      this.currentPath = path
      this.mode = 'staged'
      try {
        this.staged = await diffStaged(id, path, highlight)
        return this.staged
      } finally {
        this.loading = false
      }
    },
    // 3.3.3：多文件 DiffRequestChain 浏览。
    // A19：仅当前索引的文件立即请求，其余在导航时通过 ensureChainDiff 懒加载。
    // paths 支持 `string[]`（统一使用 mode）或 `{ path, mode }[]`（允许暂存/未暂存混合）。
    async loadChain(id, paths, mode = 'unstaged', highlight = 'by_word', initialIndex = 0) {
      this.loading = true
      this.chainToken += 1
      this.chainRepoId = id
      this.chainHighlight = highlight
      this.chainMode = mode
      // P3-B：按 path 去重（保留首次出现的 mode），避免同一文件重复请求
      const seen = new Set()
      this.chainFiles = []
      for (const item of paths || []) {
        const entry = item && typeof item === 'object'
          ? { path: item.path, mode: item.mode || mode }
          : { path: item, mode }
        if (!entry.path || seen.has(entry.path)) continue
        seen.add(entry.path)
        this.chainFiles.push(entry)
      }
      this.chainDiffs = this.chainFiles.map(() => null)
      this.chainFailed = this.chainFiles.map(() => false)
      this.chainLoaded = this.chainFiles.map(() => false)
      const start = initialIndex >= 0 && initialIndex < this.chainFiles.length ? initialIndex : 0
      this.chainIndex = start
      this.currentPath = this.chainFiles[start]?.path || null
      this.mode = 'chain'
      try {
        await this.ensureChainDiff(start)
        return this.chainDiffs
      } finally {
        this.loading = false
      }
    },
    // 链是否已与给定文件序列一致（用于避免重复选择事件重建链、丢失浏览位置）。
    isChainFor(paths, mode) {
      if (this.mode !== 'chain') return false
      const next = paths || []
      if (next.length !== this.chainFiles.length) return false
      return next.every((item, i) => {
        const path = item && typeof item === 'object' ? item.path : item
        const itemMode = item && typeof item === 'object' ? (item.mode || mode) : mode
        return this.chainFiles[i].path === path && this.chainFiles[i].mode === itemMode
      })
    },
    // A19：按需加载链中第 index 个 diff（best-effort，失败返回 null 不阻塞浏览）。
    async ensureChainDiff(index) {
      const total = this.chainFiles.length
      if (index < 0 || index >= total) return null
      const cached = this.chainDiffs[index]
      if (cached) return cached
      // 已请求过（含空结果）或已失败的文件不重复请求；loadChain 会重置这些标记。
      if (this.chainLoaded[index] || this.chainFailed[index]) return null
      // commit 链在 loadCommitDiff 时已一次性取回全部 diff，无懒加载入口。
      if (this.chainMode === 'commit') return null
      const file = this.chainFiles[index]
      const repoId = this.chainRepoId
      if (!file || !repoId || !file.path) return null
      const fileMode = file.mode || this.chainMode

      const token = this.chainToken
      const key = `${token}:${index}`
      const pending = chainInflight.get(key)
      if (pending) return pending

      const request = diffChain(repoId, [file.path], fileMode, this.chainHighlight)
        .then((list) => {
          const diff = Array.isArray(list) && list.length ? list[0] : null
          // 链已替换（或长度变化）时丢弃过期结果。
          if (token === this.chainToken && this.chainDiffs.length === total) {
            this.chainDiffs[index] = diff
            this.chainLoaded[index] = true
            this.chainFailed[index] = false
          }
          return diff
        })
        .catch(() => {
          // best-effort：失败仅标记，不向上抛出，避免中断链式浏览。
          if (token === this.chainToken && this.chainDiffs.length === total) {
            this.chainFailed[index] = true
          }
          return null
        })
        .finally(() => {
          chainInflight.delete(key)
        })

      chainInflight.set(key, request)
      return request
    },
    // 3.3.3：commit vs parent 多文件 Diff
    // 说明（R2 审计 P2）：当前无 UI 调用方。后端 GET /diff/commit/:sha 已完整实现，
    // 前端接入属于 vcslog-framework（VcsLogDetailPanel）与 3.4.10 Git Diff 集成的职责，
    // 本 change 只交付 store action 与 SimpleDiffViewer 可嵌入契约
    // （见 docs/comet/changes/diff-framework/simple-diff-viewer-contract.md）。
    async loadCommitDiff(id, sha, parent = null, highlight = 'by_word') {
      this.loading = true
      this.chainToken += 1
      this.chainRepoId = id
      this.chainHighlight = highlight
      this.chainMode = 'commit'
      this.mode = 'chain'
      try {
        const diffs = await diffCommit(id, sha, parent, highlight)
        const list = Array.isArray(diffs) ? diffs : []
        this.chainFiles = list.map((d) => ({ path: d.path, mode: 'commit' }))
        this.chainDiffs = list.slice()
        this.chainFailed = list.map(() => false)
        this.chainLoaded = list.map(() => true)
        this.chainIndex = 0
        if (list.length > 0) {
          this.currentPath = list[0].path
        }
        return list
      } finally {
        this.loading = false
      }
    },
    setChainIndex(idx) {
      if (idx >= 0 && idx < this.chainDiffs.length) {
        this.chainIndex = idx
        this.currentPath = this.chainFiles[idx]?.path || null
      }
    },
    // 退出链式浏览，回落到单文件模式（保留 chainMode 对应的数据来源）。
    exitChain() {
      if (this.mode !== 'chain') return
      this.chainToken += 1
      this.chainFiles = []
      this.chainDiffs = []
      this.chainFailed = []
      this.chainLoaded = []
      this.chainIndex = 0
      this.mode = this.chainMode === 'staged' ? 'staged' : 'unstaged'
      this.chainMode = 'unstaged'
    },
    setUntracked(path) {
      this.currentPath = path
      this.mode = 'untracked'
      this.unstaged = null
      this.staged = null
    },
    clear() {
      this.currentPath = null
      this.mode = 'unstaged'
      this.unstaged = null
      this.staged = null
      this.chainToken += 1
      this.chainFiles = []
      this.chainDiffs = []
      this.chainFailed = []
      this.chainLoaded = []
      this.chainIndex = 0
      this.chainMode = 'unstaged'
      this.chainRepoId = ''
    },
  },
})