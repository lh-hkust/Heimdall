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
 *
 * 实例化约束：createTextMateExtension() 每次调用返回独立的扩展 + 状态闭包，
 * 避免模块级单例导致分屏多 EditorPane 共享状态互相覆盖。
 */
import { Decoration, EditorView } from '@codemirror/view'
import { StateEffect, StateField } from '@codemirror/state'

import { tokenizeLine, getScopeName } from './textmate'
import { scopeToCssClass } from './theme'

/** 最大高亮行数——超出部分不做 TextMate 高亮（大文件性能保护） */
const MAX_HIGHLIGHT_LINES = 5000

/**
 * 创建 CodeMirror TextMate 高亮扩展（实例级状态）。
 * 每次 EditorPane 创建编辑器时调用，返回独立的扩展 + setter。
 * 状态（activeScopeName/activeGrammar/lineStates/currentLineCount）
 * 通过闭包绑定到本实例，分屏多 pane 互不干扰。
 * @returns {{extension: Extension[], setActive: Function}} 扩展数组 + setActive setter
 */
export function createTextMateExtension() {
  /** 本实例的行级 tokenize 状态（ruleStack）——按行号缓存，行变更时失效 */
  const lineStates = new Map()
  /** 本实例当前文档行数（变化检测） */
  let currentLineCount = 0
  /** 本实例当前文件的 scopeName */
  let activeScopeName = null
  /** 本实例当前文件的 grammar（预加载缓存） */
  let activeGrammar = null

  /** 高亮装饰重建效果——用于 grammar 就绪后触发重新计算（实例级） */
  const setDecorations = StateEffect.define()

  /**
   * 计算整个文档的高亮装饰（闭包内访问本实例状态）。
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

  /** 本实例的高亮装饰 StateField——管理当前文档的 Mark 装饰集合 */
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
   * 设置本实例编辑器的 TextMate 状态（实例级，不影响其他 pane）。
   * @param {string|null} scopeName - scopeName（null 表示纯文本）
   * @param {Object|null} grammar - 预加载的 grammar 实例
   * @param {Object|null} [view] - CodeMirror EditorView 实例（可选，用于触发重新计算）
   */
  function setActive(scopeName, grammar, view) {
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

  return {
    extension: [textMateField],
    setActive,
  }
}

/**
 * 导出 tokenizeLine 语义（供 EditorPane 预加载 grammar 使用）。
 */
export { getScopeName }
