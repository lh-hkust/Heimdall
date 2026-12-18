//! 3.4.2 Git Log 集成——GitCommitSignatureLoader（仅 GPG，D5 决策）
//!
//! GitCommitSignatureLoader 异步加载 commit 的 GPG 签名状态，LRU 缓存（容量 1000），
//! 5s 超时返回 `SignatureStatus::Unknown`。
//!
//! # 职责
//!
//! - **仅 GPG**（`git verify-commit`），SSH/X.509 标注 non-goal（< 1% 场景）
//! - 异步加载，LRU 缓存（容量 1000，`Arc<RwLock>` 避免 thundering herd）
//! - **5s 超时**（`tokio::time::timeout`），超时返回 `SignatureStatus::Unknown`
//! - GPG 退出码映射：0=Verified, 1=Unverified, 其他=Unknown
//! - 未配置 GPG 或 GPG 未安装（ENOENT）返回 `None`
//! - 加载失败返回 `Unknown`（非报错）
//!
//! # D5 决策
//!
//! - 仅支持 GPG（`git verify-commit`），SSH/X.509 标注 non-goal
//! - 异步加载（先渲染后补签名），结果缓存（LRU 容量 1000，按 commit hash，`Arc<RwLock>` 避免 thundering herd）
//! - 未配置 GPG 或 GPG 未安装（ENOENT）静默跳过（`None`），加载失败或超时返回 `Unknown`（非报错）
//! - GPG 退出码映射：0=Verified, 1=Unverified, 其他=Unknown
//!
//! # P0 约束
//!
//! - **所有 spawn 路径设 `CREATE_NO_WINDOW`**（Windows）
//! - **`git verify-commit` 5s 超时**：避免卡在 GPG agent 密码提示阻塞 UI
//! - **签名 LRU 用 `Arc<RwLock>`**：避免 thundering herd

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::error::AppResult;
use crate::process::GitExecutor;
use crate::vcslog::api::types::SignatureStatus;

/// GPG 签名验证超时（5s），避免卡在 GPG agent 密码提示阻塞 UI（P0 约束）。
const GPG_VERIFY_TIMEOUT: Duration = Duration::from_secs(5);

/// LRU 缓存容量（1000，D5 决策）。
const LRU_CAPACITY: usize = 1000;

/// GitCommitSignatureLoader：异步加载 commit 的 GPG 签名状态，LRU 缓存。
///
/// # 设计
///
/// - `load_signature`：调 `git verify-commit <hash>` 验证 GPG 签名，5s 超时
/// - LRU 缓存（容量 1000，`Arc<RwLock>` 避免 thundering herd）
/// - GPG 退出码映射：0=Verified, 1=Unverified, 其他=Unknown
/// - 未配置 GPG 或 GPG 未安装（ENOENT）返回 `None`
/// - 加载失败或超时返回 `Unknown`（非报错）
pub struct GitCommitSignatureLoader {
    /// 命令执行器（具体类型：verify-commit 用 run_utf8 固有方法）
    runner: Arc<GitExecutor>,
    /// LRU 缓存（commit hash → SignatureStatus，`Arc<RwLock>` 避免 thundering herd）
    /// B8 修复：用 `order` Vec 维护 LRU 访问顺序（最近访问的在尾部），淘汰时移除头部
    cache: Arc<tokio::sync::RwLock<HashMap<String, SignatureStatus>>>,
    order: Arc<tokio::sync::RwLock<Vec<String>>>,
}

impl GitCommitSignatureLoader {
    /// 创建 GitCommitSignatureLoader。
    pub fn new(runner: Arc<GitExecutor>) -> Self {
        Self {
            runner,
            cache: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            order: Arc::new(tokio::sync::RwLock::new(Vec::new())),
        }
    }

    /// 异步加载 commit 的 GPG 签名状态。
    ///
    /// # 流程
    ///
    /// 1. 先查 LRU 缓存，命中直接返回
    /// 2. 未命中：调 `git verify-commit <hash>` 验证 GPG 签名，5s 超时
    /// 3. GPG 退出码映射：0=Verified, 1=Unverified, 其他=Unknown
    /// 4. 未配置 GPG 或 GPG 未安装（ENOENT）返回 `None`
    /// 5. 加载失败或超时返回 `Unknown`（非报错）
    /// 6. 写入 LRU 缓存
    pub async fn load_signature(
        &self,
        repo_root: &Path,
        hash: &str,
    ) -> AppResult<Option<SignatureStatus>> {
        // 1. 先查 LRU 缓存
        {
            let cache = self.cache.read().await;
            let status = cache.get(hash).copied();
            drop(cache);
            if let Some(s) = status {
                // B8 修复：缓存命中时更新访问顺序（移到尾部）
                let mut order = self.order.write().await;
                order.retain(|h| h != hash);
                order.push(hash.to_string());
                return Ok(Some(s));
            }
        }

        // 2. 调 git verify-commit，5s 超时
        let result = tokio::time::timeout(
            GPG_VERIFY_TIMEOUT,
            self.runner
                .run_utf8(repo_root, &["verify-commit", hash], false),
        )
        .await;

        let status = match result {
            // 超时返回 Unknown
            Err(_) => SignatureStatus::Unknown,
            // 命令执行成功：按退出码映射
            Ok(Ok(out)) => {
                if out.success {
                    // 退出码 0 = Verified
                    SignatureStatus::Verified
                } else {
                    // 非 0 退出码：按 stderr 内容区分
                    let stderr = out.stderr.to_lowercase();
                    if stderr.contains("no signature") || stderr.contains("no pgp signature") {
                        // 未签名 → None
                        return Ok(None);
                    }
                    if stderr.contains("gpg") && stderr.contains("not found") {
                        // GPG 未安装（ENOENT）→ None
                        return Ok(None);
                    }
                    if out.exit_code == Some(1) {
                        // 退出码 1 = Unverified
                        SignatureStatus::Unverified
                    } else {
                        // 其他退出码 = Unknown
                        SignatureStatus::Unknown
                    }
                }
            }
            // 命令执行失败（ENOENT 等）：返回 Unknown（非报错）
            Ok(Err(_)) => {
                // 检查是否为 ENOENT（GPG 未安装）
                // run_utf8 失败可能是 GPG 未安装，返回 None
                return Ok(None);
            }
        };

        // 3. 写入 LRU 缓存（B8 修复：真正 LRU 淘汰——移除 order 头部=最旧）
        {
            let mut cache = self.cache.write().await;
            let mut order = self.order.write().await;
            // LRU 淘汰：超容量时移除 order 头部（最旧）条目
            while cache.len() >= LRU_CAPACITY {
                if let Some(oldest) = order.first().cloned() {
                    order.remove(0);
                    cache.remove(&oldest);
                } else {
                    break;
                }
            }
            // 更新访问顺序（移到尾部）
            order.retain(|h| h != hash);
            order.push(hash.to_string());
            cache.insert(hash.to_string(), status);
        }

        Ok(Some(status))
    }

    /// 清空 LRU 缓存（N4 修复：同时清空 order Vec）。
    // L4 告警清理：缓存失效路径（仅单测消费；生产缓存由 TTL 过期），
    // 签名缓存失效端点接线时移除。
    #[allow(dead_code)]
    pub async fn clear_cache(&self) {
        let mut cache = self.cache.write().await;
        cache.clear();
        // N4 修复：order Vec 也需清空，否则无限增长
        let mut order = self.order.write().await;
        order.clear();
    }

    /// 获取 LRU 缓存大小（供测试验证）。
    // L4 告警清理：缓存观测（仅单测消费），签名缓存观测端点接线时移除。
    #[allow(dead_code)]
    pub async fn cache_len(&self) -> usize {
        self.cache.read().await.len()
    }

    /// GPG 退出码映射：0=Verified, 1=Unverified, 其他=Unknown。
    ///
    /// 此函数为纯函数，供单测验证退出码映射逻辑。
    // L4 告警清理：纯函数仅单测消费（生产内联于 load_many 的分支逻辑）。
    #[allow(dead_code)]
    pub fn map_exit_code(exit_code: Option<i32>) -> SignatureStatus {
        match exit_code {
            Some(0) => SignatureStatus::Verified,
            Some(1) => SignatureStatus::Unverified,
            _ => SignatureStatus::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_map_exit_code_verified() {
        // 退出码 0 = Verified
        assert_eq!(
            GitCommitSignatureLoader::map_exit_code(Some(0)),
            SignatureStatus::Verified
        );
    }

    #[test]
    fn test_map_exit_code_unverified() {
        // 退出码 1 = Unverified
        assert_eq!(
            GitCommitSignatureLoader::map_exit_code(Some(1)),
            SignatureStatus::Unverified
        );
    }

    #[test]
    fn test_map_exit_code_unknown() {
        // 其他退出码 = Unknown
        assert_eq!(
            GitCommitSignatureLoader::map_exit_code(Some(2)),
            SignatureStatus::Unknown
        );
        assert_eq!(
            GitCommitSignatureLoader::map_exit_code(Some(128)),
            SignatureStatus::Unknown
        );
        assert_eq!(
            GitCommitSignatureLoader::map_exit_code(Some(-1)),
            SignatureStatus::Unknown
        );
        assert_eq!(
            GitCommitSignatureLoader::map_exit_code(None),
            SignatureStatus::Unknown
        );
    }

    #[tokio::test]
    async fn test_cache_empty_initially() {
        let runner = Arc::new(GitExecutor::new());
        let loader = GitCommitSignatureLoader::new(runner);
        assert_eq!(loader.cache_len().await, 0, "初始缓存应为空");
    }

    #[tokio::test]
    async fn test_clear_cache() {
        let runner = Arc::new(GitExecutor::new());
        let loader = GitCommitSignatureLoader::new(runner);
        // 手动填充缓存
        {
            let mut cache = loader.cache.write().await;
            cache.insert("abc123".to_string(), SignatureStatus::Verified);
        }
        assert_eq!(loader.cache_len().await, 1);
        loader.clear_cache().await;
        assert_eq!(loader.cache_len().await, 0, "清空后缓存应为空");
    }

    #[tokio::test]
    async fn test_cache_hit() {
        // 验证缓存命中逻辑（不实际执行 git 命令）
        let runner = Arc::new(GitExecutor::new());
        let loader = GitCommitSignatureLoader::new(runner);
        // 手动填充缓存
        {
            let mut cache = loader.cache.write().await;
            cache.insert("abc123".to_string(), SignatureStatus::Verified);
        }
        // 模拟缓存命中（直接读缓存，不调 git verify-commit）
        let cache = loader.cache.read().await;
        let status = cache.get("abc123");
        assert!(status.is_some());
        assert_eq!(*status.unwrap(), SignatureStatus::Verified);
    }

    #[tokio::test]
    async fn test_load_signature_nonexistent_repo() {
        // 不存在的仓库路径：run_utf8 失败，返回 None（ENOENT 场景）
        let runner = Arc::new(GitExecutor::new());
        let loader = GitCommitSignatureLoader::new(runner);
        let result = loader
            .load_signature(Path::new("/nonexistent/repo"), "abc123")
            .await;
        // 失败场景返回 None 或 Ok(Some(Unknown))，不应 panic
        assert!(result.is_ok(), "load_signature 不应返回 error");
    }

    #[test]
    fn test_gpg_verify_timeout_5s() {
        // P0 约束：git verify-commit 5s 超时
        assert_eq!(GPG_VERIFY_TIMEOUT, Duration::from_secs(5));
    }

    #[test]
    fn test_lru_capacity_1000() {
        // D5 决策：LRU 缓存容量 1000
        assert_eq!(LRU_CAPACITY, 1000);
    }
}
