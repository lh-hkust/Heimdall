# 发布流程（Heimdall）

## 版本号规范

遵循 [SemVer](https://semver.org/lang/zh-CN/)：`主.次.修订`（当前版本 `0.1.0`）。

- 破坏性变更 → 主版本 +1（0.x 阶段破坏性变更 → 次版本 +1）
- 新功能（向后兼容）→ 次版本 +1
- 缺陷修复 → 修订版本 +1

## 发布流程

1. **更新 CHANGELOG.md**
   在文件头部新增版本条目（Keep a Changelog 结构）：

   ```markdown
   ## [0.2.0] - <YYYY-MM-DD>
   ```

   实现细节收敛为摘要，完整验收证据指向 `docs/comet/changes/rebased-web-git-tool/verification.md`。

2. **确认两端版本一致**（版本单一源）
   手动核对以下两处的 `version` 字段（或直接执行步骤 4 的 `bash run-verification.sh`，脚本开头会自动校验并阻止不一致）：

   - 后端：`backend/Cargo.toml`
   - 前端：`frontend/package.json`

   两者必须相同；不一致时先对齐版本号再继续。

3. **打 tag**

   ```bash
   git tag v0.1.0
   ```

   当前计划：**Phase 1 完成后打首个 tag `v0.1.0`**。之后每次发布按新版本号打 tag。

4. **构建验证**

   ```bash
   bash run-verification.sh
   ```

   脚本会启动 release 后端（`HEIMDALL_PORT=2652`）并运行全部 E2E 套件；全部通过方可发布。

5. **推送**

   ```bash
   git push origin main --tags
   ```

   推送后 CI（`.github/workflows/ci.yml`）会在 Windows / Linux / macOS 三平台矩阵上复验。

## 版本一致性校验

`run-verification.sh` 开头已内置前后端版本一致性检查（对比 `backend/Cargo.toml` 与 `frontend/package.json` 的 `version` 字段），不一致时立即失败并退出。发布前以该检查通过为准。
