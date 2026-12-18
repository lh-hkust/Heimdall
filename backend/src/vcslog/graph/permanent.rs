//! 3.3.4-a VcsLog 框架——PermanentGraph（永久图，refresh 间稳定）
//!
//! PermanentGraph 含节点（0..N-1）+ 有向边（子→父）+ 布局（每行列位置）+ 分支头集合。
//! PermanentCommitsInfo 维护外部 CommitId 与内部 nodeId 双向映射。
//!
//! 内存上限保护（对齐 D16 决策）：
//! - PERMANENT_GRAPH_MAX_NODES=10000（~1MB 上限）
//! - 超限时滑动窗口淘汰旧 commit（仅保留可视区域 ±5 屏的 commit）
//! - 日志警告 + UI 提示"仓库过大，仅显示最近 N 条"

use std::collections::HashMap;

use crate::vcslog::api::types::CommitId;

use super::layout::{GraphLayout, GraphLayoutBuilder};
use super::NodeId;

/// PermanentGraph 内存上限（~1MB 上限，对齐 D16 决策）。
///
/// 10000 节点 × ~100B/节点 ≈ 1MB。
/// 超限时滑动窗口淘汰旧 commit（仅保留可视区域 ±5 屏的 commit）。
pub const PERMANENT_GRAPH_MAX_NODES: usize = 10_000;

/// 永久图：节点（0..N-1）+ 有向边（子→父）+ 布局 + 分支头集合。
///
/// 不变量：
/// - Parent 引用完整性：构建时校验 parent hash 必须在已加载集合中，
///   缺失则跳过并日志警告（不 panic）。shallow clone 的 grafted parent 跳过不警告
///   （对齐 D18 边界场景 3）。
/// - 列位置稳定：列位置不随过滤变化（refresh 间稳定）。
// L4 告警清理：图表渲染框架（is_shallow/is_overflow 字段与部分观测方法
// 待前端 Graph 组件接线时移除）。
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct PermanentGraph {
    /// 节点 ID 列表（0..N-1）
    pub nodes: Vec<NodeId>,
    /// 有向边列表（child, parent）
    pub edges: Vec<(NodeId, NodeId)>,
    /// 分支线布局（每行列位置）
    pub layout: GraphLayout,
    /// 分支头 commit 集合（用于着色与折叠）
    pub branch_heads: Vec<NodeId>,
    /// CommitId ↔ NodeId 双向映射
    pub commits_info: PermanentCommitsInfo,
    /// 是否为 shallow clone（grafted parent 跳过不警告，对齐 D18 边界场景 3）
    pub is_shallow: bool,
    /// 构建时是否因超限被滑动窗口淘汰（对齐 D16 决策：UI 提示"仓库过大，仅显示最近 N 条"）
    pub is_overflow: bool,
}

/// CommitId ↔ NodeId 双向映射（对齐 Rebased `PermanentCommitsInfoImpl`）。
#[derive(Debug, Clone, Default)]
pub struct PermanentCommitsInfo {
    pub commit_to_node: HashMap<CommitId, NodeId>,
    pub node_to_commit: HashMap<NodeId, CommitId>,
}

// L4 告警清理：图表渲染框架映射表（get_commit/len/is_empty 观测未接线，
// 前端 Graph 组件接线时移除）。
#[allow(dead_code)]
impl PermanentCommitsInfo {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, commit_id: CommitId, node_id: NodeId) {
        self.commit_to_node.insert(commit_id.clone(), node_id);
        self.node_to_commit.insert(node_id, commit_id);
    }

    pub fn get_node(&self, commit_id: &CommitId) -> Option<NodeId> {
        self.commit_to_node.get(commit_id).copied()
    }

    pub fn get_commit(&self, node_id: NodeId) -> Option<&CommitId> {
        self.node_to_commit.get(&node_id)
    }

    pub fn len(&self) -> usize {
        self.commit_to_node.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commit_to_node.is_empty()
    }
}

// L4 告警清理：图表渲染框架（前端 Graph 组件接线时移除）。
#[allow(dead_code)]
impl PermanentGraph {
    /// 构建 PermanentGraph（对齐 D17 refresh 增量对齐算法）。
    ///
    /// 构建流程：
    /// 1. 按 commit time 倒序遍历 commits
    /// 2. 为每个 commit 分配 nodeId（0..N-1）
    /// 3. 校验 parent hash 必须在已加载集合中（缺失则跳过 + 日志警告，不 panic）
    /// 4. shallow clone 的 grafted parent 跳过不警告（对齐 D18 边界场景 3）
    /// 5. GraphLayoutBuilder 计算分支线布局
    /// 6. 内存上限保护：超限时滑动窗口淘汰旧 commit
    pub fn builder() -> PermanentGraphBuilder {
        PermanentGraphBuilder::new()
    }

    /// 节点数。
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// 是否因超限被滑动窗口淘汰（构建时记录，供 UI 提示"仓库过大，仅显示最近 N 条"）。
    pub fn is_overflow(&self) -> bool {
        self.is_overflow
    }
}

/// PermanentGraph 构建器（对齐 D17 refresh 增量对齐算法）。
pub struct PermanentGraphBuilder {
    commits: Vec<(CommitId, i64, Vec<crate::vcslog::api::types::CommitHash>)>,
    is_shallow: bool,
    branch_heads: Vec<CommitId>,
}

impl Default for PermanentGraphBuilder {
    fn default() -> Self {
        Self::new()
    }
}

// L4 告警清理：图表渲染框架（with_shallow 等 builder 选项待接线时移除）。
#[allow(dead_code)]
impl PermanentGraphBuilder {
    pub fn new() -> Self {
        Self {
            commits: vec![],
            is_shallow: false,
            branch_heads: vec![],
        }
    }

    /// 设置是否为 shallow clone（grafted parent 跳过不警告，对齐 D18 边界场景 3）。
    pub fn with_shallow(mut self, is_shallow: bool) -> Self {
        self.is_shallow = is_shallow;
        self
    }

    /// 添加 commit（commit_id + timestamp + parents）。
    pub fn add_commit(
        mut self,
        commit_id: CommitId,
        timestamp: i64,
        parents: Vec<crate::vcslog::api::types::CommitHash>,
    ) -> Self {
        self.commits.push((commit_id, timestamp, parents));
        self
    }

    /// 添加分支头 commit。
    pub fn add_branch_head(mut self, commit_id: CommitId) -> Self {
        self.branch_heads.push(commit_id);
        self
    }

    /// 构建 PermanentGraph。
    ///
    /// 构建流程：
    /// 1. 按 timestamp 倒序排序 commits
    /// 2. 为每个 commit 分配 nodeId
    /// 3. 校验 parent hash（缺失则跳过 + 日志警告，shallow clone grafted parent 不警告）
    /// 4. GraphLayoutBuilder 计算布局
    /// 5. 内存上限保护：超限时滑动窗口淘汰旧 commit
    pub fn build(self) -> PermanentGraph {
        let mut commits = self.commits;
        // 按 timestamp 倒序排序（最近 commit 排前）
        commits.sort_by(|a, b| b.1.cmp(&a.1));

        // 内存上限保护（P0-5 修复，对齐 D16 决策）：
        // 超限时保留最近 PERMANENT_GRAPH_MAX_NODES 个 commit（倒序后的前 N 个），
        // 淘汰其余更旧的 commit 及其边，并置 is_overflow 标记供 UI 提示。
        let is_overflow = commits.len() > PERMANENT_GRAPH_MAX_NODES;
        if is_overflow {
            let evicted = commits.len() - PERMANENT_GRAPH_MAX_NODES;
            commits.truncate(PERMANENT_GRAPH_MAX_NODES);
            tracing_log_warn(format!(
                "permanent graph exceeds max nodes ({}), sliding window evicted {} oldest commits",
                PERMANENT_GRAPH_MAX_NODES, evicted
            ));
        }

        let mut commits_info = PermanentCommitsInfo::new();
        let mut nodes: Vec<NodeId> = Vec::with_capacity(commits.len());
        let mut edges: Vec<(NodeId, NodeId)> = Vec::new();
        let mut commit_hash_to_node: HashMap<crate::vcslog::api::types::CommitHash, NodeId> =
            HashMap::new();

        // 第一遍：为每个 commit 分配 nodeId
        for (idx, (commit_id, _timestamp, _parents)) in commits.iter().enumerate() {
            let node_id = idx as NodeId;
            commits_info.insert(commit_id.clone(), node_id);
            nodes.push(node_id);
            commit_hash_to_node.insert(commit_id.hash.clone(), node_id);
        }

        // 第二遍：校验 parent hash + 构建边
        for (_commit_id, _timestamp, parents) in &commits {
            let child_node = commits_info
                .get_node(_commit_id)
                .expect("commit_id 应已分配 nodeId");
            for parent_hash in parents {
                match commit_hash_to_node.get(parent_hash) {
                    Some(&parent_node) => {
                        edges.push((child_node, parent_node));
                    }
                    None => {
                        // Parent 引用完整性：缺失 parent 跳过（不 panic）
                        if self.is_shallow {
                            // shallow clone 的 grafted parent 跳过不警告
                            // （区别于普通缺失 parent，对齐 D18 边界场景 3）
                        } else {
                            // 普通缺失 parent：日志警告
                            tracing_log_warn(format!(
                                "parent hash not found in loaded commits: {}",
                                parent_hash.as_str()
                            ));
                        }
                    }
                }
            }
        }

        // 分支头 nodeId 集合
        let branch_head_nodes: Vec<NodeId> = self
            .branch_heads
            .iter()
            .filter_map(|cid| commits_info.get_node(cid))
            .collect();

        // GraphLayoutBuilder 计算布局（简化版，对齐 D4 决策）
        let layout = GraphLayoutBuilder::new()
            .with_nodes(&nodes)
            .with_edges(&edges)
            .with_branch_heads(&branch_head_nodes)
            .build();

        PermanentGraph {
            nodes,
            edges,
            layout,
            branch_heads: branch_head_nodes,
            commits_info,
            is_shallow: self.is_shallow,
            is_overflow,
        }
    }
}

/// 日志警告（P2-7 修复：生产路径改用项目统一的 tracing 日志，
/// 与 api.rs 等模块一致；单测无 subscriber 时 tracing 为空操作，不污染测试输出）。
fn tracing_log_warn(msg: String) {
    tracing::warn!("{}", msg);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcslog::api::types::{CommitHash, VcsRoot};

    fn make_commit_id(hash: &str, repo: &str) -> CommitId {
        CommitId::new(CommitHash(hash.to_string()), VcsRoot(repo.to_string()))
    }

    #[test]
    fn permanent_graph_build_basic() {
        // 构建 3 个 commit 的 PermanentGraph
        let builder = PermanentGraphBuilder::new()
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
            .add_commit(make_commit_id("c1", "repo"), 1000, vec![]); // root commit
        let graph = builder.build();

        assert_eq!(graph.node_count(), 3);
        assert_eq!(graph.edges.len(), 2); // c3→c2, c2→c1
        assert!(!graph.is_overflow());
    }

    #[test]
    fn permanent_graph_missing_parent_skipped_not_panic() {
        // Parent 引用完整性：缺失 parent 跳过（不 panic，对齐 D18 边界场景）
        let builder = PermanentGraphBuilder::new()
            .add_commit(
                make_commit_id("c2", "repo"),
                2000,
                vec![CommitHash("missing".to_string())],
            )
            .add_commit(make_commit_id("c1", "repo"), 1000, vec![]);
        let graph = builder.build();

        // c2 的 parent "missing" 不在已加载集合中，跳过（不 panic）
        assert_eq!(graph.node_count(), 2);
        assert_eq!(graph.edges.len(), 0); // missing parent 边被跳过
    }

    #[test]
    fn permanent_graph_shallow_clone_grafted_parent_no_warning() {
        // shallow clone 的 grafted parent 跳过不警告（区别于普通缺失 parent，对齐 D18 边界场景 3）
        let builder = PermanentGraphBuilder::new()
            .with_shallow(true)
            .add_commit(
                make_commit_id("c2", "repo"),
                2000,
                vec![CommitHash("grafted".to_string())],
            )
            .add_commit(make_commit_id("c1", "repo"), 1000, vec![]);
        let graph = builder.build();

        assert_eq!(graph.node_count(), 2);
        assert!(graph.is_shallow); // shallow clone 标记
        assert_eq!(graph.edges.len(), 0); // grafted parent 边跳过
    }

    #[test]
    fn permanent_graph_merge_commit_multiple_parents() {
        // merge commit 多 parent：c3 有 c1 和 c2 两个 parent
        let builder = PermanentGraphBuilder::new()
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
            .add_commit(make_commit_id("c1", "repo"), 1000, vec![]);
        let graph = builder.build();

        assert_eq!(graph.node_count(), 3);
        assert_eq!(graph.edges.len(), 3); // c3→c1, c3→c2, c2→c1
    }

    #[test]
    fn permanent_graph_overflow_detection() {
        // 内存上限保护：超限检测（对齐 D16 决策）
        let mut builder = PermanentGraphBuilder::new();
        for i in 0..(PERMANENT_GRAPH_MAX_NODES + 100) {
            builder =
                builder.add_commit(make_commit_id(&format!("c{}", i), "repo"), i as i64, vec![]);
        }
        let graph = builder.build();
        assert!(graph.is_overflow(), "节点数超限应检测到 overflow");
    }

    /// P0-5：超限时滑动窗口淘汰——保留最近 PERMANENT_GRAPH_MAX_NODES 个节点。
    ///
    /// 回归保护：原实现只检测 is_overflow 但不淘汰，内存无上限增长
    /// （10000 节点 × N 倍仓库规模，远超 ~1MB 上限）。
    #[test]
    fn permanent_graph_sliding_window_evicts_oldest() {
        let total = PERMANENT_GRAPH_MAX_NODES + 100;
        let mut builder = PermanentGraphBuilder::new();
        // timestamp = i，i 越大越新；parent 链 c{i} → c{i-1}
        for i in 0..total {
            let parents = if i == 0 {
                vec![]
            } else {
                vec![CommitHash(format!("c{}", i - 1))]
            };
            builder = builder.add_commit(
                make_commit_id(&format!("c{}", i), "repo"),
                i as i64,
                parents,
            );
        }
        let graph = builder.build();

        // 1. 淘汰后节点数恰为上限
        assert_eq!(graph.node_count(), PERMANENT_GRAPH_MAX_NODES);
        assert!(graph.is_overflow(), "淘汰发生后应保留 is_overflow 标记");
        // 2. 保留的是最新 commit（node 0 = 最新，因按 timestamp 倒序分配 nodeId）
        let newest = graph.commits_info.get_commit(0).expect("node 0 应有映射");
        assert_eq!(
            newest.hash.as_str(),
            format!("c{}", total - 1),
            "node 0 应是最新 commit"
        );
        // 3. 最旧 commit 已被淘汰（不在双向映射中）
        let oldest = make_commit_id("c0", "repo");
        assert!(
            graph.commits_info.get_node(&oldest).is_none(),
            "最旧 commit c0 应被滑动窗口淘汰"
        );
        // 4. 边界 commit 仍在（第 N 新，即 c{total - MAX}）
        let boundary = make_commit_id(&format!("c{}", total - PERMANENT_GRAPH_MAX_NODES), "repo");
        assert!(
            graph.commits_info.get_node(&boundary).is_some(),
            "保留窗口边界 commit 应存在"
        );
        // 5. 淘汰后边不引用已淘汰节点（边端点都在 nodes 集合内）
        let node_set: std::collections::HashSet<NodeId> = graph.nodes.iter().copied().collect();
        assert!(
            graph
                .edges
                .iter()
                .all(|(c, p)| node_set.contains(c) && node_set.contains(p)),
            "淘汰后不应残留指向已淘汰节点的边"
        );
    }

    /// 未超限时不淘汰（边界：恰好等于上限）。
    #[test]
    fn permanent_graph_at_limit_not_evicted() {
        let mut builder = PermanentGraphBuilder::new();
        for i in 0..PERMANENT_GRAPH_MAX_NODES {
            builder =
                builder.add_commit(make_commit_id(&format!("c{}", i), "repo"), i as i64, vec![]);
        }
        let graph = builder.build();
        assert_eq!(graph.node_count(), PERMANENT_GRAPH_MAX_NODES);
        assert!(!graph.is_overflow(), "恰好等于上限不应标记 overflow");
    }

    #[test]
    fn permanent_commits_info_bidirectional_mapping() {
        let mut info = PermanentCommitsInfo::new();
        let commit_id = make_commit_id("abc", "repo");
        info.insert(commit_id.clone(), 42);

        assert_eq!(info.get_node(&commit_id), Some(42));
        assert_eq!(info.get_commit(42), Some(&commit_id));
        assert_eq!(info.len(), 1);
        assert!(!info.is_empty());
    }
}
