/**
 * Copyright (c) 2026 Heimdall Project.
 * All rights reserved.
 *
 * TextMate scope → CodeMirror 6 HighlightStyle tag 映射。
 * 对齐 Rebased EditorColorsScheme 语义：keyword/string/comment/type/function 等
 * 标准 scope 映射到 CodeMirror 语义 tag，由主题决定具体颜色。
 */
import { tags as t } from '@lezer/highlight'
import { HighlightStyle, syntaxHighlighting } from '@codemirror/language'

/**
 * 将 TextMate scopeName 映射到 CSS class（用于 Decoration.mark 高亮）。
 * @param {string} scope - TextMate scopeName（如 'keyword.control.rust'）
 * @returns {string|null} CSS class（如 'cm-tm-keyword'），无匹配返回 null
 */
export function scopeToCssClass(scope) {
  const parts = scope.split('.')
  for (let i = parts.length - 1; i >= 0; i--) {
    const key = parts.slice(0, i + 1).join('.')
    const cls = SCOPE_CSS_MAP[key]
    if (cls) return cls
  }
  return null
}

/**
 * 将 TextMate scopeName 映射到 CodeMirror 语义 tag。
 * 规则：scopeName 由点号分隔，从右向左匹配最具体的 scope。
 * @param {string} scope - TextMate scopeName（如 'keyword.control.rust'）
 * @returns {Tag|null} CodeMirror tag（无匹配返回 null）
 */
export function scopeToTag(scope) {
  const parts = scope.split('.')
  // 反向匹配：优先匹配最具体 scope
  for (let i = parts.length - 1; i >= 0; i--) {
    const key = parts.slice(0, i + 1).join('.')
    const tag = SCOPE_TAG_MAP[key]
    if (tag) return tag
  }
  return null
}

/** TextMate scope → CSS class 映射表（用于 Decoration.mark 高亮） */
const SCOPE_CSS_MAP = {
  'comment': 'cm-tm-comment',
  'comment.line': 'cm-tm-comment',
  'comment.block': 'cm-tm-comment',
  'comment.documentation': 'cm-tm-comment',
  'punctuation.definition.comment': 'cm-tm-comment',
  'keyword': 'cm-tm-keyword',
  'keyword.control': 'cm-tm-keyword',
  'keyword.operator': 'cm-tm-keyword',
  'keyword.other': 'cm-tm-keyword',
  'storage.type': 'cm-tm-type',
  'storage.modifier': 'cm-tm-keyword',
  'storage': 'cm-tm-keyword',
  'string': 'cm-tm-string',
  'string.quoted': 'cm-tm-string',
  'string.quoted.single': 'cm-tm-string',
  'string.quoted.double': 'cm-tm-string',
  'string.quoted.triple': 'cm-tm-string',
  'string.interpolated': 'cm-tm-string',
  'string.template': 'cm-tm-string',
  'string.escape': 'cm-tm-string',
  'constant.character.escape': 'cm-tm-string',
  'punctuation.definition.string': 'cm-tm-string',
  'constant': 'cm-tm-constant',
  'constant.numeric': 'cm-tm-number',
  'constant.language': 'cm-tm-constant',
  'constant.character': 'cm-tm-string',
  'constant.other': 'cm-tm-constant',
  'entity.name.tag': 'cm-tm-tag',
  'variable': 'cm-tm-variable',
  'variable.language': 'cm-tm-variable',
  'variable.other': 'cm-tm-variable',
  'variable.parameter': 'cm-tm-variable',
  'entity.name.function': 'cm-tm-function',
  'meta.function': 'cm-tm-function',
  'support.function': 'cm-tm-function',
  'support.type': 'cm-tm-type',
  'entity.name.type': 'cm-tm-type',
  'entity.name.class': 'cm-tm-type',
  'entity.name.struct': 'cm-tm-type',
  'entity.name.enum': 'cm-tm-type',
  'entity.name.interface': 'cm-tm-type',
  'entity.name.namespace': 'cm-tm-namespace',
  'entity.name.module': 'cm-tm-namespace',
  'meta': 'cm-tm-meta',
  'punctuation': 'cm-tm-punctuation',
  'punctuation.separator': 'cm-tm-punctuation',
  'punctuation.accessor': 'cm-tm-punctuation',
  'punctuation.definition': 'cm-tm-punctuation',
  'markup.heading': 'cm-tm-heading',
  'markup.bold': 'cm-tm-bold',
  'markup.italic': 'cm-tm-italic',
  'markup.underline': 'cm-tm-link',
  'markup.quote': 'cm-tm-quote',
  'markup.list': 'cm-tm-list',
  'markup.inline.raw': 'cm-tm-mono',
  'markup.fenced_code': 'cm-tm-mono',
  'markup.raw': 'cm-tm-mono',
  'markup.link': 'cm-tm-link',
  'invalid': 'cm-tm-invalid',
  'invalid.illegal': 'cm-tm-invalid',
  'invalid.deprecated': 'cm-tm-invalid',
}

/** TextMate scope → CodeMirror tag 映射表（最长前缀匹配） */
const SCOPE_TAG_MAP = {
  // comment
  'comment': t.comment,
  'comment.line': t.lineComment,
  'comment.block': t.blockComment,
  'comment.documentation': t.docComment,
  'punctuation.definition.comment': t.comment,

  // keyword
  'keyword': t.keyword,
  'keyword.control': t.controlKeyword,
  'keyword.operator': t.operatorKeyword,
  'keyword.other': t.keyword,
  'storage.type': t.typeName,
  'storage.modifier': t.modifier,
  'storage': t.keyword,

  // string
  'string': t.string,
  'string.quoted': t.string,
  'string.quoted.single': t.string,
  'string.quoted.double': t.string,
  'string.quoted.triple': t.string,
  'string.interpolated': t.string,
  'string.template': t.string,
  'string.escape': t.escape,
  'constant.character.escape': t.escape,
  'punctuation.definition.string': t.string,

  // constant
  'constant': t.constant,
  'constant.numeric': t.number,
  'constant.language': t.bool,
  'constant.character': t.character,
  'constant.other': t.constant,
  'entity.name.tag': t.tagName,

  // variable
  'variable': t.variableName,
  'variable.language': t.variableName,
  'variable.other': t.variableName,
  'variable.parameter': t.variableName,

  // function / method
  'entity.name.function': t.function(t.variableName),
  'meta.function': t.function(t.variableName),
  'support.function': t.function(t.variableName),
  'support.type': t.typeName,
  'entity.name.type': t.typeName,
  'entity.name.class': t.typeName,
  'entity.name.struct': t.typeName,
  'entity.name.enum': t.typeName,
  'entity.name.interface': t.typeName,
  'entity.name.namespace': t.namespace,
  'entity.name.module': t.namespace,

  // meta / punctuation
  'meta': t.meta,
  'punctuation': t.punctuation,
  'punctuation.separator': t.separator,
  'punctuation.accessor': t.punctuation,
  'punctuation.definition': t.punctuation,

  // markup (markdown)
  'markup.heading': t.heading,
  'markup.bold': t.strong,
  'markup.italic': t.emphasis,
  'markup.underline': t.link,
  'markup.quote': t.quote,
  'markup.list': t.list,
  'markup.inline.raw': t.monospace,
  'markup.fenced_code': t.monospace,
  'markup.raw': t.monospace,
  'markup.link': t.link,

  // invalid / error
  'invalid': t.invalid,
  'invalid.illegal': t.invalid,
  'invalid.deprecated': t.invalid,
}

/**
 * 创建 CodeMirror 6 高亮扩展。
 * 通过 TextMate scope → tag 映射 + syntaxHighlighting 应用主题样式。
 *
 * 02-Audit P1「编辑器主题不随 UI 切换」：高亮颜色随主题变体注入，
 * 由 EditorPane 的 theme Compartment 在主题切换时 reconfigure。
 *
 * @param {'dark'|'light'} [variant] 主题变体（默认 dark，与迁移前一致）
 * @returns {Extension} CodeMirror 扩展
 */
export function createTextMateHighlighting(variant = 'dark') {
  const light = variant === 'light'
  const highlightStyle = HighlightStyle.define(
    light
      ? [
          { tag: t.comment, color: '#008000', fontStyle: 'italic' },
          { tag: [t.keyword, t.controlKeyword, t.operatorKeyword], color: '#0000ff' },
          { tag: [t.string, t.character, t.escape], color: '#a31515' },
          { tag: [t.number, t.bool], color: '#098658' },
          { tag: [t.typeName, t.className, t.namespace], color: '#267f99' },
          { tag: [t.function(t.variableName), t.function(t.definition(t.variableName))], color: '#795e26' },
          { tag: [t.variableName, t.propertyName], color: '#001080' },
          { tag: t.tagName, color: '#800000' },
          { tag: [t.meta, t.punctuation], color: '#333333' },
          { tag: t.heading, color: '#0000ff', fontWeight: 'bold' },
          { tag: [t.strong], fontWeight: 'bold' },
          { tag: [t.emphasis], fontStyle: 'italic' },
          { tag: [t.link, t.url], color: '#0000ff', textDecoration: 'underline' },
          { tag: [t.monospace], fontFamily: 'monospace' },
          { tag: t.invalid, color: '#cd3131' },
        ]
      : [
          { tag: t.comment, color: '#6a9955', fontStyle: 'italic' },
          { tag: [t.keyword, t.controlKeyword, t.operatorKeyword], color: '#569cd6' },
          { tag: [t.string, t.character, t.escape], color: '#ce9178' },
          { tag: [t.number, t.bool], color: '#b5cea8' },
          { tag: [t.typeName, t.className, t.namespace], color: '#4ec9b0' },
          { tag: [t.function(t.variableName), t.function(t.definition(t.variableName))], color: '#dcdcaa' },
          { tag: [t.variableName, t.propertyName], color: '#9cdcfe' },
          { tag: t.tagName, color: '#569cd6' },
          { tag: [t.meta, t.punctuation], color: '#d4d4d4' },
          { tag: t.heading, color: '#569cd6', fontWeight: 'bold' },
          { tag: [t.strong], fontWeight: 'bold' },
          { tag: [t.emphasis], fontStyle: 'italic' },
          { tag: [t.link, t.url], color: '#569cd6', textDecoration: 'underline' },
          { tag: [t.monospace], fontFamily: 'monospace' },
          { tag: t.invalid, color: '#f48771' },
        ],
  )
  return syntaxHighlighting(highlightStyle)
}
