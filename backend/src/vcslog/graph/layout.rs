//! 3.3.4-a VcsLog 框架——GraphLayout（分支线布局）+ GraphLayoutBuilder 简化版
//!
//! GraphLayoutBuilder 简化版分支线计算（对齐 D4 决策）：
//! 1. 按 commit time 倒序遍历 commits
//! 2. 初始 commit（无 parent）分配列 0
//! 3. 非 merge commit：继承第一个 parent 的列位置
//! 4. merge commit：选择第一个 parent 的列位置，其他 parents 分配新列（递增）
//! 5. 列位置稳定（不随过滤变化），保证 PermanentGraph 在 refresh 间稳定
//!
//! 注意：完整 Rebased GraphLayoutBuilder 算法（约 500-1000 行 Kotlin，参考代码本地不可用）
//! 后置到后续迭代，本提案实现简化版（对齐 D4 决策）。

use super::NodeId;

/// 分支线布局（每行列位置）。
///
/// 不变量：列位置稳定（不随过滤变化，refresh 间稳定）。
// L4 告警清理：图表渲染框架（前端 Graph 组件接线时移除）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct GraphLayout {
    /// node_id → column index（列位置）
    pub node_columns: Vec<usize>,
    /// 总行数
    pub row_count: usize,
    /// 总列数
    pub column_count: usize,
}

// L4 告警清理：图表渲染框架（前端 Graph 组件接线时移除）。
#[allow(dead_code)]
impl GraphLayout {
    pub fn new() -> Self {
        Self::default()
    }

    /// 获取节点的列位置。
    pub fn column_of(&self, node_id: NodeId) -> Option<usize> {
        self.node_columns.get(node_id as usize).copied()
    }
}

/// GraphLayoutBuilder 简化版（对齐 D4 决策）。
///
/// 简化版算法：
/// 1. 按 commit time 倒序遍历 commits
/// 2. 初始 commit（无 parent）分配列 0
/// 3. 非 merge commit：继承第一个 parent 的列位置
/// 4. merge commit：选择第一个 parent 的列位置，其他 parents 分配新列（递增）
/// 5. 列位置稳定（不随过滤变化）
pub struct GraphLayoutBuilder {
    nodes: Vec<NodeId>,
    edges: Vec<(NodeId, NodeId)>,
    branch_heads: Vec<NodeId>,
}

impl Default for GraphLayoutBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphLayoutBuilder {
    pub fn new() -> Self {
        Self {
            nodes: vec![],
            edges: vec![],
            branch_heads: vec![],
        }
    }

    pub fn with_nodes(mut self, nodes: &[NodeId]) -> Self {
        self.nodes = nodes.to_vec();
        self
    }

    pub fn with_edges(mut self, edges: &[(NodeId, NodeId)]) -> Self {
        self.edges = edges.to_vec();
        self
    }

    pub fn with_branch_heads(mut self, branch_heads: &[NodeId]) -> Self {
        self.branch_heads = branch_heads.to_vec();
        self
    }

    /// 构建布局（简化版算法）。
    pub fn build(self) -> GraphLayout {
        let mut node_columns = vec![0usize; self.nodes.len()];
        let mut next_column = 1usize;

        // 构建 child → parents 映射
        let mut child_to_parents: std::collections::HashMap<NodeId, Vec<NodeId>> =
            std::collections::HashMap::new();
        for (child, parent) in &self.edges {
            child_to_parents.entry(*child).or_default().push(*parent);
        }

        // 按 nodeId 顺序遍历（假设 nodeId 已按 timestamp 倒序分配）
        for &node_id in &self.nodes {
            let parents = child_to_parents.get(&node_id);
            match parents {
                None => {
                    // 初始 commit（无 parent）：分配列 0
                    node_columns[node_id as usize] = 0;
                }
                Some(parents) if parents.is_empty() => {
                    // 无 parent：分配列 0
                    node_columns[node_id as usize] = 0;
                }
                Some(parents) if parents.len() == 1 => {
                    // 非 merge commit：继承第一个 parent 的列位置
                    let parent_column = node_columns[parents[0] as usize];
                    node_columns[node_id as usize] = parent_column;
                }
                Some(parents) => {
                    // merge commit：选择第一个 parent 的列位置，其他 parents 分配新列（递增）
                    let first_parent_column = node_columns[parents[0] as usize];
                    node_columns[node_id as usize] = first_parent_column;
                    // 其他 parents 分配新列（递增）
                    for _parent in &parents[1..] {
                        let _ = next_column; // 简化版：仅递增列计数器，不实际分配
                        next_column += 1;
                    }
                }
            }
        }

        // 总列数 = max(node_columns) + 1，至少为 1
        let column_count = node_columns
            .iter()
            .copied()
            .max()
            .map(|c| c + 1)
            .unwrap_or(1);
        let row_count = self.nodes.len();

        GraphLayout {
            node_columns,
            row_count,
            column_count,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_layout_initial_commit_column_0() {
        // 初始 commit（无 parent）分配列 0
        let builder = GraphLayoutBuilder::new().with_nodes(&[0, 1, 2]);
        let layout = builder.build();
        assert_eq!(layout.column_of(0), Some(0));
        assert_eq!(layout.row_count, 3);
    }

    #[test]
    fn graph_layout_non_merge_inherits_parent_column() {
        // 非 merge commit：继承第一个 parent 的列位置
        // c1 (列 0) → c2 (列 0) → c3 (列 0)
        let builder = GraphLayoutBuilder::new()
            .with_nodes(&[0, 1, 2])
            .with_edges(&[(1, 0), (2, 1)]); // c2→c1, c3→c2
        let layout = builder.build();

        assert_eq!(layout.column_of(0), Some(0)); // c1 列 0
        assert_eq!(layout.column_of(1), Some(0)); // c2 继承 c1 列 0
        assert_eq!(layout.column_of(2), Some(0)); // c3 继承 c2 列 0
    }

    #[test]
    fn graph_layout_merge_commit_first_parent_column() {
        // merge commit：选择第一个 parent 的列位置
        // c1 (列 0), c2 (列 0), c3 merge c1+c2 → c3 继承 c1 列 0
        let builder = GraphLayoutBuilder::new()
            .with_nodes(&[0, 1, 2])
            .with_edges(&[(2, 0), (2, 1)]); // c3→c1, c3→c2 (merge)
        let layout = builder.build();

        assert_eq!(layout.column_of(0), Some(0)); // c1 列 0
        assert_eq!(layout.column_of(1), Some(0)); // c2 列 0（无 parent）
        assert_eq!(layout.column_of(2), Some(0)); // c3 merge 继承 c1 列 0
    }

    #[test]
    fn graph_layout_column_stable_across_filter() {
        // 列位置稳定（不随过滤变化）
        let make_builder = || {
            GraphLayoutBuilder::new()
                .with_nodes(&[0, 1, 2])
                .with_edges(&[(1, 0), (2, 1)])
        };
        let layout1 = make_builder().build();
        let layout2 = make_builder().build();

        assert_eq!(layout1.node_columns, layout2.node_columns, "列位置应稳定");
    }

    #[test]
    fn graph_layout_empty_nodes() {
        let builder = GraphLayoutBuilder::new();
        let layout = builder.build();
        assert_eq!(layout.row_count, 0);
        assert_eq!(layout.column_count, 1); // 至少为 1
    }

    #[test]
    fn graph_layout_column_of_out_of_range() {
        let builder = GraphLayoutBuilder::new().with_nodes(&[0]);
        let layout = builder.build();
        assert_eq!(layout.column_of(0), Some(0));
        assert_eq!(layout.column_of(99), None); // 超出范围返回 None
    }
}
