# Comet Native dispatch-verifier 检查计划指纹匹配

## 异常现象
Builder 提交后进入 Verify，`dispatch-verifier` 反复报 `Native check input changed after the candidate was built; the change returned to Build for a new candidate`，导致循环无法派发验证者。

## 根因
dispatch-verifier 的 `checks` 列表必须与候选构建时（builder-handoff 提交时）记录的检查计划**字节级一致**：
- 若 builder-handoff 的 `verification_checks: []`（空计划），则 dispatch-verifier 必须提交 `checks: []`（空），非空即报指纹不匹配。
- 若 builder-handoff 提供非空 `verification_checks`，则 dispatch 必须逐字复制同一 JSON（字段顺序、缩进、键值都一致），从 continuation 模板提取也可能被拒。

## 正确流程
1. builder-handoff 使用 `verification_checks: []`（不预置 Runtime 计划）。
2. dispatch-verifier 提交 `checks: []` —— 成功派发验证者。
3. 派发后通过 verifier-response 的 `request-checks` 动态请求需要的检查（如 build-frontend / build-backend / a33-static-check），由 Runtime 执行。
4. 检查全部通过后提交最终结果。

## 关键教训
- **空计划配空 dispatch**，非空计划须逐字复制，混合必然触发指纹不匹配。
- `request-checks` 是验证者主动请求检查的正规通道，不要试图在 dispatch 时塞检查。
- Runtime 执行结果保存在 `.comet/runtime/native/changes/<name>/state.json`，可通过检查 `status: passed` + `exitCode: 0` 确认。
