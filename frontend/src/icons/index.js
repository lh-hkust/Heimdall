/**
 * IntelliJ 经典 UI 风格 SVG 图标组件集
 *
 * 所有图标使用 SVG 内联，通过 currentColor 适配主题。
 * 图标尺寸默认 16x16px，对齐 IntelliJ 经典 UI 图标尺寸。
 * 还原 IntelliJ IDEA 经典图标的简洁线条风格。
 */

import { h, defineComponent } from 'vue'

function svgIcon(name, paths, defaultSize) {
  const size = defaultSize || 16
  return defineComponent({
    name: 'Ide' + name + 'Icon',
    props: {
      size: { type: Number, default: size },
    },
    setup(props) {
      return () =>
        h(
          'svg',
          {
            class: 'ide-icon',
            width: props.size,
            height: props.size,
            viewBox: '0 0 16 16',
            fill: 'currentColor',
            xmlns: 'http://www.w3.org/2000/svg',
            'aria-hidden': 'true',
          },
          paths.map(function (d) {
            return h('path', { d: d })
          })
        )
    },
  })
}

// 文件夹图标（项目树目录节点）
export const FolderIcon = svgIcon('Folder', [
  'M1.5 2.5h4l1.5 2h7.5a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1z',
])

// 文件图标（项目树文件节点）
export const FileIcon = svgIcon('File', [
  'M3 1.5h6l4 4v9a.5.5 0 0 1-.5.5h-9.5a.5.5 0 0 1-.5-.5v-12a.5.5 0 0 1 .5-.5zM9 2v3h3l-3-3z',
])

// 打开项目图标
export const OpenProjectIcon = svgIcon('OpenProject', [
  'M2 3h4l1.5 2H14v9H2V3zm1 1v9h10V6H7L5.5 4H3z',
])

// 设置齿轮图标
export const SettingsIcon = svgIcon('Settings', [
  'M8 5.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zm0 1a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3z',
  'M8 1l1 2.2 2.4-.5-.5 2.4L13 6l-2.1 1 .5 2.4-2.4-.5L8 11l-1-2.1-2.4.5.5-2.4L3 6l2.1-1L4.6 2.6l2.4.5L8 1z',
])

// 刷新图标
export const RefreshIcon = svgIcon('Refresh', [
  'M8 3a5 5 0 1 0 4.5 2.8l-.9.5A4 4 0 1 1 8 4v2l3-2.5L8 1v2z',
])

// 主题切换图标
export const ThemeIcon = svgIcon('Theme', [
  'M8 1a7 7 0 1 0 0 14A7 7 0 0 0 8 1zm0 1v12a6 6 0 0 1 0-12z',
])

// Git 分支图标
export const GitBranchIcon = svgIcon('GitBranch', [
  'M4 2a2 2 0 1 0 0 4 2 2 0 0 0 0-4zm0 1a1 1 0 1 1 0 2 1 1 0 0 1 0-2zM4 10a2 2 0 1 0 0 4 2 2 0 0 0 0-4zm0 1a1 1 0 1 1 0 2 1 1 0 0 1 0-2zM12 2a2 2 0 1 0 0 4 2 2 0 0 0 0-4zm0 1a1 1 0 1 1 0 2 1 1 0 0 1 0-2zM4 6v2a4 4 0 0 0 4 4h4',
])

// 变更列表图标
export const ChangesIcon = svgIcon('Changes', [
  'M2 3h12v10H2V3zm1 1v8h10V4H3zm2 2h6v1H5V6zm0 2h6v1H5V8z',
])

// 提交图标
export const CommitIcon = svgIcon('Commit', [
  'M8 3a3 3 0 1 0 0 6 3 3 0 0 0 0-6zm0 1a2 2 0 1 1 0 4 2 2 0 0 1 0-4zM8 9v6M3 12h10',
])

// 新建文件图标
export const NewFileIcon = svgIcon('NewFile', [
  'M8 2v5h5M8 7l5-5M3 14h10v-4',
  'M2 3h6v1H3v9h10V8h1v6H2V3z',
])

// 删除图标
export const DeleteIcon = svgIcon('Delete', [
  'M5 2h6l1 2h3v1h-1v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V5H2V4h3l1-2zm1 1l-.5 1h5L10 3H6zM4 5v9h8V5H4z',
])

// 重命名图标
export const RenameIcon = svgIcon('Rename', [
  'M2 12h12v1H2v-1zm2-9h4l6 6-4 4-6-6V3zm1 1v4.5l5 5L14.5 9l-5-5H5zm2 1l4 4-1 1-4-4 1-1z',
])

// 复制路径图标
export const CopyPathIcon = svgIcon('CopyPath', [
  'M4 2h7l3 3v9H4V2zm1 1v10h8V6h-3V3H5zm1 1h3v1H6V4zm0 2h5v1H6V6zm0 2h5v1H6V8zm0 2h5v1H6v-1z',
])

// 关闭图标
export const CloseIcon = svgIcon('Close', [
  'M4 4l8 8M12 4l-8 8',
])

// 收起箭头图标
export const CollapseIcon = svgIcon('Collapse', [
  'M3 6l5 5 5-5',
])

// 展开箭头图标
export const ExpandIcon = svgIcon('Expand', [
  'M3 10l5-5 5 5',
])

// 齿轮（工具窗口标题栏）
export const GearIcon = svgIcon('Gear', [
  'M8 5.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zm0 1a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3z',
  'M8 1l1 2.2 2.4-.5-.5 2.4L13 6l-2.1 1 .5 2.4-2.4-.5L8 11l-1-2.1-2.4.5.5-2.4L3 6l2.1-1L4.6 2.6l2.4.5L8 1z',
])

// Heimdall 应用图标
export const HeimdallIcon = svgIcon('Heimdall', [
  'M8 1L2 4v8l6 3 6-3V4l-6-3zm0 1.2L13 5v6.5L8 14l-5-2.5V5l5-2.8z',
  'M8 4L4.5 6v4L8 12l3.5-2V6L8 4z',
])

// 搜索图标
export const SearchIcon = svgIcon('Search', [
  'M7 2a5 5 0 1 0 0 10A5 5 0 0 0 7 2zm0 1a4 4 0 1 1 0 8 4 4 0 0 1 0-8zm4.5 7.5l3 3',
])

// 克隆图标
export const CloneIcon = svgIcon('Clone', [
  'M2 3h5v5H2V3zm7 0h5v5H9V3zM3 4v3h3V4H3zm7 0v3h3V4h-3zM2 9h5v5H2V9zm7 0h5v5H9V9zm-6 1v3h3v-3H3zm7 0v3h3v-3h-3z',
])

// 全屏图标
export const FullScreenIcon = svgIcon('FullScreen', [
  'M2 2h5v1H3v4H2V2zm12 0v5h-1V3h-4V2h5zM2 14V9h1v4h4v1H2zm12 0H9v-1h4V9h1v5z',
])

// 项目视图图标（工具窗口 stripe）
export const ProjectViewIcon = svgIcon('ProjectView', [
  'M2 3h12v10H2V3zm1 1v8h10V4H3zm2 2h6v1H5V6zm0 2h4v1H5V8z',
])

// 终端图标
export const TerminalIcon = svgIcon('Terminal', [
  'M2 3h12v10H2V3zm1 1v8h10V4H3zm2 2l2 2-2 2M8 9h3',
])

// 菜单图标
export const MenuIcon = svgIcon('Menu', [
  'M2 4h12v1H2V4zm0 3h12v1H2V7zm0 3h12v1H2v-1z',
])

export default {
  FolderIcon,
  FileIcon,
  OpenProjectIcon,
  SettingsIcon,
  RefreshIcon,
  ThemeIcon,
  GitBranchIcon,
  ChangesIcon,
  CommitIcon,
  NewFileIcon,
  DeleteIcon,
  RenameIcon,
  CopyPathIcon,
  CloseIcon,
  CollapseIcon,
  ExpandIcon,
  GearIcon,
  HeimdallIcon,
  SearchIcon,
  CloneIcon,
  FullScreenIcon,
  ProjectViewIcon,
  TerminalIcon,
  MenuIcon,
}
