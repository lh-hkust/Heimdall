## Approach

按 `docs/same-pattern-sweep.md` 5 步流程修复每个模式：抽象底层模式 → 全仓 grep → 修全部实例
→ 分支驱动验证 → commit message 记录扩散范围。

### 修复方案（每个模式 1 个方案，无多方案对比）

#### 模式 B/G：update_settings save 错误处理

**底层模式**：同类写端点（update_general_settings 已是基线）save 失败必须 `map_err` 返回 500，
不能 `if let Err(e)` 静默吞（返回 200 让客户端误以为成功）。

**修复**（`backend/src/api.rs:3804`）：

```rust
// 原：
if let Err(e) = config.save_atomic().await {
    eprintln!("save_atomic failed: {}", e);
}

// 改为：
config.save_atomic().await.map_err(|e| {
    eprintln!("save_atomic failed: {}", e);
    AppError::internal("配置保存失败")
})?;
```

对齐 `update_general_settings`（`api.rs:2503`）的 `map_err` 模式。

#### 模式 C：collect_indexable_files_recursive 深度限制

**底层模式**：递归 `std::fs::read_dir` 无深度限制，符号链接环/极深目录栈溢出 panic。

**修复**（`backend/src/indexing/mod.rs:699`）：加 `max_depth: usize` 参数 + 深度上限 32 +
符号链接跳过：

```rust
const MAX_SCAN_DEPTH: usize = 32;

fn collect_indexable_files_recursive(
    project_root: &Path,
    rel: &Path,
    out: &mut Vec<(String, PathBuf)>,
    depth: usize,
) {
    if depth > MAX_SCAN_DEPTH {
        eprintln!("Heimdall Indexing: 目录深度超过 {}，跳过 {}", MAX_SCAN_DEPTH, rel.display());
        return;
    }
    let dir_abs = project_root.join(rel);
    let entries = match std::fs::read_dir(&dir_abs) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let entry_path = entry.path();
        let file_type = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        // 跳过符号链接（防止环）
        if file_type.is_symlink() {
            continue;
        }
        let rel_child = rel.join(entry.file_name());
        if file_type.is_dir() {
            collect_indexable_files_recursive(project_root, &rel_child, out, depth + 1);
        } else if file_type.is_file() {
            out.push((rel_child.to_string_lossy().replace('\\', "/"), entry_path));
        }
    }
}
```

调用点 `mod.rs:695` 改为 `collect_indexable_files_recursive(project_root, Path::new(""), &mut files, 0);`

`collect_indexable_files`（包装函数，已在 `spawn_blocking` 内）保持同步 `std::fs::read_dir`
（不在 async 路径，已通过 spawn_blocking 隔离），仅加深度限制。

#### 模式 E：cancel_and_clear 锁顺序统一

**底层模式**：`start_scan` 锁顺序 `dirty → indices → handles`，`cancel_and_clear` 顺序
`handles → indices → dirty → roots`，相反。当前各锁块独立（无嵌套）无死锁，但顺序不一致是
维护陷阱（未来加嵌套即死锁）。

**修复**（`backend/src/indexing/mod.rs:443`）：调整 `cancel_and_clear` 块顺序为
`dirty → indices → handles → roots`：

```rust
pub async fn cancel_and_clear(&self, project_key: &str) {
    // 1. 取消扫描（handles 块独立，标记 cancel）
    {
        let handles = self.scan_handles.lock().unwrap();
        if let Some(handle) = handles.get(project_key) {
            handle.cancel.store(true, Ordering::SeqCst);
        }
    }
    // 异步等待扫描退出（5s 超时）
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let done = {
            let handles = self.scan_handles.lock().unwrap();
            handles.get(project_key).map(|h| h.done.load(Ordering::SeqCst)).unwrap_or(true)
        };
        if done || std::time::Instant::now() >= deadline { break; }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // 2. 统一锁顺序：dirty → indices → handles → roots
    {
        let mut dirty = self.dirty.lock().unwrap();
        dirty.remove(project_key);
    }
    {
        let mut indices = self.indices.lock().unwrap();
        if let Some(index) = indices.get_mut(project_key) { index.clear(); }
        indices.remove(project_key);
    }
    {
        let mut handles = self.scan_handles.lock().unwrap();
        handles.remove(project_key);
    }
    {
        let mut roots = self.project_roots.lock().unwrap();
        roots.remove(project_key);
    }
}
```

#### 模式 I：补 traversal E2E + UI 数据流断言

**底层模式**：verification.md "passed" 大量基于"代码审查确认"非测试执行；E2E 覆盖了"名字"
没覆盖"另一分支"。

**修复**：新增 `frontend/tests/audit-sweep-test.mjs`：
- A12 traversal E2E：indexing=false 时 `/api/search/content` 走 traversal 分支，断言
  `mode=traversal` + 结果不丢失
- UI 数据流断言：Playwright 打开 RepoView 搜索面板，断言搜索结果 DOM 渲染（不只测 API）
- update_settings 端口泄漏断言：写入 settings 后 `config.toml` 不含 env `HEIMDALL_PORT` 值

接入 `run-verification.sh`（唯一全量入口）。

#### 模式 J：file-indexing verification.md 同步

**修复**（`docs/comet/changes/file-indexing/verification.md`）：
- 测试数修正为实际数（重新统计 backend 单测 + E2E 套件数）
- A12 reason 由"代码审查确认"改为"audit-sweep-test.mjs traversal E2E 实证"
- 标注：本 change 不重跑 file-indexing Comet 流程（已归档），仅更新 verification.md

#### 模式 K：tray/vfs taskkill windowsHide

**底层模式**：所有 `spawnSync('taskkill'/'tasklist'/'git'/...)` 在无控制台父进程下会弹 CMD
窗口。R4 已修 `helpers.mjs gitIn`，但 taskkill/tasklist 同类遗漏。

**修复**（`frontend/tests/tray-smoke-test.mjs:52,56` + `frontend/tests/vfs-test.mjs:83`）：
所有 `spawnSync` 调用补 `windowsHide: true`。

#### 模式 L：ProjectList handleRemove 错误提示

**底层模式**：`catch {}` 吞所有 reject，无法区分用户取消与真实错误。

**修复**（`frontend/src/views/ProjectList.vue:122`）：

```javascript
} catch (e) {
  // ElMessageBox.confirm 用户取消 reject 'cancel'/'close'——预期，静默
  // closeWithCleanupPrompt 内部已区分用户取消与 DELETE 失败，DELETE 失败会向上抛
  const userCancelled = e === 'cancel' || e === 'close';
  if (!userCancelled) {
    ElMessage.error(`移除项目失败：${e?.message || e}`);
  }
}
```

### 验证方案（分支驱动）

每个修复项按 `docs/verification-matrix.md` 标注分支覆盖：

| 修复项 | 分支维度 | 覆盖分支 | 测试证据 |
|--------|---------|---------|---------|
| B/G | 成功/失败 | save 成功 + save 失败返回 500 | 新单测：update_settings save 失败 mock 返回 500 |
| C | 边界 | 深度 ≤32 + >32 + 符号链接 | 新单测：MAX_SCAN_DEPTH 边界 + symlink 跳过 |
| E | 生命周期 | 取消扫描 + 清理 + 无扫描 | 已有 cancel_and_clear_cancels_and_clears 单测 |
| I | 模式开关 | indexing=true + indexing=false | 新 E2E：traversal 分支 + UI DOM 断言 |
| K | 平台 | Windows CMD 弹窗 | 已有 windowsHide 模式 + grep 自检 |
| L | 成功/取消/失败 | 用户取消 + DELETE 失败 | 新 E2E：handleRemove 失败弹错误提示 |

## Risks

- **file-indexing 已归档**：不重跑 Comet 流程，仅更新 verification.md；A12 reason 修正依赖
  audit-sweep-test.mjs 在 run-verification.sh 中实际通过
- **run-verification.sh 全量回归**：补的 E2E 套件必须接入，否则成孤儿测试（本项目反复出现）
- **spawn_blocking panic 已修**：collect_indexable_files 在 spawn_blocking 内，加深度限制
  不改变 spawn_blocking 语义，仅防栈溢出

## Non-goals

- 不重跑已归档 change 的 Comet 流程（仅更新 verification.md）
- 不引入新 capability / 新 API
- 不改 UI 视觉
- run_change_consumer 的 Arc 循环引用若需架构级重构，记录为后续 change（评估后无需改）
