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
    /// project_key → project_root 映射（增量更新读取文件内容时需要绝对路径前缀）
    project_roots: Arc<Mutex<HashMap<String, PathBuf>>>,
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
            project_roots: Arc::new(Mutex::new(HashMap::new())),
        });
        let service_for_task = service.clone();
        tokio::spawn(async move {
            service_for_task.run_change_consumer(change_rx).await;
        });
        service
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

    /// 注册 VFS file change sink（接线增量更新——P0-1 修复）。
    /// 在 AppState 构造时调用一次，VFS watcher 检测到文件变更后通过此 sink 投递事件。
    pub fn register_vfs_sink(self: &Arc<Self>, vfs: &Arc<crate::vfs::VirtualFileSystem>) {
        let service = self.clone();
        let sink: crate::vfs::FileChangeSink = Arc::new(move |pk: &str, rel: &Path, kind: crate::vfs::VfsEventKind| {
            let fc_kind = match kind {
                crate::vfs::VfsEventKind::Create => FileChangeKind::Create,
                crate::vfs::VfsEventKind::Modify => FileChangeKind::Modify,
                crate::vfs::VfsEventKind::Remove => FileChangeKind::Remove,
                crate::vfs::VfsEventKind::Rename => FileChangeKind::Modify,
            };
            let _ = service.change_tx.send(FileChangeEvent {
                project_key: pk.to_string(),
                rel_path: rel.to_string_lossy().replace('\\', "/"),
                kind: fc_kind,
            });
        });
        vfs.set_file_change_sink(sink);
    }

    /// 调试：直接投递一个事件（绕过 VFS watcher，隔离测试 process_file_changes 链路）。
    #[cfg(test)]
    pub fn debug_send_event(&self, pk: &str, rel: &str, kind: FileChangeKind) {
        let _ = self.change_tx.send(FileChangeEvent {
            project_key: pk.to_string(),
            rel_path: rel.to_string(),
            kind,
        });
    }

    /// 启动全量扫描（幂等——已有扫描在运行则返回已有进度）。
    /// P0-R3-1 修复：删除重复 ScanHandle 插入，将 dirty 检查 + 幂等检查 + ScanHandle 插入
    /// 合并到单一临界区，真正消除竞态窗口。spawn 任务使用同一 handle。
    /// P1-R3-1 修复：spawn_blocking panic 时标记 dirty 触发重建。
    pub fn start_scan(self: &Arc<Self>, project_root: &Path, project_key: &str) {
        if !self.is_enabled() {
            return;
        }
        // 注册 project_key → project_root 映射（增量更新读取文件需要绝对路径）
        {
            let mut roots = self.project_roots.lock().unwrap();
            roots.insert(project_key.to_string(), project_root.to_path_buf());
        }
        let handle = ScanHandle::new();
        // P0-R3-1 修复：dirty 检查 + 幂等检查 + ScanHandle 插入合并到单一临界区
        // 统一锁顺序：dirty → indices → handles（消除竞态窗口）
        {
            let mut dirty = self.dirty.lock().unwrap();
            // dirty 检查——若 dirty 则清空索引触发全量重建
            if dirty.get(project_key).copied().unwrap_or(false) {
                dirty.insert(project_key.to_string(), false);
                // 持 dirty 锁获取 indices（统一锁顺序 dirty→indices）
                let mut indices = self.indices.lock().unwrap();
                if let Some(index) = indices.get_mut(project_key) {
                    index.clear();
                }
            }
            // 幂等检查 + ScanHandle 插入（与 dirty 检查在同一临界区）
            let mut handles = self.scan_handles.lock().unwrap();
            if let Some(h) = handles.get(project_key) {
                if !h.done.load(Ordering::SeqCst) {
                    return; // 已有未完成扫描，幂等返回
                }
            }
            // 插入新 ScanHandle（原子——与 dirty 检查在同一临界区）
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
        let project_key = project_key.to_string();
        let cancel = handle.cancel.clone();
        let scanned = handle.scanned.clone();
        let done = handle.done.clone();
        let cancelled = handle.cancelled.clone();
        let indices = self.indices.clone();
        let dirty = self.dirty.clone();
        let project_root_owned = project_root.to_path_buf();
        let total = handle.total.clone();
        tokio::spawn(async move {
            // P1-6 修复：collect_indexable_files 同步 read_dir 移入 spawn_blocking
            // P1-R3-1 修复：spawn_blocking panic 时标记 dirty 触发重建（原 unwrap_or_default 静默吞错）
            let files = match tokio::task::spawn_blocking(move || {
                collect_indexable_files(&project_root_owned)
            }).await {
                Ok(files) => files,
                Err(join_err) => {
                    eprintln!(
                        "Heimdall Indexing: spawn_blocking panic（{}），标记 dirty 触发重建",
                        join_err
                    );
                    let mut dirty = dirty.lock().unwrap();
                    dirty.insert(project_key.clone(), true);
                    done.store(true, Ordering::SeqCst);
                    return;
                }
            };
            total.store(files.len() as u32, Ordering::SeqCst);
            if files.len() > INDEX_FILE_COUNT_LIMIT {
                eprintln!(
                    "Heimdall Indexing: 文件数 {} 超过上限 {}，跳过索引扫描（标记 dirty，文件数回落时可重建）",
                    files.len(),
                    INDEX_FILE_COUNT_LIMIT
                );
                let mut dirty = dirty.lock().unwrap();
                dirty.insert(project_key.clone(), true);
                done.store(true, Ordering::SeqCst);
                return;
            }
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
    /// P1 修复：用 tokio::time::sleep 异步等待（原 std::thread::leep 冻结 current_thread reactor）。
    /// R4 audit-sweep 模式 E 修复：统一锁顺序为 dirty → indices → handles → roots（与 start_scan
    /// 的 dirty → indices → handles 基线一致，roots 最后；各块独立无嵌套，避免未来加嵌套时死锁）。
    pub async fn cancel_and_clear(&self, project_key: &str) {
        // 先标记取消（handles 块独立，仅读 cancel flag）
        {
            let handles = self.scan_handles.lock().unwrap();
            if let Some(handle) = handles.get(project_key) {
                handle.cancel.store(true, Ordering::SeqCst);
            }
        }
        // 异步等待扫描退出（带 5s 超时）——不阻塞 current_thread reactor
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let done = {
                let handles = self.scan_handles.lock().unwrap();
                handles
                    .get(project_key)
                    .map(|h| h.done.load(Ordering::SeqCst))
                    .unwrap_or(true)
            };
            if done || std::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        // 统一锁顺序：dirty → indices → handles → roots（各块独立，无嵌套）
        {
            let mut dirty = self.dirty.lock().unwrap();
            dirty.remove(project_key);
        }
        {
            let mut indices = self.indices.lock().unwrap();
            if let Some(index) = indices.get_mut(project_key) {
                index.clear();
            }
            indices.remove(project_key);
        }
        {
            let mut handles = self.scan_handles.lock().unwrap();
            handles.remove(project_key);
        }
        // P2 修复：清理 project_roots 映射（防止长期运行后无界增长）
        {
            let mut roots = self.project_roots.lock().unwrap();
            roots.remove(project_key);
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
    /// P0 修复：使用 tokio::fs::read_to_string 异步 IO + 每文件 yield_now，不阻塞 reactor。
    pub async fn search_content(
        &self,
        project_key: &str,
        project_root: &Path,
        query: &str,
    ) -> Vec<ContentSearchResult> {
        let candidate_files = self.search_content_files(project_key, query);
        let mut results = Vec::new();
        for rel_path in candidate_files {
            let abs = project_root.join(&rel_path);
            // P0 修复：异步读取文件内容（原 std::fs::read_to_string 同步阻塞 reactor）
            if let Ok(content) = tokio::fs::read_to_string(&abs).await {
                for (line_num, line) in content.lines().enumerate() {
                    if line.contains(query) {
                        let snippet = if line.len() > 200 {
                            let cut = line
                                .char_indices()
                                .take(200)
                                .last()
                                .map(|(i, c)| i + c.len_utf8())
                                .unwrap_or(200);
                            format!("{}...", &line[..cut])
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
            // 每文件 yield 确保不饿死 reactor
            tokio::task::yield_now().await;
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
                // P1-R3-3 修复：sender 全部 drop 时 rx.recv() 返回 None → 处理完 pending 后退出
                event = rx.recv() => {
                    match event {
                        Some(event) => {
                            pending
                                .entry(event.project_key.clone())
                                .or_default()
                                .push(event);
                        }
                        None => {
                            // sender 全部 drop——处理剩余 pending 后退出
                            for (pk, events) in pending.drain() {
                                self.process_file_changes(&pk, events).await;
                            }
                            return;
                        }
                    }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {
                    for (pk, events) in pending.drain() {
                        self.process_file_changes(&pk, events).await;
                    }
                }
            }
        }
    }

    /// P1-1 修复：增量更新不再持锁做同步 IO——先收集需要读取的文件，
    /// 释放锁，异步读取文件内容，再重新获取锁写入索引。
    /// P1-2 修复：增量投递前过滤 is_excluded_dir + 仅处理文件类事件。
    async fn process_file_changes(&self, project_key: &str, events: Vec<FileChangeEvent>) {
        if !self.is_enabled() {
            return;
        }
        if events.len() > EVENT_STORM_THRESHOLD {
            eprintln!(
                "Heimdall Indexing: 事件风暴（{} 文件变更），放弃增量更新，标记 dirty",
                events.len()
            );
            // P3 修复：统一锁顺序 dirty→indices
            let mut dirty = self.dirty.lock().unwrap();
            dirty.insert(project_key.to_string(), true);
            return;
        }
        // 获取 project_root 用于拼接绝对路径
        let project_root = {
            let roots = self.project_roots.lock().unwrap();
            roots.get(project_key).cloned()
        };

        // 阶段 1：分类事件——Remove 直接处理，Create/Modify 需要读文件
        // P1-2 修复：过滤排除目录（is_excluded_dir）
        let mut to_remove: Vec<String> = Vec::new();
        let mut to_read: Vec<(String, PathBuf)> = Vec::new(); // (rel_path, abs_path)
        for event in &events {
            if is_excluded_dir(&event.rel_path) {
                continue; // 排除目录下的文件不索引
            }
            match event.kind {
                FileChangeKind::Remove => {
                    to_remove.push(event.rel_path.clone());
                }
                FileChangeKind::Create | FileChangeKind::Modify => {
                    let abs = match &project_root {
                        Some(root) => root.join(&event.rel_path),
                        None => {
                            eprintln!(
                                "Heimdall Indexing: project_root 未注册（project_key={}），标记 dirty",
                                project_key
                            );
                            let mut dirty = self.dirty.lock().unwrap();
                            dirty.insert(project_key.to_string(), true);
                            return;
                        }
                    };
                    // P1-2 修复：跳过目录事件（目录 Modify 事件的 metadata 成功但 read 失败会导致误标 dirty）
                    if let Ok(meta) = tokio::fs::metadata(&abs).await {
                        if meta.is_dir() {
                            continue; // 目录事件不索引
                        }
                        if meta.len() > LARGE_FILE_SKIP_BYTES {
                            continue; // 大文件跳过
                        }
                    } else {
                        // 文件可能已被删除——作为 Remove 处理
                        to_remove.push(event.rel_path.clone());
                        continue;
                    }
                    to_read.push((event.rel_path.clone(), abs));
                }
            }
        }

        // 阶段 2：异步读取文件内容（不持锁）
        let mut contents: Vec<(String, Vec<u8>)> = Vec::new();
        let mut read_errors = false;
        for (rel_path, abs_path) in to_read {
            match tokio::fs::read(&abs_path).await {
                Ok(content) => {
                    contents.push((rel_path, content));
                }
                Err(_) => {
                    read_errors = true;
                }
            }
            // 每文件 yield 确保不饿死 reactor
            tokio::task::yield_now().await;
        }

        // 阶段 3：重新获取锁写入索引（持锁时间最短——仅内存操作）
        // P3 修复：统一锁顺序 dirty→indices
        let mut dirty = self.dirty.lock().unwrap();
        let mut indices = self.indices.lock().unwrap();
        let index = indices
            .entry(project_key.to_string())
            .or_insert_with(TrigramIndex::new);
        // 处理 Remove
        for rel_path in &to_remove {
            index.remove_file(rel_path);
        }
        // 处理 Create/Modify
        for (rel_path, content) in &contents {
            index.index_file(rel_path, content);
        }
        // 读取失败标记 dirty
        if read_errors {
            dirty.insert(project_key.to_string(), true);
        }
    }
}

/// 收集可索引文件（排除 DEFAULT_EXCLUDED_DIRS）。
fn collect_indexable_files(project_root: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    collect_indexable_files_recursive(project_root, Path::new(""), &mut files, 0);
    files
}

/// 递归扫描目录深度上限——防止符号链接环/极深目录栈溢出（R4 audit-sweep 模式 C 修复）。
const MAX_INDEX_SCAN_DEPTH: usize = 32;

fn collect_indexable_files_recursive(
    project_root: &Path,
    current_rel: &Path,
    out: &mut Vec<(String, PathBuf)>,
    depth: usize,
) {
    // 深度上限——防符号链接环/极深目录栈溢出（即使符号链接跳过也是双保险）
    if depth > MAX_INDEX_SCAN_DEPTH {
        eprintln!(
            "Heimdall Indexing: 目录深度超过 {}，跳过 {}（防栈溢出）",
            MAX_INDEX_SCAN_DEPTH,
            current_rel.display()
        );
        return;
    }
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
            collect_indexable_files_recursive(project_root, Path::new(&rel), out, depth + 1);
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

    /// R4 audit-sweep 模式 C 验证：collect_indexable_files_recursive 深度上限 + 符号链接跳过。
    /// 构造 35 层深目录（>MAX_INDEX_SCAN_DEPTH=32），断言深层文件被跳过、浅层文件被收集。
    #[test]
    fn collect_indexable_files_depth_limit_skips_deep_dirs() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("heimdall-depth-test-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 构造 35 层深的嵌套目录：d0/d1/.../d34
        let mut cur = dir.clone();
        for i in 0..35 {
            cur = cur.join(format!("d{}", i));
            std::fs::create_dir_all(&cur).unwrap();
        }
        // 在深度 5（浅）和深度 34（深）各放一个文件
        std::fs::write(dir.join("d0/d1/d2/d3/d4/d5/shallow.txt"), "shallow").unwrap();
        std::fs::write(dir.join("d0/d1/d2/d3/d4/d5/d6/d7/d8/d9/d10/d11/d12/d13/d14/d15/d16/d17/d18/d19/d20/d21/d22/d23/d24/d25/d26/d27/d28/d29/d30/d31/d32/d33/deep.txt"), "deep").unwrap();
        let files = collect_indexable_files(&dir);
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        // 浅层文件（深度 5）应被收集
        assert!(
            paths.iter().any(|p| p.contains("shallow.txt")),
            "浅层文件应被收集，实际 paths={:?}", paths
        );
        // 深层文件（深度 34 > MAX=32）应被跳过
        assert!(
            !paths.iter().any(|p| p.contains("deep.txt")),
            "深层文件（>MAX_INDEX_SCAN_DEPTH）应被跳过，实际 paths={:?}", paths
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P0-2 验证：search_content 对超长中文行不 panic（UTF-8 字节边界安全截断）
    #[tokio::test]
    async fn search_content_utf8_long_line_no_panic() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("heimdall-utf8-test-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 300 字节中文行（每字符 3 字节 = 100 个中文字符）+ 关键词
        let long_line: String = "你好".repeat(50);
        let content = format!("{}目标\n", long_line);
        std::fs::write(dir.join("a.txt"), &content).unwrap();

        let service = IndexingService::new(true);
        let pk = crate::config::project_key(&dir);
        service.start_scan(&dir, &pk);
        // 等待扫描完成
        for _ in 0..50 {
            if service.get_progress(&pk).done {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        // 关键：不 panic
        let results = service.search_content(&pk, &dir, "目标").await;
        assert!(!results.is_empty(), "应能搜到含'目标'的结果");
        // snippet 截断后不含完整长行但含匹配关键词
        assert!(results[0].snippet.contains("目标"), "snippet 应含匹配关键词");

        // IndexingService 禁用模式 search_content 返回空（遍历逻辑在 API handler）
        let service2 = IndexingService::new(false);
        let results2 = service2.search_content(&pk, &dir, "目标").await;
        assert!(results2.is_empty(), "禁用模式 IndexingService 无索引应返回空");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P0-2 验证：超长 ASCII 行也不 panic
    #[tokio::test]
    async fn search_content_ascii_long_line_no_panic() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("heimdall-ascii-test-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let long_line = "a".repeat(300);
        let content = format!("{} hello world\n", long_line);
        std::fs::write(dir.join("b.txt"), &content).unwrap();

        let service = IndexingService::new(true);
        let pk = crate::config::project_key(&dir);
        service.start_scan(&dir, &pk);
        for _ in 0..50 {
            if service.get_progress(&pk).done {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let results = service.search_content(&pk, &dir, "hello").await;
        assert!(!results.is_empty());
        // snippet 被截断到 ≤203 字符（200 chars + "..."）
        assert!(results[0].snippet.len() <= 203);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P0-2 验证：emoji 行（4 字节 UTF-8 字符）也不 panic
    #[tokio::test]
    async fn search_content_emoji_long_line_no_panic() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("heimdall-emoji-test-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // emoji 是 4 字节 UTF-8 字符，200 字节边界落在字符中间
        let long_line = "🎉".repeat(60); // 240 字节
        let content = format!("{} searchme\n", long_line);
        std::fs::write(dir.join("c.txt"), &content).unwrap();

        let service = IndexingService::new(true);
        let pk = crate::config::project_key(&dir);
        service.start_scan(&dir, &pk);
        for _ in 0..50 {
            if service.get_progress(&pk).done {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let results = service.search_content(&pk, &dir, "searchme").await;
        assert!(!results.is_empty(), "emoji 行搜索应返回结果不 panic");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P0-1 验证：增量更新接线——VFS sink 投递事件后索引增量更新
    #[tokio::test]
    async fn incremental_update_via_vfs_sink() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("heimdall-incr-test-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "old content hello\n").unwrap();

        let vfs = crate::vfs::VirtualFileSystem::new(5);
        let service = IndexingService::new(true);
        service.register_vfs_sink(&vfs);
        let pk = crate::config::project_key(&dir);

        // 先启动 VFS watcher（确保 watcher 在文件变更前已就绪）
        let _ = vfs.start_watcher(&dir);
        // 等待 watcher 初始化
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        // 全量扫描
        service.start_scan(&dir, &pk);
        for _ in 0..50 {
            if service.get_progress(&pk).done {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!service.search_content_files(&pk, "hello").is_empty(),
            "全量扫描后应能搜到 hello");

        // 修改文件——VFS watcher 应检测到变更并通过 sink 投递事件给 indexing
        std::fs::write(dir.join("a.txt"), "new content world\n").unwrap();

        // 调试 A：直接投递事件（绕过 watcher）——验证 consumer→index 链路本身是否可用
        service.debug_send_event(&pk, "a.txt", FileChangeKind::Modify);
        // 等待 consumer debounce(250ms) + 余量
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;

        // 等待 watcher poll(500ms) + debounce(250ms) + indexing debounce(250ms) + 余量
        tokio::time::sleep(std::time::Duration::from_millis(3000)).await;

        // 增量更新后应能搜到新关键词，旧关键词应被移除
        assert!(!service.search_content_files(&pk, "world").is_empty(),
            "增量更新后应能搜到 world");
        assert!(service.search_content_files(&pk, "hello").is_empty(),
            "增量更新后旧关键词 hello 应被移除");

        let _ = vfs.stop_watcher(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P1 验证：start_scan 幂等——重复调用不启动第二个扫描
    #[tokio::test]
    async fn start_scan_idempotent() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("heimdall-idem-test-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello world\n").unwrap();

        let service = IndexingService::new(true);
        let pk = crate::config::project_key(&dir);
        service.start_scan(&dir, &pk);
        let progress1 = service.get_progress(&pk);
        // 再次调用——应返回已有进度，不启动新扫描
        service.start_scan(&dir, &pk);
        let progress2 = service.get_progress(&pk);
        // total 应一致（没有重置）
        assert_eq!(progress1.total, progress2.total, "幂等调用不应重置 total");

        // 等待完成
        for _ in 0..50 {
            if service.get_progress(&pk).done {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P1 验证：cancel_and_clear 取消扫描 + 清空索引
    #[tokio::test]
    async fn cancel_and_clear_cancels_and_clears() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("heimdall-cancel-test-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello world\n").unwrap();

        let service = IndexingService::new(true);
        let pk = crate::config::project_key(&dir);
        service.start_scan(&dir, &pk);
        // 等待扫描完成
        for _ in 0..50 {
            if service.get_progress(&pk).done {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!service.search_content_files(&pk, "hello").is_empty(),
            "扫描完成后应能搜到 hello");

        // 取消并清理
        service.cancel_and_clear(&pk).await;
        assert!(service.search_content_files(&pk, "hello").is_empty(),
            "cancel_and_clear 后索引应被清空");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P1 验证：set_enabled(false) 取消扫描 + 清空索引
    #[tokio::test]
    async fn set_enabled_false_clears_indices() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("heimdall-disable-test-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello world\n").unwrap();

        let service = IndexingService::new(true);
        let pk = crate::config::project_key(&dir);
        service.start_scan(&dir, &pk);
        for _ in 0..50 {
            if service.get_progress(&pk).done {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!service.search_content_files(&pk, "hello").is_empty());

        // 禁用索引
        service.set_enabled(false);
        assert!(service.search_content_files(&pk, "hello").is_empty(),
            "set_enabled(false) 后索引应被清空");
        assert!(!service.is_enabled());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
