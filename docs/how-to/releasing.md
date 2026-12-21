# 发布流程（Heimdall）

## 版本号规范

遵循 [SemVer](https://semver.org/lang/zh-CN/)：`主.次.修订`（当前版本 `0.3.0`）。

- 破坏性变更 → 主版本 +1（0.x 阶段破坏性变更 → 次版本 +1）
- 新功能（向后兼容）→ 次版本 +1
- 缺陷修复 → 修订版本 +1

## 发行产物构建

一键构建脚本（需 Rust 工具链、Node.js、NSIS `makensis` 已加入 PATH）：

```bash
bash scripts/build-dist.sh
```

Windows 无 Git Bash 环境可用 PowerShell 镜像脚本（参数为 `-SkipFrontend` / `-SkipNsis`）：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-dist.ps1
```

产物输出到 `release/`（gitignore）：

| 产物 | 说明 |
|------|------|
| `heimdall-<version>-win-x64.zip` | 便携版（目录结构包：`heimdall.exe` + README + 图标 + PORTABLE.txt） |
| `heimdall-setup-<version>-win-x64.exe` | NSIS 安装包（中英双语向导、路径选择、卸载确认删除数据） |
| `*.sha256` | 每个产物的 SHA-256 校验和 |

参数：

- `--skip-frontend`：跳过前端构建与后端重编译（复用既有 `backend/target/release/heimdall.exe`）
- `--skip-nsis`：仅产出便携版（不编译安装包）

前置依赖：Rust 工具链（`cargo`）、Node.js（`npm`）、NSIS 3.x（`makensis` 在 PATH 或自动探测 `%LOCALAPPDATA%\tauri\NSIS`、Program Files 位置）。脚本会校验前后端版本一致、检测依赖缺失并给出指引。

校验产物完整性（两版本脚本的 `.sha256` sidecar 均为 LF 行尾的 sha256sum 标准格式，可直接校验）：

```bash
cd release && sha256sum -c *.sha256
```

> `release/` 已 gitignore，不入库；产物由 CI `build-dist` job 在 windows runner 上自动产出并上传 artifact。

## 发布流程

1. **更新 CHANGELOG.md**
   在文件头部新增版本条目（Keep a Changelog 结构）：

   ```markdown
   ## [0.2.0] - <YYYY-MM-DD>
   ```

   实现细节收敛为摘要，完整验收证据见 `CHANGELOG.md` 各版本条目。

2. **确认两端版本一致**（版本单一源）
   手动核对以下两处的 `version` 字段（或直接执行步骤 4 的 `bash scripts/run-verification.sh`，脚本开头会自动校验并阻止不一致）：

   - 后端：`backend/Cargo.toml`
   - 前端：`frontend/package.json`

   两者必须相同；不一致时先对齐版本号再继续。

3. **打 tag**

   ```bash
   git tag v<x.y.z>
   ```

   每次发布按 SemVer 规则递增版本号并打 tag（当前版本 `0.3.0`）。

4. **构建验证**

   ```bash
   bash scripts/run-verification.sh
   ```

   脚本会启动 release 后端（`HEIMDALL_PORT=2652`）并运行全部 E2E 套件；全部通过方可发布。

5. **构建发行产物**

   ```bash
   bash scripts/build-dist.sh
   ```

   产出便携版 zip 与安装包 exe（含 sha256）。CI（`.github/workflows/ci.yml`）的 `build-dist` job 也会在 windows runner 上自动产出并上传 artifact。

6. **推送**

   ```bash
   git push origin main --tags
   ```

   推送后 CI（`.github/workflows/ci.yml`）会在 Windows / Linux / macOS 三平台矩阵上复验。

7. **验证 tag 推送成功**

   ```bash
   git ls-remote --tags origin v<x.y.z>
   ```

   预期输出包含刚推送的 tag 哈希；若输出为空，说明 tag 未推送到远程，立即重新执行 `git push origin v<x.y.z>`。

## 版本一致性校验

`scripts/run-verification.sh` 开头已内置前后端版本一致性检查（对比 `backend/Cargo.toml` 与 `frontend/package.json` 的 `version` 字段），不一致时立即失败并退出。`scripts/build-dist.sh` 同样内置该校验。发布前以该检查通过为准。
