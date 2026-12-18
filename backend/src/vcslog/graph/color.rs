//! 3.3.4-a VcsLog 框架——GraphColorGetter（节点圆点颜色）+ RootColorPalette
//!
//! GraphColorGetter 提供 commit 节点圆点颜色（branch head 特殊颜色）。
//! 多 root 合并时按 root 着色区分（对齐 D7 决策，3.3.4-d 实现）。
//!
//! 主题切换时颜色用 CSS 变量（自动响应，对齐 D29 决策）。

use serde::{Deserialize, Serialize};

/// 节点圆点颜色获取器（对齐 Rebased `GraphColorGetter`）。
///
/// branch head 特殊颜色，其他 commit 默认颜色。
/// 主题切换时颜色用 CSS 变量（`var(--ide-vcslog-node-radius)` 等，自动响应）。
// L4 告警清理：图表渲染框架（前端 Graph 组件接线时移除）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct GraphColorGetter {
    /// branch head 颜色（CSS 变量名，如 `var(--ide-vcs-branch-bg)`）
    pub branch_head_color: String,
    /// 普通 commit 颜色（CSS 变量名）
    pub default_color: String,
}

// L4 告警清理：图表渲染框架（前端 Graph 组件接线时移除）。
#[allow(dead_code)]
impl GraphColorGetter {
    pub fn new() -> Self {
        Self::default()
    }

    /// 获取节点颜色（CSS 变量名）。
    ///
    /// branch head 用 branch_head_color，其他用 default_color。
    /// 主题切换时 CSS 变量自动响应（对齐 D29 决策）。
    pub fn color_for(&self, is_branch_head: bool) -> &str {
        if is_branch_head {
            &self.branch_head_color
        } else {
            &self.default_color
        }
    }
}

/// 多 root 着色调色板（对齐 D7 决策，3.3.4-d 实现）。
///
/// 预定义 10 色（对齐 IntelliJ VcsLog 颜色方案），
/// root 数 > 10 时循环复用 + 加饱和度区分。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RootColorPalette {
    /// 预定义 10 色（CSS 变量名）
    pub colors: Vec<String>,
}

impl Default for RootColorPalette {
    fn default() -> Self {
        Self {
            colors: vec![
                "var(--ide-vcs-root-1)".to_string(),
                "var(--ide-vcs-root-2)".to_string(),
                "var(--ide-vcs-root-3)".to_string(),
                "var(--ide-vcs-root-4)".to_string(),
                "var(--ide-vcs-root-5)".to_string(),
                "var(--ide-vcs-root-6)".to_string(),
                "var(--ide-vcs-root-7)".to_string(),
                "var(--ide-vcs-root-8)".to_string(),
                "var(--ide-vcs-root-9)".to_string(),
                "var(--ide-vcs-root-10)".to_string(),
            ],
        }
    }
}

// L4 告警清理：图表渲染框架（前端 Graph 组件接线时移除）。
#[allow(dead_code)]
impl RootColorPalette {
    pub fn new() -> Self {
        Self::default()
    }

    /// 获取 root 颜色（root 数 > 10 时循环复用）。
    pub fn color_for_root(&self, root_index: usize) -> &str {
        let idx = root_index % self.colors.len();
        &self.colors[idx]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_color_getter_branch_head_color() {
        let getter = GraphColorGetter {
            branch_head_color: "var(--ide-vcs-branch-bg)".to_string(),
            default_color: "var(--ide-vcs-default)".to_string(),
        };
        assert_eq!(getter.color_for(true), "var(--ide-vcs-branch-bg)");
        assert_eq!(getter.color_for(false), "var(--ide-vcs-default)");
    }

    #[test]
    fn root_color_palette_default_10_colors() {
        let palette = RootColorPalette::default();
        assert_eq!(palette.colors.len(), 10);
    }

    #[test]
    fn root_color_palette_cyclic_reuse() {
        let palette = RootColorPalette::default();
        // root 数 > 10 时循环复用
        assert_eq!(palette.color_for_root(0), palette.color_for_root(10));
        assert_eq!(palette.color_for_root(1), palette.color_for_root(11));
    }
}
