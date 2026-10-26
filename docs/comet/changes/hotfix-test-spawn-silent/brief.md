# 目标

修复测试缺陷：E2E / 后端集成测试在 Windows 上频繁弹出 CMD 控制台窗口（标题含 `D:\DevOps\SCM\Git\ucrt64\bin`，即本机 git.exe 所在目录），并修复由此引发的 git add/commit 偶发失败（错误 2147942632 = 0x800700e8 ERROR_NO_DATA）。所有测试子进程须静默执行，不干扰前台任务。

# 范围

## 根因分析

1. **CMD 弹窗**：测试套件通过 Node `spawnSync('git', ...)`（`helpers.mjs` 的 `gitIn`、`phase2-*`/`phase3-*` 的 `gitRaw`）与后端 Rust 单测 `std::process::Command::new("git")`（`git_executor.rs` 的 `setup_temp_repo`/`large_output_no_deadlock`）直接 spawn git。git.exe 是 console 子系统程序；当父进程**无控制台**（CI 无窗口会话、PowerShell `Start-Job`、GUI 子系统二进制、`cargo test` 从无窗口会话派生）时，Windows 为 console 子进程**新建可见控制台窗口**，窗口标题 = git.exe 所在目录。Node 的 `spawnSync`/`spawn` 默认 `windowsHide: false`（Node 文档明示 Default: false），未显式设置 `windowsHide: true` 就会弹窗。后端 `ProcessExecutor` 已正确设置 `CREATE_NO_WINDOW`，但**测试代码路径**（Rust 单测里的 `std::process::Command` 直接 spawn）未设置。

2. **0x800700e8 (ERROR_NO_DATA)**：git.exe（ucrt64/MSYS2 变体，依赖 `usr/bin/msys-2.0.dll`）的 MSYS2 运行时在**无控制台 + 管道 stdio** 下 spawn 孙进程（`git-upload-pack`、`git-remote-http`、hook 脚本、`git-askpass` 等）时，`CreateProcessW` 返回 ERROR_NO_DATA。这是已知的 MSYS2/Cygwin 行为：console 子进程从无控制台父进程创建时会申请新控制台，若被抑制或管道接管失败，孙进程数据写入失败。用户看到的错误弹窗格式「出现错误 2147942632 (0x800700e8) (启动“"git" add file.txt”时)」是 **MSYS2 运行时的 fork/spawn 失败弹窗**（中文 locale），非 Node 的 ENOENT 报错格式。

3. **并发重复执行**：`run-verification.sh` 与 `scripts/run-verification.ps1` 是**镜像脚本**但套件列表**不一致**——ps1 缺 7 个套件（credential-store、editor-framework、file-indexing、phase3-e2e、phase3-ui-smoke、project-model、settings-general）。若用户两侧交替运行会重复/遗漏执行。另外未跟踪的调试残留文件（`debug-probe.mjs`、`editor-framework-ipv4-tmp.mjs`）含相同测试逻辑，不应入库。

## 修复目标

- 前端所有 `spawnSync('git', ...)` 调用统一显式 `windowsHide: true`（Windows 静默，非 Windows 无害）
- 后端 Rust 单测中的 `std::process::Command::new("git")` 统一加 `CREATE_NO_WINDOW`（Windows）
- `scripts/run-verification.ps1` 补全缺失的 7 个套件，与 `run-verification.sh` 对齐
- 删除未跟踪调试残留文件（`frontend/tests/debug-probe.mjs`、`frontend/tests/editor-framework-ipv4-tmp.mjs`）

## 验收

- 全量验证 `bash run-verification.sh` 通过（Windows 本地）
- 后端 `cargo test`（dev + release）通过
- 无 CMD 弹窗：验证期间不出现标题为 git 目录的控制台窗口
