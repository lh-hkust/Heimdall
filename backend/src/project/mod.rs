//! 项目模型模块（T0: 3.1.2）
//!
//! 对齐 Rebased 项目模型规格（platform-core/README.md §3 + §2.3 + implementation-plan.md §3.1.2）。
//! Heimdall 仅支持 Git，裁剪 IntelliJ 多 VCS/多模块/扩展点/服务容器/WorkspaceModel 复杂度，
//! 保留 Project/Module/ContentRoot 核心抽象与文件归属判定能力。
//!
//! 单模型设计（D9）：不引入独立 Project 领域模型层，直接扩展 ProjectInfo。

pub mod file_index;
pub mod model;
pub mod store;
pub mod tree;
