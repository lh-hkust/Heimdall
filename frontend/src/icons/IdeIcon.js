/**
 * IntelliJ 经典 UI 风格 SVG 图标组件
 *
 * 所有图标使用 SVG 内联，通过 currentColor 适配主题。
 * 图标尺寸默认 16x16px，对齐 IntelliJ 经典 UI 图标尺寸。
 */

export default {
  name: 'IdeIcon',
  props: {
    size: { type: Number, default: 16 },
  },
}
