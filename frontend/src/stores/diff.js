import { defineStore } from 'pinia'
import { diffUnstaged, diffStaged, diffChain, diffCommit } from '../api'

export const useDiffStore = defineStore('diff', {
  state: () => ({
    currentPath: null,
    mode: 'unstaged', // unstaged | staged | untracked | commit
    unstaged: null,
    staged: null,
    loading: false,
    // 3.3.3 DiffRequestChain 多文件浏览状态
    chainFiles: [],      // [{ path, mode }]
    chainDiffs: [],      // [{ path, binary, left_lines, right_lines }] 与 chainFiles 对齐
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
    // 3.3.3：多文件 DiffRequestChain 浏览（一次加载全部链 diff）
    async loadChain(id, paths, mode = 'unstaged', highlight = 'by_word') {
      this.loading = true
      this.mode = mode
      try {
        const diffs = await diffChain(id, paths, mode, highlight)
        this.chainFiles = paths.map((p, i) => ({ path: p, mode }))
        this.chainDiffs = diffs
        this.chainIndex = 0
        if (diffs.length > 0) {
          this.currentPath = paths[0]
        }
        return diffs
      } finally {
        this.loading = false
      }
    },
    // 3.3.3：commit vs parent 多文件 Diff（供下游 3.4.10 Git Diff 集成使用）
    async loadCommitDiff(id, sha, parent = null, highlight = 'by_word') {
      this.loading = true
      this.mode = 'commit'
      try {
        const diffs = await diffCommit(id, sha, parent, highlight)
        this.chainFiles = diffs.map((d) => ({ path: d.path, mode: 'commit' }))
        this.chainDiffs = diffs
        this.chainIndex = 0
        if (diffs.length > 0) {
          this.currentPath = diffs[0].path
        }
        return diffs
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
      this.chainFiles = []
      this.chainDiffs = []
      this.chainIndex = 0
    },
  },
})
