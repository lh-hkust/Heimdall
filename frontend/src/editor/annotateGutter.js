// 3.4.16 Annotate Gutter（CodeMirror 6）
//
// 设计：
// - 后端 blame 逐行返回 {line_number, hash, author, relative_date, summary}；
// - 前端按 hash 连续段合并：段首显示“作者 · 相对时间”，段内显示连续竖线（视觉块）；
// - 每个 marker 带 `title`（hash subject / author / date）与 click 回调（打开 commit Diff）；
// - 未提交行（blame 返回全 0 hash / author=Not Committed Yet）显示 "Not Committed Yet"；
// - CodeMirror 只渲染可视行，天然虚拟化；扩展仅按行号查表，不在每次 transaction 重算。

import { GutterMarker, gutter } from '@codemirror/view'

const ZERO_HASH = /^0+$/

class AnnotateMarker extends GutterMarker {
  constructor(text, info, isFirst, onClick) {
    super()
    this.text = text
    this.info = info
    this.isFirst = isFirst
    this.onClick = onClick
  }

  eq(other) {
    return (
      other instanceof AnnotateMarker &&
      other.text === this.text &&
      other.isFirst === this.isFirst &&
      other.info.hash === this.info.hash
    )
  }

  toDOM() {
    const el = document.createElement('div')
    el.className = this.isFirst ? 'cm-annotate-mark' : 'cm-annotate-mark cm-annotate-cont'
    el.textContent = this.text
    el.setAttribute('data-hash', this.info.hash || '')
    el.setAttribute('data-annotate-first', this.isFirst ? '1' : '0')
    if (this.info.spacer) el.setAttribute('data-annotate-spacer', '1')
    if (this.isFirst) {
      el.setAttribute('data-testid', 'annotate-mark')
      const hash = this.info.shortHash || (this.info.hash || '').slice(0, 7)
      el.title = `${hash} ${this.info.summary || ''}\n${this.info.author || ''} · ${this.info.date || ''}`
      if (this.info.notCommitted) el.title = 'Not Committed Yet'
    }
    const handler = this.onClick
    if (handler && this.isFirst) {
      el.addEventListener('mousedown', (event) => {
        event.preventDefault()
        event.stopPropagation()
        handler(this.info)
      })
    }
    return el
  }
}

/**
 * 构造 Annotate Gutter 扩展。
 *
 * @param {Array} lines blame 行（后端 `BlameLine[]`）
 * @param {Object} options
 * @param {(info:Object)=>void} [options.onClick] 点击段首回调（打开 commit Diff）
 * @param {boolean} [options.simple] true=仅作者；false=作者 · 相对时间
 * @returns {import('@codemirror/state').Extension}
 */
export function annotateGutterExtension(lines, options = {}) {
  const onClick = options.onClick
  const simple = options.simple === true
  const byLine = new Map()
  let prevHash = null
  let prevInfo = null
  for (const line of lines || []) {
    const hash = line.hash || ''
    const notCommitted = ZERO_HASH.test(hash) || line.author === 'Not Committed Yet'
    const isFirst = hash !== prevHash
    const info = {
      hash,
      shortHash: line.short_hash || hash.slice(0, 7),
      author: line.author || '',
      date: line.relative_date || '',
      summary: line.summary || '',
      notCommitted,
      line: line.line_number,
    }
    let text
    if (notCommitted) {
      text = isFirst ? 'Not Committed Yet' : '│'
    } else if (isFirst) {
      text = simple ? info.author : `${info.author} · ${info.date}`
    } else {
      text = '│'
    }
    byLine.set(line.line_number, new AnnotateMarker(text, info, isFirst, onClick))
    if (isFirst) {
      prevHash = hash
      prevInfo = info
    }
  }
  void prevInfo
  return gutter({
    class: 'cm-annotate-gutter',
    initialSpacer: () => new AnnotateMarker('author · 1 day ago', {
      hash: '0'.repeat(40), shortHash: '0000000', author: 'author', date: '1 day ago', summary: '', notCommitted: false, spacer: true,
    }, true, null),
    lineMarker(view, line) {
      // CM6 的 BlockInfo.number 在部分版本为 undefined：以 doc 反查行号（1-based）。
      const lineNo = line.number ?? view.state.doc.lineAt(line.from).number
      return byLine.get(lineNo) || null
    },
  })
}

/** 合并为块区间（测试/诊断用，与渲染逻辑一致）。 */
export function annotateBlocks(lines) {
  const blocks = []
  let prev = null
  for (const line of lines || []) {
    const hash = line.hash || ''
    if (hash !== prev) {
      blocks.push({ hash, start: line.line_number, end: line.line_number, author: line.author })
      prev = hash
    } else if (blocks.length) {
      blocks[blocks.length - 1].end = line.line_number
    }
  }
  return blocks
}
