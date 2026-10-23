//! 文件索引模块（3.2.3）
//!
//! 对齐 Rebased 文件索引规格（platform-core/README.md §4 + low-resource-customization.md §3）：
//! - Trigram 索引：3 字节滑动窗口，UTF-8 字节级处理（支持中文等非 ASCII）
//! - IndexingService：全量扫描（tokio::fs::read 异步 IO + yield_now）+ 增量更新 + 扫描取消
//! - 索引命名空间：project_key（与 VFS 缓存键对齐）
//! - 内存硬上限：200MB / 20,000 文件
//! - 事件风暴保护：单次 debounce 窗口内 >100 文件变更放弃增量，标记 dirty 全量重建
//!
//! 设计约束：
//! - 保持 `tokio current_thread` flavor——扫描用 `tokio::fs::read`（异步），禁止 `std::fs::read`
//! - 每文件读取后 `yield_now`，确保 reactor 不被饿死
//! - 扫描去重：`start_scan` 幂等，已有扫描在运行则返回已有进度
//! - VFS watcher 事件通过 mpsc 投递给 indexing 独立任务（避免 VFS 依赖 indexing 模块）

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tokio::sync::mpsc;

use crate::config::is_excluded_dir;

/// 索引内存硬上限（字节）——超过则停止扫描 + 标记 dirty + 日志警告。
const INDEX_MEMORY_LIMIT_BYTES: usize = 200 * 1024 * 1024; // 200 MB

/// 索引文件数硬上限——超过则不启动扫描。
const INDEX_FILE_COUNT_LIMIT: usize = 20_000;

/// 大文件跳过阈值（1 MB）——超过则跳过索引，全文搜索时退化为遍历。
const LARGE_FILE_SKIP_BYTES: u64 = 1024 * 1024;

/// 事件风暴阈值——单次 debounce 窗口内变更文件数超过此值则放弃增量更新。
const EVENT_STORM_THRESHOLD: usize = 100;

/// Trigram（3 字节序列）。
type Trigram = [u8; 3];

/// 文件路径表——u32 索引到路径字符串，减少 String 重复存储。
#[derive(Debug, Default)]
struct PathTable {
    paths: Vec<String>,
    path_to_id: HashMap<String, u32>,
}

impl PathTable {
    fn get_or_insert(&mut self, path: &str) -> u32 {
        if let Some(&id) = self.path_to_id.get(path) {
            return id;
        }
        let id = self.paths.len() as u32;
        self.paths.push(path.to_string());
        self.path_to_id.insert(path.to_string(), id);
        id
    }

    fn get_id(&self, path: &str) -> Option<u32> {
        self.path_to_id.get(path).copied()
    }

    fn remove(&mut self, path: &str) {
        self.path_to_id.remove(path);
    }
}

/// Trigram 索引——`HashMap<Trigram, Vec<u32>>`（u32 为路径表索引）。
#[derive(Debug, Default)]
struct TrigramIndex {
    index: HashMap<Trigram, Vec<u32>>,
    path_table: PathTable,
    file_trigrams: HashMap<u32, HashSet<Trigram>>,
}

impl TrigramIndex {
    fn new() -> Self {
        Self::default()
    }

    /// 索引单个文件内容——先删除旧 trigram 项，再提取新 trigram 写入。
    fn index_file(&mut self, rel_path: &str, content: &[u8]) {
        let file_id = self.path_table.get_or_insert(rel_path);
        self.remove_file_trigrams(file_id);
        if content.len() < 3 {
            return;
        }
        let mut trigrams = HashSet::new();
        for window in content.windows(3) {
            let tri: Trigram = [window[0], window[1], window[2]];
            trigrams.insert(tri);
            self.index.entry(tri).or_default().push(file_id);
        }
        self.file_trigrams.insert(file_id, trigrams);
    }

    /// 删除单个文件的全部 trigram 项。
    fn remove_file(&mut self, rel_path: &str) {
        if let Some(file_id) = self.path_table.get_id(rel_path) {
            self.remove_file_trigrams(file_id);
            self.path_table.remove(rel_path);
        }
    }

    fn remove_file_trigrams(&mut self, file_id: u32) {
        if let Some(trigrams) = self.file_trigrams.remove(&file_id) {
            for tri in trigrams {
                if let Some(ids) = self.index.get_mut(&tri) {
                    ids.retain(|&id| id != file_id);
                    if ids.is_empty() {
                        self.index.remove(&tri);
                    }
                }
            }
        }
    }

    /// 基于 trigram 索引搜索——返回包含所有查询 trigram 的文件路径列表。
    fn search(&self, query: &str) -> Vec<String> {
        let query_bytes = query.as_bytes();
        if query_bytes.len() < 3 {
            return self
                .path_table
                .paths
                .iter()
                .filter(|p| p.contains(query))
                .cloned()
                .collect();
        }
        let query_trigrams: HashSet<Trigram> = query_bytes
            .windows(3)
            .map(|w| [w[0], w[1], w[2]])
            .collect();
        if query_trigrams.is_empty() {
            return Vec::new();
        }
        let mut candidate_sets: Vec<HashSet<u32>> = Vec::new();
        for tri in &query_trigrams {
            if let Some(ids) = self.index.get(tri) {
                candidate_sets.push(ids.iter().copied().collect());
            } else {
                return Vec::new();
            }
        }
        let intersection = candidate_sets
            .into_iter()
            .reduce(|a, b| a.intersection(&b).copied().collect())
            .unwrap_or_default();
        intersection
            .into_iter()
            .filter_map(|id| self.path_table.paths.get(id as usize).cloned())
            .collect()
    }

    /// 估算当前索引内存占用（字节）。
    fn estimated_memory_bytes(&self) -> usize {
        let index_size = self.index.len() * 24;
        let vec_size: usize = self.index.values().map(|v| v.len() * 4 + 24).sum();
        let path_size = self.path_table.paths.len() * 40;
        let ft_size = self.file_trigrams.len() * 200;
        index_size + vec_size + path_size + ft_size
    }

    fn clear(&mut self) {
        self.index.clear();
        self.path_table = PathTable::default();
        self.file_trigrams.clear();
    }
}

/// 扫描句柄——持有取消标志与进度计数器。
struct ScanHandle {
    cancel: Arc<AtomicBool>,
    scanned: Arc<AtomicU32>,
    total: Arc<AtomicU32>,
    done: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

impl ScanHandle {
    fn new() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            scanned: Arc::new(AtomicU32::new(0)),
            total: Arc::new(AtomicU32::new(0)),
            done: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// 索引进度响应（`GET /api/indexing/progress`）。
#[derive(Debug, Clone, Serialize)]
pub struct IndexingProgress {
    pub scanned: u32,
    pub total: u32,
    pub done: bool,
    pub cancelled: bool,
}

/// 文件变更事件（VFS watcher 投递给 indexing 模块）。
#[derive(Debug, Clone)]
pub struct FileChangeEvent {
    pub project_key: String,
    pub rel_path: String,
    pub kind: FileChangeKind,
}

#[derive(Debug, Clone, Copy)]
pub enum FileChangeKind {
    Create,
    Modify,
    Remove,
}

/// 全文搜索结果项。
#[derive(Debug, Clone, Serialize)]
pub struct ContentSearchResult {
    pub path: String,
    pub line: u32,
    pub snippet: String,
}

/// 索引服务——管理多个项目的 trigram 索引与扫描任务。
pub struct IndexingService {
    indices: Arc<Mutex<HashMap<String, TrigramIndex>>>,
    scan_handles: Mutex<HashMap<String, ScanHandle>>,
    dirty: Arc<Mutex<HashMap<String, bool>>>,
    change_tx: mpsc::UnboundedSender<FileChangeEvent>,
    enabled: Arc<AtomicBool>,
}

impl IndexingService {
    pub fn new(indexing_enabled: bool) -> Arc<Self> {
        let (change_tx, change_rx) = mpsc::unbounded_channel::<FileChangeEvent>();
        let service = Arc::new(Self {
            indices: Arc::new(Mutex::new(HashMap::new())),
            scan_handles: Mutex::new(HashMap::new()),
            dirty: Arc::new(Mutex::new(HashMap::new())),
            change_tx,
            enabled: Arc::new(AtomicBool::new(indexing_enabled)),
        });
        let service_for_task = service.clone();
        tokio::spawn(async move {
            service_for_task.run_change_consumer(change_rx).await;
        });
        service
    }

    pub fn change_sender(&self) -> mpsc::UnboundedSender<FileChangeEvent> {
        self.change_tx.clone()
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    /// 设置索引启用/禁用（运行时切换）。
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::SeqCst);
        if !enabled {
            self.cancel_all_scans();
            self.clear_all_indices();
        }
    }

    /// 启动全量扫描（幂等——已有扫描在运行则返回已有进度）。
    pub fn start_scan(self: &Arc<Self>, project_root: &Path, project_key: &str) {
        if !self.is_enabled() {
            return;
        }
        {
            let handles = self.scan_handles.lock().unwrap();
            if let Some(handle) = handles.get(project_key) {
                if !handle.done.load(Ordering::SeqCst) {
                    return;
                }
            }
        }
        let handle = ScanHandle::new();
        {
            let mut handles = self.scan_handles.lock().unwrap();
            handles.insert(
                project_key.to_string(),
                ScanHandle {
                    cancel: handle.cancel.clone(),
                    scanned: handle.scanned.clone(),
                    total: handle.total.clone(),
                    done: handle.done.clone(),
                    cancelled: handle.cancelled.clone(),
                },
            );
        }
        let files = collect_indexable_files(project_root);
        handle.total.store(files.len() as u32, Ordering::SeqCst);
        if files.len() > INDEX_FILE_COUNT_LIMIT {
            eprintln!(
                "Heimdall Indexing: 文件数 {} 超过上限 {}，跳过索引扫描",
                files.len(),
                INDEX_FILE_COUNT_LIMIT
            );
            handle.done.store(true, Ordering::SeqCst);
            return;
        }
        let project_key = project_key.to_string();
        let cancel = handle.cancel.clone();
        let scanned = handle.scanned.clone();
        let done = handle.done.clone();
        let cancelled = handle.cancelled.clone();
        let indices = self.indices.clone();
        let dirty = self.dirty.clone();
        let project_root_owned = project_root.to_path_buf();
        tokio::spawn(async move {
            for (rel_path, abs_path) in files {
                if cancel.load(Ordering::SeqCst) {
                    cancelled.store(true, Ordering::SeqCst);
                    done.store(true, Ordering::SeqCst);
                    return;
                }
                let content_result = tokio::fs::read(&abs_path).await;
                match content_result {
                    Ok(content) => {
                        if content.len() as u64 > LARGE_FILE_SKIP_BYTES {
                            scanned.fetch_add(1, Ordering::Relaxed);
                            tokio::task::yield_now().await;
                            continue;
                        }
                        let mut indices = indices.lock().unwrap();
                        let index = indices
                            .entry(project_key.clone())
                            .or_insert_with(TrigramIndex::new);
                        index.index_file(&rel_path, &content);
                        if index.estimated_memory_bytes() > INDEX_MEMORY_LIMIT_BYTES {
                            eprintln!(
                                "Heimdall Indexing: 索引内存超过上限 {}MB，停止扫描",
                                INDEX_MEMORY_LIMIT_BYTES / (1024 * 1024)
                            );
                            index.clear();
                            drop(indices);
                            let mut dirty_map = dirty.lock().unwrap();
                            dirty_map.insert(project_key.clone(), true);
                            done.store(true, Ordering::SeqCst);
                            return;
                        }
                    }
                    Err(_) => { /* 文件读取失败——跳过 */ }
                }
                scanned.fetch_add(1, Ordering::Relaxed);
                tokio::task::yield_now().await;
            }
            done.store(true, Ordering::SeqCst);
            let _ = project_root_owned;
        });
    }

    pub fn get_progress(&self, project_key: &str) -> IndexingProgress {
        let handles = self.scan_handles.lock().unwrap();
        if let Some(handle) = handles.get(project_key) {
            IndexingProgress {
                scanned: handle.scanned.load(Ordering::Relaxed),
                total: handle.total.load(Ordering::Relaxed),
                done: handle.done.load(Ordering::Relaxed),
                cancelled: handle.cancelled.load(Ordering::Relaxed),
            }
        } else {
            IndexingProgress {
                scanned: 0,
                total: 0,
                done: true,
                cancelled: false,
            }
        }
    }

    /// 取消扫描并清理索引（close_project 调用）。
    pub fn cancel_and_clear(&self, project_key: &str) {
        {
            let handles = self.scan_handles.lock().unwrap();
            if let Some(handle) = handles.get(project_key) {
                handle.cancel.store(true, Ordering::SeqCst);
            }
        }
        // 等待扫描退出（带 5s 超时）——在当前线程轮询 done 标志
        let start = std::time::Instant::now();
        loop {
            let done = {
                let handles = self.scan_handles.lock().unwrap();
                handles
                    .get(project_key)
                    .map(|h| h.done.load(Ordering::SeqCst))
                    .unwrap_or(true)
            };
            if done || start.elapsed() > std::time::Duration::from_secs(5) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        {
            let mut handles = self.scan_handles.lock().unwrap();
            handles.remove(project_key);
        }
        {
            let mut indices = self.indices.lock().unwrap();
            if let Some(index) = indices.get_mut(project_key) {
                index.clear();
            }
            indices.remove(project_key);
        }
        {
            let mut dirty = self.dirty.lock().unwrap();
            dirty.remove(project_key);
        }
    }

    fn cancel_all_scans(&self) {
        let handles = self.scan_handles.lock().unwrap();
        for handle in handles.values() {
            handle.cancel.store(true, Ordering::SeqCst);
        }
    }

    fn clear_all_indices(&self) {
        let mut indices = self.indices.lock().unwrap();
        for index in indices.values_mut() {
            index.clear();
        }
        indices.clear();
    }

    /// 基于 trigram 索引搜索全文——返回匹配文件路径列表。
    pub fn search_content_files(&self, project_key: &str, query: &str) -> Vec<String> {
        let indices = self.indices.lock().unwrap();
        if let Some(index) = indices.get(project_key) {
            index.search(query)
        } else {
            Vec::new()
        }
    }

    /// 全文搜索——索引启用时基于 trigram，返回匹配行内容片段。
    /// 调用方需提供 project_root 用于读取文件内容验证匹配行。
    pub fn search_content(
        &self,
        project_key: &str,
        project_root: &Path,
        query: &str,
    ) -> Vec<ContentSearchResult> {
        let candidate_files = self.search_content_files(project_key, query);
        let mut results = Vec::new();
        for rel_path in candidate_files {
            let abs = project_root.join(&rel_path);
            if let Ok(content) = std::fs::read_to_string(&abs) {
                for (line_num, line) in content.lines().enumerate() {
                    if line.contains(query) {
                        let snippet = if line.len() > 200 {
                            format!("{}...", &line[..200])
                        } else {
                            line.to_string()
                        };
                        results.push(ContentSearchResult {
                            path: rel_path.clone(),
                            line: (line_num + 1) as u32,
                            snippet,
                        });
                    }
                }
            }
        }
        results
    }

    async fn run_change_consumer(
        self: Arc<Self>,
        mut rx: mpsc::UnboundedReceiver<FileChangeEvent>,
    ) {
        let mut pending: HashMap<String, Vec<FileChangeEvent>> = HashMap::new();
        loop {
            tokio::select! {
                Some(event) = rx.recv() => {
                    pending
                        .entry(event.project_key.clone())
                        .or_default()
                        .push(event);
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {
                    for (pk, events) in pending.drain() {
                        self.process_file_changes(&pk, events);
                    }
                }
            }
        }
    }

    fn process_file_changes(&self, project_key: &str, events: Vec<FileChangeEvent>) {
        if !self.is_enabled() {
            return;
        }
        if events.len() > EVENT_STORM_THRESHOLD {
            eprintln!(
                "Heimdall Indexing: 事件风暴（{} 文件变更），放弃增量更新，标记 dirty",
                events.len()
            );
            let mut dirty = self.dirty.lock().unwrap();
            dirty.insert(project_key.to_string(), true);
            return;
        }
        let mut indices = self.indices.lock().unwrap();
        let index = indices
            .entry(project_key.to_string())
            .or_insert_with(TrigramIndex::new);
        for event in &events {
            match event.kind {
                FileChangeKind::Remove => {
                    index.remove_file(&event.rel_path);
                }
                FileChangeKind::Create | FileChangeKind::Modify => {
                    let abs = Path::new(&event.rel_path);
                    if let Ok(meta) = std::fs::metadata(abs) {
                        if meta.len() > LARGE_FILE_SKIP_BYTES {
                            continue;
                        }
                    }
                    match std::fs::read(abs) {
                        Ok(content) => {
                            index.index_file(&event.rel_path, &content);
                        }
                        Err(_) => {
                            let mut dirty = self.dirty.lock().unwrap();
                            dirty.insert(project_key.to_string(), true);
                        }
                    }
                }
            }
        }
    }
}

/// 收集可索引文件（排除 DEFAULT_EXCLUDED_DIRS）。
fn collect_indexable_files(project_root: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    collect_indexable_files_recursive(project_root, Path::new(""), &mut files);
    files
}

fn collect_indexable_files_recursive(
    project_root: &Path,
    current_rel: &Path,
    out: &mut Vec<(String, PathBuf)>,
) {
    let dir_abs = project_root.join(current_rel);
    let entries = match std::fs::read_dir(&dir_abs) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let entry_path = entry.path();
        let rel = entry_path
            .strip_prefix(project_root)
            .unwrap_or(&entry_path)
            .to_string_lossy()
            .replace('\\', "/");
        if is_excluded_dir(&rel) {
            continue;
        }
        let file_type = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if file_type.is_dir() {
            // 不递归符号链接目录（防符号链接环）
            if file_type.is_symlink() {
                continue;
            }
            collect_indexable_files_recursive(project_root, Path::new(&rel), out);
        } else if file_type.is_file() {
            out.push((rel, entry_path));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigram_index_basic() {
        let mut index = TrigramIndex::new();
        index.index_file("src/main.rs", b"fn main() {}");
        let results = index.search("main");
        assert!(results.contains(&"src/main.rs".to_string()));
    }

    #[test]
    fn trigram_index_short_query() {
        let mut index = TrigramIndex::new();
        index.index_file("src/main.rs", b"fn main() {}");
        let results = index.search("ma");
        assert!(results.contains(&"src/main.rs".to_string()));
    }

    #[test]
    fn trigram_index_no_match() {
        let mut index = TrigramIndex::new();
        index.index_file("src/main.rs", b"fn main() {}");
        let results = index.search("xyz123");
        assert!(results.is_empty());
    }

    #[test]
    fn trigram_index_remove_file() {
        let mut index = TrigramIndex::new();
        index.index_file("src/main.rs", b"fn main() {}");
        assert!(!index.search("main").is_empty());
        index.remove_file("src/main.rs");
        assert!(index.search("main").is_empty());
    }

    #[test]
    fn trigram_index_utf8_chinese() {
        let mut index = TrigramIndex::new();
        index.index_file("doc.md", "你好世界".as_bytes());
        let results = index.search("你好");
        assert!(results.contains(&"doc.md".to_string()));
    }

    #[test]
    fn trigram_index_reindex_updates() {
        let mut index = TrigramIndex::new();
        index.index_file("a.txt", b"hello world");
        assert!(!index.search("hello").is_empty());
        index.index_file("a.txt", b"goodbye world");
        assert!(index.search("hello").is_empty());
        assert!(!index.search("goodbye").is_empty());
    }

    #[test]
    fn trigram_index_clear() {
        let mut index = TrigramIndex::new();
        index.index_file("a.txt", b"hello");
        index.clear();
        assert!(index.search("hello").is_empty());
    }

    #[test]
    fn is_excluded_dir_filters_build_artifacts() {
        assert!(is_excluded_dir(".git/config"));
        assert!(is_excluded_dir("node_modules/vue"));
        assert!(is_excluded_dir("target/debug/app"));
        assert!(!is_excluded_dir("src/main.rs"));
    }

    #[test]
    fn collect_indexable_files_excludes_dirs() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("heimdall-index-test-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.join(".git/config"), "test").unwrap();
        std::fs::write(dir.join("node_modules/lib.js"), "test").unwrap();
        let files = collect_indexable_files(&dir);
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert!(paths.contains(&"src/main.rs"));
        assert!(!paths.iter().any(|p| p.starts_with(".git")));
        assert!(!paths.iter().any(|p| p.starts_with("node_modules")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
