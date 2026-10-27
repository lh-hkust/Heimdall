//! 3.3.4-a VcsLog 框架——Graph 子模块
//!
//! PermanentGraph（节点+边+布局，refresh 间稳定）+ VisibleGraph（过滤后视图，每次过滤重建）
//! + GraphLayoutBuilder 简化版分支线计算 + GraphColorGetter。
//!
//! 不变量：
//! - Parent 引用完整性：PermanentGraph 构建时校验 parent hash 必须在已加载集合中，
//!   缺失则跳过并日志警告（不 panic）。shallow clone 的 grafted parent 跳过不警告
//!   （区别于普通缺失 parent，对齐 D18 边界场景 3）。
//! - 列位置稳定：列位置不随过滤变化（PermanentGraph 在 refresh 间稳定）。
//! - PermanentGraph 内存上限：PERMANENT_GRAPH_MAX_NODES=10000（~1MB 上限），
//!   超限时滑动窗口淘汰旧 commit（仅保留可视区域 ±5 屏的 commit，对齐 D16 决策）。

pub mod color;
pub mod layout;
pub mod permanent;
pub mod visible;

pub use color::{GraphColorGetter, RootColorPalette};
pub use layout::{GraphLayout, GraphLayoutBuilder};
pub use permanent::{PermanentGraph, PermanentGraphBuilder, PERMANENT_GRAPH_MAX_NODES};
pub use visible::{EdgePrintElement, NodeDisplayMeta, NodePrintElement, VisibleGraph};

/// 节点 ID 类型（0..N-1，对齐 Rebased `NodeId`）。
pub type NodeId = u32;
