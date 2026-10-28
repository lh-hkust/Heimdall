# SimpleDiffViewer 可嵌入 Props 契约（供 vcslog / 下游 change 复用）

> 归属：diff-framework（3.3.3）
> 状态：**稳定契约**（R3 交付，供 vcslog 的 `VcsLogDetailPanel` 嵌入 diff 预览）
> 边界：diff-framework 只交付组件与契约，不修改 vcslog 组件

## 组件位置

`frontend/src/components/diff/SimpleDiffViewer.vue`

## Props

| 名称 | 类型 | 必填 | 默认 | 契约说明 |
|------|------|------|------|----------|
| `diff` | `Object \| null` | 是 | — | `DiffResponse` 结构：`{ path: string, binary: boolean, left_lines: DiffLine[], right_lines: DiffLine[] }`。传 `null` 显示空态。**稳定性：字段只增不减**（`DiffLine.inner_fragments` 为可选扩展）。 |
| `emptyText` | `String` | 否 | `'选择一个变更文件查看 Diff'` | 空态文案。 |
| `selectable` | `Boolean` | 否 | `false` | 是否允许行选择（行级暂存/回滚场景）。为 `true` 时点击行号触发 `select` 事件。 |
| `selectedKeys` | `String[]` | 否 | `[]` | 已选行 key 列表（与 `select` 事件返回的 `key` 对应）。 |
| `highlight` | `String` | 否 | `'by_word'` | 高亮策略：`'by_line'` / `'by_word'` / `'by_char'` / `'none'`。**`by_word`/`by_char` 依赖后端填充 `inner_fragments`**；`by_line`/`none` 仅整行背景色（组件内部 `showInner` 据此跳过行内片段渲染）。 |
| `collapseThreshold` | `Number` | 否 | `6` | 连续 N 行以上未变更折叠为单行省略；`0` 关闭折叠。 |

## Events

| 名称 | payload | 说明 |
|------|---------|------|
| `select` | `{ key: string, mode: 'replace' \| 'toggle' \| 'range' \| 'drag', anchor?: string }` | 行选择事件（仅 `selectable=true` 时触发）。 |

## DiffLine 结构（后端契约）

```ts
interface DiffLine {
  kind: '+' | '-' | ' '      // 新增 / 删除 / 上下文
  left_number: number | null  // 左栏行号（1-based）
  right_number: number | null // 右栏行号（1-based）
  text: string                // 行文本（不含行尾换行）
  inner_fragments?: DiffFragment[]  // 可选：行内 word/char 级差异片段
}

interface DiffFragment {
  start_offset1: number  // text1（左栏）字节偏移
  end_offset1: number
  start_offset2: number  // text2（右栏）字节偏移
  end_offset2: number
}
```

**注意**：`inner_fragments` 的 offset 是 **UTF-8 字节偏移**，不是字符偏移。组件内部用 `TextEncoder`/`TextDecoder` 做字节切片。

## 嵌入示例（vcslog 的 VcsLogDetailPanel）

```vue
<SimpleDiffViewer
  :diff="diffPreview"
  :highlight="'by_word'"
  empty-text="选择提交以查看变更"
/>
```

数据来源：`GET /api/repos/:id/diff/commit/:sha`（返回 `DiffResponse[]`，按文件选取）。

## 稳定性承诺

1. **Props 只增不减**：新增 prop 一律给默认值，不破坏既有调用方。
2. **DiffResponse 结构兼容**：`left_lines`/`right_lines`/`binary`/`path` 字段语义不变。
3. **可选字段**：`inner_fragments` 缺失时组件降级为纯文本渲染（不报错）。
4. **不引入全局副作用**：组件不使用全局 store，纯 props 驱动。