//! 3.3.4-a VcsLog 框架——Tabs 子模块
//!
//! VcsLogTabsManager 契约（前端持有 logId + PermanentGraph 引用，后端无状态）。
//!
//! 注意（对齐 D6 决策）：
//! - 后端无状态（REST API），前端持有 logId + PermanentGraph 引用
//! - 后端不维护 logId → VcsLogData 映射（避免破坏 REST 无状态架构）
//! - 本模块仅定义前端契约类型，后端不实现 VcsLogTabsManager

use serde::{Deserialize, Serialize};

use crate::vcslog::api::types::VcsLogFilter;

/// VcsLog Tab 状态（前端 vcsLog store 的 Map<logId, VcsLogState> 值类型）。
///
/// 注意（对齐 D6 决策）：
/// - PermanentGraph 跨 Tab 共享（按 project_key），前端用 markRaw 标记
/// - 每 Tab 仅持有独立 VisibleGraph + filter
/// - VisibleGraph 用 reactive({}) 深度追踪（小数据量）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VcsLogTabState {
    pub log_id: String,
    pub project_key: String,
    pub filter: VcsLogFilter,
    pub selected_commit_hash: Option<String>,
    pub scroll_position: u32,
    pub is_loading: bool,
    pub load_error: Option<String>,
}

impl VcsLogTabState {
    // L4 告警清理：前端契约类型的 Rust 侧构造器（后端无状态，见模块头注释），
    // 后端 Tab 状态端点接线时移除。
    #[allow(dead_code)]
    pub fn new(log_id: String, project_key: String) -> Self {
        Self {
            log_id,
            project_key,
            filter: VcsLogFilter::default(),
            selected_commit_hash: None,
            scroll_position: 0,
            is_loading: false,
            load_error: None,
        }
    }
}

/// VcsLog Tab 位置（编辑器窗口 vs 工具窗口，对齐 D5 决策）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VcsLogTabLocation {
    /// 编辑器窗口模式（Rebased 默认，vcslog_show_in_editor=true）
    Editor,
    /// 工具窗口模式（底部 VcsLog 工具窗口，vcslog_show_in_editor=false）
    ToolWindow,
}

impl Default for VcsLogTabLocation {
    fn default() -> Self {
        // Rebased 默认：编辑器窗口模式（对齐 D5 决策）
        VcsLogTabLocation::Editor
    }
}

/// VcsLogTabsManager 契约（前端持有，后端无状态）。
///
/// 注意（对齐 D6 决策）：
/// - 后端无状态（REST API），前端持有 logId + PermanentGraph 引用
/// - 后端不维护 logId → VcsLogData 映射
/// - 本 trait 仅定义前端契约，后端不实现
// L4 告警清理：前端持有契约（后端无状态、不实现，见上方注释），仅作为
// D6 决策的接口文档保留；Tab 管理端点接线时移除。
#[allow(dead_code)]
pub trait VcsLogTabsManagerContract {
    /// 创建新 Log Tab（返回 logId）。
    fn create_log_tab(&self, project_key: &str, filter: VcsLogFilter) -> String;

    /// 关闭 Log Tab（清理 logTabs + PermanentGraph 引用计数）。
    fn close_log_tab(&self, log_id: &str);

    /// 获取 Tab 状态。
    fn get_tab_state(&self, log_id: &str) -> Option<VcsLogTabState>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vcs_log_tab_state_new() {
        let state = VcsLogTabState::new("log-1".to_string(), "project-key-1".to_string());
        assert_eq!(state.log_id, "log-1");
        assert_eq!(state.project_key, "project-key-1");
        assert!(!state.is_loading);
        assert!(state.load_error.is_none());
        assert!(state.selected_commit_hash.is_none());
        assert_eq!(state.scroll_position, 0);
    }

    #[test]
    fn vcs_log_tab_location_default_editor() {
        // Rebased 默认：编辑器窗口模式（对齐 D5 决策）
        assert_eq!(VcsLogTabLocation::default(), VcsLogTabLocation::Editor);
    }
}
