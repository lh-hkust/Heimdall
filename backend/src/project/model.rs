//! 项目模型数据结构（T0: 3.1.2）
//!
//! 单模型设计（D9）：ModuleInfo / ContentRootInfo 作为 ProjectInfo 的嵌套结构，
//! 不引入独立 Project 领域模型层。对齐 Rebased Module/ContentEntry 抽象。

use serde::{Deserialize, Serialize};

/// 模块信息（对齐 Rebased `com.intellij.openapi.module.Module`）。
///
/// 本次仅单默认模块（D3），`content_roots` 结构为后续多模块留扩展点。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleInfo {
    /// 模块名（默认与项目同名）
    pub name: String,
    /// 内容根列表（默认含一个 ContentRootInfo，path = 项目根）
    pub content_roots: Vec<ContentRootInfo>,
}

/// 内容根信息（对齐 Rebased `com.intellij.openapi.roots.ContentEntry` / `ContentFolder`）。
///
/// 裁剪 folder type（source/test/resource），Git 客户端只需"在内容根内/被排除"判定。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentRootInfo {
    /// 内容根路径（默认 = 项目根路径）
    pub path: String,
    /// 排除目录列表（默认含 `.git`）
    pub excluded_folders: Vec<String>,
}

impl ModuleInfo {
    /// 构造默认模块：name = 项目名，content_roots 含一个默认 ContentRootInfo。
    pub fn default_for(project_name: &str, base_path: &str) -> Self {
        Self {
            name: project_name.to_string(),
            content_roots: vec![ContentRootInfo::default_for(base_path)],
        }
    }
}

impl ContentRootInfo {
    /// 构造默认内容根：path = base_path，excluded_folders 含 `.git`。
    pub fn default_for(base_path: &str) -> Self {
        Self {
            path: base_path.to_string(),
            excluded_folders: vec![".git".to_string()],
        }
    }
}
