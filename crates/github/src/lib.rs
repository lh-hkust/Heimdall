//! GitHub 平台集成（阶段 4 · 3.5.1 github-integration）。
//!
//! 对齐 Rebased 默认打包的 `intellij.vcs.github` + `intellij.vcs.github.tracker`
//! 的用户感知行为，但不沿用 IntelliJ 的扩展点/服务容器：
//!
//! | 能力 | 实现位置 |
//! |---|---|
//! | github.com / GHE 服务器抽象 | [`server::GithubServer`] |
//! | 远程 URL → 仓库标识 | [`hosting::parse_remote`] |
//! | 账户清单（无令牌持久化） | [`account::AccountStore`] |
//! | 令牌 keychain 抽象 | [`account::TokenVault`] |
//! | 令牌登录 + OAuth 设备码 | [`auth`] |
//! | REST 客户端（ETag/限流/分页） | [`client::GithubClient`] |
//! | 账户/客户端门面 | [`service::GithubService`] |
//!
//! ## 设计约束
//!
//! - **令牌不落盘**：只有 [`account::TokenVault`] 的实现（backend 用 `keyring`）持有令牌，
//!   账户清单 JSON、HTTP 响应、日志都不含令牌；
//! - **零 git 子进程**：本 crate 只做 HTTP 与数据模型，克隆/推送仍由 backend 的
//!   `GitExecutor`（3.4.1/3.4.5）负责，避免两套进程管理；
//! - **可测试**：HTTP 基址经由 [`server::GithubServer`] 注入，集成测试可用本地 axum
//!   mock 服务替代真实 GitHub（提案 §4.5 决策 12）。
//!
//! 已实现能力映射到提案 §5 验收标准：账户认证（令牌 + 设备码）、GHE、多账户/项目默认、
//! 仓库列表（克隆对话框）、PR 列表/详情/创建/合并/关闭/重开、Review 与行内评论、
//! Issue 列表/搜索、Actions check runs、Share Project 建仓。
//!
//! 延迟到后续增量（本 crate 之外）：PR Review 在 Diff 框架中的可视化、
//! Suggested Change 自动应用、Reactions、workflow YAML JSON Schema。

pub mod account;
pub mod auth;
pub mod client;
pub mod error;
pub mod hosting;
pub mod models;
pub mod server;
pub mod service;

pub use account::{
    account_id, remote_key, GithubAccount, ResolveLevel, SuppressSnapshot, TokenVault,
    GITHUB_CREDENTIAL_SERVICE,
};
pub use auth::{DeviceCodeInfo, DevicePoll, TokenCheck};
pub use client::GithubClient;
pub use error::{GithubError, GithubErrorKind, GithubResult};
pub use hosting::{detect_remote, parse_remote, RemoteRepo};
pub use models::*;
pub use server::GithubServer;
pub use service::{DeviceLoginState, GithubService};
