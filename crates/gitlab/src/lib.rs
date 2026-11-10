//! GitLab 平台集成（阶段 4 · 3.5.2 gitlab-integration）。
//!
//! 对齐 Rebased 默认打包的 `intellij.vcs.gitlab` 模块的用户感知行为，
//! 但不沿用 IntelliJ 的扩展点/服务容器：
//!
//! | 能力 | 实现位置 |
//! |---|---|
//! | gitlab.com / 自建 GitLab 服务器抽象 | [`server::GitlabServer`] |
//! | 远程 URL → 仓库标识 | [`hosting::parse_remote`] |
//! | 账户清单（无令牌持久化） | [`account::AccountStore`] |
//! | 令牌 keychain 抽象 | [`account::TokenVault`] |
//! | 令牌登录 + OAuth 直连 | [`auth`] |
//! | REST v4 客户端（ETag/限流/分页） | [`client::GitlabClient`] |
//! | 账户/客户端门面 | [`service::GitlabService`] |
//!
//! ## 设计约束
//!
//! - **令牌不落盘**：只有 [`account::TokenVault`] 的实现（backend 用 `keyring`）持有令牌，
//!   账户清单 JSON、HTTP 响应、日志都不含令牌；
//! - **零 git 子进程**：本 crate 只做 HTTP 与数据模型，克隆/推送仍由 backend 的
//!   `GitExecutor`（3.4.1/3.4.5）负责；
//! - **OAuth 直连**：GitLab OAuth 直连 GitLab（不通过 JetBrains 中间代理，
//!   与 GitHub 不同，提案 §4.1 决策 2）；支持 Authorization Code + PKCE 流程；
//! - **可测试**：HTTP 基址经由 [`server::GitlabServer`] 注入，集成测试可用本地 axum
//!   mock 服务替代真实 GitLab（提案 §4.5 决策 12）。
//!
//! 已实现能力映射到提案 §5 验收标准：账户认证（令牌 + OAuth 直连）、自建 GitLab、
//! 多账户/项目默认、项目列表（克隆对话框）、MR 列表/详情/创建/合并/关闭/重开、
//! MR 评论与讨论线程、Issue 列表/评论、CI 流水线状态、分支管理、Snippet 创建、
//! Share Project 建仓。

pub mod account;
pub mod auth;
pub mod client;
pub mod error;
pub mod hosting;
pub mod models;
pub mod server;
pub mod service;

pub use account::{account_id, GitlabAccount, TokenVault, GITLAB_CREDENTIAL_SERVICE};
pub use auth::{OAuthCallback, TokenCheck};
pub use client::GitlabClient;
pub use error::{GitlabError, GitlabErrorKind, GitlabResult};
pub use hosting::{detect_remote, parse_remote, RemoteProject};
pub use models::*;
pub use server::GitlabServer;
pub use service::{GitlabService, OAuthLoginState};
