/**
 * Copyright (c) 2026 Heimdall Project.
 * All rights reserved.
 *
 * TextMate 语法高亮引擎——基于 vscode-textmate + vscode-oniguruma（WASM）。
 * 加载 TextMate Bundles，逐行 tokenize 产出 token + scope。
 *
 * 设计约束：
 * - vscode-textmate 的 tokenizeLine2 在 oniguruma WASM 初始化后为同步调用。
 * - EditorPane 创建 CodeMirror 前先 await initTextMate() + loadGrammar(scope)，
 *   此后高亮插件同步消费 grammar.tokenizeLine2。
 */
import { Registry, parseRawGrammar } from 'vscode-textmate'
import * as oniguruma from 'vscode-oniguruma'

import rustPkg from './bundles/rust/package.json'
import rustGrammar from './bundles/rust/syntaxes/rust.tmLanguage.json'
import tsPkg from './bundles/typescript-basics/package.json'
import tsGrammar from './bundles/typescript-basics/syntaxes/TypeScript.tmLanguage.json'
import tsxGrammar from './bundles/typescript-basics/syntaxes/TypeScriptReact.tmLanguage.json'
import jsonPkg from './bundles/json/package.json'
import jsonGrammar from './bundles/json/syntaxes/JSON.tmLanguage.json'
import yamlPkg from './bundles/yaml/package.json'
import yamlGrammar from './bundles/yaml/syntaxes/yaml.tmLanguage.json'
import mdPkg from './bundles/markdown-basics/package.json'
import mdGrammar from './bundles/markdown-basics/syntaxes/markdown.tmLanguage.json'
import vuePkg from './bundles/vue/package.json'
import vueGrammar from './bundles/vue/syntaxes/vue.tmLanguage.json'
import vueDirectives from './bundles/vue/syntaxes/vue-directives.json'
import vueInterpolations from './bundles/vue/syntaxes/vue-interpolations.json'
import vueSfcScriptFix from './bundles/vue/syntaxes/vue-sfc-script-leading-operator-fix.json'
import vueSfcStyleInjection from './bundles/vue/syntaxes/vue-sfc-style-variable-injection.json'
import markdownVue from './bundles/vue/syntaxes/markdown-vue.json'
import mdxVue from './bundles/vue/syntaxes/mdx-vue.json'

/** 已加载的 scopeName → grammar 注册表（懒加载，单例） */
let registryPromise = null

/** grammar 缓存（EditorPane 预加载后复用） */
const grammarCache = new Map()

/** 全部已注册 scopeName（预加载列表） */
const REGISTERED_SCOPES = [
  'source.rust', 'source.ts', 'source.tsx', 'source.js', 'source.js.jsx',
  'source.json', 'source.yaml', 'text.html.markdown', 'text.html.vue',
]

/**
 * Vue Bundle 注入语法映射表（scopeName → injectTo 目标 scopeName 列表）。
 * vscode-textmate 的 Registry 通过 getInjections 回调实现 injectTo 机制——
 * 注入语法的 JSON 本身只有 injectionSelector（无 injectTo 字段），
 * 需由 RegistryOptions.getInjections 告知哪些 scope 应注入哪些子 grammar。
 * 来源：vue/package.json 的 grammars[].injectTo 字段。
 */
const VUE_INJECTIONS = {
  'text.html.vue': [
    'vue.directives',
    'vue.interpolations',
    'vue.sfc.script.leading-operator-fix',
    'vue.sfc.style.variable.injection',
  ],
  'text.html.markdown': ['markdown.vue.codeblock', 'vue.directives', 'vue.interpolations'],
  'text.html.derivative': ['vue.directives', 'vue.interpolations'],
  'text.pug': ['vue.directives', 'vue.interpolations'],
  'source.mdx': ['mdx.vue.codeblock'],
}

/**
 * 初始化 vscode-textmate Registry（含 oniguruma WASM）。
 * 幂等：多次调用返回同一实例。
 * @returns {Promise<Registry>} 初始化完成的 Registry
 */
export function initTextMate() {
  if (!registryPromise) {
    registryPromise = (async () => {
      // vscode-oniguruma 的 loadWASM 需要传入 WASM 二进制数据
      const wasmResp = await fetch('/onig.wasm')
      if (!wasmResp.ok) {
        // P2-NEW-3 修复：失败后清除 registryPromise 允许重试（避免永久拒绝）
        registryPromise = null
        throw new Error('WASM fetch failed: ' + wasmResp.status)
      }
      const wasmBin = await wasmResp.arrayBuffer()
      try {
        await oniguruma.loadWASM(wasmBin)
      } catch (e) {
        // WASM 加载失败——清除 promise 允许重试
        registryPromise = null
        throw e
      }
      const onigLib = {
        createOnigScanner: (sources) => new oniguruma.OnigScanner(sources),
        createOnigString: (s) => new oniguruma.OnigString(s),
      }
      const registry = new Registry({
        onigLib: Promise.resolve(onigLib),
        loadGrammar: (scopeName) => loadGrammarByScope(scopeName),
        // 实现 injectTo 机制：返回应注入到 scopeName 的子 grammar scope 列表。
        // vscode-textmate 的 IRawGrammar 无 injectTo 字段（仅 VSCode package.json 有），
        // 需通过此回调告知 Registry 注入关系。
        getInjections: (scopeName) => VUE_INJECTIONS[scopeName],
      })
      return registry
    })()
  }
  return registryPromise
}

/**
 * 预加载指定 scope 的 grammar（EditorPane 在创建 CodeMirror 前调用）。
 * @param {string} scopeName - TextMate scopeName
 * @returns {Promise<Object|null>} grammar 实例（纯文本返回 null）
 */
export async function preloadGrammar(scopeName) {
  if (!scopeName) return null
  if (grammarCache.has(scopeName)) return grammarCache.get(scopeName)
  const registry = await initTextMate()
  try {
    const grammar = await registry.loadGrammar(scopeName)
    grammarCache.set(scopeName, grammar)
    return grammar
  } catch (e) {
    grammarCache.set(scopeName, null)
    return null
  }
}

/**
 * 预加载全部已注册语法（应用启动时预热，避免首文件打开延迟）。
 * @returns {Promise<void>}
 */
export async function preloadAllGrammars() {
  await initTextMate()
  for (const scope of REGISTERED_SCOPES) {
    // eslint-disable-next-line no-await-in-loop
    await preloadGrammar(scope)
  }
}

/**
 * 根据 scopeName 加载对应 grammar（Registry loadGrammar 回调）。
 * @param {string} scopeName - TextMate scopeName
 * @returns {Promise<IGrammar|null>} grammar 或 null
 */
async function loadGrammarByScope(scopeName) {
  const def = getGrammarDefinition(scopeName)
  if (!def) {
    return null
  }
  try {
    const raw = JSON.stringify(def)
    const grammar = parseRawGrammar(raw, `${scopeName}.tmLanguage.json`)
    return grammar
  } catch (e) {
    return null
  }
}

/**
 * 获取指定 scopeName 的 grammar 定义（原始 JSON）。
 * @param {string} scopeName - scopeName
 * @returns {Object|null} grammar JSON
 */
function getGrammarDefinition(scopeName) {
  const defs = getGrammarDefinitions()
  return defs[scopeName] || null
}

/**
 * 获取全部 grammar 定义表（scopeName → grammar JSON）。
 * 包含 Vue Bundle 的 7 个语法文件（通过 embeddedLanguages/injectTo 组合）。
 * @returns {Object} scopeName → grammar JSON
 */
function getGrammarDefinitions() {
  return {
    'source.rust': rustGrammar,
    'source.ts': tsGrammar,
    'source.tsx': tsxGrammar,
    // JavaScript 复用 TypeScript grammar（TypeScript 是 JavaScript 的超集）
    'source.js': tsGrammar,
    'source.js.jsx': tsGrammar,
    'source.json': jsonGrammar,
    'source.yaml': yamlGrammar,
    'text.html.markdown': mdGrammar,
    'text.html.vue': vueGrammar,
    // Vue Bundle 附加语法文件（注入语法，通过 getInjections 回调组合）
    // key 必须与 JSON 内 scopeName 字段一致（Registry 按 scopeName 请求）
    'vue.directives': vueDirectives,
    'vue.interpolations': vueInterpolations,
    'vue.sfc.script.leading-operator-fix': vueSfcScriptFix,
    'vue.sfc.style.variable.injection': vueSfcStyleInjection,
    'markdown.vue.codeblock': markdownVue,
    'mdx.vue.codeblock': mdxVue,
  }
}

/**
 * 获取指定文件的 TextMate scopeName。
 * @param {string} fileTypeId - FileType id（来自 fileTypes.js）
 * @returns {string|null} scopeName（null 表示纯文本无高亮）
 */
export function getScopeName(fileTypeId) {
  const map = {
    rust: 'source.rust',
    typescript: 'source.ts',
    typescriptreact: 'source.tsx',
    javascript: 'source.js',
    javascriptreact: 'source.js.jsx',
    vue: 'text.html.vue',
    json: 'source.json',
    yaml: 'source.yaml',
    markdown: 'text.html.markdown',
  }
  return map[fileTypeId] || null
}

/**
 * Tokenize 一行文本（同步——vscode-textmate tokenizeLine 在 WASM 就绪后同步）。
 * @param {string} line - 单行文本（不含换行符）
 * @param {Object} prevState - 上一行的 tokenize 状态（首行为 null）
 * @param {string} scopeName - TextMate scopeName
 * @param {Object} grammar - 预加载的 grammar 实例
 * @returns {{tokens: Array, ruleStack: Object}} token 流 + 状态
 * tokens 格式：[{startIndex, endIndex, scopes}, ...]（tokenizeLine 返回格式）
 */
export function tokenizeLine(line, prevState, scopeName, grammar) {
  if (!grammar) return { tokens: [], ruleStack: null }
  const result = grammar.tokenizeLine(line, prevState)
  return { tokens: result.tokens, ruleStack: result.ruleStack }
}
