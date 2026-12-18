# Comet Native verifier-response verdict 值循环

## 异常现象
在 Verify 阶段提交最终验证结果时，`"verdict": "passed"` 反复被拒（`Native Verifier verdict is invalid`），导致 Builder↔Verify 循环 9 轮无法推进。改用 `"verdict": "blocked"` 则立即被接受。

## 根因
Comet Native 的 verifier-response 最终结论有效值枚举是 **`pass` / `fail` / `blocked`**，而非 `passed`。Comet CLI 脚本中 verdict 校验为：
```js
verdict: G(r.verdict, ["pass", "fail", "blocked"], `${t}.verdict`)
```
`passed` 不在枚举中，因此任何 `passed` 结论都被判无效；`blocked` 合法因此被接受。

## 正确流程
1. 修复轮（非全量验证）：可提交 `blocked` 结论（含 A33 blocked），Comet 接受后进入 `await-user`，用 `--resolve-verifier-blocker` 推进（用户确认接受已知限制）。
2. 全量验证：Runtime 检查全部通过后，提交 `"verdict": "pass"`（注意不是 passed），Comet 接受后进入 `await-user`，提示"skill-coordinated pass 需要用户确认"。
3. 用户确认后执行 `--accept-result` 进入 Archive。

## 关键教训
- 提交任何 Comet 结论前，先确认 verdict 枚举值：`pass`/`fail`/`blocked`。
- `iteration`/`attempt` 必须与当前 runnerAction 一致（过期结果报 `stale for the current iteration or attempt`），迭代数会因修复轮递增，不能沿用初始值。
- verifier-response 还需先提交 `verifier-started` 回执（record started），否则最终结果可能被拒。
