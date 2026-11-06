//! DiffManager 入口协调器（3.3.3 Diff Framework）
//!
//! 对应 Rebased `DiffManager`：
//! - 接收 `DiffRequest` / `DiffRequestChain`，调用算法生成 `DiffResponse`
//! - 使用 `ContentRevisionCache` 避免重复加载
//! - 重构现有 `diff_unstaged` / `diff_staged` 为通过 DiffManager 生成（保持 API 兼容）

use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::diff::algo::{self, compare_chars, compare_lines, compare_words, DiffAlgoError};
use crate::diff::cache::{sha256_hex, ContentRevisionCache};
use crate::diff::model::{
    ComparisonPolicy, ContentRevision, DiffContent, DiffFragment, HighlightPolicy, LineFragment,
};
use crate::error::{AppError, AppResult};
use crate::model::{DiffLine as ModelDiffLine, DiffResponse as ModelDiffResponse};
use crate::process::GitExecutor;

/// `POST /diff/chain` 单次请求的最大文件数（P1-4：防止客户端传 1000 paths
/// 导致串行 git diff 阻塞 close_project 数百秒的 DoS 风险）。
pub const MAX_CHAIN_PATHS: usize = 100;

/// 缓存命中统计（供 E2E 观测命中率，spec A20）。
#[derive(Debug, Clone, Copy, Default)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    /// diff_commit 走算法层（compare_lines）的文件数（E2E 鉴别力锚点）
    pub algo_path: u64,
    /// diff_commit 回退 git diff 文本解析的文件数（E2E 鉴别力锚点）
    pub git_fallback: u64,
}

impl CacheStats {
    /// 命中率（无请求时为 0）。
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 {
            0.0
        } else {
            self.hits as f64 / total as f64
        }
    }
}

/// DiffManager 协调器（对应 Rebased `DiffManager`）。
///
/// 持有 `GitExecutor` 引用与按项目根目录划分的 `ContentRevisionCache`。
pub struct DiffManager {
    git: Arc<GitExecutor>,
    /// 项目级缓存（按 repo_root 索引）
    caches: Mutex<std::collections::HashMap<std::path::PathBuf, Arc<ContentRevisionCache>>>,
    /// 缓存命中统计（P0-1：供 E2E 观测真实缓存命中，而非仅 HTTP 200）
    stats: Mutex<CacheStats>,
}

impl DiffManager {
    pub fn new(git: Arc<GitExecutor>) -> Self {
        Self {
            git,
            caches: Mutex::new(std::collections::HashMap::new()),
            stats: Mutex::new(CacheStats::default()),
        }
    }

    /// 读取累计缓存统计。
    pub fn cache_stats(&self) -> CacheStats {
        *self.stats.lock().unwrap()
    }

    /// 记录 diff_commit 的生成路径（算法层 / git 回退）。
    fn record_path(&self, algo: bool) {
        let mut s = self.stats.lock().unwrap();
        if algo {
            s.algo_path += 1;
        } else {
            s.git_fallback += 1;
        }
    }

    /// 记录一次命中/未命中。
    fn record_cache(&self, hit: bool) {
        let mut s = self.stats.lock().unwrap();
        if hit {
            s.hits += 1;
        } else {
            s.misses += 1;
        }
    }

    /// 获取或初始化项目级 ContentRevisionCache。
    fn cache_for(&self, repo_root: &Path) -> Arc<ContentRevisionCache> {
        let canon = repo_root
            .canonicalize()
            .unwrap_or_else(|_| repo_root.to_path_buf());
        let mut caches = self.caches.lock().unwrap();
        caches
            .entry(canon)
            .or_insert_with(|| Arc::new(ContentRevisionCache::new(repo_root)))
            .clone()
    }

    /// 项目关闭时释放资源（P1-D：清磁盘缓存 + 回收项目级 cache 实例）。
    pub async fn release_project(&self, repo_root: &Path) {
        let canon = repo_root
            .canonicalize()
            .unwrap_or_else(|_| repo_root.to_path_buf());
        let cache = {
            let mut caches = self.caches.lock().unwrap();
            caches.remove(&canon)
        };
        if let Some(cache) = cache {
            // 磁盘清理为 IO，放到 blocking 线程避免冻结 current_thread reactor
            let cache_clone = cache.clone();
            let _ = tokio::task::spawn_blocking(move || cache_clone.clear_disk()).await;
        }
    }

    /// 计算 unstaged diff（保持与现有 `git::diff_unstaged` API 兼容）。
    ///
    /// P0-1 接线：结果按「路径 + 左右侧内容 SHA」缓存，重复查看同一文件
    /// 直接命中缓存，不重复调用 git。
    pub async fn diff_unstaged(
        &self,
        repo_root: &Path,
        path: &str,
        highlight: HighlightPolicy,
    ) -> AppResult<ModelDiffResponse> {
        self.diff_side(repo_root, path, highlight, false, false)
            .await
    }

    /// 计算 staged diff（保持与现有 `git::diff_staged` API 兼容）。
    pub async fn diff_staged(
        &self,
        repo_root: &Path,
        path: &str,
        highlight: HighlightPolicy,
    ) -> AppResult<ModelDiffResponse> {
        self.diff_side(repo_root, path, highlight, true, false)
            .await
    }

    /// R5 U3：每文件 +/- 与字节数统计（unstaged + staged 合并；未跟踪按全文新增计）。
    pub async fn diff_stat(
        &self,
        repo_root: &Path,
        untracked: &[String],
    ) -> AppResult<Vec<crate::model::DiffStatEntry>> {
        let mut map: std::collections::HashMap<String, crate::model::DiffStatEntry> =
            std::collections::HashMap::new();
        for staged in [false, true] {
            let mut args: Vec<&str> = vec!["diff", "--numstat", "--ignore-cr-at-eol"];
            if staged {
                args.push("--cached");
            }
            let out = self.git.run_utf8(repo_root, &args, false).await?;
            if !out.success {
                continue;
            }
            for line in out.stdout.lines() {
                let mut cols = line.splitn(3, '\t');
                let add = cols.next().unwrap_or("");
                let del = cols.next().unwrap_or("");
                let path = cols.next().unwrap_or("").trim();
                if path.is_empty() || path.contains(" => ") {
                    continue;
                }
                let binary = add == "-" || del == "-";
                let additions = add.parse::<u64>().unwrap_or(0);
                let deletions = del.parse::<u64>().unwrap_or(0);
                let entry =
                    map.entry(path.to_string())
                        .or_insert_with(|| crate::model::DiffStatEntry {
                            path: path.to_string(),
                            ..Default::default()
                        });
                entry.additions = entry.additions.saturating_add(additions);
                entry.deletions = entry.deletions.saturating_add(deletions);
                entry.binary |= binary;
            }
        }
        for path in untracked {
            let full = repo_root.join(path);
            let meta = tokio::fs::metadata(&full).await.ok();
            let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let mut binary = false;
            let mut additions = 0u64;
            if size > 0 && size <= 8 * 1024 * 1024 {
                if let Ok(bytes) = tokio::fs::read(&full).await {
                    binary = bytes.iter().take(8192).any(|b| *b == 0);
                    if !binary {
                        additions = bytes.iter().filter(|b| **b == b'\n').count() as u64;
                        if !bytes.ends_with(b"\n") {
                            additions += 1;
                        }
                    }
                }
            }
            let entry = map
                .entry(path.clone())
                .or_insert_with(|| crate::model::DiffStatEntry {
                    path: path.clone(),
                    ..Default::default()
                });
            entry.additions = additions;
            entry.deletions = 0;
            entry.binary = binary;
            entry.size = size;
        }
        let mut out: Vec<_> = map.into_values().collect();
        for entry in &mut out {
            if entry.size == 0 && !entry.path.is_empty() {
                if let Ok(m) = tokio::fs::metadata(repo_root.join(&entry.path)).await {
                    entry.size = m.len();
                }
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    /// 统一的单文件 diff 生成（含缓存）。    /// 统一的单文件 diff 生成（含缓存）。
    ///
    /// 缓存 key = SHA-256(`mode` + `path` + raw git diff 输出)。
    /// 命中则直接反序列化；未命中则解析并写入内存 + 磁盘。
    /// R5 U4：超大文件降级——只取变更 hunk（`-U0`），跳过整文件行数/字节阈值。
    pub async fn diff_changes_only(
        &self,
        repo_root: &Path,
        path: &str,
        highlight: HighlightPolicy,
        staged: bool,
    ) -> AppResult<ModelDiffResponse> {
        self.diff_side(repo_root, path, highlight, staged, true)
            .await
    }

    async fn diff_side(
        &self,
        repo_root: &Path,
        path: &str,
        highlight: HighlightPolicy,
        staged: bool,
        changes_only: bool,
    ) -> AppResult<ModelDiffResponse> {
        // `-U20`：加大 hunk 上下文（默认 3 行）以便前端「折叠未变更区域」
        // 有足够的连续上下文行可折叠（A21 语义需要 >6 行连续未变更）。
        let context_flag = if changes_only { "-U0" } else { "-U20" };
        let args: Vec<&str> = if staged {
            vec![
                "diff",
                "--cached",
                "--no-color",
                context_flag,
                "--ignore-cr-at-eol",
                "--",
                path,
            ]
        } else {
            vec![
                "diff",
                "--no-color",
                context_flag,
                "--ignore-cr-at-eol",
                "--",
                path,
            ]
        };
        // P0-3：先按**文件实际总行数**判断阈值（git diff 只输出变更 hunk，
        // 用 hunk 行数判断会漏掉「文件很大但只改几行」的场景）。
        // R5 U4：changes_only 模式**跳过**阈值（只输出变更 hunk；仍受 32MB 输出上限保护），
        // 让超大文件也能看到变更行，而不是 413 后无路可走。
        if !changes_only {
            let (file_lines, file_bytes) = self.count_file_size(repo_root, path).await;
            if let Err(DiffAlgoError::TooBig(e)) = algo::check_total_lines_too_big(file_lines) {
                return Err(AppError::payload_too_large(format!("DIFF_TOO_BIG: {}", e)));
            }
            if file_bytes > algo::DIFF_TOO_BIG_BYTE_THRESHOLD {
                return Err(AppError::payload_too_large(format!(
                    "DIFF_TOO_BIG: 文件字节数 {} 超过阈值 {}",
                    file_bytes,
                    algo::DIFF_TOO_BIG_BYTE_THRESHOLD
                )));
            }
        }

        // P2-2 修复：缓存 key 改为「工作区文件元信息指纹 + mode + highlight + path」，
        // 不含 git diff 全文，从而**可先查缓存、命中即不执行 git**。
        // 修复前 key 含 raw，必须先跑 git diff 才能算出 key，缓存完全不省 git 调用
        // （实测 20k 行文件 4 次 GET 耗时 215/185/177/163ms 近恒定）。
        let highlight_tag = match highlight {
            HighlightPolicy::ByLine => "line",
            HighlightPolicy::ByWord => "word",
            HighlightPolicy::ByChar => "char",
            HighlightPolicy::DoNotHighlight => "none",
        };
        let fingerprint = self.file_fingerprint(repo_root, path, staged).await;
        let key = sha256_hex(
            format!(
                "{}:{}:{}:{}:{}",
                if staged { "s" } else { "u" },
                if changes_only { "co" } else { "full" },
                highlight_tag,
                path,
                fingerprint
            )
            .as_bytes(),
        );
        let cache = self.cache_for(repo_root);
        // P1-A：内存 → 磁盘两级查询（命中即返回，**不执行 git**）。
        if let Some(cached) = cache.get_cached_or_disk_async(&key).await {
            if let Ok(resp) = serde_json::from_slice::<ModelDiffResponse>(&cached) {
                self.record_cache(true);
                return Ok(resp);
            }
        }
        self.record_cache(false);

        let out = self.git.run_utf8(repo_root, &args, true).await?;
        let raw = out.stdout;

        let mut response = parse_diff(path, &raw);
        if !response.binary {
            self.enrich_inner_fragments(&mut response, highlight)?;
        }
        // P1：异步写缓存（不阻塞 current_thread reactor），失败不影响返回。
        if let Ok(bytes) = serde_json::to_vec(&response) {
            let _ = cache.insert_async(&key, bytes).await;
        }
        Ok(response)
    }

    /// 生成工作区文件指纹（P2-2：供「先查缓存不跑 git」的 key）。
    ///
    /// unstaged：工作区文件 mtime + size（文件不存在用 "absent"）。
    /// staged：额外拼接索引中该 path 的 blob sha（`git ls-files -s`），
    /// 保证暂存内容变化时 key 随之变化。
    async fn file_fingerprint(&self, repo_root: &Path, path: &str, staged: bool) -> String {
        let full = repo_root.join(path);
        let mut parts: Vec<String> = Vec::new();
        match tokio::fs::metadata(&full).await {
            Ok(m) => {
                let mtime = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                parts.push(format!("w:{}:{}", mtime, m.len()));
            }
            Err(_) => parts.push("w:absent".to_string()),
        }
        // 索引 blob sha（形如 `100644 <sha> 0\t<path>`）。
        //
        // **unstaged 也必须包含**：行级暂存/取消暂存只改 index，不改工作区文件
        // 的 mtime/大小；若缓存 key 只看工作区指纹，暂存后再次请求会命中「暂存前」
        // 的缓存，表现为“已暂存的行仍出现在未暂存 diff 里”（F2-12 回归，
        // phase2-line-staging S1/S4/S6 实测）。
        if let Ok(out) = self
            .git
            .run_utf8(repo_root, &["ls-files", "-s", "--", path], false)
            .await
        {
            let sha = out
                .stdout
                .split_whitespace()
                .nth(1)
                .unwrap_or("no-index-entry")
                .to_string();
            parts.push(format!("i:{}", sha));
        }
        if staged {
            // HEAD blob（用于 staged diff 的缓存身份）
            if let Ok(out) = self
                .git
                .run_utf8(repo_root, &["rev-parse", "HEAD"], false)
                .await
            {
                if out.success {
                    parts.push(format!("h:{}", out.stdout.trim()));
                }
            }
        }
        parts.join("|")
    }

    /// 统计文件总行数 + 字节数（P0-3 阈值判定 + P2-B 单行超大防护）。
    ///
    /// P2-A：先 `metadata()` 拿大小，超过字节阈值直接短路返回（不读全文），
    /// 避免大文件被整体读入内存。文件不存在（删除）时返回 (0, 0)。
    async fn count_file_size(&self, repo_root: &Path, path: &str) -> (usize, u64) {
        let full = repo_root.join(path);
        // P2-A：先用 metadata 判定字节数，超阈值直接短路，不读全文
        let size = match tokio::fs::metadata(&full).await {
            Ok(m) => {
                if !m.is_file() {
                    return (0, 0);
                }
                m.len()
            }
            Err(_) => return (0, 0),
        };
        if size > algo::DIFF_TOO_BIG_BYTE_THRESHOLD {
            // 已超字节阈值，行数无需精确（调用方会先因字节超限拒绝）
            return (0, size);
        }
        // 未超字节阈值：读全文统计行数（有界，最大 = BYTE_THRESHOLD）
        match tokio::fs::read(&full).await {
            Ok(bytes) => {
                if bytes.contains(&0) {
                    return (0, size); // 二进制文件不参与行数阈值
                }
                let newlines = bytes.iter().filter(|b| **b == b'\n').count();
                let lines = if bytes.is_empty() {
                    0
                } else if bytes.ends_with(b"\n") {
                    newlines
                } else {
                    newlines + 1
                };
                (lines, size)
            }
            Err(_) => (0, size),
        }
    }

    /// 计算 commit vs parent 的多文件 Diff（对应 `GET /diff/commit/:sha`）。
    ///
    /// 返回 `Vec<ModelDiffResponse>`，每个文件一个。
    /// P1-1：先 `cat-file -e` 校验 sha / parent 存在，不存在返回 404，
    /// 避免客户端收到 200 + 空数组无法区分「无变更」与「sha 不存在」。
    pub async fn diff_commit(
        &self,
        repo_root: &Path,
        sha: &str,
        parent: Option<&str>,
        highlight: HighlightPolicy,
    ) -> AppResult<Vec<ModelDiffResponse>> {
        // P1-1：sha 存在性校验
        self.ensure_commit_exists(repo_root, sha).await?;
        // Resolve parent SHA
        let parent_sha = match parent {
            Some(p) => {
                self.ensure_commit_exists(repo_root, p).await?;
                p.to_string()
            }
            None => format!("{}^", sha),
        };
        // root commit 无 parent 时返回空（而非 500）
        if parent.is_none() && !self.commit_exists(repo_root, &parent_sha).await {
            return Ok(Vec::new());
        }
        // List files changed between parent and sha
        let name_status = self
            .git
            .run_utf8(
                repo_root,
                &["diff", "--name-status", &parent_sha, sha],
                false,
            )
            .await?;
        let mut results = Vec::new();
        for line in name_status.stdout.lines() {
            // Format: "M\tpath/to/file" or "A\tpath" or "D\tpath" or "R100\told\tnew"
            let parts: Vec<&str> = line.splitn(3, '\t').collect();
            if parts.is_empty() {
                continue;
            }
            let status = parts[0];
            // Use the latest path (for renames, parts[2]; otherwise parts[1])
            let path_str = if parts.len() >= 3 {
                parts[2]
            } else if parts.len() == 2 {
                parts[1]
            } else {
                continue;
            };
            let _ = status;
            // A12：按 SHA 缓存内容（spec 语义：二次访问同一 sha 不再调 git show）。
            // 侧内容分别取自 parent（left）与 commit（right），均走同一个
            // ContentRevisionCache（内存 LRU → 磁盘 → git show 三级）。
            let left_content = self
                .load_revision_content(repo_root, &parent_sha, path_str)
                .await;
            let right_content = self.load_revision_content(repo_root, sha, path_str).await;

            // 两侧内容都拿到时，直接用算法层（compare_lines）生成行级 diff，
            // 不再依赖 git diff 文本解析（真正兑现「Diff 框架」而非 git 透传）。
            // 任一侧缺失（新增/删除/二进制）或内容过大时，回退 git diff。
            let algorithm_response = match (&left_content, &right_content) {
                (Some(l), Some(r))
                    if !l.contains(&0)
                        && !r.contains(&0)
                        && l.len() as u64 <= algo::DIFF_TOO_BIG_BYTE_THRESHOLD
                        && r.len() as u64 <= algo::DIFF_TOO_BIG_BYTE_THRESHOLD =>
                {
                    let ls = String::from_utf8_lossy(l);
                    let rs = String::from_utf8_lossy(r);
                    self.build_response_from_fragments(path_str, &ls, &rs, highlight)
                        .ok()
                }
                _ => None,
            };
            if let Some(resp) = algorithm_response {
                self.record_path(true);
                results.push(resp);
                continue;
            }
            self.record_path(false);

            // Get unified diff for this file
            let out = self
                .git
                .run_utf8(
                    repo_root,
                    &["diff", "--no-color", &parent_sha, sha, "--", path_str],
                    false,
                )
                .await?;
            let mut response = parse_diff(path_str, &out.stdout);
            if !response.binary {
                self.enrich_inner_fragments(&mut response, highlight)?;
            }
            results.push(response);
        }
        Ok(results)
    }

    /// 处理 DiffRequestChain（对应 `POST /diff/chain`）。
    ///
    /// 接收文件路径列表与模式，返回每个文件的 `ModelDiffResponse`。
    /// P1-4：`paths` 数量超过 `MAX_CHAIN_PATHS` 直接拒绝，避免串行 git diff 阻塞。
    pub async fn diff_chain(
        &self,
        repo_root: &Path,
        paths: &[String],
        mode: &str,
        highlight: HighlightPolicy,
    ) -> AppResult<Vec<ModelDiffResponse>> {
        if paths.len() > MAX_CHAIN_PATHS {
            return Err(AppError::bad_request(format!(
                "paths 数量 {} 超过上限 {}",
                paths.len(),
                MAX_CHAIN_PATHS
            )));
        }
        let mut results = Vec::with_capacity(paths.len());
        for path in paths {
            let response = match mode {
                "staged" => self.diff_staged(repo_root, path, highlight).await?,
                _ => self.diff_unstaged(repo_root, path, highlight).await?,
            };
            results.push(response);
        }
        Ok(results)
    }

    /// 为 DiffResponse 填充行内 word 级 / char 级 fragments。
    ///
    /// P0-3：基于**整体行数**检查阈值（不再对单行文本调 compare_words 导致
    /// `lines().count()==1` 永不触发）。超阈值返回 `AppError::payload_too_large`
    /// （HTTP 413 + `DIFF_TOO_BIG` 业务码），前端可展示明确提示。
    ///
    /// `highlight = BY_LINE` 或 `DO_NOT_HIGHLIGHT` 时跳过 enrich（保持向后兼容）。
    fn enrich_inner_fragments(
        &self,
        response: &mut ModelDiffResponse,
        highlight: HighlightPolicy,
    ) -> AppResult<()> {
        // P0-3：整体行数阈值检查（左右侧取最大）
        let total_lines = response.left_lines.len().max(response.right_lines.len());
        if let Err(DiffAlgoError::TooBig(e)) = algo::check_total_lines_too_big(total_lines) {
            return Err(AppError::payload_too_large(format!("DIFF_TOO_BIG: {}", e)));
        }
        match highlight {
            HighlightPolicy::ByLine | HighlightPolicy::DoNotHighlight => Ok(()),
            HighlightPolicy::ByWord => {
                self.compute_inner_fragments(response, compare_words);
                Ok(())
            }
            HighlightPolicy::ByChar => {
                self.compute_inner_fragments(response, compare_chars);
                Ok(())
            }
        }
    }

    /// 计算行内 fragments（P1-6：word / char 共用一套配对逻辑，仅算法函数不同）。
    fn compute_inner_fragments<F>(&self, response: &mut ModelDiffResponse, compare: F)
    where
        F: Fn(&str, &str, ComparisonPolicy) -> Result<Vec<DiffFragment>, DiffAlgoError>,
    {
        let mut li = 0usize;
        let mut ri = 0usize;
        while li < response.left_lines.len() && ri < response.right_lines.len() {
            let l = &response.left_lines[li];
            let r = &response.right_lines[ri];
            if l.kind == '-' && r.kind == '+' {
                if let Ok(fragments) = compare(&l.text, &r.text, ComparisonPolicy::Default) {
                    if !fragments.is_empty() && !l.text.is_empty() && !r.text.is_empty() {
                        response.left_lines[li].inner_fragments = fragments.clone();
                        response.right_lines[ri].inner_fragments = fragments;
                    }
                }
                li += 1;
                ri += 1;
            } else if l.kind == '-' {
                li += 1;
            } else if r.kind == '+' {
                ri += 1;
            } else {
                li += 1;
                ri += 1;
            }
        }
    }

    /// 直接对两段文本做行级 Diff（不依赖 git，对应 Rebased `DiffManager.compareContents`）。
    ///
    /// 用于「Compare with Clipboard」等无 VCS 来源的场景，也是
    /// `compare_lines` 算法入口的生产接线点。
    pub fn compare_texts(
        &self,
        text1: &str,
        text2: &str,
        policy: ComparisonPolicy,
    ) -> AppResult<Vec<LineFragment>> {
        algo::compare_lines(text1, text2, policy).map_err(|e| match e {
            DiffAlgoError::TooBig(e) => AppError::payload_too_large(format!("DIFF_TOO_BIG: {}", e)),
        })
    }

    /// 基于 `DiffContent` 抽象的对比（对齐 Rebased `DiffContent` / `ContentRevision`）。
    ///
    /// 支持 File / Document / Empty 三类内容：
    /// - `DiffContent::Empty` 表示该侧缺失（新增文件的 before / 删除文件的 after），
    ///   对比结果该侧为空。
    /// - `Document` 按 charset 解码；`File` 按 UTF-8 lossy 解码。
    ///
    /// 这是 `DiffContent` / `ContentRevision` 抽象的生产接线点，供下游
    /// （3.4.10 Git Diff 集成 / Compare with Branch / Compare with Clipboard）复用。
    pub fn compare_contents(
        &self,
        left: &DiffContent,
        right: &DiffContent,
        policy: ComparisonPolicy,
    ) -> AppResult<Vec<LineFragment>> {
        let l = decode_content(left);
        let r = decode_content(right);
        self.compare_texts(&l, &r, policy)
    }

    /// 从 `ContentRevision` 构造对比（对齐 Rebased `ContentRevision.getContent()`）。
    pub fn compare_revisions(
        &self,
        left: &ContentRevision,
        right: &ContentRevision,
        policy: ComparisonPolicy,
    ) -> AppResult<Vec<LineFragment>> {
        let l = String::from_utf8_lossy(left.get_content()).into_owned();
        let r = String::from_utf8_lossy(right.get_content()).into_owned();
        self.compare_texts(&l, &r, policy)
    }

    /// 三方合并（brief D7-5 承诺的公开方法，供下游 3.4.6 Merge/Rebase 与
    /// 3.4.7 冲突解决直接调用，无需绕到 `git::diff3_blocks`）。
    ///
    /// 返回 `Vec<ThreeWayBlock>`；每块含 `block_type`（Context/Conflict）与
    /// `resolution_side`（Both/Ours/Theirs/None），调用方可据此正确重建文件
    /// （避免 P0-A 式「单侧修改被丢弃」）。
    pub fn three_way(
        &self,
        base: &str,
        ours: &str,
        theirs: &str,
        policy: ComparisonPolicy,
    ) -> AppResult<Vec<algo::ThreeWayBlock>> {
        algo::compare_lines_three_way(base, ours, theirs, policy).map_err(|e| match e {
            DiffAlgoError::TooBig(e) => AppError::payload_too_large(format!("DIFF_TOO_BIG: {}", e)),
        })
    }

    /// 按 SHA 加载版本内容（A12：内存 LRU → 磁盘 → git show 三级）。
    ///
    /// 缓存键 = SHA-256(sha:path)（40 位十六进制，满足 `is_full_sha`）。
    /// 命中任一缓存层不调用 git；未命中时 `git show <sha>:<path>` 并写入两级缓存。
    async fn load_revision_content(
        &self,
        repo_root: &Path,
        sha: &str,
        path: &str,
    ) -> Option<Vec<u8>> {
        let cache = self.cache_for(repo_root);
        let key = sha256_hex(format!("{}:{}", sha, path).as_bytes());
        // 三级查找（内存 → 磁盘）
        if let Some(bytes) = cache.get_cached_or_disk_async(&key).await {
            self.record_cache(true);
            return Some(bytes);
        }
        // 未命中：git show
        let show = self
            .git
            .run_raw(
                repo_root,
                &["show", &format!("{}:{}", sha, path)],
                None,
                crate::process::COMPLEX_OP_TIMEOUT,
            )
            .await;
        match show {
            Ok(out) if out.success => {
                self.record_cache(false);
                let bytes = out.stdout;
                let _ = cache.insert_async(&key, bytes.clone()).await;
                Some(bytes)
            }
            _ => None,
        }
    }

    /// 用算法层（`compare_lines` + word/char enrich）直接生成 `DiffResponse`（A12 真正落地）。
    ///
    /// 与 `git diff` 文本解析路径等价，但完全走框架算法，不依赖 git 输出格式。
    fn build_response_from_fragments(
        &self,
        path: &str,
        left_text: &str,
        right_text: &str,
        highlight: HighlightPolicy,
    ) -> AppResult<ModelDiffResponse> {
        let left_lines: Vec<String> = left_text.lines().map(String::from).collect();
        let right_lines: Vec<String> = right_text.lines().map(String::from).collect();
        // R5：行尾 CR 不参与比较（否则 CRLF 一侧会把整个文件判成全改）。
        let left_cmp = left_text.replace("\r\n", "\n");
        let right_cmp = right_text.replace("\r\n", "\n");
        let fragments = compare_lines(&left_cmp, &right_cmp, ComparisonPolicy::Default).map_err(
            |e| match e {
                DiffAlgoError::TooBig(e) => {
                    AppError::payload_too_large(format!("DIFF_TOO_BIG: {}", e))
                }
            },
        )?;

        // 把 LineFragment（0-based 行区间）展开为左右 DiffLine 列表
        let mut left_out: Vec<ModelDiffLine> = Vec::new();
        let mut right_out: Vec<ModelDiffLine> = Vec::new();
        let mut l_idx = 0usize;
        let mut r_idx = 0usize;
        for f in &fragments {
            // 区间前的上下文行
            while l_idx < f.start1 && r_idx < f.start2 {
                left_out.push(ModelDiffLine {
                    kind: ' ',
                    left_number: Some((l_idx + 1) as u32),
                    right_number: None,
                    text: left_lines.get(l_idx).cloned().unwrap_or_default(),
                    inner_fragments: Vec::new(),
                });
                right_out.push(ModelDiffLine {
                    kind: ' ',
                    left_number: None,
                    right_number: Some((r_idx + 1) as u32),
                    text: right_lines.get(r_idx).cloned().unwrap_or_default(),
                    inner_fragments: Vec::new(),
                });
                l_idx += 1;
                r_idx += 1;
            }
            // 变更区间
            for i in f.start1..f.end1 {
                left_out.push(ModelDiffLine {
                    kind: '-',
                    left_number: Some((i + 1) as u32),
                    right_number: None,
                    text: left_lines.get(i).cloned().unwrap_or_default(),
                    inner_fragments: Vec::new(),
                });
            }
            for i in f.start2..f.end2 {
                right_out.push(ModelDiffLine {
                    kind: '+',
                    left_number: None,
                    right_number: Some((i + 1) as u32),
                    text: right_lines.get(i).cloned().unwrap_or_default(),
                    inner_fragments: Vec::new(),
                });
            }
            l_idx = l_idx.max(f.end1);
            r_idx = r_idx.max(f.end2);
        }
        // 尾部上下文
        while l_idx < left_lines.len() && r_idx < right_lines.len() {
            left_out.push(ModelDiffLine {
                kind: ' ',
                left_number: Some((l_idx + 1) as u32),
                right_number: None,
                text: left_lines.get(l_idx).cloned().unwrap_or_default(),
                inner_fragments: Vec::new(),
            });
            right_out.push(ModelDiffLine {
                kind: ' ',
                left_number: None,
                right_number: Some((r_idx + 1) as u32),
                text: right_lines.get(r_idx).cloned().unwrap_or_default(),
                inner_fragments: Vec::new(),
            });
            l_idx += 1;
            r_idx += 1;
        }

        let mut response = ModelDiffResponse {
            path: path.to_string(),
            binary: false,
            left_lines: left_out,
            right_lines: right_out,
        };
        self.enrich_inner_fragments(&mut response, highlight)?;
        Ok(response)
    }

    /// 校验 commit 是否存在（P1-1）。
    async fn ensure_commit_exists(&self, repo_root: &Path, sha: &str) -> AppResult<()> {
        if self.commit_exists(repo_root, sha).await {
            Ok(())
        } else {
            Err(AppError::not_found(format!("commit 不存在: {}", sha)))
        }
    }

    /// 判断 commit 是否存在（`git cat-file -e <sha>^{commit}`）。
    ///
    /// P1-1：`run_utf8` 不检查子进程退出码（非零也返回 Ok），
    /// 必须显式检查 `success`，否则不存在的 sha 会被误判为存在。
    async fn commit_exists(&self, repo_root: &Path, sha: &str) -> bool {
        let rev = format!("{}^{{commit}}", sha);
        match self
            .git
            .run_utf8(repo_root, &["cat-file", "-e", &rev], false)
            .await
        {
            Ok(out) => out.success,
            Err(_) => false,
        }
    }
}

/// 将 `DiffContent` 解码为字符串（`Empty` → 空串）。
fn decode_content(content: &DiffContent) -> String {
    match content {
        DiffContent::Empty => String::new(),
        _ => String::from_utf8_lossy(content.get_content()).into_owned(),
    }
}

/// 解析 unified diff 文本为 `model::DiffResponse`（迁移自 `git::parse_diff`）。
///
/// 与现有 `git::parse_diff` 实现完全一致，保持向后兼容。
fn parse_diff(path: &str, raw: &str) -> ModelDiffResponse {
    if raw.contains("Binary files") || raw.contains("GIT binary patch") {
        return ModelDiffResponse {
            path: path.to_string(),
            binary: true,
            left_lines: vec![],
            right_lines: vec![],
        };
    }
    let mut left_lines = Vec::new();
    let mut right_lines = Vec::new();
    let mut left_no = 0u32;
    let mut right_no = 0u32;
    let mut in_hunk = false;

    for line in raw.lines() {
        if line.starts_with("@@") {
            in_hunk = true;
            if let Some(hunk) = parse_hunk_header(line) {
                left_no = hunk.0;
                right_no = hunk.1;
            }
            continue;
        }
        if !in_hunk {
            continue;
        }
        // P1-F：进入 hunk 后，所有以 '+'/'-'/' ' 开头的行都是内容行。
        // 文件头 `--- a/x` / `+++ b/x` 只出现在第一个 hunk 之前（in_hunk == false），
        // 因此这里不能再按前缀 `---`/`+++` 丢弃——否则内容行 `-- dash` / `++ plus`
        // 会被静默丢弃（R2 审计 P1-F 实测复现）。
        let (kind, text) = if let Some(rest) = line.strip_prefix('+') {
            ('+', rest)
        } else if let Some(rest) = line.strip_prefix('-') {
            ('-', rest)
        } else if let Some(rest) = line.strip_prefix(' ') {
            (' ', rest)
        } else {
            continue;
        };
        match kind {
            '-' => {
                left_lines.push(ModelDiffLine {
                    kind,
                    left_number: Some(left_no),
                    right_number: None,
                    text: text.to_string(),
                    inner_fragments: Vec::new(),
                });
                left_no += 1;
            }
            '+' => {
                right_lines.push(ModelDiffLine {
                    kind,
                    left_number: None,
                    right_number: Some(right_no),
                    text: text.to_string(),
                    inner_fragments: Vec::new(),
                });
                right_no += 1;
            }
            _ => {
                left_lines.push(ModelDiffLine {
                    kind,
                    left_number: Some(left_no),
                    right_number: None,
                    text: text.to_string(),
                    inner_fragments: Vec::new(),
                });
                right_lines.push(ModelDiffLine {
                    kind,
                    left_number: None,
                    right_number: Some(right_no),
                    text: text.to_string(),
                    inner_fragments: Vec::new(),
                });
                left_no += 1;
                right_no += 1;
            }
        }
    }
    ModelDiffResponse {
        path: path.to_string(),
        binary: false,
        left_lines,
        right_lines,
    }
}

fn parse_hunk_header(line: &str) -> Option<(u32, u32)> {
    let rest = line.trim_start_matches("@@").trim();
    let parts: Vec<&str> = rest
        .split(" @@")
        .next()
        .unwrap_or(rest)
        .split(' ')
        .collect();
    if parts.len() < 2 {
        return None;
    }
    let left = parts[0].trim_start_matches('-');
    let right = parts[1].trim_start_matches('+');
    let left_start: u32 = left.split(',').next()?.parse().ok()?;
    let right_start: u32 = right.split(',').next()?.parse().ok()?;
    Some((left_start, right_start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_diff_binary_files() {
        let raw = "Binary files a/x.bin and b/x.bin differ\n";
        let r = parse_diff("x.bin", raw);
        assert!(r.binary);
        assert!(r.left_lines.is_empty());
        assert!(r.right_lines.is_empty());
    }

    #[test]
    fn parse_diff_unified_format() {
        let raw = "\
diff --git a/x.txt b/x.txt
index abc..def 100644
--- a/x.txt
+++ b/x.txt
@@ -1,3 +1,3 @@
 line1
-old line
+new line
 line3
";
        let r = parse_diff("x.txt", raw);
        assert!(!r.binary);
        assert_eq!(r.path, "x.txt");
        // 3 left lines: line1, old line, line3
        assert_eq!(r.left_lines.len(), 3);
        // 3 right lines: line1, new line, line3
        assert_eq!(r.right_lines.len(), 3);
        assert_eq!(r.left_lines[1].kind, '-');
        assert_eq!(r.left_lines[1].text, "old line");
        assert_eq!(r.right_lines[1].kind, '+');
        assert_eq!(r.right_lines[1].text, "new line");
    }

    /// P1-F：内容行以 `--` / `++` 开头时不得被丢弃（旧实现按前缀误判为文件头）。
    #[test]
    fn parse_diff_keeps_dash_and_plus_prefixed_content_lines() {
        let raw = "\
diff --git a/x.txt b/x.txt
--- a/x.txt
+++ b/x.txt
@@ -1,2 +1,2 @@
--- dash comment
+++ plus comment
 context
";
        let r = parse_diff("x.txt", raw);
        assert!(!r.binary);
        let left_texts: Vec<&str> = r.left_lines.iter().map(|l| l.text.as_str()).collect();
        let right_texts: Vec<&str> = r.right_lines.iter().map(|l| l.text.as_str()).collect();
        assert!(
            left_texts.contains(&"-- dash comment"),
            "删除行 '-- dash comment' 不得丢失: {:?}",
            left_texts
        );
        assert!(
            right_texts.contains(&"++ plus comment"),
            "新增行 '++ plus comment' 不得丢失: {:?}",
            right_texts
        );
    }

    #[test]
    fn parse_hunk_header_basic() {
        let h = parse_hunk_header("@@ -1,3 +1,3 @@");
        assert_eq!(h, Some((1, 1)));
    }

    #[test]
    fn parse_hunk_header_no_count() {
        let h = parse_hunk_header("@@ -10 +20 @@");
        assert_eq!(h, Some((10, 20)));
    }

    #[test]
    fn parse_hunk_header_invalid() {
        assert_eq!(parse_hunk_header("not a hunk"), None);
    }

    #[test]
    fn diff_response_with_inner_fragments_default_empty() {
        // Without enriching, inner_fragments is empty
        let mut r = ModelDiffResponse {
            path: "x.txt".to_string(),
            binary: false,
            left_lines: vec![ModelDiffLine {
                kind: '-',
                left_number: None,
                right_number: None,
                text: "old".to_string(),
                inner_fragments: Vec::new(),
            }],
            right_lines: vec![ModelDiffLine {
                kind: '+',
                left_number: None,
                right_number: None,
                text: "new".to_string(),
                inner_fragments: Vec::new(),
            }],
        };
        assert!(r.left_lines[0].inner_fragments.is_empty());
        // simulate word-level enrichment manually using compare_words
        if let Ok(fragments) = compare_words("old", "new", ComparisonPolicy::Default) {
            r.left_lines[0].inner_fragments = fragments.clone();
            r.right_lines[0].inner_fragments = fragments;
        }
        // After enrichment, fragments may be non-empty if words differ
        assert!(
            !r.left_lines[0].inner_fragments.is_empty()
                || !r.right_lines[0].inner_fragments.is_empty(),
            "Expected word-level fragments for 'old' vs 'new'"
        );
    }

    #[test]
    fn content_revision_cache_diff_manager_construction() {
        // Smoke test: DiffManager can be constructed
        let git = Arc::new(GitExecutor::new());
        let manager = DiffManager::new(git);
        // Caches map starts empty
        let caches = manager.caches.lock().unwrap();
        assert!(caches.is_empty());
    }

    // ---- P0 整改验证单测 ----

    /// P0-3：整体行数超阈值时 enrich 返回 413（而非静默 return）。
    #[test]
    fn enrich_inner_fragments_returns_too_big_error() {
        let git = Arc::new(GitExecutor::new());
        let manager = DiffManager::new(git);
        let over = crate::diff::algo::DIFF_TOO_BIG_LINE_THRESHOLD + 1;
        let mut r = ModelDiffResponse {
            path: "big.txt".to_string(),
            binary: false,
            left_lines: (0..over)
                .map(|i| ModelDiffLine {
                    kind: '-',
                    left_number: Some(i as u32 + 1),
                    right_number: None,
                    text: format!("line {}", i),
                    inner_fragments: Vec::new(),
                })
                .collect(),
            right_lines: Vec::new(),
        };
        let err = manager
            .enrich_inner_fragments(&mut r, HighlightPolicy::ByWord)
            .expect_err("超过阈值必须返回错误");
        assert_eq!(err.status(), axum::http::StatusCode::PAYLOAD_TOO_LARGE);
        assert!(err.message().contains("DIFF_TOO_BIG"), "{}", err.message());
    }

    /// P0-3：未超阈值时正常 enrich，不返回错误。
    #[test]
    fn enrich_inner_fragments_ok_under_threshold() {
        let git = Arc::new(GitExecutor::new());
        let manager = DiffManager::new(git);
        let mut r = ModelDiffResponse {
            path: "small.txt".to_string(),
            binary: false,
            left_lines: vec![ModelDiffLine {
                kind: '-',
                left_number: Some(1),
                right_number: None,
                text: "old word".to_string(),
                inner_fragments: Vec::new(),
            }],
            right_lines: vec![ModelDiffLine {
                kind: '+',
                left_number: None,
                right_number: Some(1),
                text: "new word".to_string(),
                inner_fragments: Vec::new(),
            }],
        };
        manager
            .enrich_inner_fragments(&mut r, HighlightPolicy::ByWord)
            .expect("未超阈值应成功");
        assert!(
            !r.left_lines[0].inner_fragments.is_empty(),
            "word 级 fragments 应被填充"
        );
    }

    /// P0-5：`compare_lines_three_way`（被 `git::diff3_blocks` 生产调用）返回冲突块。
    #[test]
    fn three_way_wired_returns_conflict() {
        let blocks = algo::compare_lines_three_way(
            "line\n",
            "ours\n",
            "theirs\n",
            ComparisonPolicy::Default,
        )
        .expect("三方合并应成功");
        assert!(
            blocks
                .iter()
                .any(|b| b.block_type == algo::ThreeWayBlockType::Conflict),
            "ours/theirs 都改且不同应产生 conflict: {:?}",
            blocks
        );
    }

    /// P0-5：only one side changed 不应判为冲突（旧实现 bug 回归）。
    #[test]
    fn three_way_only_one_side_changed_is_context() {
        let blocks = algo::compare_lines_three_way(
            "line\n",
            "modified\n",
            "line\n",
            ComparisonPolicy::Default,
        )
        .expect("三方合并应成功");
        assert!(
            blocks
                .iter()
                .all(|b| b.block_type == algo::ThreeWayBlockType::Context),
            "只有一侧修改不应判冲突: {:?}",
            blocks
        );
    }

    /// P1-4：diff_chain 超过上限直接拒绝。
    #[tokio::test]
    async fn diff_chain_rejects_too_many_paths() {
        let git = Arc::new(GitExecutor::new());
        let manager = DiffManager::new(git);
        let paths: Vec<String> = (0..MAX_CHAIN_PATHS + 1)
            .map(|i| format!("f{}.txt", i))
            .collect();
        let err = manager
            .diff_chain(Path::new("."), &paths, "unstaged", HighlightPolicy::ByWord)
            .await
            .expect_err("超过上限必须拒绝");
        assert_eq!(err.status(), axum::http::StatusCode::BAD_REQUEST);
    }

    /// P0-1：缓存统计初始为 0 且命中率计算正确。
    #[test]
    fn cache_stats_initial_zero() {
        let git = Arc::new(GitExecutor::new());
        let manager = DiffManager::new(git);
        let s = manager.cache_stats();
        assert_eq!(s.hits, 0);
        assert_eq!(s.misses, 0);
        assert_eq!(s.hit_rate(), 0.0);
        manager.record_cache(true);
        manager.record_cache(false);
        let s = manager.cache_stats();
        assert_eq!(s.hits, 1);
        assert_eq!(s.misses, 1);
        assert!((s.hit_rate() - 0.5).abs() < f64::EPSILON);
    }
}
