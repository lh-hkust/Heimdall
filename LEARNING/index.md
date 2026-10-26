# 项目经验

以下为在此项目工作的经验, 详情只在必要时按需阅读。

# 执行异常及解决方式
1. Comet Native 验证循环-犯错次数<2>: Comet 的 verifier-response 最终结论值不是 `passed` 而是 `pass`/`fail`/`blocked`；修复轮中 `passed` 被拒，`blocked`+resolve 可推进，最终全量验证用 `pass` + `--accept-result` 进入归档。详情见: <LEARNING/comet-native-verdict-pass-loop.md>
2. dispatch-verifier 检查指纹-犯错次数<2>: dispatch-verifier 的 checks 必须与候选构建时（builder-handoff verification_checks）字节级一致；空 verification_checks 须配空 dispatch，非空须逐字复制，从 status 模板提取也可能被拒。详情见: <LEARNING/comet-native-dispatch-check-fingerprint.md>
3. 浏览器 OOM 崩溃定位-犯错次数<1>: 复杂 Vue 组件（GitWorkspace 集成全部 Git 组件）导致浏览器 tab 崩溃（Target crashed）；二分法简化组件隔离根因后，改为自定义轻量组件。详情见: <LEARNING/frontend-browser-oom-component-crash.md>
4. Comet 产物与 Git 分支合并-犯错次数<1>: Comet 推进状态会更新 comet-state.yaml/verification.md，需入库提交；合并 main 到特性分支时 window-bounds 与 vfs 路由冲突需手工共存解决。详情见: <LEARNING/comet-artifacts-branch-merge-conflict.md>
5. Comet Classic hotfix 初始化与归档-犯错次数<1>: `comet init --workflow classic` 会改写 .comet/config.yaml 破坏 Native（需还原）；无 delta change 的 .openspec.yaml 须含 schema: spec-driven + skip_specs: true；change 语言默认 en 与项目 zh-CN 不匹配须 set language zh-CN；worktree 构建优先复制主仓库 node_modules+dist（npm ci 因 fsevents 损坏失败）；squash merge 会带回分支历史已删除的 Comet 会话产物（builder-handoff.json 等）须清理。详情见: <LEARNING/comet-classic-hotfix-init-archive-pitfalls.md>
