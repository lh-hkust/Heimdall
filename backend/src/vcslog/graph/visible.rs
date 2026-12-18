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
// L4 告警清理：图表渲染框架（前端 Graph 组件接线时移除）。
#[allow(dead_code)]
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

/// 节点打印元素（供前端 SVG 渲染节点圆点 + 提交行信息）。
///
/// commit_hash / subject / author / relative_date 为表格行展示字段，供前端
/// VcsLogGraphTable 渲染真实提交信息（避免前端伪造 mock 数据）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodePrintElement {
    pub node_id: NodeId,
    pub column: usize,
    pub is_branch_head: bool,
    pub is_current_head: bool,
    /// commit 完整 hash（前端显示 short hash 时自行截断）
    #[serde(default)]
    pub commit_hash: String,
    /// commit subject（单行摘要）
    #[serde(default)]
    pub subject: String,
    /// 作者名
    #[serde(default)]
    pub author: String,
    /// 相对时间（如 "2 days ago"）
    #[serde(default)]
    pub relative_date: String,
    /// 是否为 merge commit（多 parent）
    #[serde(default)]
    pub is_merge: bool,
    /// 父 commit hash 列表（P2-5 修复：供前端详情面板/合并徽标消费，
    /// 前端原实现 `parents: []` 硬编码导致父提交信息恒空）
    #[serde(default)]
    pub parents: Vec<String>,
    /// 审计 L-10/A22：行内签名状态（Verified/Unverified/Unknown/None）。
    /// 来自 `git log %G?` 同进程解析快照，前端据此在 commit 行显示徽章。
    #[serde(default)]
    pub signature: Option<String>,
}

/// 节点展示元数据（可选注入，供 build 填充 NodePrintElement 的展示字段）。
#[derive(Debug, Clone, Default)]
pub struct NodeDisplayMeta {
    pub commit_hash: String,
    pub subject: String,
    pub author: String,
    pub relative_date: String,
    /// 父 commit hash 列表（P2-5 修复：前端曾把 `parents` 硬编码为 `[]`，
    /// 导致 CommitDetailDrawer 的父提交行恒空、merge 徽标恒 false）。
    pub parents: Vec<String>,
    /// 行内签名状态（审计 L-10/A22）。
    pub signature: Option<String>,
}

use serde::{Deserialize, Serialize};

// L4 告警清理：图表渲染框架（前端 Graph 组件接线时移除）。
#[allow(dead_code)]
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
        Self::build_with_meta(permanent, visible_nodes, matching_heads, current_head, None)
    }

    /// 构建 VisibleGraph，并注入节点展示元数据（供前端渲染真实提交行）。
    ///
    /// `meta` 为 `None` 时展示字段留空（保持与旧 `build` 行为一致）。
    pub fn build_with_meta(
        permanent: Arc<PermanentGraph>,
        visible_nodes: Vec<NodeId>,
        matching_heads: Vec<NodeId>,
        current_head: Option<NodeId>,
        meta: Option<&std::collections::HashMap<NodeId, NodeDisplayMeta>>,
    ) -> Self {
        // P2-8 修复：预先构建 child → parents 索引（一次 O(E)），
        // 避免为每条边再次全量遍历 edges 找 child_parents（原 O(E²)）。
        let mut child_parents_index: std::collections::HashMap<NodeId, Vec<NodeId>> =
            std::collections::HashMap::new();
        for &(child, parent) in &permanent.edges {
            child_parents_index.entry(child).or_default().push(parent);
        }

        // merge commit 判定：节点出边数 >= 2
        let merge_nodes: std::collections::HashSet<NodeId> = child_parents_index
            .iter()
            .filter(|(_, parents)| parents.len() >= 2)
            .map(|(&id, _)| id)
            .collect();

        // 生成 NodePrintElement
        let node_elements: Vec<NodePrintElement> = visible_nodes
            .iter()
            .map(|&node_id| {
                let column = permanent.layout.column_of(node_id).unwrap_or(0);
                let is_branch_head = permanent.branch_heads.contains(&node_id);
                let is_current_head = current_head == Some(node_id);
                let is_merge = merge_nodes.contains(&node_id);
                let m = meta.and_then(|map| map.get(&node_id));
                NodePrintElement {
                    node_id,
                    column,
                    is_branch_head,
                    is_current_head,
                    commit_hash: m.map(|x| x.commit_hash.clone()).unwrap_or_default(),
                    subject: m.map(|x| x.subject.clone()).unwrap_or_default(),
                    author: m.map(|x| x.author.clone()).unwrap_or_default(),
                    relative_date: m.map(|x| x.relative_date.clone()).unwrap_or_default(),
                    is_merge,
                    parents: m.map(|x| x.parents.clone()).unwrap_or_default(),
                    signature: m.and_then(|x| x.signature.clone()),
                }
            })
            .collect();

        // 生成 EdgePrintElement（仅保留 visible_nodes 内的边）
        let visible_set: std::collections::HashSet<NodeId> =
            visible_nodes.iter().copied().collect();
        let edge_elements: Vec<EdgePrintElement> = permanent
            .edges
            .iter()
            .filter(|(child, parent)| visible_set.contains(child) && visible_set.contains(parent))
            .map(|&(child, parent)| {
                let child_column = permanent.layout.column_of(child).unwrap_or(0);
                let parent_column = permanent.layout.column_of(parent).unwrap_or(0);
                // merge commit 边：child 有多 parent（查预建索引，O(1)）
                let is_merge = child_parents_index
                    .get(&child)
                    .map(|parents| parents.len() >= 2)
                    .unwrap_or(false);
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
            .add_commit(
                make_commit_id("c3", "repo"),
                3000,
                vec![CommitHash("c2".to_string())],
            )
            .add_commit(
                make_commit_id("c2", "repo"),
                2000,
                vec![CommitHash("c1".to_string())],
            )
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
            .add_commit(
                make_commit_id("c2", "repo"),
                2000,
                vec![CommitHash("c1".to_string())],
            )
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
            .add_commit(
                make_commit_id("c2", "repo"),
                2000,
                vec![CommitHash("c1".to_string())],
            )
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
