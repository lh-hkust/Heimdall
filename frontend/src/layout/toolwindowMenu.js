/**
 * 工具窗口右键菜单项组装（stripe 按钮 / 工具窗口标题栏共用）。
 *
 * R3 审计 P1「工具窗口无右键菜单（移动到/隐藏/浮动/拆分）」修复的状态层：
 * 菜单项直接映射工具窗口 store 的原子动作，UI 组件只负责渲染与定位。
 * 勾选态来自 store，所以 View 菜单与右键菜单看到的是**同一个**可见性状态。
 */
export function isWindowVisible(tw, id) {
  const win = tw.windowById(id)
  if (!win) return false
  if (win.side === 'left') return tw.activeLeft === id && tw.leftExpanded
  if (win.side === 'right') return tw.activeRight === id && tw.rightExpanded
  return tw.activeBottom === id && tw.bottomExpanded
}

/** 组装某个工具窗口的右键菜单（Hide / Move Left|Right|Bottom / Float / View 勾选）。 */
export function buildToolWindowMenu(tw, id) {
  const win = tw.windowById(id)
  if (!win) return []
  const floating = tw.floating?.id === id
  const visible = isWindowVisible(tw, id)
  return [
    { key: 'hide', title: '隐藏', run: () => tw.hide(id) },
    { key: 'sep1', separator: true },
    { key: 'move-left', title: '移动到左栏', disabled: win.side === 'left', run: () => tw.moveToSide(id, 'left') },
    { key: 'move-right', title: '移动到右栏', disabled: win.side === 'right', run: () => tw.moveToSide(id, 'right') },
    { key: 'move-bottom', title: '移动到底部', disabled: win.side === 'bottom', run: () => tw.moveToSide(id, 'bottom') },
    {
      key: 'float',
      title: floating ? '取消浮动（停靠回原栏）' : '浮动窗口',
      checked: floating,
      run: () => (floating ? tw.dockWindow() : tw.floatWindow(id)),
    },
    { key: 'sep2', separator: true },
    {
      key: 'view',
      title: visible ? '隐藏（View 菜单取消勾选）' : '显示（View 菜单勾选）',
      checked: visible,
      run: () => tw.toggle(id),
    },
  ]
}

/** 空栏右键菜单：给出可执行的下一步，而不是什么都没有。 */
export function buildEmptyStripeMenu(side) {
  const sideLabel = side === 'left' ? '左栏' : side === 'right' ? '右栏' : '底栏'
  return [
    { key: 'empty', title: `${sideLabel}暂无工具窗口`, disabled: true },
    { key: 'tip', title: '视图 → 工具窗口 可开启', disabled: true },
  ]
}