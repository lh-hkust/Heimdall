# Comet 工件归档

本目录存放 Comet 工作流产生的构建/验证交接工件（Phase 1 归档）。

| 文件 | 说明 | 状态 |
| --- | --- | --- |
| `builder-handoff.json` | Phase 1 Builder 交接工件（含 48 项验收清单、checks、verification_checks）。原位于仓库根目录，归档于此。其 `verification_checks` 段与已删除的根目录 `dispatch-verifier.json` 内容重复。 | 已归档 |
| `verifier-response.json` | Verifier 最终响应。**模板化验收失实产物**：48 项验收 reason 全部为同一模板文本，未记录真实测试断言证据（Phase 1 审计已确认）。已加 `_comment` 失实标注后归档。 | 已废弃（标注失实） |

## 处理记录（2026-10-14）

- 根目录 `dispatch-verifier.json`：与 `builder-handoff.json` 内容重复，**已删除**。
- 根目录 `verifier-response.json`：模板化验收失实，**已加失实标注并移入本目录**。
- 根目录 `builder-handoff.json`：**已移入本目录**。

真实验收证据以 `frontend/tests/` 测试套件与 `docs/comet/changes/rebased-web-git-tool/verification.md` 的验收表为准。
