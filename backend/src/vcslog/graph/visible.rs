//! 3.3.4-a VcsLog 框架——VisibleGraph（过滤后视图，每次过滤重建）
//!
//! VisibleGraph 由 PermanentGraph + 过滤后的 matching_commits 生成，
//! 含 EdgePrintElement 与 NodePrintElement。
//!
//! 不变量：
//! - VisibleGraph 每次过滤重建（不缓存）
//! - PermanentGraph 在 refresh 间稳定（缓存）

use std::sync::Arc;

use super::permanent::PermanentGraph;
use super::NodeId;

/// 过滤后视图（每次过滤重建）。
#[derive(Debug, Clone)]
pub struct VisibleGraph {
    /// 共享 PermanentGraph 不可变引用
    pub permanent: Arc<PermanentGraph>,
    /// 过滤后保留的节点子集
    pub visible_nodes: Vec<NodeId>,
    /// 匹配的分支头节点
    pub matching_heads: Vec<NodeId>,
    /// 边打印元素（供前端 SVG 渲染）
    pub edge_elements: Vec<EdgePrintElement>,
    /// 节点打印元素（供前端 SVG 渲染）
    pub node_elements: Vec<NodePrintElement>,
}

/// 边打印元素（供前端 SVG 渲染分支线）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EdgePrintElement {
    pub child_node: NodeId,
    pub parent_node: NodeId,
    pub child_column: usize,
    pub parent_column: usize,
    pub is_merge: bool,
}

/// 节点打印元素（供前端 SVG 渲染节点圆点）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodePrintElement {
    pub node_id: NodeId,
    pub column: usize,
    pub is_branch_head: bool,
    pub is_current_head: bool,
}

use serde::{Deserialize, Serialize};

impl VisibleGraph {
    /// 构建 VisibleGraph（过滤后视图）。
    ///
    /// 构建流程：
    /// 1. 从 PermanentGraph 过滤出 matching_nodes
    /// 2. 生成 EdgePrintElement（仅保留 visible_nodes 内的边）
    /// 3. 生成 NodePrintElement（标记 branch_head / current_head）
    pub fn build(
        permanent: Arc<PermanentGraph>,
        visible_nodes: Vec<NodeId>,
        matching_heads: Vec<NodeId>,
        current_head: Option<NodeId>,
    ) -> Self {
        // 生成 NodePrintElement
        let node_elements: Vec<NodePrintElement> = visible_nodes
            .iter()
            .map(|&node_id| {
                let column = permanent
                    .layout
                    .column_of(node_id)
                    .unwrap_or(0);
                let is_branch_head = permanent.branch_heads.contains(&node_id);
                let is_current_head = current_head == Some(node_id);
                NodePrintElement {
                    node_id,
                    column,
                    is_branch_head,
                    is_current_head,
                }
            })
            .collect();

        // 生成 EdgePrintElement（仅保留 visible_nodes 内的边）
        let visible_set: std::collections::HashSet<NodeId> = visible_nodes.iter().copied().collect();
        let edge_elements: Vec<EdgePrintElement> = permanent
            .edges
            .iter()
            .filter(|(child, parent)| visible_set.contains(child) && visible_set.contains(parent))
            .map(|&(child, parent)| {
                let child_column = permanent.layout.column_of(child).unwrap_or(0);
                let parent_column = permanent.layout.column_of(parent).unwrap_or(0);
                // merge commit 边：child 有多 parent
                let child_parents: Vec<NodeId> = permanent
                    .edges
                    .iter()
                    .filter(|(c, _)| *c == child)
                    .map(|(_, p)| *p)
                    .collect();
                let is_merge = child_parents.len() >= 2;
                EdgePrintElement {
                    child_node: child,
                    parent_node: parent,
                    child_column,
                    parent_column,
                    is_merge,
                }
            })
            .collect();

        VisibleGraph {
            permanent,
            visible_nodes,
            matching_heads,
            edge_elements,
            node_elements,
        }
    }

    /// 可见节点数。
    pub fn visible_count(&self) -> usize {
        self.visible_nodes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcslog::api::types::{CommitHash, CommitId, VcsRoot};
    use crate::vcslog::graph::permanent::PermanentGraphBuilder;

    fn make_commit_id(hash: &str, repo: &str) -> CommitId {
        CommitId::new(CommitHash(hash.to_string()), VcsRoot(repo.to_string()))
    }

    #[test]
    fn visible_graph_build_filters_nodes() {
        // 构建 3 个 commit 的 PermanentGraph
        let permanent = PermanentGraphBuilder::new()
            .add_commit(make_commit_id("c3", "repo"), 3000, vec![CommitHash("c2".to_string())])
            .add_commit(make_commit_id("c2", "repo"), 2000, vec![CommitHash("c1".to_string())])
            .add_commit(make_commit_id("c1", "repo"), 1000, vec![])
            .build();
        let permanent = Arc::new(permanent);

        // 过滤：仅保留 c3 和 c1（跳过 c2）
        let visible_nodes = vec![0, 2]; // c3=0, c1=2
        let visible = VisibleGraph::build(permanent, visible_nodes, vec![], None);

        assert_eq!(visible.visible_count(), 2);
        // c2 被过滤掉，c3→c2 和 c2→c1 的边都不在 visible_nodes 内，所以 edge_elements 应为空
        assert_eq!(visible.edge_elements.len(), 0);
    }

    #[test]
    fn visible_graph_build_with_branch_head() {
        let permanent = PermanentGraphBuilder::new()
            .add_commit(make_commit_id("c2", "repo"), 2000, vec![CommitHash("c1".to_string())])
            .add_commit(make_commit_id("c1", "repo"), 1000, vec![])
            .add_branch_head(make_commit_id("c2", "repo"))
            .build();
        let permanent = Arc::new(permanent);

        let visible_nodes = vec![0, 1]; // c2=0, c1=1
        let visible = VisibleGraph::build(permanent, visible_nodes, vec![0], Some(0));

        // c2 是 branch_head + current_head
        let c2_element = visible
            .node_elements
            .iter()
            .find(|e| e.node_id == 0)
            .unwrap();
        assert!(c2_element.is_branch_head);
        assert!(c2_element.is_current_head);
    }

    #[test]
    fn visible_graph_build_merge_edge() {
        // c3 merge c1 + c2
        let permanent = PermanentGraphBuilder::new()
            .add_commit(
                make_commit_id("c3", "repo"),
                3000,
                vec![CommitHash("c1".to_string()), CommitHash("c2".to_string())],
            )
            .add_commit(make_commit_id("c2", "repo"), 2000, vec![CommitHash("c1".to_string())])
            .add_commit(make_commit_id("c1", "repo"), 1000, vec![])
            .build();
        let permanent = Arc::new(permanent);

        let visible_nodes = vec![0, 1, 2]; // c3=0, c2=1, c1=2
        let visible = VisibleGraph::build(permanent, visible_nodes, vec![], None);

        // c3 有 2 个 parent（c1, c2），是 merge commit
        let merge_edges: Vec<&EdgePrintElement> = visible
            .edge_elements
            .iter()
            .filter(|e| e.child_node == 0)
            .collect();
        assert_eq!(merge_edges.len(), 2); // c3→c1, c3→c2
        assert!(merge_edges.iter().all(|e| e.is_merge));
    }

    #[test]
    fn visible_graph_visible_count() {
        let permanent = PermanentGraphBuilder::new()
            .add_commit(make_commit_id("c1", "repo"), 1000, vec![])
            .build();
        let permanent = Arc::new(permanent);

        let visible = VisibleGraph::build(permanent, vec![0], vec![], None);
        assert_eq!(visible.visible_count(), 1);
    }
}
