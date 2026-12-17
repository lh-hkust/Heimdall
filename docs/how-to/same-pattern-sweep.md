# 同类模式扩散排查规范（Same-Pattern Sweep）

> **目的**：根治"修复只做了一半"的系统性问题——整改者聚焦审查点名的行号，遗漏同一底层模式的全部实例，导致同类缺陷跨轮次反复出现（本项目已复现 6+ 次，贯穿 R1→R4 四轮审查）。
> **适用**：所有代码修复（含审计整改、Bug 修复、重构）。**必读**：修复前先读本规范；修复后对照「扩散排查清单」自检。

---

## 1. 问题模式（Why）

本项目四轮审查记录的同类型遗漏：

| # | 底层模式 | 实例演变 | 轮次 |
|---|---------|---------|------|
| 1 | client.js 拦截器已解包 `response.data`，前端再取 `res.data` 恒 undefined | project.js → Settings.vue×4 → RepoView.vue×2 → file-indexing 搜索 ×2 | R1→R4 |
| 2 | 后端读-改-写路径需 `load_for_update()`（不应用 env 覆盖）+ CONFIG_RW_LOCK 串行化 | update_general_settings → update_settings（load+锁）→ update_settings（save 错误处理） | R2→R4 |
| 3 | current_thread 下 async 路径禁止同步 `std::fs::read` | 全文搜索 indexed → traversal → 增量消费 → collect_indexable_files_recursive | R1→R4 |
| 4 | UTF-8 字节切片须 char 边界安全 | `line[..200]` indexed → traversal | R1→R2 |
| 5 | merge 引入重复 UI 卡片 / data-test 重复 / 死字段还原 | 设置卡片 ×2 → indexing_enabled 字段 | R2→R4 |
| 6 | E2E 覆盖"声称的路径"而非"该路径所有分支" | indexing=false 全程 → FI-12 indexed 冒充 traversal → A12 reason 不符 | R1→R4 |

**共性根因**：修复是"点驱动"（被点名行号）而非"模式驱动"（底层模式 + 全仓 grep 扩散）；验证是"路径驱动"（测试通过=修复完成）而非"分支驱动"（该路径所有分支都有断言）。

---

## 2. 修复流程（How）

任何修复遵循以下 5 步：

### 步骤 1：抽象底层模式

修复前先回答：
- 这个 bug 的**底层模式**是什么？（一句话：如"拦截器已解包，调用方再取 `.data` 是错的"）
- 该模式在**本文件**、**相邻文件**、**全仓**还有哪些实例？

### 步骤 2：全仓 grep 扩散排查

对抽象出的模式执行 grep，识别全部实例：

```bash
# 示例：拦截器解包模式
grep -rn "res\.data" frontend/src/          # 区分合法（axios error.response.data）与非法
# 示例：load 模式
grep -rn "AppConfig::load()" backend/src/   # 读-改-写路径必须 load_for_update
# 示例：同步 IO 模式
grep -rn "std::fs::read\|std::fs::metadata" backend/src/  # async 路径禁止
# 示例：字节切片模式
grep -rn "\[\.\.[0-9]*\]" backend/src/      # 字符串切片必须 char 边界
# 示例：错误处理模式
grep -rn "save_atomic\|map_err\|if let Err" backend/src/api.rs  # 同类端点错误处理须一致
```

**判定规则**：
- **同类必须一并修**：同一底层模式、语义相同的实例（如同一文件的多个 `res.data`）
- **可记录不修**：语义不同（如 `error.response.data` 是 axios 错误对象正确用法）、或超出本次范围但必须在 commit message 记录"已知同类实例清单"
- **禁止只修被点名的行**：审查报告点名的位置只是"发现入口"，不是"修复边界"

### 步骤 3：修复全部实例

- 一次修完清单中所有"同类必须修"实例
- 每个实例的修复方式**保持一致**（提取公共工具函数或统一写法，避免产生新变体）

### 步骤 4：验证（分支驱动）

对每个被修实例，验证**该实例的所有分支**：

| 验证类型 | 覆盖要求 |
|---------|---------|
| 单测 | 每个分支至少 1 个断言（成功/失败/边界） |
| E2E | 该路径的**启用与禁用两条分支**都覆盖（如 indexed + traversal） |
| UI 数据流 | 若有前端取值，补 UI 层断言或 Playwright，不能只测后端 API |
| 回归入口 | 新套件必须接入 `run-verification.sh`（唯一全量入口） |

### 步骤 5：commit message 记录扩散范围

commit message 必须包含：
- 修复的底层模式（一句话）
- 全仓 grep 结果：共 N 处同类，修了 M 处，跳过 K 处及原因
- 验证方式与结果

---

## 3. 扩散排查清单（Checklist）

修复完成后逐项自检：

- [ ] 我抽象出了底层模式（一句话能说清"什么模式、为什么错"）
- [ ] 我对该模式执行了全仓 grep（而非只看被点名的文件）
- [ ] 所有同类实例已一并修复（或已记录"跳过及原因"）
- [ ] 每个实例的成功/失败/边界分支都有断言
- [ ] 前端取值错误类修复补了 UI 层断言（不只测 API）
- [ ] 新增 E2E 已接入 `run-verification.sh`
- [ ] commit message 记录了扩散范围（N 处同类 / M 处已修 / K 处跳过）
- [ ] 涉及 merge 后检查：`grep data-test` 无重复、`cargo test` 无 E0560（字段不同步）、死字段无残留

---

## 4. 审查配合（Review 侧）

审查报告在点名位置之外，应给出**同类模式分布清单**：
- 该 bug 的底层模式是什么
- 全仓还有哪些位置可能命中同一模式（供修复者扩散）
- 建议的 grep 命令

审查报告也应使用「分支覆盖矩阵」（见 `docs/reference/verification-matrix.md`）标注每个验收项的实际覆盖分支，杜绝"名字覆盖、分支未覆盖"的虚假通过。

---

## 5. 与现有规范的关系

- AGENTS.md「验证原则」：本规范是验证原则在"修复扩散"维度的补充
- `docs/how-to/verification-principles.md`：本规范第 2 步（分支驱动验证）与其一致，不冲突
- Comet 流程：本规范适用于 Build 阶段内部修复，审计整改同样适用（R1→R4 的教训来源）
