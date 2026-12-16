//! 应用标识与品牌（T0: 3.1.1）
//!
//! 对齐 Rebased 品牌规格的用户可见行为：编译期常量，作为品牌信息单一来源，
//! 供 `/api/about` 端点、后续关于对话框、窗口标题等使用。
//!
//! 参考 Rebased 规格（rebased-custom/README.md §2）：
//! - product_name="Rebased"（Heimdall 对应自己的产品名）
//! - company="detachhead"
//! - company_url="https://github.com/detachhead"
//! - motto="A git client based on the Intellij platform"
//! - show_splash=false（对齐 Rebased useSplash=false）
//! - show_ai_promotion=false（对齐 Rebased -Dllm.show.ai.promotion.window.on.start=false）
//! - version 从 Cargo.toml CARGO_PKG_VERSION 编译期注入

use serde::Serialize;

/// 应用标识常量结构（编译期常量）。
///
/// 品牌是构建期决定，避免运行期配置覆盖品牌信息。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct AppInfo {
    /// 产品名
    pub product_name: &'static str,
    /// 公司名
    pub company: &'static str,
    /// 公司 URL
    pub company_url: &'static str,
    /// Motto
    pub motto: &'static str,
    /// 版本号（从 Cargo.toml CARGO_PKG_VERSION 编译期注入）
    pub version: &'static str,
    /// 是否显示启动 splash（对齐 Rebased useSplash=false，固定为 false）
    pub show_splash: bool,
    /// 是否显示 AI 推广窗（对齐 Rebased -Dllm.show.ai.promotion.window.on.start=false，固定为 false）
    pub show_ai_promotion: bool,
}

impl AppInfo {
    /// 应用标识常量实例（品牌信息单一来源）。
    pub const fn const_instance() -> Self {
        Self {
            product_name: "Heimdall",
            company: "Heimdall Project",
            company_url: "https://github.com/heimdall-project",
            motto: "Local-first Git client by Heimdall",
            version: env!("CARGO_PKG_VERSION"),
            show_splash: false,
            show_ai_promotion: false,
        }
    }
}

/// 全局应用标识实例（编译期常量）。
pub const APP_INFO: AppInfo = AppInfo::const_instance();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_constants_align_with_rebased_brand_spec() {
        let info = APP_INFO;
        assert_eq!(info.product_name, "Heimdall");
        assert_eq!(info.company, "Heimdall Project");
        assert_eq!(info.company_url, "https://github.com/heimdall-project");
        assert_eq!(info.motto, "Local-first Git client by Heimdall");
        // version 从 CARGO_PKG_VERSION 编译期注入，与 Cargo.toml 一致
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        // 对齐 Rebased useSplash=false
        assert!(!info.show_splash);
        // 对齐 Rebased -Dllm.show.ai.promotion.window.on.start=false
        assert!(!info.show_ai_promotion);
    }

    #[test]
    fn app_info_serializes_to_json_for_api_about() {
        let json = serde_json::to_string(&APP_INFO).expect("AppInfo 序列化");
        assert!(json.contains("\"product_name\":\"Heimdall\""));
        assert!(json.contains("\"company\":\"Heimdall Project\""));
        assert!(json.contains("\"company_url\":\"https://github.com/heimdall-project\""));
        assert!(json.contains("\"motto\":\"Local-first Git client by Heimdall\""));
        assert!(json.contains("\"show_splash\":false"));
        assert!(json.contains("\"show_ai_promotion\":false"));
    }
}
