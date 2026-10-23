/**
 * Copyright (c) 2026 Heimdall Project.
 * All rights reserved.
 *
 * CodeMirror 6 TextMate 高亮插件——监听文档变更，
 * 逐行调用 vscode-textmate tokenizeLine2（同步）获取 token + scope，
 * 通过 scope → tag 映射生成 Decoration.mark 高亮。
 *
 * 设计约束：EditorPane 在创建 CodeMirror 前必须先 await initTextMate()
 * 并预加载 grammar，此后 tokenizeLine2 为同步调用（vscode-textmate 特性）。
 */
import { ViewPlugin, Decoration, EditorView } from '@codemirror/view'
import { StateEffect, StateField } from '@codemirror/state'

import { tokenizeLine, getScopeName } from './textmate'
import { scopeToCssClass } from './theme'

/** 行级 tokenize 状态（ruleStack）——按行号缓存，行变更时失效 */
const lineStates = new Map()
let currentLineCount = 0

/** 当前文件的 scopeName（EditorPane 通过 setActiveScopeName 设置） */
let activeScopeName = null

/** 当前文件的 grammar（预加载缓存） */
let activeGrammar = null

/** 高亮装饰重建效果——用于 grammar 就绪后触发重新计算 */
const setDecorations = StateEffect.define()

/** 最大高亮行数——超出部分不做 TextMate 高亮（大文件性能保护） */
const MAX_HIGHLIGHT_LINES = 5000

/** 高亮装饰 StateField——管理当前文档的 Mark 装饰集合 */
const textMateField = StateField.define({
  create() {
    return Decoration.none
  },
  update(deco, tr) {
    // grammar 就绪信号——重新计算装饰
    for (const e of tr.effects) {
      if (e.is(setDecorations)) {
        return computeDecorations(tr.state.doc)
      }
    }
    if (!activeGrammar) return deco
    if (tr.docChanged || tr.state.doc.lines !== currentLineCount) {
      currentLineCount = tr.state.doc.lines
      lineStates.clear()
      return computeDecorations(tr.state.doc)
    }
    return deco
  },
  provide: (f) => EditorView.decorations.from(f),
})

/**
 * 计算整个文档的高亮装饰。
 * @param {Object} doc - CodeMirror Document
 * @returns {DecorationSet} 装饰集合
 */
function computeDecorations(doc) {
  const totalLines = doc.lines
  if (totalLines > MAX_HIGHLIGHT_LINES) return Decoration.none
  if (!activeGrammar) return Decoration.none
  const decos = []
  let ruleStack = null
  for (let i = 1; i <= totalLines; i++) {
    const line = doc.line(i)
    try {
      const result = tokenizeLine(line.text, ruleStack, activeScopeName, activeGrammar)
      ruleStack = result.ruleStack
      const tokens = result.tokens
      // tokenizeLine 返回 [{startIndex, endIndex, scopes}, ...]
      // scopes 是 scope 路径数组（如 ["source.rust", "keyword.control.rust"]）
      // 取最后一个元素（最具体的 scope）做 tag 映射
      for (const tok of tokens) {
        const scopes = Array.isArray(tok.scopes) ? tok.scopes : [tok.scopes]
        const scope = scopes[scopes.length - 1]
        if (typeof scope !== 'string') continue
        const cssClass = scopeToCssClass(scope)
        if (cssClass) {
          decos.push(
            Decoration.mark({ attributes: { class: cssClass } }).range(
              line.from + tok.startIndex,
              line.from + tok.endIndex,
            ),
          )
        }
      }
    } catch (e) {
      // tokenize 失败——跳过该行，不阻塞编辑器渲染
      ruleStack = null
    }
  }
  return Decoration.set(decos, true)
}

/**
 * 设置当前编辑器的 TextMate 状态。
 * @param {string|null} scopeName - scopeName（null 表示纯文本）
 * @param {Object|null} grammar - 预加载的 grammar 实例
 * @param {Object|null} [view] - CodeMirror EditorView 实例（可选，用于触发重新计算）
 */
export function setActiveTextMate(scopeName, grammar, view) {
  activeScopeName = scopeName
  activeGrammar = grammar
  lineStates.clear()
  currentLineCount = 0
  // grammar 就绪后触发 StateField 重新计算装饰
  if (view && grammar) {
    try {
      view.dispatch({ effects: [setDecorations.of(null)] })
    } catch (e) {
      // view 已销毁——忽略
    }
  }
}

/**
 * 创建 CodeMirror TextMate 高亮扩展。
 * @returns {Extension[]} CodeMirror 扩展数组
 */
export function createTextMateExtension() {
  return [textMateField]
}

/**
 * 导出 tokenizeLine 语义（供 EditorPane 预加载 grammar 使用）。
 */
export { getScopeName }
