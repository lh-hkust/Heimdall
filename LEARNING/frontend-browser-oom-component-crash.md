# 前端浏览器 OOM 崩溃定位（Target crashed）

## 异常现象
打开项目后浏览器标签页崩溃（Playwright 报 `Target crashed` / `locator.count: Target crashed`），页面无 console 错误，API 层正常（curl 直接调用 API 全部返回 200）。只有挂载特定 Vue 组件后才崩溃。

## 根因
`GitWorkspace` 组件一次性集成了全部现有 Git 功能组件（ChangeFileList、CommitEditor、CommitHistory、BranchSelector、多个 Dialog 等），组件挂载时的数据流触发响应式循环/渲染风暴，导致浏览器渲染进程 OOM。崩溃发生在组件挂载瞬间，因此 console 无错误记录。

## 定位方法（二分法）
1. **API 先行隔离**：先用 page.evaluate 直接调用后端 API（POST /projects、GET tree），确认数据层正常 → 排除后端问题。
2. **简化组件**：把 `GitWorkspace` 逐步替换为最小模板（仅 `<ProjectTreeView>`），崩溃消失 → 确认是某子组件引发。
3. **分批恢复**：先恢复轻量自定义变更列表（不引旧组件），验证通过后保留。

## 解决方式
不强行迁移全部旧组件（ChangeFileList 等），改为 GitWorkspace 内嵌**自定义轻量变更列表/提交历史组件**（约 200 行），复用 repo store 数据，功能等价且稳定。

## 关键教训
- 浏览器 tab 崩溃（Target crashed）通常是 OOM，优先怀疑响应式循环/巨型组件树，而不是后端或网络。
- 页面无 console 错误 + API 正常时，用"简化组件二分法"定位渲染崩溃根因。
- 迁移旧组件到新框架时，若触发崩溃，优先用等价的轻量自定义组件替代，不必强行保留旧实现。
