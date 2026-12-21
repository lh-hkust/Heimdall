//! 3.4.18 持久化 Log 索引（大仓库）——嵌入式 JSON 索引 + 增量 + 损坏重建。
//!
//! 选型说明：提案建议 SQLite，但允许「等价嵌入式方案」。本实现选择
//! **单文件 JSON + SHA-256 校验 + schema 版本**：无新增二进制依赖、跨平台、
//! 便于测试篡改重建；10 万 commit 全量索引约 20-30MB，加载/查询足够快。
//!
//! 职责：
//! - 按仓库持久化 commit 元数据（hash/parents/author/email/时间/subject/signature）
//! - 以 HEAD 为基准增量更新：`git log --all --not <last_head>` 只取新增
//! - schema/checksum/JSON 任一项校验失败 → 自动重建（不让 UI 500）
//! - 后台构建（不阻塞首屏）；状态可查（missing/building/ready/error）
//! - 全量 hash 查询与索引分页（commit_time DESC）
//!
//! 限制：不做可达性 GC（force-push 后的孤儿 commit 保留到下一次 rebuild）；
//! 超过 500k commit 降级在线分页（状态 error，API 返回 not_implemented）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};
use crate::process::GitExecutor;

pub const LOG_INDEX_SCHEMA: u32 = 1;
pub const MAX_INDEXED_COMMITS: usize = 500_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexedCommit {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub author_time: i64,
    pub commit_time: i64,
    pub subject: String,
    /// `%G?`（G/G?/B/U/N…）；索引构建时采集，避免首屏逐行加载签名。
    pub signature: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct IndexFile {
    schema: u32,
    last_head: String,
    updated_at: i64,
    commits: Vec<IndexedCommit>,
    checksum: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum IndexStatus {
    Missing,
    Building,
    Ready,
    Error,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexSnapshot {
    pub status: String,
    pub indexed_commits: usize,
    pub last_head: Option<String>,
    pub updated_at: Option<i64>,
    pub error: Option<String>,
    /// 最近一次更新方式：`full`（首次/重建）/`incremental`（HEAD 变化）/`loaded`（磁盘命中）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_update_mode: Option<String>,
}

struct RepoState {
    status: IndexStatus,
    commits: Vec<IndexedCommit>,
    by_hash: HashMap<String, usize>,
    last_head: Option<String>,
    updated_at: Option<i64>,
    error: Option<String>,
    last_update_mode: Option<String>,
    building: bool,
}

impl Default for RepoState {
    fn default() -> Self {
        Self {
            status: IndexStatus::Missing,
            commits: Vec::new(),
            by_hash: HashMap::new(),
            last_head: None,
            updated_at: None,
            error: None,
            last_update_mode: None,
            building: false,
        }
    }
}

/// 持久化 Log 索引管理器（按 repo_id 分片）。
pub struct LogIndexManager {
    states: std::sync::Mutex<HashMap<String, RepoState>>,
    dir: PathBuf,
}

impl LogIndexManager {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            states: std::sync::Mutex::new(HashMap::new()),
            dir,
        }
    }

    /// 生产构造：`<config_dir>/log-index`（测试用 HEIMDALL_CONFIG_PATH 隔离）。
    pub fn with_config_dir() -> Self {
        Self::new(crate::config::AppConfig::config_dir().join("log-index"))
    }

    fn index_path(dir: &Path, root: &Path) -> PathBuf {
        let canon = root
            .canonicalize()
            .unwrap_or_else(|_| root.to_path_buf())
            .to_string_lossy()
            .to_lowercase();
        let digest = hex_sha256(canon.as_bytes());
        dir.join(format!("{digest}.json"))
    }

    pub fn snapshot(&self, repo_key: &str) -> IndexSnapshot {
        let states = self.states.lock().unwrap_or_else(|e| e.into_inner());
        match states.get(repo_key) {
            Some(s) => IndexSnapshot {
                status: status_str(&s.status).to_string(),
                indexed_commits: s.commits.len(),
                last_head: s.last_head.clone(),
                updated_at: s.updated_at,
                error: s.error.clone(),
                last_update_mode: s.last_update_mode.clone(),
            },
            None => IndexSnapshot {
                status: "missing".to_string(),
                indexed_commits: 0,
                last_head: None,
                updated_at: None,
                error: None,
                last_update_mode: None,
            },
        }
    }

    pub fn all_hashes(&self, repo_key: &str) -> Option<Vec<String>> {
        let states = self.states.lock().unwrap_or_else(|e| e.into_inner());
        let s = states.get(repo_key)?;
        if s.status != IndexStatus::Ready {
            return None;
        }
        Some(s.commits.iter().map(|c| c.hash.clone()).collect())
    }

    /// 索引分页（commit_time DESC, hash DESC）；未 ready 返回 None。
    pub fn query_page(
        &self,
        repo_key: &str,
        page: usize,
        per_page: usize,
    ) -> Option<(Vec<IndexedCommit>, usize)> {
        let states = self.states.lock().unwrap_or_else(|e| e.into_inner());
        let s = states.get(repo_key)?;
        if s.status != IndexStatus::Ready {
            return None;
        }
        let total = s.commits.len();
        let start = (page.saturating_sub(1)).saturating_mul(per_page);
        if start >= total {
            return Some((Vec::new(), total));
        }
        let end = (start + per_page).min(total);
        Some((s.commits[start..end].to_vec(), total))
    }

    /// 确保索引存在且尽量新：命中磁盘/内存直接 ready；否则启动后台构建，
    /// 立即返回 building（首屏不等待 10 万 commit 构建）。
    pub async fn ensure(
        self: &Arc<Self>,
        repo_key: &str,
        root: &Path,
        git: Arc<GitExecutor>,
    ) -> IndexSnapshot {
        let head = resolve_head(&git, root).await.unwrap_or_default();
        {
            let mut states = self.states.lock().unwrap_or_else(|e| e.into_inner());
            let state = states.entry(repo_key.to_string()).or_default();
            if state.building {
                return self.snapshot_locked(state);
            }
            if state.status == IndexStatus::Ready {
                if state.last_head.as_deref() == Some(head.as_str()) {
                    return self.snapshot_locked(state);
                }
                let base = state.last_head.clone();
                state.building = true;
                state.status = IndexStatus::Building;
                drop(states);
                self.spawn_build(repo_key.to_string(), root.to_path_buf(), git, base, head);
                return self.snapshot(repo_key);
            }
        }

        // 首次：尝试从磁盘加载（持久化命中 → 直接 ready）
        if let Some((commits, last_head, updated_at)) = load_disk(&self.dir, root) {
            let mut states = self.states.lock().unwrap_or_else(|e| e.into_inner());
            let state = states.entry(repo_key.to_string()).or_default();
            state.commits = commits;
            state.by_hash = rebuild_map(&state.commits);
            state.last_head = Some(last_head.clone());
            state.updated_at = Some(updated_at);
            state.last_update_mode = Some("loaded".to_string());
            state.status = IndexStatus::Ready;
            state.error = None;
            if last_head == head {
                return self.snapshot_locked(state);
            }
            state.building = true;
            state.status = IndexStatus::Building;
            drop(states);
            self.spawn_build(
                repo_key.to_string(),
                root.to_path_buf(),
                git,
                Some(last_head),
                head,
            );
            return self.snapshot(repo_key);
        }

        {
            let mut states = self.states.lock().unwrap_or_else(|e| e.into_inner());
            let state = states.entry(repo_key.to_string()).or_default();
            if state.building {
                return self.snapshot_locked(state);
            }
            state.building = true;
            state.status = IndexStatus::Building;
        }
        self.spawn_build(repo_key.to_string(), root.to_path_buf(), git, None, head);
        self.snapshot(repo_key)
    }

    /// 强制全量重建（清除损坏索引 / 手动入口）。
    pub async fn rebuild(
        self: &Arc<Self>,
        repo_key: &str,
        root: &Path,
        git: Arc<GitExecutor>,
    ) -> IndexSnapshot {
        let head = resolve_head(&git, root).await.unwrap_or_default();
        {
            let mut states = self.states.lock().unwrap_or_else(|e| e.into_inner());
            let state = states.entry(repo_key.to_string()).or_default();
            if state.building {
                return self.snapshot_locked(state);
            }
            state.building = true;
            state.status = IndexStatus::Building;
            state.error = None;
        }
        let path = Self::index_path(&self.dir, root);
        let _ = std::fs::remove_file(path);
        self.spawn_build(repo_key.to_string(), root.to_path_buf(), git, None, head);
        self.snapshot(repo_key)
    }

    fn snapshot_locked(&self, state: &RepoState) -> IndexSnapshot {
        IndexSnapshot {
            status: status_str(&state.status).to_string(),
            indexed_commits: state.commits.len(),
            last_head: state.last_head.clone(),
            updated_at: state.updated_at,
            error: state.error.clone(),
            last_update_mode: state.last_update_mode.clone(),
        }
    }

    fn spawn_build(
        self: &Arc<Self>,
        repo_key: String,
        root: PathBuf,
        git: Arc<GitExecutor>,
        base: Option<String>,
        head: String,
    ) {
        let manager = self.clone();
        tokio::spawn(async move {
            let result = build_index(&git, &root, base.as_deref()).await;
            match result {
                Ok(new_commits) => {
                    let path = LogIndexManager::index_path(&manager.dir, &root);
                    let (commits, updated_at) = {
                        let mut states = manager.states.lock().unwrap_or_else(|e| e.into_inner());
                        let state = states.entry(repo_key.clone()).or_default();
                        // 增量合并（按 hash 去重）；全量时 new_commits 即全集
                        if base.is_some() && !state.commits.is_empty() {
                            let existing: std::collections::HashSet<String> =
                                state.commits.iter().map(|c| c.hash.clone()).collect();
                            state.commits.extend(
                                new_commits
                                    .into_iter()
                                    .filter(|c| !existing.contains(&c.hash)),
                            );
                        } else {
                            state.commits = new_commits;
                        }
                        if state.commits.len() > MAX_INDEXED_COMMITS {
                            state.status = IndexStatus::Error;
                            state.error = Some(format!(
                                "索引超过 {MAX_INDEXED_COMMITS} 条 commit，已降级在线分页"
                            ));
                            state.building = false;
                            return;
                        }
                        state.commits.sort_by(|a, b| {
                            b.commit_time
                                .cmp(&a.commit_time)
                                .then_with(|| b.hash.cmp(&a.hash))
                        });
                        state.by_hash = rebuild_map(&state.commits);
                        state.last_head = Some(head.clone());
                        state.updated_at = Some(now_secs());
                        state.last_update_mode = Some(if base.is_some() {
                            "incremental".to_string()
                        } else {
                            "full".to_string()
                        });
                        state.status = IndexStatus::Ready;
                        state.error = None;
                        state.building = false;
                        (state.commits.clone(), state.updated_at.unwrap_or(0))
                    };
                    if let Err(e) = persist(&path, &commits, &head, updated_at).await {
                        tracing::warn!(error = ?e, "Log 索引持久化失败（内存索引仍可用）");
                    }
                }
                Err(e) => {
                    let mut states = manager.states.lock().unwrap_or_else(|x| x.into_inner());
                    let state = states.entry(repo_key).or_default();
                    state.status = IndexStatus::Error;
                    state.error = Some(format!("{e:?}"));
                    state.building = false;
                    tracing::warn!(error = ?e, "Log 索引构建失败，降级在线分页");
                }
            }
        });
    }
}

fn status_str(status: &IndexStatus) -> &'static str {
    match status {
        IndexStatus::Missing => "missing",
        IndexStatus::Building => "building",
        IndexStatus::Ready => "ready",
        IndexStatus::Error => "error",
    }
}

fn rebuild_map(commits: &[IndexedCommit]) -> HashMap<String, usize> {
    commits
        .iter()
        .enumerate()
        .map(|(i, c)| (c.hash.clone(), i))
        .collect()
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn hex_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

async fn resolve_head(git: &GitExecutor, root: &Path) -> AppResult<String> {
    let out = git.run_utf8(root, &["rev-parse", "HEAD"], false).await?;
    if !out.success {
        return Ok(String::new());
    }
    Ok(out.stdout.trim().to_string())
}

async fn build_index(
    git: &GitExecutor,
    root: &Path,
    base: Option<&str>,
) -> AppResult<Vec<IndexedCommit>> {
    // 字段分隔 0x1f、记录分隔 0x1e，避免空格/中文作者名歧义。
    let format = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ct%x1f%G?%x1f%s%x1e";
    // 只索引用户可见的提交（HEAD/分支/Tag/远端），排除 refs/notes/*（AI/工具 notes 会污染 Log）。
    let mut args: Vec<&str> = vec![
        "log",
        "HEAD",
        "--branches",
        "--tags",
        "--remotes",
        "--date=unix",
    ];
    if let Some(base) = base.filter(|b| !b.is_empty()) {
        args.push("--not");
        args.push(base);
    }
    args.push(format);
    let out = git.run_utf8(root, &args, false).await?;
    if out.stdout_truncated {
        return Err(AppError::payload_too_large(
            "git log 输出超过 32MB 上限，无法构建完整索引（降级在线分页）",
        ));
    }
    if !out.success {
        if out.stderr.contains("does not have any commits yet")
            || out.stderr.contains("unknown revision")
        {
            return Ok(Vec::new());
        }
        return Err(AppError::git_error(format!(
            "构建 Log 索引失败: {}",
            out.stderr
        )));
    }
    let mut commits = Vec::new();
    for record in out.stdout.split('\u{1e}') {
        let record = record.trim_matches('\n');
        if record.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = record.split('\u{1f}').collect();
        if fields.len() < 8 {
            continue;
        }
        let hash = fields[0].trim();
        if hash.is_empty() {
            continue;
        }
        let parents = fields[1]
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        let author_time = fields[4].trim().parse::<i64>().unwrap_or(0);
        let commit_time = fields[5].trim().parse::<i64>().unwrap_or(author_time);
        let signature = fields[6].trim();
        commits.push(IndexedCommit {
            hash: hash.to_string(),
            parents,
            author: fields[2].to_string(),
            email: fields[3].to_string(),
            author_time,
            commit_time,
            subject: fields[7].to_string(),
            signature: if signature.is_empty() {
                None
            } else {
                Some(signature.to_string())
            },
        });
    }
    Ok(commits)
}

fn checksum_for(commits: &[IndexedCommit], last_head: &str) -> String {
    let payload = serde_json::json!({ "head": last_head, "commits": commits });
    hex_sha256(payload.to_string().as_bytes())
}

fn load_disk(dir: &Path, root: &Path) -> Option<(Vec<IndexedCommit>, String, i64)> {
    let path = LogIndexManager::index_path(dir, root);
    let raw = std::fs::read_to_string(&path).ok()?;
    let file: IndexFile = match serde_json::from_str(&raw) {
        Ok(file) => file,
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "Log 索引 JSON 损坏，将重建");
            let _ = std::fs::remove_file(&path);
            return None;
        }
    };
    if file.schema != LOG_INDEX_SCHEMA {
        tracing::warn!(path = %path.display(), "Log 索引 schema 不匹配，将重建");
        let _ = std::fs::remove_file(path);
        return None;
    }
    let expected = checksum_for(&file.commits, &file.last_head);
    if expected != file.checksum {
        tracing::warn!(path = %path.display(), "Log 索引 checksum 不匹配，将重建");
        let _ = std::fs::remove_file(path);
        return None;
    }
    Some((file.commits, file.last_head, file.updated_at))
}

async fn persist(
    path: &Path,
    commits: &[IndexedCommit],
    last_head: &str,
    updated_at: i64,
) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| AppError::internal(format!("创建 Log 索引目录失败: {e}")))?;
    }
    let file = IndexFile {
        schema: LOG_INDEX_SCHEMA,
        last_head: last_head.to_string(),
        updated_at,
        commits: commits.to_vec(),
        checksum: checksum_for(commits, last_head),
    };
    let data = serde_json::to_vec(&file)
        .map_err(|e| AppError::internal(format!("序列化 Log 索引失败: {e}")))?;
    let tmp = path.with_extension("json.tmp");
    tokio::fs::write(&tmp, data)
        .await
        .map_err(|e| AppError::internal(format!("写 Log 索引失败: {e}")))?;
    tokio::fs::rename(&tmp, path)
        .await
        .map_err(|e| AppError::internal(format!("替换 Log 索引失败: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(hash: &str, time: i64) -> IndexedCommit {
        IndexedCommit {
            hash: hash.to_string(),
            parents: Vec::new(),
            author: "Alice".into(),
            email: "a@example.com".into(),
            author_time: time,
            commit_time: time,
            subject: format!("subject {hash}"),
            signature: None,
        }
    }

    #[test]
    fn checksum_detects_tamper() {
        let commits = vec![commit("a", 1), commit("b", 2)];
        let sum = checksum_for(&commits, "head1");
        let mut tampered = commits.clone();
        tampered[0].subject = "changed".into();
        assert_ne!(sum, checksum_for(&tampered, "head1"));
        assert_eq!(sum, checksum_for(&commits, "head1"));
    }

    #[test]
    fn query_page_sorted_and_bounded() {
        let manager = LogIndexManager::new(std::env::temp_dir().join("heimdall-log-index-test"));
        {
            let mut states = manager.states.lock().unwrap();
            let mut state = RepoState {
                status: IndexStatus::Ready,
                commits: vec![commit("a", 1), commit("b", 3), commit("c", 2)],
                ..Default::default()
            };
            state
                .commits
                .sort_by(|a, b| b.commit_time.cmp(&a.commit_time));
            states.insert("r".into(), state);
        }
        let (page1, total) = manager.query_page("r", 1, 2).unwrap();
        assert_eq!(total, 3);
        assert_eq!(
            page1.iter().map(|c| c.hash.as_str()).collect::<Vec<_>>(),
            vec!["b", "c"]
        );
        let (page2, _) = manager.query_page("r", 2, 2).unwrap();
        assert_eq!(page2.len(), 1);
        assert_eq!(page2[0].hash, "a");
        let (page3, _) = manager.query_page("r", 3, 2).unwrap();
        assert!(page3.is_empty());
    }

    #[test]
    fn corrupt_index_file_is_rejected() {
        let dir =
            std::env::temp_dir().join(format!("heimdall-log-index-corrupt-{}", std::process::id()));
        let root = dir.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        let path = LogIndexManager::index_path(&dir, &root);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "not-json").unwrap();
        assert!(load_disk(&dir, &root).is_none());
        assert!(!path.exists(), "损坏索引应被删除以便重建");
    }

    #[tokio::test]
    async fn persist_then_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "heimdall-log-index-roundtrip-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let root = dir.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        let commits = vec![commit("abc", 10), commit("def", 20)];
        let path = LogIndexManager::index_path(&dir, &root);
        persist(&path, &commits, "head-x", 123).await.unwrap();
        let (loaded, head, updated) = load_disk(&dir, &root).expect("持久化索引应可加载");
        assert_eq!(loaded, commits);
        assert_eq!(head, "head-x");
        assert_eq!(updated, 123);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_index_status_defaults() {
        let manager = LogIndexManager::new(std::env::temp_dir());
        assert_eq!(manager.snapshot("nope").status, "missing");
        assert!(manager.all_hashes("nope").is_none());
    }
}
