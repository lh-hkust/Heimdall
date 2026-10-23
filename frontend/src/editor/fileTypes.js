/**
 * Copyright (c) 2026 Heimdall Project.
 * All rights reserved.
 *
 * 文件类型识别——扩展名 → FileType 映射表（对齐 Rebased FileType 抽象）。
 * 静态声明，不运行时探测文件内容。二进制文件通过 VFS encoding:"hex" 标识识别。
 */

/**
 * @typedef {Object} FileType
 * @property {string} id - FileType 唯一标识
 * @property {string} name - 显示名
 * @property {string} icon - Element Plus 图标名（用于 Tab 标签）
 * @property {string|null} scopeName - TextMate scopeName（null 表示纯文本，无高亮）
 * @property {boolean} binary - 是否二进制文件
 */

/** 扩展名 → FileType 映射表 */
const EXTENSION_MAP = {
  '.rs': { id: 'rust', name: 'Rust', icon: 'Document', scopeName: 'source.rust', binary: false },
  '.ts': { id: 'typescript', name: 'TypeScript', icon: 'Document', scopeName: 'source.ts', binary: false },
  '.tsx': { id: 'typescriptreact', name: 'TypeScript React', icon: 'Document', scopeName: 'source.tsx', binary: false },
  '.js': { id: 'javascript', name: 'JavaScript', icon: 'Document', scopeName: 'source.js', binary: false },
  '.jsx': { id: 'javascriptreact', name: 'JavaScript React', icon: 'Document', scopeName: 'source.js.jsx', binary: false },
  '.vue': { id: 'vue', name: 'Vue', icon: 'Document', scopeName: 'text.html.vue', binary: false },
  '.json': { id: 'json', name: 'JSON', icon: 'Document', scopeName: 'source.json', binary: false },
  '.yaml': { id: 'yaml', name: 'YAML', icon: 'Document', scopeName: 'source.yaml', binary: false },
  '.yml': { id: 'yaml', name: 'YAML', icon: 'Document', scopeName: 'source.yaml', binary: false },
  '.md': { id: 'markdown', name: 'Markdown', icon: 'Document', scopeName: 'text.html.markdown', binary: false },
  '.markdown': { id: 'markdown', name: 'Markdown', icon: 'Document', scopeName: 'text.html.markdown', binary: false },
}

/** 二进制文件扩展名集合 */
const BINARY_EXTENSIONS = new Set([
  '.png', '.jpg', '.jpeg', '.gif', '.bmp', '.ico', '.webp', '.tiff', '.svg',
  '.pdf', '.zip', '.gz', '.tar', '.7z', '.rar', '.bz2',
  '.exe', '.dll', '.so', '.dylib', '.a', '.lib',
  '.class', '.jar', '.war',
  '.mp3', '.mp4', '.avi', '.mov', '.wav', '.flv',
  '.woff', '.woff2', '.ttf', '.otf', '.eot',
])

/** 纯文本 FileType（未知扩展名 fallback） */
const PLAINTEXT = { id: 'plaintext', name: 'Plain Text', icon: 'Document', scopeName: null, binary: false }

/** 大文件阈值（字节）——超过此值显示占位提示，不加载内容 */
export const LARGE_FILE_THRESHOLD = 10 * 1024 * 1024 // 10 MB

/**
 * 根据文件路径识别文件类型。
 * @param {string} path - 文件相对路径
 * @returns {FileType} 文件类型
 */
export function detectFileType(path) {
  const ext = getExtension(path).toLowerCase()
  if (BINARY_EXTENSIONS.has(ext)) {
    return { id: 'binary', name: 'Binary', icon: 'Document', scopeName: null, binary: true }
  }
  return EXTENSION_MAP[ext] || PLAINTEXT
}

/**
 * 获取文件扩展名（含点号）。
 * @param {string} path - 文件路径
 * @returns {string} 扩展名（如 '.rs'），无扩展名返回空字符串
 */
function getExtension(path) {
  const idx = path.lastIndexOf('.')
  if (idx === -1) return ''
  // 排除目录名中的点（如 `foo.bar/baz`）
  const slashIdx = path.lastIndexOf('/')
  const backslashIdx = path.lastIndexOf('\\')
  const lastSep = Math.max(slashIdx, backslashIdx)
  if (idx < lastSep) return ''
  return path.slice(idx)
}

/**
 * 获取文件名（不含目录路径）。
 * @param {string} path - 文件路径
 * @returns {string} 文件名
 */
export function getFileName(path) {
  const normalized = path.replace(/\\/g, '/')
  const idx = normalized.lastIndexOf('/')
  return idx === -1 ? normalized : normalized.slice(idx + 1)
}
