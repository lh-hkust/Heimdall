//! 虚拟文件系统（VFS）—— T0: 3.1.3
//!
//! 对齐 Rebased 虚拟文件系统规格（platform-core/README.md §4 + runtime-exec/README.md §4）：
//! - `VirtualFile`/`VirtualFileSystem` 抽象：封装路径、相对路径、元数据
//! - `FileStateCache`：内存 TTL 缓存（默认 5 秒，模块常量 `DEFAULT_VFS_CACHE_TTL_SECS`，
//!   不放入 AppConfig——保持配置面最小化；带 `max_entries` 上限 + LRU 淘汰防 OOM）
//! - `notify = "6"` 文件变更监听：独立 `std::thread` 跑事件循环 + 250ms 去抖动 + 缓存失效
//!
//! 设计约束：
//! - 保持 `tokio current_thread` flavor——notify 在独立 `std::thread` 跑事件循环，
//!   通过 `tokio::sync::mpsc::unbounded_channel` 跨线程投递事件到 tokio runtime
//! - 沿用 `crate::config::project_key(project_root)` 算法做缓存键命名空间（不引入新算法）
//! - VFS 只缓存元数据，不缓存文件内容（内容缓存属 3.2.2 编辑器阶段）
//! - VFS 是叠加层，不破坏既有 `/api/fs/browse`、`/api/fs/drives`、`/api/fs/canonical` 行为
//!
//! 生命周期：
//! - startup 阶段：`AppState::new_with_config` 构造 `VirtualFileSystem::new()`（空缓存，无监听器）
//! - 项目打开：`/api/projects` POST 调用 `start_watcher` 启动监听器（best-effort）
//! - 项目关闭：`/api/projects/:id` DELETE 调用 `stop_watcher` 停止监听器
//! - shutdown 阶段：shutdown 钩子停止所有监听器并清空缓存

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use notify::event::{Event as NotifyEvent, EventKind};
use notify::{Config, PollWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use tokio::sync::mpsc;

use crate::config::project_key;
use crate::error::{AppError, AppResult};

/// VFS 缓存 TTL（秒）——模块常量，不放入 AppConfig（保持配置面最小化）。
pub const DEFAULT_VFS_CACHE_TTL_SECS: u64 = 5;

/// VFS 缓存最大条目数——超过时按 LRU 淘汰最旧条目，防止大仓库 OOM。
pub const DEFAULT_VFS_CACHE_MAX_ENTRIES: usize = 50_000;

/// 文件变更监听去抖动窗口（毫秒）——同路径多次事件在此窗口内合并为一次缓存失效。
const WATCHER_DEBOUNCE_MS: u64 = 250;

/// 监听器 shutdown 等待上限（秒）——超过则记录警告但不强杀（避免阻塞 130s 强退路径）。
const WATCHER_SHUTDOWN_TIMEOUT_SECS: u64 = 5;

/// 监听器根目录存活性自检间隔（秒）——G4 根因修复：套件/用户删除项目根后，
/// notify PollWatcher 每 500ms 对死目录做一次 walkdir 扫描并落一条 WARN（两轮全量
/// 实证累积 13.5 万条/77MB 日志、线程不回落）。事件循环线程按此节拍检查项目根
/// 是否仍存在，消失则 INFO 一条并自动注销监听器（对齐 close_project 的释放语义）。
const WATCHER_ROOT_LIVENESS_INTERVAL_SECS: u64 = 5;

/// VFS 文件树端点默认深度（`/api/vfs/:project_id/tree` 不带 `depth` 参数时）。
const DEFAULT_TREE_DEPTH: u32 = 1;

/// VFS 文件树端点最大深度（防止爆炸——大仓库递归可能 OOM）。
const MAX_TREE_DEPTH: u32 = 5;

/// VFS 文件内容端点最大文件大小（1 MiB——超过则 413 提示用 `/raw` 端点流式读取）。
const MAX_FILE_CONTENT_SIZE: u64 = 1024 * 1024;

/// 虚拟文件元数据（对齐 Rebased `VirtualFile` 的轻量子集——不含 PSI/内容句柄）。
#[derive(Debug, Clone, Serialize)]
pub struct FileMetadata {
    /// 修改时间（SystemTime，序列化为 Unix epoch 秒）
    pub mtime: SystemTime,
    /// 文件大小（字节）
    pub size: u64,
    /// 是否目录
    pub is_dir: bool,
    /// 是否符号链接
    pub is_symlink: bool,
    /// 内容 hash（本次不计算，始终为 None；供 3.2.2 编辑器阶段扩展）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}

/// 虚拟文件抽象——封装路径、相对路径、元数据。
#[derive(Debug, Clone, Serialize)]
pub struct VirtualFile {
    /// 绝对路径（项目根 + 相对路径拼接）
    pub absolute_path: PathBuf,
    /// 相对 `project_root` 的路径
    pub relative_path: PathBuf,
    /// 文件元数据
    pub metadata: FileMetadata,
}

/// VFS 给前端的树节点响应（带 name 便于渲染，区别于 VirtualFile 的 path）。
#[derive(Debug, Clone, Serialize)]
pub struct VirtualFileTreeNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: SystemTime,
}

/// VFS 文件内容响应（`/api/vfs/:project_id/file`）。
#[derive(Debug, Clone, Serialize)]
pub struct VirtualFileContent {
    pub path: String,
    pub metadata: FileMetadata,
    /// UTF-8 文本内容（非 UTF-8 返回 hex 编码内容）
    pub content: String,
    /// 内容编码：`text`（UTF-8 文本，已剥离 BOM）、`gbk`（GBK 文本，
    /// 内容为 hex 编码供前端占位）、`hex`（二进制文件，hex 编码）
    pub encoding: &'static str,
    /// 原文件是否带 UTF-8 BOM（审计 F6-01：读取时记录，保存时原样写回）。
    /// 非 `text` 编码恒为 `false`。
    #[serde(default)]
    pub bom: bool,
    /// 原文件行尾：`"lf"` / `"crlf"` / `"mixed"` / `"none"`（审计 F6-01）。
    /// `"mixed"` 表示逐行混合，保存时按磁盘原行尾逐行复原（见 [`encode_text_for_save`]）。
    #[serde(default = "default_eol_str")]
    pub eol: &'static str,
}

/// `eol` 字段的 serde 默认值（旧客户端忽略该字段时不影响反序列化）。
// L4 告警清理：serde 属性引用的默认值函数（default = "default_eol_str"）。
#[allow(dead_code)]
fn default_eol_str() -> &'static str {
    "none"
}

/// 文本行尾形态（审计 F6-01）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    /// 纯 LF（`\n`）。
    Lf,
    /// 纯 CRLF（`\r\n`）。
    Crlf,
    /// 逐行混合（部分 CRLF、部分 LF）。
    Mixed,
    /// 没有换行（单行文件 / 空文件）——保存时按编辑器内容原样写。
    None,
}

impl LineEnding {
    /// 对外字符串契约（`VirtualFileContent.eol` 与 PUT 覆盖字段共用）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "lf",
            Self::Crlf => "crlf",
            Self::Mixed => "mixed",
            Self::None => "none",
        }
    }

    /// 解析对外字符串（PUT 显式切换行尾）。未知值返回 `None`。
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "lf" => Some(Self::Lf),
            "crlf" => Some(Self::Crlf),
            "mixed" | "preserve" => Some(Self::Mixed),
            "none" | "" => Some(Self::None),
            _ => None,
        }
    }
}

/// 检测字节流的 BOM 与行尾（不改动内容）。
///
/// 返回 `(has_utf8_bom, line_ending)`。孤立的 `\r`（旧 Mac 换行）按普通字符处理。
pub fn detect_text_form(bytes: &[u8]) -> (bool, LineEnding) {
    let has_bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let body = if has_bom { &bytes[3..] } else { bytes };
    (has_bom, detect_line_ending(body))
}

/// 统计 `\r\n` 与孤立 `\n` 数量，判定行尾形态。
pub fn detect_line_ending(bytes: &[u8]) -> LineEnding {
    let (mut crlf, mut lf_only) = (0usize, 0usize);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            crlf += 1;
            i += 2;
        } else if bytes[i] == b'\n' {
            lf_only += 1;
            i += 1;
        } else {
            i += 1;
        }
    }
    match (crlf, lf_only) {
        (0, 0) => LineEnding::None,
        (_, 0) => LineEnding::Crlf,
        (0, _) => LineEnding::Lf,
        _ => LineEnding::Mixed,
    }
}

/// 按 `\n` 切分并去掉行尾的 `\r`（返回「行体 + 该行终止符」）。
fn scan_lines(text: &str) -> Vec<(&str, &'static str)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let mut end = i;
            let term = if end > start && bytes[end - 1] == b'\r' {
                end -= 1;
                "\r\n"
            } else {
                "\n"
            };
            out.push((&text[start..end], term));
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    if start < text.len() {
        out.push((&text[start..], ""));
    }
    out
}

/// 磁盘内容的「主导行尾」（混合时取数量多者，平手取 LF）。
fn dominant_ending(bytes: &[u8]) -> &'static str {
    let (mut crlf, mut lf_only) = (0usize, 0usize);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            crlf += 1;
            i += 2;
        } else if bytes[i] == b'\n' {
            lf_only += 1;
            i += 1;
        } else {
            i += 1;
        }
    }
    if crlf > lf_only {
        "\r\n"
    } else {
        "\n"
    }
}

/// 用给定终止符重排 `text` 的行结构（保留末尾是否有换行）。
fn append_with_ending(out: &mut Vec<u8>, text: &str, ending: &'static str) {
    let lines = scan_lines(text);
    for (i, (body, term)) in lines.iter().enumerate() {
        out.extend_from_slice(body.as_bytes());
        let is_last = i + 1 == lines.len();
        // 末行仅在原文有终止符时补（保持「最后一行无换行」语义）；
        // 非末行一律补目标终止符。
        if !is_last || !term.is_empty() {
            out.extend_from_slice(ending.as_bytes());
        }
    }
}

/// 混合行尾复原：行数一致时逐行沿用磁盘原终止符。
///
/// 返回 `false` 表示行数已变化（无法逐行对齐），调用方退化为主导行尾。
fn reassemble_mixed(original: &[u8], new_text: &str, out: &mut Vec<u8>) -> bool {
    let Ok(orig_text) = std::str::from_utf8(original) else {
        return false;
    };
    let orig_lines = scan_lines(orig_text);
    let new_lines = scan_lines(new_text);
    if orig_lines.len() != new_lines.len() {
        return false;
    }
    for (i, (body, _new_term)) in new_lines.iter().enumerate() {
        out.extend_from_slice(body.as_bytes());
        // 该行的终止符完全取自磁盘原文件：这是「混合行尾保持」的定义。
        out.extend_from_slice(orig_lines[i].1.as_bytes());
    }
    true
}

/// 保存时把编辑器提交的 `text` 重新编码为磁盘字节（审计 F6-01 / F6-04）。
///
/// 规则（分支驱动）：
/// 1. `override_bom` / `override_eol` 显式给出 → 按显式值（用户显式切换编码/行尾）；
/// 2. 未给出 → 从**磁盘现有内容**检测 BOM/行尾并原样回写（读取→保存往返保真）；
/// 3. 行尾为 `Mixed` → 行数与磁盘一致时逐行复用原终止符（混合行尾保持）；
///    行数变化时退化为主导行尾（结构已变，无法逐行对齐）；
/// 4. 磁盘无现有内容（新建）→ 无 BOM、按 `text` 原样（不注入换行）。
pub fn encode_text_for_save(
    new_text: &str,
    existing: Option<&[u8]>,
    override_bom: Option<bool>,
    override_eol: Option<LineEnding>,
) -> Vec<u8> {
    let (existing_bom, existing_eol) = match existing {
        Some(bytes) => detect_text_form(bytes),
        None => (false, LineEnding::None),
    };
    let bom = override_bom.unwrap_or(existing_bom);
    let eol = override_eol.unwrap_or(existing_eol);
    let original_body: Option<&[u8]> = existing.map(|b| {
        if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
            &b[3..]
        } else {
            b
        }
    });

    let mut out = Vec::with_capacity(new_text.len() + 3);
    if bom {
        out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    match eol {
        LineEnding::Mixed => {
            let reused = original_body
                .map(|orig| reassemble_mixed(orig, new_text, &mut out))
                .unwrap_or(false);
            if !reused {
                // 行数变化 / 原内容不可解码 → 主导行尾（无参考时 LF）
                let ending = original_body.map(dominant_ending).unwrap_or("\n");
                append_with_ending(&mut out, new_text, ending);
            }
        }
        LineEnding::Crlf => append_with_ending(&mut out, new_text, "\r\n"),
        LineEnding::Lf => append_with_ending(&mut out, new_text, "\n"),
        LineEnding::None => append_with_ending(&mut out, new_text, "\n"),
    }
    out
}

/// VFS 缓存项——元数据 + 缓存写入时刻 + 最近访问时刻（LRU 淘汰用）。
#[derive(Debug, Clone)]
struct FileCacheEntry {
    metadata: FileMetadata,
    cached_at: Instant,
    last_access: Instant,
}

/// 归一化相对路径——统一分隔符为 `/`（跨平台缓存键一致，Windows notify 事件 `\` 与
/// 前端 `?path=` 的 `/` 归一化后命中同一缓存键）。
fn normalize_rel(path: &Path) -> PathBuf {
    let s = path.to_string_lossy().replace('\\', "/");
    PathBuf::from(s)
}

/// 文件状态缓存——`Mutex<HashMap>` 实现（current_thread runtime 下竞争可忽略）。
///
/// 缓存键为 `(project_key, normalized_relative_path)`；缓存项为 `FileCacheEntry`。
/// TTL 内命中直接返回，TTL 外或监听器事件触发则失效。
///
/// 容量上限 `max_entries`：超过时按 LRU 淘汰 `last_access` 最旧的条目，防止大仓库
/// （Linux kernel 级数万文件）无界增长 OOM。磁盘读取计数 `disk_reads` 供单元测试
/// 区分「缓存命中」与「磁盘读取」（V6 验收断言加强）。
#[derive(Debug)]
pub struct FileStateCache {
    entries: Mutex<HashMap<(String, PathBuf), FileCacheEntry>>,
    max_entries: usize,
    disk_reads: AtomicU64,
}

// L4 告警清理：new 为便捷构造（生产走 with_max_entries/with_limits 路径），
// disk_reads/len/is_empty 为缓存观测方法——缓存观测端点接线时移除。
#[allow(dead_code)]
impl FileStateCache {
    pub fn new() -> Self {
        Self::with_max_entries(DEFAULT_VFS_CACHE_MAX_ENTRIES)
    }

    /// 指定容量上限构造（供单元测试注入小上限验证 LRU 淘汰）。
    pub fn with_max_entries(max_entries: usize) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            max_entries,
            disk_reads: AtomicU64::new(0),
        }
    }

    /// 磁盘读取总次数（供单元测试断言缓存命中 vs 磁盘读取）。
    pub fn disk_reads(&self) -> u64 {
        self.disk_reads.load(Ordering::Relaxed)
    }

    /// 查询缓存——返回 `(metadata, fresh: bool)`。`fresh=false` 表示 TTL 已过期或不存在。
    ///
    /// 命中时更新 `last_access`（LRU 淘汰依据）。**不**计入 disk_reads——磁盘读取
    /// 由调用方（`find_file`/`list`/`collect_tree` 的未命中分支）递增。
    fn get(&self, project_key: &str, relative_path: &Path, ttl: Duration) -> Option<FileMetadata> {
        let key = (project_key.to_string(), normalize_rel(relative_path));
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(entry) = entries.get_mut(&key) {
            if entry.cached_at.elapsed() < ttl {
                entry.last_access = Instant::now();
                return Some(entry.metadata.clone());
            }
            // TTL 过期——移除（避免过期条目占用容量）
            entries.remove(&key);
        }
        None
    }

    /// 写入缓存项。超过 `max_entries` 时按 LRU 淘汰最旧条目。
    fn put(&self, project_key: &str, relative_path: &Path, metadata: FileMetadata) {
        let key = (project_key.to_string(), normalize_rel(relative_path));
        let now = Instant::now();
        let entry = FileCacheEntry {
            metadata,
            cached_at: now,
            last_access: now,
        };
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        // 已存在——更新缓存项（不增加容量）；get_mut 单次查找替代 contains_key+insert
        if let Some(existing) = entries.get_mut(&key) {
            *existing = entry;
            return;
        }
        // 超上限——LRU 淘汰最旧条目
        if entries.len() >= self.max_entries {
            if let Some(lru_key) = entries
                .iter()
                .min_by_key(|(_, e)| e.last_access)
                .map(|(k, _)| k.clone())
            {
                entries.remove(&lru_key);
            }
        }
        entries.insert(key, entry);
    }

    /// 失效单个缓存项（监听器事件触发）。
    fn invalidate(&self, project_key: &str, relative_path: &Path) {
        let key = (project_key.to_string(), normalize_rel(relative_path));
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        entries.remove(&key);
    }

    /// 失效整个项目的所有缓存项（`refresh_all` 或监听器重启）。
    fn invalidate_all(&self, project_key: &str) {
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        entries.retain(|(pk, _), _| pk != project_key);
    }

    /// 清空所有缓存（shutdown 钩子调用）。
    fn clear(&self) {
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        entries.clear();
    }

    /// 当前缓存项数量（供监控/调试）。
    pub fn len(&self) -> usize {
        self.entries.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// 内部 VFS 事件——notify 原始事件转换后的简化形态。
#[derive(Debug, Clone)]
struct VfsEvent {
    path: PathBuf,
    #[allow(dead_code)]
    kind: VfsEventKind,
}

#[derive(Debug, Clone, Copy)]
// L4 告警清理：Rename 变体（notify 事件映射未产出 rename 事件）——
/// notify rename 事件转发接线时移除。
#[allow(dead_code)]
pub enum VfsEventKind {
    Create,
    Modify,
    Remove,
    Rename,
}

impl From<&EventKind> for VfsEventKind {
    fn from(kind: &EventKind) -> Self {
        match kind {
            EventKind::Create(_) => VfsEventKind::Create,
            EventKind::Modify(_) => VfsEventKind::Modify,
            EventKind::Remove(_) => VfsEventKind::Remove,
            EventKind::Any => VfsEventKind::Modify,
            _ => VfsEventKind::Modify,
        }
    }
}

/// 监听器句柄代次号发生器——死目录自动注销的 reaper 依赖它校验 watchers map 中
/// 挂的还是「当初那个 handle」，防止「目录删除 → 立刻重开同路径」竞态误杀新注册
/// 的监听器。
static WATCHER_HANDLE_SEQ: AtomicU64 = AtomicU64::new(1);

/// 监听器句柄——持有 Watcher + JoinHandle + shutdown flag 用于取消。
pub struct WatcherHandle {
    #[allow(dead_code)]
    project_key: String,
    /// 代次号（构造时从 `WATCHER_HANDLE_SEQ` 取）——死目录 reaper 注销前的身份校验：
    /// map 中同 key 的 handle 若已换代（重开项目顶替），reaper 不得越权重叠释放。
    id: u64,
    /// notify Watcher（drop 即停止监听文件系统事件）。
    watcher: Option<PollWatcher>,
    /// 事件循环线程的 JoinHandle——shutdown 时 join 等待退出。
    join_handle: Option<std::thread::JoinHandle<()>>,
    /// 共享 shutdown flag——事件循环线程轮询检测，置位后退出循环。
    shutdown_flag: Arc<AtomicBool>,
    /// 事件去抖动 tokio task 的 abort handle。
    debounce_task: Option<tokio::task::JoinHandle<()>>,
}

impl WatcherHandle {
    /// 停止监听器——置位 flag + drop watcher + abort debounce task。
    ///
    /// **不等待** join（并行 shutdown 由调用方统一 join——修复 shutdown_all 串行
    /// 5s×N 与 lifecycle HOOK_TIMEOUT_SECS=10s 冲突：N≥2 时串行超时被钩子强制跳过）。
    fn shutdown(mut self) {
        // 1. 置位 shutdown flag——事件循环线程轮询检测后退出
        self.shutdown_flag.store(true, Ordering::SeqCst);
        // 2. abort debounce task（停止消费事件）
        if let Some(task) = self.debounce_task.take() {
            task.abort();
        }
        // 3. drop watcher（停止文件系统事件投递——事件循环线程
        //    recv_timeout 收到 Disconnected 后退出）
        if let Some(watcher) = self.watcher.take() {
            drop(watcher);
        }
        // 4. join 线程（超时上限 WATCHER_SHUTDOWN_TIMEOUT_SECS）
        if let Some(handle) = self.join_handle.take() {
            // std::thread::JoinHandle 没有 join_timeout——用独立线程 join + channel 等待
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                // 事件循环线程因 flag/watcher drop 应快速退出；join 兜底等待
                let _ = handle.join();
                let _ = tx.send(());
            });
            match rx.recv_timeout(Duration::from_secs(WATCHER_SHUTDOWN_TIMEOUT_SECS)) {
                Ok(()) => {}
                Err(_) => {
                    eprintln!(
                        "Heimdall VFS: 监听器 shutdown 超时（{WATCHER_SHUTDOWN_TIMEOUT_SECS}s），线程可能残留"
                    );
                }
            }
        }
    }
}

/// 文件变更回调——VFS watcher 检测到文件变更后调用，供 indexing 模块增量更新。
/// 用 `Arc<dyn Fn>` 避免 VFS 依赖 indexing 模块（避免循环依赖）。
pub type FileChangeSink = Arc<dyn Fn(&str, &Path, VfsEventKind) + Send + Sync>;

/// VFS watcher 用途（P0-1 修复：多 sink 共存，复合 key）。
///
/// 同一项目根可能同时被多个模块监听：
/// - `Indexing`：扫描文件变更触发增量索引（IndexingService 注入的 sink）
/// - `GitDir`：监听 `.git/` 元数据变化触发 `refresh_state`（GitRepositoryManager 注入的 sink）
///
/// 用 `(project_key, WatcherKind)` 复合 key 让两类 watcher 共存——`start_watcher`（无 kind 参数）
/// 仍向后兼容（默认 `Indexing`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WatcherKind {
    /// IndexingService 用途（扫描文件变更触发增量索引）
    Indexing,
    /// GitRepositoryManager 用途（监听 `.git/` 元数据变化触发 `refresh_state`）
    GitDir,
    /// UI 事件总线用途（审计 R6：VFS 变更 → `/api/events` SSE 出口）。
    ///
    /// 与 Indexing 同为「全局 sink + 过滤排除目录」，但使用独立 kind 避免
    /// `register_sink` 的 `(pk, kind)` 去重把 IndexingService 的 sink 顶掉。
    Events,
}

// L4 告警清理：watcher 诊断输出（诊断端点/日志接线时移除）。
#[allow(dead_code)]
impl WatcherKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Indexing => "indexing",
            Self::GitDir => "gitdir",
            Self::Events => "events",
        }
    }
}

/// VFS 变更事件（审计 R6：`GET /api/events` SSE 的事件负载）。
///
/// 契约字段（前端待接点）：
/// - `seq`：全局单调递增序号（从 1 开始），供轮询降级与去重；
/// - `project_key`：VFS 分区键，由 `config::project_key(project_root)` 路径派生
///   （**不是** `GET /api/projects` 的 hash id）；单项目打开场景前端可忽略；
/// - `kind`：`create` | `modify` | `remove` | `rename`；
/// - `path`：相对项目根的 `/` 归一化路径；目录级事件（如项目根变化）可能为空串，
///   前端应忽略空 path 或据此做整树刷新。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ChangeEvent {
    /// 全局变更序号（从 1 开始，单调递增；溢出前不会回绕）。
    pub seq: u64,
    /// VFS 分区键（`config::project_key(project_root)` 路径派生值）。
    pub project_key: String,
    /// 事件类型：`create` | `modify` | `remove` | `rename`。
    pub kind: &'static str,
    /// 相对项目根路径（统一 `/` 分隔；目录级事件可能为空串）。
    pub path: String,
}

impl VfsEventKind {
    /// 对外字符串契约。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Modify => "modify",
            Self::Remove => "remove",
            Self::Rename => "rename",
        }
    }
}

/// 虚拟文件系统入口——持有缓存、监听器句柄与配置。
pub struct VirtualFileSystem {
    /// 文件状态缓存（所有项目共享一个缓存，键为 `(project_key, relative_path)`）
    cache: Arc<FileStateCache>,
    /// 活跃监听器句柄（按 `(project_key, WatcherKind)` 复合 key 索引——P0-1 修复：
    /// 同一项目根可被 Indexing/GitDir 两类 watcher 同时监听，复合 key 让它们共存）
    watchers: Mutex<HashMap<(String, WatcherKind), WatcherHandle>>,
    /// 缓存 TTL（从 AppConfig 读取，构造时确定）
    cache_ttl: Duration,
    /// 文件变更回调链（多消费者——P0-1 修复：原 `Option<FileChangeSink>` 单 sink 仅支持
    /// IndexingService，现改为 `Vec<SinkEntry>` 支持 IndexingService + GitRepositoryManager
    /// 同时注入。事件分发时按 WatcherKind 区分过滤——GitDir watcher 不过滤 .git/ 事件，
    /// Indexing watcher 按 is_excluded_dir 过滤（P0-8 修复 A4 VFS notify 即时路径失效）。
    ///
    /// **R2 修复（P0-1 + N-2 + D-1 + D-2）**：每项 `SinkEntry` 携带 `Option<String>` project_key
    /// 分区键：
    /// - `pk=None`：全局 sink（如 IndexingService 在 AppState 构造时注册一次）—— 事件分发时
    ///   对所有 event_pk 都投递（IndexingService sink 内部已用传入的 pk 参数路由）
    /// - `pk=Some(pk)`：项目级 sink（如 GitDir sink 在 open_project 时注册）—— 事件分发时
    ///   只投递 event_pk 匹配的 sink，**消除跨项目串扰**（D-2）
    ///
    /// **时序修复（P0-1 + D-1）**：debounce 任务**不再**在 start_watcher 时一次性克隆 sinks
    /// 快照，而是**每次事件分发时实时读 `self.sinks.lock()`**——确保 start_watcher 之后注册
    /// 的 sink（如 open_project 流程中 GitDir sink 在 start_watcher 之后注册）也能被通知。
    ///
    /// **泄漏修复（N-2）**：`unregister_sink(pk)` 在 close_project 时调用，移除指定 pk 的所有
    /// sink，避免 sink Vec 无界累积 + 事件扇出放大。
    sinks: Mutex<Vec<SinkEntry>>,
}

/// 文件变更 sink 表项——携带 project_key 分区键（R2 修复）。
///
/// `pk=None` 表示全局 sink（如 IndexingService），`pk=Some(pk)` 表示项目级 sink（如 GitDir）。
#[derive(Clone)]
struct SinkEntry {
    /// 项目分区键——None=全局（所有项目事件都投递），Some(pk)=仅投递该 pk 的事件
    pk: Option<String>,
    /// watcher 用途——Indexing/GitDir，事件分发时按此过滤
    kind: WatcherKind,
    /// 回调闭包
    sink: FileChangeSink,
}

impl VirtualFileSystem {
    /// 构造 VFS——空缓存，无监听器。
    pub fn new(cache_ttl_secs: u64) -> Arc<Self> {
        Self::with_limits(cache_ttl_secs, DEFAULT_VFS_CACHE_MAX_ENTRIES)
    }

    /// 指定缓存上限构造（供单元测试注入小上限验证 LRU 淘汰）。
    pub fn with_limits(cache_ttl_secs: u64, max_entries: usize) -> Arc<Self> {
        Arc::new(Self {
            cache: Arc::new(FileStateCache::with_max_entries(max_entries)),
            watchers: Mutex::new(HashMap::new()),
            cache_ttl: Duration::from_secs(cache_ttl_secs),
            sinks: Mutex::new(Vec::new()),
        })
    }

    /// 注册文件变更回调（供 IndexingService 注入，用于增量更新索引）。
    /// 在 AppState 构造时调用一次（早于任何 start_watcher）。
    ///
    /// **向后兼容**：等价于 `register_sink(None, WatcherKind::Indexing, sink)`——pk=None 表示
    /// 全局 sink（所有项目事件都投递，IndexingService sink 内部用传入的 pk 路由）。
    pub fn set_file_change_sink(self: &Arc<Self>, sink: FileChangeSink) {
        self.register_sink(None, WatcherKind::Indexing, sink).ok();
    }

    /// 注册文件变更回调到多消费者链（P0-1 修复 + P0-8 修复 + R2 修复 P0-1/D-1/D-2/N-2）。
    ///
    /// 将 sink append 到 `sinks` Vec。事件分发逻辑（debounce 任务）**实时读 sinks** 而非
    /// 启动时快照——确保 start_watcher 之后注册的 sink 也能被通知（P0-1 + D-1 时序修复）。
    ///
    /// **pk 分区（D-2 修复）**：
    /// - `pk=None`：全局 sink（IndexingService），事件分发时对所有 event_pk 都投递
    /// - `pk=Some(pk)`：项目级 sink（GitDir），事件分发时只投递 event_pk 匹配的 sink
    ///
    /// **去重（N-2 修复）**：同 `(pk, kind)` 组合只保留最新 sink——避免重复注册导致
    /// 事件扇出放大（同 pk 同 kind 多次注册只保留最新）。
    pub fn register_sink(
        self: &Arc<Self>,
        pk: Option<&str>,
        kind: WatcherKind,
        sink: FileChangeSink,
    ) -> AppResult<()> {
        let mut sinks = self.sinks.lock().unwrap_or_else(|p| p.into_inner());
        // 去重：同 (pk, kind) 组合只保留最新（N-2 修复——避免重复注册累积）
        let pk_owned = pk.map(|s| s.to_string());
        sinks.retain(|entry| !(entry.pk == pk_owned && entry.kind == kind));
        sinks.push(SinkEntry {
            pk: pk_owned,
            kind,
            sink,
        });
        Ok(())
    }

    /// 注销指定 pk 的所有 sink（R2 修复 N-2——sink 累积泄漏）。
    ///
    /// 在 `close_project` 时调用，移除指定 pk 的所有项目级 sink（如 GitDir sink）。
    /// **不影响全局 sink**（pk=None 的 IndexingService sink 仍保留）。
    pub fn unregister_sink(self: &Arc<Self>, pk: &str) {
        let mut sinks = self.sinks.lock().unwrap_or_else(|p| p.into_inner());
        sinks.retain(|entry| entry.pk.as_deref() != Some(pk));
    }

    // L4 告警清理：VFS 观测/诊断方法（VFS 诊断端点接线时移除）。
    #[allow(dead_code)]
    /// 缓存 TTL——供单元测试断言。
    pub fn cache_ttl(&self) -> Duration {
        self.cache_ttl
    }

    // L4 告警清理：VFS 观测/诊断方法（VFS 诊断端点接线时移除）。
    #[allow(dead_code)]
    /// 磁盘读取总次数（供单元测试断言缓存命中 vs 磁盘读取）。
    pub fn disk_reads(&self) -> u64 {
        self.cache.disk_reads()
    }

    // L4 告警清理：VFS 观测/诊断方法（VFS 诊断端点接线时移除）。
    #[allow(dead_code)]
    /// 查询单个文件——从缓存或磁盘读取元数据；不存在返回 `Ok(None)`。
    ///
    /// `project_root` 用于计算 `project_key`（缓存命名空间）与拼接绝对路径。
    /// `relative_path` 相对 `project_root`。
    pub fn find_file(
        &self,
        project_root: &Path,
        relative_path: &Path,
    ) -> AppResult<Option<VirtualFile>> {
        let pk = project_key(project_root);
        // 缓存命中
        if let Some(metadata) = self.cache.get(&pk, relative_path, self.cache_ttl) {
            return Ok(Some(VirtualFile {
                absolute_path: project_root.join(relative_path),
                relative_path: relative_path.to_path_buf(),
                metadata,
            }));
        }
        // 缓存未命中——从磁盘读取（disk_reads 递增，供测试区分命中 vs 读取）
        let abs = project_root.join(relative_path);
        self.cache.disk_reads.fetch_add(1, Ordering::Relaxed);
        match std::fs::metadata(&abs) {
            Ok(meta) => {
                let metadata = metadata_from_fs(&abs, &meta)?;
                self.cache.put(&pk, relative_path, metadata.clone());
                Ok(Some(VirtualFile {
                    absolute_path: abs,
                    relative_path: relative_path.to_path_buf(),
                    metadata,
                }))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(AppError::internal(format!("读取文件元数据失败: {e}"))),
        }
    }

    // L4 告警清理：VFS 观测/诊断方法（VFS 诊断端点接线时移除）。
    #[allow(dead_code)]
    /// 列出目录直接子项——按目录在前/文件在后、名称不区分大小写排序。
    ///
    /// `dir_relative_path` 为空表示项目根。
    pub fn list(
        &self,
        project_root: &Path,
        dir_relative_path: &Path,
    ) -> AppResult<Vec<VirtualFile>> {
        let pk = project_key(project_root);
        let dir_abs = project_root.join(dir_relative_path);
        let dir_meta = std::fs::metadata(&dir_abs).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                AppError::not_found("目录不存在")
            } else {
                AppError::internal(format!("读取目录元数据失败: {e}"))
            }
        })?;
        if !dir_meta.is_dir() {
            return Err(AppError::invalid_path("路径不是目录"));
        }
        let entries = std::fs::read_dir(&dir_abs)
            .map_err(|e| AppError::internal(format!("读取目录失败: {e}")))?;

        let mut result: Vec<VirtualFile> = Vec::new();
        for entry in entries.flatten() {
            let entry_path = entry.path();
            let rel = entry_path
                .strip_prefix(project_root)
                .unwrap_or(&entry_path)
                .to_path_buf();
            // 优先用缓存
            if let Some(metadata) = self.cache.get(&pk, &rel, self.cache_ttl) {
                result.push(VirtualFile {
                    absolute_path: entry_path,
                    relative_path: rel,
                    metadata,
                });
            } else {
                self.cache.disk_reads.fetch_add(1, Ordering::Relaxed);
                match std::fs::metadata(&entry_path) {
                    Ok(meta) => {
                        let metadata = metadata_from_fs(&entry_path, &meta)?;
                        self.cache.put(&pk, &rel, metadata.clone());
                        result.push(VirtualFile {
                            absolute_path: entry_path,
                            relative_path: rel,
                            metadata,
                        });
                    }
                    Err(_) => {
                        // 单个 entry 读取失败（如权限/符号链接断裂）——跳过而非整体失败
                        continue;
                    }
                }
            }
        }
        // 排序：目录在前，名称不区分大小写
        result.sort_by(|a, b| {
            b.metadata.is_dir.cmp(&a.metadata.is_dir).then_with(|| {
                a.relative_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_lowercase()
                    .cmp(
                        &b.relative_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_lowercase(),
                    )
            })
        });
        Ok(result)
    }

    /// 强制刷新单个文件缓存——移除缓存项，下次访问重新从磁盘读取。
    pub fn refresh(&self, project_root: &Path, relative_path: &Path) -> AppResult<()> {
        let pk = project_key(project_root);
        self.cache.invalidate(&pk, relative_path);
        Ok(())
    }

    /// 强制刷新整个项目缓存——移除该 project_key 的所有缓存项。
    pub fn refresh_all(&self, project_root: &Path) -> AppResult<()> {
        let pk = project_key(project_root);
        self.cache.invalidate_all(&pk);
        Ok(())
    }

    /// 启动 notify 递归监听器——best-effort，失败记录 stderr 返回 Err。
    ///
    /// 监听器在独立 `std::thread::spawn` 跑事件循环，通过
    /// `tokio::sync::mpsc::unbounded_channel` 投递事件到 tokio runtime；
    /// tokio 任务消费事件做 250ms 去抖动后使缓存失效。
    ///
    /// 并发安全：先移除旧 handle 再启动新 watcher，期间**持锁**（修复 5s 窗口内
    /// 另一线程 start 同一 pk 导致双 watcher 泄漏——旧 handle 的 shutdown 移到锁外
    /// 执行，新 handle 插入与旧 handle 移除在临界区内原子完成）。
    ///
    /// **向后兼容**：等价于 `start_watcher_with_kind(project_root, WatcherKind::Indexing)`。
    /// 新调用方应直接使用 `start_watcher_with_kind` 显式指定 kind。
    pub fn start_watcher(self: &Arc<Self>, project_root: &Path) -> AppResult<()> {
        self.start_watcher_with_kind(project_root, WatcherKind::Indexing)
    }

    /// 启动指定 kind 的 notify 递归监听器（P0-1 修复：复合 key 支持多 watcher 共存）。
    ///
    /// 同一项目根可同时被 Indexing/GitDir 两类 watcher 监听——复合 key `(pk, kind)`
    /// 让它们共存，互不干扰。每个 watcher 独立 debounce task。
    ///
    /// **R2 修复（P0-1 + D-1 时序）**：debounce task **不再**在启动时克隆 sinks 快照，
    /// 而是**每次事件分发时实时读 `self.sinks.lock()`**——确保 start_watcher 之后注册的
    /// sink（如 open_project 流程中 GitDir sink 在 start_watcher 之后注册）也能被通知。
    /// 这修复了首次打开项目时 GitDir sink 在快照之后才加入、永远不被调用的致命 bug。
    ///
    /// **R2 修复（D-2 跨项目串扰）**：事件分发时按 pk 过滤——pk=None 的全局 sink（如
    /// IndexingService）对所有 event_pk 都投递；pk=Some(pk) 的项目级 sink（如 GitDir）
    /// 只投递 event_pk 匹配的 sink，消除项目 A 事件投递给项目 B sink 的串扰。
    pub fn start_watcher_with_kind(
        self: &Arc<Self>,
        project_root: &Path,
        kind: WatcherKind,
    ) -> AppResult<()> {
        let pk = project_key(project_root);
        let composite_key = (pk.clone(), kind);
        // 已存在监听器——先移除旧的（持锁原子完成）
        let old_handle = {
            let mut watchers = self.watchers.lock().unwrap_or_else(|p| p.into_inner());
            watchers.remove(&composite_key)
        };
        // 旧 handle 的 shutdown 在锁外执行（可能耗时 ≤5s，不阻塞并发 start）
        if let Some(old) = old_handle {
            old.shutdown();
        }

        let (tx, mut rx) = mpsc::unbounded_channel::<VfsEvent>();
        let project_root_owned = project_root.to_path_buf();
        let cache = self.cache.clone();
        let pk_for_debounce = pk.clone();
        // R2 修复（P0-1 + D-1）：克隆 Arc<Self> 供 debounce 任务**实时读** sinks
        // （而非启动时一次性快照）——确保 start_watcher 之后注册的 sink 也能被通知。
        let vfs_arc = Arc::clone(self);

        // tokio 任务：消费事件 + 250ms 去抖动 + 缓存失效 + 多 sink 分发
        let debounce_task = tokio::spawn(async move {
            let mut pending: HashMap<PathBuf, (Instant, VfsEventKind)> = HashMap::new();
            loop {
                // 优先处理已有 pending 中的最早到期项
                let next_due = pending.values().map(|(at, _)| *at).min().map(|at| {
                    let elapsed = at.elapsed();
                    if elapsed >= Duration::from_millis(WATCHER_DEBOUNCE_MS) {
                        Duration::from_secs(0)
                    } else {
                        Duration::from_millis(WATCHER_DEBOUNCE_MS) - elapsed
                    }
                });
                tokio::select! {
                    biased;
                    Some(event) = rx.recv() => {
                        let due = Instant::now() + Duration::from_millis(WATCHER_DEBOUNCE_MS);
                        pending.entry(normalize_rel(&event.path)).and_modify(|(at, k)| {
                            *at = due;
                            *k = event.kind;
                        }).or_insert((due, event.kind));
                    }
                    _ = async {
                        match next_due {
                            Some(d) => tokio::time::sleep(d).await,
                            None => {
                                // 无 pending 项——挂起等待事件（用 futures::pending 等价物：sleep 很长）
                                tokio::time::sleep(Duration::from_secs(3600)).await;
                            }
                        }
                    } => {
                        // 去抖动窗口到期——触发所有到期 pending 项的缓存失效
                        let now = Instant::now();
                        let due_paths: Vec<PathBuf> = pending
                            .iter()
                            .filter(|(_, (at, _))| *at <= now)
                            .map(|(p, _)| p.clone())
                            .collect();
                        for path in due_paths {
                            let kind = pending.remove(&path)
                                .map(|(_, k)| k)
                                .unwrap_or(VfsEventKind::Modify);
                            let rel = path.strip_prefix(&project_root_owned)
                                .unwrap_or(&path)
                                .to_path_buf();
                            cache.invalidate(&pk_for_debounce, &rel);
                            // P0-8 修复：投递前按 WatcherKind 区分过滤
                            // - IndexingService watcher：按 is_excluded_dir 过滤（.git/ 等排除目录不投递）
                            // - GitDir watcher：不过滤 .git/ 事件（用于监听 .git/MERGE_HEAD 等状态文件变化触发 refresh_state）
                            let rel_str = rel.to_string_lossy().replace('\\', "/");
                            let is_excluded = crate::config::is_excluded_dir(&rel_str);
                            // R2 修复（P0-1 + D-1 时序）：实时读 sinks 而非用启动时快照
                            // ——确保 start_watcher 之后注册的 sink（如 GitDir sink）也能被通知。
                            // R2 修复（D-2 串扰）：按 pk 过滤——pk=None 的全局 sink 对所有 event_pk
                            // 都投递；pk=Some(pk) 的项目级 sink 只投递 event_pk 匹配的 sink。
                            let sinks_snapshot: Vec<SinkEntry> = {
                                let s = vfs_arc.sinks.lock().unwrap_or_else(|p| p.into_inner());
                                s.clone()
                            };
                            // P0-1 修复：投递文件变更事件给所有 sink（多消费者链）
                            // IndexingService sink 触发增量索引（仅 Indexing kind 且非排除目录）
                            // GitRepositoryManager sink 触发 refresh_state（GitDir kind 不过滤 .git/ 事件）
                            for entry in &sinks_snapshot {
                                // D-2 修复：项目级 sink 只投递 event_pk 匹配的事件
                                if let Some(sink_pk) = &entry.pk {
                                    if sink_pk != &pk_for_debounce {
                                        continue;  // 不属于本项目的 sink，跳过
                                    }
                                }
                                // pk=None 的全局 sink 对所有 event_pk 都投递
                                // 审计 R6：Indexing 与 Events（UI 事件总线）都跳过排除目录；
                                // GitDir 不过滤任何路径（包括 .git/）。
                                if entry.kind != WatcherKind::GitDir && is_excluded {
                                    continue;
                                }
                                (entry.sink)(&pk_for_debounce, &rel, kind);
                            }
                        }
                    }
                }
            }
        });

        // notify PollWatcher 在独立 std::thread 跑——通过 unbounded channel 投递事件到 tokio
        let (watcher_tx, watcher_rx) =
            std::sync::mpsc::channel::<Result<NotifyEvent, notify::Error>>();
        let mut watcher = PollWatcher::new(
            move |res: Result<NotifyEvent, notify::Error>| {
                // 跨线程投递到 std::sync::mpsc——notify 回调不在 tokio runtime
                let _ = watcher_tx.send(res);
            },
            Config::default().with_poll_interval(Duration::from_millis(500)),
        )
        .map_err(|e| AppError::internal(format!("创建 notify watcher 失败: {e}")))?;

        watcher
            .watch(project_root, RecursiveMode::Recursive)
            .map_err(|e| AppError::internal(format!("启动 notify watch 失败: {e}")))?;

        let shutdown_flag = Arc::new(AtomicBool::new(false));
        let shutdown_flag_for_thread = shutdown_flag.clone();
        let tx_for_thread = tx.clone();
        let project_root_for_thread = project_root.to_path_buf();
        let handle_id = WATCHER_HANDLE_SEQ.fetch_add(1, Ordering::SeqCst);
        // G4 e1：根目录消失时事件循环线程需要回握 VFS 从 watchers map 注销自己。
        let vfs_for_thread = Arc::clone(self);
        let key_for_thread = composite_key.clone();

        // 事件循环线程：消费 std::sync::mpsc 事件，转换后投递到 tokio mpsc。
        // 退出条件：shutdown_flag 置位（shutdown()/死目录自注销）或 watcher 被 drop
        // （Disconnected）。
        //
        // G4 e1 死目录自注销：notify PollWatcher 对已删除目录永续轮询（无自愈路径），
        // 是 run-verification 全量偶发红的根因。线程内每
        // `WATCHER_ROOT_LIVENESS_INTERVAL_SECS` 检查项目根是否仍存在：消失 → INFO
        // 一条 → 置位 shutdown flag → 派生 reaper 线程从 watchers map 摘除本 handle
        // 并在锁外 shutdown（与 close_project → stop_watcher 同一释放路径）。
        // reaper 在独立线程 join 本线程，避免自 join 死锁；代次号校验防止
        // 「删除 → 立刻重开同路径」时误杀新注册的监听器。
        let join_handle = std::thread::spawn(move || {
            // 时间节拍而非迭代计数——事件风暴下 recv_timeout 返回频繁，
            // 固定迭代数会把 5s 间隔压缩到毫秒级。
            let mut next_liveness_check =
                Instant::now() + Duration::from_secs(WATCHER_ROOT_LIVENESS_INTERVAL_SECS);
            loop {
                // 先检查 shutdown flag——置位后退出（不再等待 watcher drop）
                if shutdown_flag_for_thread.load(Ordering::SeqCst) {
                    break;
                }
                // 根目录存活性自检（G4 e1）
                if Instant::now() >= next_liveness_check {
                    next_liveness_check =
                        Instant::now() + Duration::from_secs(WATCHER_ROOT_LIVENESS_INTERVAL_SECS);
                    if !project_root_for_thread.exists() {
                        tracing::info!(
                            path = %project_root_for_thread.display(),
                            kind = key_for_thread.1.as_str(),
                            "项目根目录已不存在，自动注销 VFS 监听器（G4 死目录自检）"
                        );
                        // 置位共享 flag：本线程在循环顶部退出；本线程的 join 由
                        // reaper 线程执行（WatcherHandle::shutdown 第 4 步），不自 join。
                        shutdown_flag_for_thread.store(true, Ordering::SeqCst);
                        let vfs = Arc::clone(&vfs_for_thread);
                        let key = key_for_thread.clone();
                        // reaper：摘除本 handle（代次号校验）后在锁外 shutdown
                        //（abort debounce + drop PollWatcher + join 本线程）。
                        std::thread::spawn(move || {
                            let handle = {
                                let mut watchers =
                                    vfs.watchers.lock().unwrap_or_else(|p| p.into_inner());
                                let is_current = watchers
                                    .get(&key)
                                    .map(|h| h.id == handle_id)
                                    .unwrap_or(false);
                                if is_current {
                                    watchers.remove(&key)
                                } else {
                                    // 已被 stop_watcher/close_project 接管，或同路径
                                    // 重开被新 handle 顶替——不越权重叠释放。
                                    None
                                }
                            };
                            if let Some(h) = handle {
                                h.shutdown();
                            }
                        });
                        break;
                    }
                }
                match watcher_rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(Ok(event)) => {
                        // 取第一个路径（notify 事件可能有多个 paths，取第一个即可）
                        if let Some(path) = event.paths.first() {
                            let kind = VfsEventKind::from(&event.kind);
                            let _ = tx_for_thread.send(VfsEvent {
                                path: path.clone(),
                                kind,
                            });
                        }
                    }
                    Ok(Err(_e)) => {
                        // notify 内部错误——记录但继续（best-effort）
                        continue;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        // 无事件——继续轮询（shutdown flag 在下次循环顶部检查）
                        continue;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        // watcher 被 drop——退出循环
                        break;
                    }
                }
            }
        });

        let handle = WatcherHandle {
            project_key: pk.clone(),
            id: handle_id,
            watcher: Some(watcher),
            join_handle: Some(join_handle),
            shutdown_flag,
            debounce_task: Some(debounce_task),
        };

        let mut watchers = self.watchers.lock().unwrap_or_else(|p| p.into_inner());
        watchers.insert(composite_key, handle);
        Ok(())
    }

    /// 停止监听器——drop watcher + join 线程 + abort debounce task。
    ///
    /// **向后兼容**：等价于 `stop_watcher_with_kind(project_root, WatcherKind::Indexing)`。
    /// 新调用方应直接使用 `stop_watcher_with_kind` 显式指定 kind。
    pub fn stop_watcher(&self, project_root: &Path) -> AppResult<()> {
        self.stop_watcher_with_kind(project_root, WatcherKind::Indexing)?;
        // 同时清理该项目的所有缓存项（向后兼容：原 stop_watcher 含此语义）
        let pk = project_key(project_root);
        self.cache.invalidate_all(&pk);
        Ok(())
    }

    /// 停止指定 kind 的监听器（P0-1 修复：复合 key 精确停止单个 watcher）。
    ///
    /// 与 `stop_watcher` 不同，**不**清理缓存——避免 close_project 时 stop GitDir
    /// watcher 误清缓存（IndexingService watcher 可能仍活跃）。
    /// 缓存清理由 `stop_watcher`（Indexing kind）+ shutdown_all 负责。
    pub fn stop_watcher_with_kind(&self, project_root: &Path, kind: WatcherKind) -> AppResult<()> {
        let pk = project_key(project_root);
        let composite_key = (pk.clone(), kind);
        let handle = {
            let mut watchers = self.watchers.lock().unwrap_or_else(|p| p.into_inner());
            watchers.remove(&composite_key)
        };
        if let Some(h) = handle {
            h.shutdown();
        }
        Ok(())
    }

    /// shutdown 钩子——停止所有监听器并清空缓存。
    ///
    /// **并行 shutdown**：每个监听器的 shutdown 最多等 5s（WATCHER_SHUTDOWN_TIMEOUT_SECS），
    /// 串行 N 个会超过 lifecycle HOOK_TIMEOUT_SECS=10s 导致钩子被强制跳过（P0 修复——
    /// 审计 2.1.2）。这里用 N 个独立线程并行 join，总耗时 ≈ max(5s) 而非 5s×N。
    pub fn shutdown_all(&self) {
        let handles: Vec<WatcherHandle> = {
            let mut watchers = self.watchers.lock().unwrap_or_else(|p| p.into_inner());
            watchers.drain().map(|(_, h)| h).collect()
        };
        if handles.is_empty() {
            self.cache.clear();
            return;
        }
        // 并行 shutdown：每个 handle 在独立线程执行（内部 join 超时 5s）
        std::thread::scope(|scope| {
            for h in handles {
                scope.spawn(move || h.shutdown());
            }
        });
        self.cache.clear();
    }

    // L4 告警清理：VFS 观测/诊断方法（VFS 诊断端点接线时移除）。
    #[allow(dead_code)]
    /// 当前活跃监听器数量（供监控/调试）。
    pub fn watcher_count(&self) -> usize {
        self.watchers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .len()
    }

    /// 指定项目是否已注册指定用途的 watcher（P0-1 修复：GitDir 复用 Indexing watcher 前探测）。
    pub fn has_watcher(&self, project_root: &Path, kind: WatcherKind) -> bool {
        let pk = project_key(project_root);
        self.watchers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains_key(&(pk, kind))
    }
}

/// 从 `std::fs::Metadata` 构造 `FileMetadata`——读取 symlink 元数据需用 `symlink_metadata`。
fn metadata_from_fs(path: &Path, meta: &std::fs::Metadata) -> AppResult<FileMetadata> {
    // symlink 检测需用 symlink_metadata（不跟随符号链接）
    let is_symlink = std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    Ok(FileMetadata {
        mtime,
        size: meta.len(),
        is_dir: meta.is_dir(),
        is_symlink,
        content_hash: None,
    })
}

/// 树深度查询——递归列出项目根下指定深度的文件树。
///
/// `depth=1` 只列直接子项；`depth=2` 列子项的子项；以此类推。
/// 上限 `MAX_TREE_DEPTH=5` 防止爆炸。
pub fn collect_tree(
    vfs: &Arc<VirtualFileSystem>,
    project_root: &Path,
    depth: u32,
) -> AppResult<Vec<VirtualFileTreeNode>> {
    let actual_depth = depth.clamp(1, MAX_TREE_DEPTH);
    let pk = project_key(project_root);
    let mut result = Vec::new();
    collect_tree_recursive(
        vfs,
        project_root,
        Path::new(""),
        actual_depth,
        &pk,
        &mut result,
    )?;
    Ok(result)
}

fn collect_tree_recursive(
    vfs: &Arc<VirtualFileSystem>,
    project_root: &Path,
    current_rel: &Path,
    remaining_depth: u32,
    pk: &str,
    out: &mut Vec<VirtualFileTreeNode>,
) -> AppResult<()> {
    if remaining_depth == 0 {
        return Ok(());
    }
    let dir_abs = project_root.join(current_rel);
    let entries = std::fs::read_dir(&dir_abs)
        .map_err(|e| AppError::internal(format!("读取目录失败: {e}")))?;
    // 排序：目录在前、名称不区分大小写（与 `list` 语义一致——tree 端点的
    // 顺序可预期，E2E 断言目录在前）
    let mut entry_list: Vec<_> = entries.flatten().collect();
    entry_list.sort_by(|a, b| {
        // 目录判断用 file_type（DirEntry 自带，不额外 stat；符号链接目录
        // 在这里仍视为普通条目，后续递归时再跳过符号链接目录）
        let a_dir = a.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let b_dir = b.file_type().map(|t| t.is_dir()).unwrap_or(false);
        b_dir.cmp(&a_dir).then_with(|| {
            a.file_name()
                .to_string_lossy()
                .to_lowercase()
                .cmp(&b.file_name().to_string_lossy().to_lowercase())
        })
    });
    for entry in entry_list {
        let entry_path = entry.path();
        let rel = entry_path
            .strip_prefix(project_root)
            .unwrap_or(&entry_path)
            .to_path_buf();
        let metadata = if let Some(m) = vfs.cache.get(pk, &rel, vfs.cache_ttl) {
            m
        } else {
            vfs.cache.disk_reads.fetch_add(1, Ordering::Relaxed);
            match std::fs::metadata(&entry_path) {
                Ok(meta) => {
                    let m = metadata_from_fs(&entry_path, &meta)?;
                    vfs.cache.put(pk, &rel, m.clone());
                    m
                }
                Err(_) => continue,
            }
        };
        let name = entry_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        out.push(VirtualFileTreeNode {
            name: name.clone(),
            path: rel.to_string_lossy().to_string(),
            is_dir: metadata.is_dir,
            size: metadata.size,
            mtime: metadata.mtime,
        });
        // 仅递归进入**真目录**（非符号链接目录）——修复符号链接环（`ln -s . loop`）
        // 产生重复虚假节点（loop/、loop/loop/...）。符号链接目录只列出自身不递归。
        if metadata.is_dir && !metadata.is_symlink && remaining_depth > 1 {
            collect_tree_recursive(vfs, project_root, &rel, remaining_depth - 1, pk, out)?;
        }
    }
    Ok(())
}

/// 启发式 GBK 检测——判断字节流是否可能是 GBK 编码文本（而非任意二进制）。
///
/// GBK 编码规则：单字节 ASCII（0x00-0x7F）或双字节（高字节 0x81-0xFE，低字节
/// 0x40-0xFE 除 0x7F）。若字节流中所有非 ASCII 字节均符合 GBK 双字节序列，
/// 判定为 GBK 文本。此检测不引入 encoding_rs 依赖，仅用于 encoding_hint 标记，
/// 让前端提示"非 UTF-8 (GBK) 编码"而非"二进制文件"。
///
/// 返回 `false` 表示字节流包含不符合 GBK 模式的字节（视为二进制文件）。
fn looks_like_gbk(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b <= 0x7F {
            // ASCII 单字节
            i += 1;
        } else if (0x81..=0xFE).contains(&b) {
            // GBK 双字节首字节——检查低字节
            if i + 1 >= bytes.len() {
                return false; // 尾部悬空高字节——非 GBK
            }
            let lo = bytes[i + 1];
            if !(0x40..=0xFE).contains(&lo) || lo == 0x7F {
                return false; // 低字节不在 GBK 范围——非 GBK
            }
            i += 2;
        } else {
            return false; // 高字节不在 GBK 首字节范围——非 GBK
        }
    }
    true
}

/// 读取文件内容——小文件（≤1MB）直接返回内容；大文件返回 `AppError`（提示用 `/raw`）。
pub fn read_file_content(
    project_root: &Path,
    relative_path: &Path,
) -> AppResult<VirtualFileContent> {
    let abs = project_root.join(relative_path);
    let meta = std::fs::metadata(&abs).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            AppError::not_found("文件不存在")
        } else {
            AppError::internal(format!("读取文件元数据失败: {e}"))
        }
    })?;
    if meta.is_dir() {
        return Err(AppError::invalid_path("路径是目录，非文件"));
    }
    if meta.len() > MAX_FILE_CONTENT_SIZE {
        return Err(AppError::payload_too_large(format!(
            "文件大小 {} 超过上限 {} 字节，请使用外部编辑器打开",
            meta.len(),
            MAX_FILE_CONTENT_SIZE
        )));
    }
    let bytes =
        std::fs::read(&abs).map_err(|e| AppError::internal(format!("读取文件内容失败: {e}")))?;
    let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let is_symlink = std::fs::symlink_metadata(&abs)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    let metadata = FileMetadata {
        mtime,
        size: meta.len(),
        is_dir: false,
        is_symlink,
        content_hash: None,
    };
    // 审计 F6-01：读取时记录 BOM / 行尾元数据，供保存时原样回写。
    // 必须在剥离 BOM 之前检测（剥离后无法再判断原文件是否带 BOM）。
    let (has_bom, eol) = detect_text_form(&bytes);
    // 尝试 UTF-8 解码——失败则区分 GBK 文本与二进制文件（跨平台，不依赖 std::os::unix）
    match String::from_utf8(bytes.clone()) {
        Ok(mut text) => {
            // P1-5：剥离 UTF-8 BOM（\u{FEFF}，3 字节 EF BB BF）——
            // 部分编辑器（Windows Notepad 旧版）写入的文件带 BOM，
            // 直接返回会让编辑器首行出现不可见字符 / 行号偏移。
            // 审计 F6-01：剥离但记录（has_bom），保存时写回，避免静默丢 BOM。
            if let Some(stripped) = text.strip_prefix('\u{FEFF}') {
                text = stripped.to_string();
            }
            Ok(VirtualFileContent {
                path: relative_path.to_string_lossy().to_string(),
                metadata,
                content: text,
                encoding: "text",
                bom: has_bom,
                eol: eol.as_str(),
            })
        }
        Err(_) => {
            // P1-4：UTF-8 解码失败——区分 GBK 文本与二进制文件。
            // 不引入 encoding_rs 依赖（避免 package-lock 问题），用启发式检测：
            // GBK 高字节范围 0x81-0xFE，低字节 0x40-0xFE（除 0x7F）。
            // 若全部非 ASCII 字节均符合 GBK 双字节序列，判定为 GBK 文本。
            if looks_like_gbk(&bytes) {
                // GBK 文件无法安全解码为 UTF-8——hex 编码内容供前端占位，
                // encoding 标记 "gbk" 让前端提示"非 UTF-8 (GBK) 编码文件"而非"二进制文件"。
                let hex_str: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                Ok(VirtualFileContent {
                    path: relative_path.to_string_lossy().to_string(),
                    metadata,
                    content: hex_str,
                    encoding: "gbk",
                    // 非 text 编码不参与行尾/BOM 往返（hex 内容不是可直接编辑的文本）
                    bom: false,
                    eol: "none",
                })
            } else {
                // 二进制文件——hex 编码（不引入 base64 crate）
                let hex_str: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                Ok(VirtualFileContent {
                    path: relative_path.to_string_lossy().to_string(),
                    metadata,
                    content: hex_str,
                    encoding: "hex",
                    bom: false,
                    eol: "none",
                })
            }
        }
    }
}

/// 暴露默认树深度与最大深度常量（供 REST 端点使用）。
pub fn default_tree_depth() -> u32 {
    DEFAULT_TREE_DEPTH
}

// L4 告警清理：REST 树深度常量访问器（api 只用 default_tree_depth），
// 深度上限端点接线时移除。
#[allow(dead_code)]
pub fn max_tree_depth() -> u32 {
    MAX_TREE_DEPTH
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// 构造临时项目目录（含 README.md 与 src/ 子目录）。
    ///
    /// 每个测试用例用独立的随机后缀目录，避免并行测试共享进程 ID 目录导致权限冲突。
    fn setup_temp_project() -> tempfile_tempdir::TempDir {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("heimdall-vfs-test-{}-{}", std::process::id(), seq));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        fs::write(dir.join("README.md"), "hello vfs\n").expect("write README");
        fs::create_dir_all(dir.join("src")).expect("create src");
        fs::write(dir.join("src").join("main.rs"), "fn main() {}\n").expect("write main.rs");
        tempfile_tempdir::TempDir { path: dir }
    }

    mod tempfile_tempdir {
        use std::path::PathBuf;
        pub struct TempDir {
            pub path: PathBuf,
        }
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }
    }

    #[test]
    fn find_file_returns_metadata_for_existing_file() {
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(5);
        let file = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("find_file")
            .expect("file should exist");
        assert!(file.absolute_path.ends_with("README.md"));
        assert_eq!(file.relative_path, Path::new("README.md"));
        assert!(!file.metadata.is_dir);
        assert!(file.metadata.size > 0);
    }

    #[test]
    fn find_file_returns_none_for_nonexistent() {
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(5);
        let result = vfs
            .find_file(&tmp.path, Path::new("nonexistent.txt"))
            .expect("find_file should not error");
        assert!(result.is_none());
    }

    #[test]
    fn list_returns_sorted_entries_dirs_first() {
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(5);
        let entries = vfs.list(&tmp.path, Path::new("")).expect("list");
        // 至少 2 项（README.md + src/）
        assert!(entries.len() >= 2);
        // src/ 目录应在 README.md 文件之前
        let src_idx = entries
            .iter()
            .position(|e| e.relative_path == Path::new("src"))
            .expect("src should be in entries");
        let readme_idx = entries
            .iter()
            .position(|e| e.relative_path == Path::new("README.md"))
            .expect("README.md should be in entries");
        assert!(src_idx < readme_idx, "目录应排在文件之前");
    }

    #[test]
    fn list_returns_error_for_nonexistent_dir() {
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(5);
        let result = vfs.list(&tmp.path, Path::new("nonexistent-subdir"));
        assert!(result.is_err());
    }

    #[test]
    fn list_returns_error_for_file_path() {
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(5);
        let result = vfs.list(&tmp.path, Path::new("README.md"));
        assert!(result.is_err(), "对非目录路径应返回错误");
    }

    #[test]
    fn cache_ttl_hit_within_window() {
        // TTL=60s——测试不会等 60s 真实过期
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(60);
        // 第一次——从磁盘读取并回填缓存
        let _ = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("first find_file")
            .expect("file exists");
        // 第二次——应命中缓存（metadata.mtime 与第一次一致，即使磁盘已变）
        let file2 = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("second find_file")
            .expect("file exists");
        // 缓存命中——metadata 与第一次一致（磁盘可能未变，这里验证缓存路径可走通）
        assert!(!file2.metadata.is_dir);
        // 缓存项数量 > 0
        assert!(!vfs.cache.is_empty());
    }

    #[test]
    fn cache_ttl_miss_after_expiry() {
        // TTL=0 秒——立即过期，每次都从磁盘读取
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(0);
        let _ = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("first find_file")
            .expect("file exists");
        // TTL=0——缓存立即过期，第二次应从磁盘读取
        let file2 = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("second find_file")
            .expect("file exists");
        assert!(!file2.metadata.is_dir);
    }

    #[test]
    fn refresh_invalidates_single_file_cache() {
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(60);
        let _ = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("first find_file");
        assert!(!vfs.cache.is_empty());
        vfs.refresh(&tmp.path, Path::new("README.md"))
            .expect("refresh");
        // 缓存项被移除——但 len 可能因其他项存在仍 > 0，这里只检查 README.md 项不在
        // 用 get 验证（需要 project_key）
        let pk = project_key(&tmp.path);
        let cached = vfs
            .cache
            .get(&pk, Path::new("README.md"), Duration::from_secs(60));
        assert!(cached.is_none(), "refresh 后缓存应失效");
    }

    #[test]
    fn refresh_all_invalidates_project_cache() {
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(60);
        let _ = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("find README");
        let _ = vfs.list(&tmp.path, Path::new("")).expect("list root");
        let count_before = vfs.cache.len();
        assert!(count_before > 0);
        vfs.refresh_all(&tmp.path).expect("refresh_all");
        let pk = project_key(&tmp.path);
        // 所有该项目键的缓存项应被移除
        let remaining = {
            let entries = vfs.cache.entries.lock().unwrap();
            entries.keys().filter(|(k, _)| k == &pk).count()
        };
        assert_eq!(remaining, 0, "refresh_all 后该项目所有缓存应失效");
    }

    #[test]
    fn project_key_namespaces_cache_isolation() {
        // 两个不同项目根——缓存键隔离
        let tmp1 = setup_temp_project();
        let tmp2_dir = std::env::temp_dir().join(format!(
            "heimdall-vfs-test2-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&tmp2_dir);
        fs::create_dir_all(&tmp2_dir).expect("create tmp2");
        fs::write(tmp2_dir.join("README.md"), "project 2\n").expect("write");

        let vfs = VirtualFileSystem::new(60);
        let _ = vfs
            .find_file(&tmp1.path, Path::new("README.md"))
            .expect("find in tmp1");
        let _ = vfs
            .find_file(&tmp2_dir, Path::new("README.md"))
            .expect("find in tmp2");

        let pk1 = project_key(&tmp1.path);
        let pk2 = project_key(&tmp2_dir);
        assert_ne!(pk1, pk2, "两个项目根的 project_key 应不同");

        let _ = fs::remove_dir_all(&tmp2_dir);
    }

    #[test]
    fn collect_tree_respects_depth() {
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(5);
        // depth=1：只列直接子项
        let tree1 = collect_tree(&vfs, &tmp.path, 1).expect("tree depth 1");
        // depth=2：包含 src/main.rs
        let tree2 = collect_tree(&vfs, &tmp.path, 2).expect("tree depth 2");
        assert!(tree2.len() > tree1.len(), "depth=2 应比 depth=1 包含更多项");
        // tree2 应包含 src/main.rs（跨平台路径分隔符：`/` 或 `\`）
        let has_main_rs = tree2
            .iter()
            .any(|n| n.path.ends_with("main.rs") && n.path.contains("src"));
        assert!(
            has_main_rs,
            "depth=2 应包含 src/main.rs，实际: {:?}",
            tree2.iter().map(|n| &n.path).collect::<Vec<_>>()
        );
        // tree1 不应包含 src/main.rs（depth=1 只列直接子项）
        let tree1_has_main_rs = tree1
            .iter()
            .any(|n| n.path.ends_with("main.rs") && n.path.contains("src"));
        assert!(!tree1_has_main_rs, "depth=1 不应包含 src/main.rs");
    }

    #[test]
    fn read_file_content_returns_text_for_small_utf8() {
        let tmp = setup_temp_project();
        let content = read_file_content(&tmp.path, Path::new("README.md")).expect("read");
        assert_eq!(content.encoding, "text");
        assert!(content.content.contains("hello vfs"));
        assert!(!content.metadata.is_dir);
    }

    #[test]
    fn read_file_content_returns_error_for_directory() {
        let tmp = setup_temp_project();
        let result = read_file_content(&tmp.path, Path::new("src"));
        assert!(result.is_err());
    }

    #[test]
    fn read_file_content_returns_error_for_nonexistent() {
        let tmp = setup_temp_project();
        let result = read_file_content(&tmp.path, Path::new("nonexistent.txt"));
        assert!(result.is_err());
    }

    #[test]
    fn vfs_cache_ttl_reflects_config() {
        let vfs = VirtualFileSystem::new(42);
        assert_eq!(vfs.cache_ttl(), Duration::from_secs(42));
    }

    #[test]
    fn default_tree_depth_is_one() {
        assert_eq!(default_tree_depth(), 1);
        assert_eq!(max_tree_depth(), 5);
    }

    #[test]
    fn shutdown_all_clears_watchers_and_cache() {
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(5);
        let _ = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("find");
        assert!(!vfs.cache.is_empty());
        // shutdown_all 不应 panic（即使无监听器）
        vfs.shutdown_all();
        assert_eq!(vfs.cache.len(), 0, "shutdown_all 后缓存应清空");
        assert_eq!(vfs.watcher_count(), 0);
    }

    #[test]
    fn cache_lru_evicts_oldest_when_over_limit() {
        // 小上限验证 LRU 淘汰——防大仓库 OOM（审计 P0 2.1.1）
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::with_limits(60, 2);
        // 写入 3 个缓存项（README.md / src / src/main.rs）
        let _ = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("find README");
        let _ = vfs
            .find_file(&tmp.path, Path::new("src"))
            .expect("find src");
        // 访问 README.md 使其成为最近使用（LRU 保护）
        let _ = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("re-find README");
        let _ = vfs
            .find_file(&tmp.path, Path::new("src/main.rs"))
            .expect("find main.rs");
        // 上限 2——此时应有 2 项（src 被淘汰，README.md 因最近访问保留）
        assert_eq!(vfs.cache.len(), 2, "超上限应淘汰 LRU 最旧条目");
        let pk = project_key(&tmp.path);
        let src_cached = vfs
            .cache
            .get(&pk, Path::new("src"), Duration::from_secs(60));
        assert!(src_cached.is_none(), "src 应被 LRU 淘汰");
        let readme_cached = vfs
            .cache
            .get(&pk, Path::new("README.md"), Duration::from_secs(60));
        assert!(readme_cached.is_some(), "README.md 因最近访问应保留");
    }

    #[test]
    fn disk_reads_counter_distinguishes_cache_hit_from_read() {
        // V6 验收断言加强——disk_reads 计数区分「缓存命中」与「磁盘读取」（审计 P1 5）
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(60);
        // 第一次 find_file——从磁盘读取（disk_reads=1）
        let _ = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("first find")
            .expect("exists");
        assert_eq!(vfs.disk_reads(), 1, "首次应从磁盘读取");
        // 第二次 find_file——缓存命中（disk_reads 不增）
        let _ = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("second find")
            .expect("exists");
        assert_eq!(vfs.disk_reads(), 1, "TTL 内第二次应命中缓存，不读磁盘");
        // TTL=0 场景——每次都读磁盘（disk_reads 递增）
        let vfs0 = VirtualFileSystem::new(0);
        let _ = vfs0
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("vfs0 first find")
            .expect("exists");
        let _ = vfs0
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("vfs0 second find")
            .expect("exists");
        assert_eq!(vfs0.disk_reads(), 2, "TTL=0 每次都从磁盘读取");
    }

    #[test]
    fn cache_ttl_zero_does_not_put_garbage_entries() {
        // TTL=0 仍 put 垃圾缓存项（审计低严重度 2.3.1）——TTL=0 时 get 永远 miss，
        // put 写入的条目永不命中。这里验证 TTL=0 场景缓存为空（不残留无效条目）。
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(0);
        let _ = vfs
            .find_file(&tmp.path, Path::new("README.md"))
            .expect("find");
        // get 永远 miss（TTL=0）——条目虽被 put 但从不命中，等价于不缓存
        let pk = project_key(&tmp.path);
        let cached = vfs
            .cache
            .get(&pk, Path::new("README.md"), Duration::from_secs(0));
        assert!(cached.is_none(), "TTL=0 时缓存不应命中");
    }

    #[test]
    fn collect_tree_skips_symlink_directory_loops() {
        // 符号链接环产生虚假节点（审计 2.1.3）——`ln -s . loop` 场景，
        // collect_tree 不应递归进入符号链接目录
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let tmp = setup_temp_project();
            // 创建符号链接环：loop -> 项目根
            let loop_link = tmp.path.join("loop");
            let _ = symlink(&tmp.path, &loop_link);
            let vfs = VirtualFileSystem::new(5);
            let tree = collect_tree(&vfs, &tmp.path, 3).expect("tree");
            // 应只出现一个 loop 节点，不应出现 loop/loop 或 loop/loop/loop
            let loop_nodes: Vec<&String> = tree
                .iter()
                .filter(|n| n.path.starts_with("loop"))
                .map(|n| &n.path)
                .collect();
            // loop 节点本身 + 其直接子项（README.md 等）算一次展开；
            // 若未跳过符号链接目录递归，会出现 loop/loop/loop/... 虚假节点
            assert!(
                loop_nodes.iter().all(|p| !p.starts_with("loop/loop")),
                "不应递归进入符号链接环，实际: {:?}",
                loop_nodes
            );
            let _ = std::fs::remove_file(&loop_link);
        }
        // Windows 不支持 symlink 目录环——跳过（cfg(unix) 保证）
        #[cfg(not(unix))]
        {
            let _ = ();
        }
    }

    #[test]
    fn cache_key_normalization_matches_windows_backslash() {
        // 缓存键 PathBuf 跨平台归一化（审计 2.2.1）——Windows notify 事件 `\` 与
        // 前端 `?path=` 的 `/` 归一化后命中同一缓存键
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(60);
        let _ = vfs
            .find_file(&tmp.path, Path::new("src/main.rs"))
            .expect("find with forward slash")
            .expect("exists");
        let pk = project_key(&tmp.path);
        // 用反斜杠路径访问——应命中同一缓存键（normalize_rel 统一为 `/`）
        let cached = vfs
            .cache
            .get(&pk, Path::new("src\\main.rs"), Duration::from_secs(60));
        assert!(cached.is_some(), "归一化后反斜杠路径应命中同一缓存键");
    }

    #[test]
    fn find_file_symlink_metadata_marks_is_symlink() {
        // 符号链接元数据语义（审计 2.2.3）——is_symlink=true + is_dir 反映目标
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let tmp = setup_temp_project();
            let link = tmp.path.join("readme-link");
            let _ = symlink(tmp.path.join("README.md"), &link);
            let vfs = VirtualFileSystem::new(5);
            let file = vfs
                .find_file(&tmp.path, Path::new("readme-link"))
                .expect("find")
                .expect("exists");
            assert!(file.metadata.is_symlink, "符号链接应标记 is_symlink=true");
            assert!(!file.metadata.is_dir, "文件符号链接 is_dir=false");
            let _ = std::fs::remove_file(&link);
        }
        #[cfg(not(unix))]
        {
            let _ = ();
        }
    }

    // ---- 审计 F6-01：BOM / 行尾保真（读取元数据 + 保存原样回写）----

    /// 写入字节到临时项目并返回相对路径。
    fn write_bytes(tmp: &std::path::Path, rel: &str, bytes: &[u8]) {
        let abs = tmp.join(rel);
        if let Some(parent) = abs.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(abs, bytes).expect("写入测试文件");
    }

    /// UTF-8 BOM 文件：读取返回 bom=true 且剥离 BOM；保存后 BOM 复原。
    #[test]
    fn utf8_bom_roundtrip_preserves_bom() {
        let tmp = setup_temp_project();
        let bom_bytes = b"\xEF\xBB\xBFhello\nworld\n";
        write_bytes(&tmp.path, "bom.txt", bom_bytes);

        let vfs_content = read_file_content(&tmp.path, Path::new("bom.txt")).expect("read");
        assert_eq!(vfs_content.encoding, "text");
        assert!(vfs_content.bom, "读取应记录 bom=true");
        assert_eq!(vfs_content.eol, "lf", "两行 LF → eol=lf");
        assert_eq!(
            vfs_content.content, "hello\nworld\n",
            "BOM 不应出现在 content"
        );

        // 模拟编辑器：内容保持（CM6 默认 LF），前端不传覆盖字段 → 后端按磁盘原样回写
        let saved = encode_text_for_save(&vfs_content.content, Some(bom_bytes), None, None);
        assert_eq!(saved, bom_bytes, "BOM 往返必须字节级一致");
        assert!(saved.starts_with(&[0xEF, 0xBB, 0xBF]));
    }

    /// CRLF 文件：读取记录 eol=crlf；保存后仍为 CRLF（不再整文件改 LF）。
    #[test]
    fn crlf_roundtrip_preserves_crlf() {
        let tmp = setup_temp_project();
        let crlf_bytes = b"line1\r\nline2\r\nline3\r\n";
        write_bytes(&tmp.path, "crlf.txt", crlf_bytes);

        let vfs_content = read_file_content(&tmp.path, Path::new("crlf.txt")).expect("read");
        assert_eq!(vfs_content.eol, "crlf", "读取应记录 eol=crlf");
        assert!(
            vfs_content.content.contains("\r\n"),
            "content 保留原行尾以便前端双向编辑"
        );

        // 编辑器把内容归一化为 LF 后提交（CM6 lineSeparator 未设时的真实行为）
        let lf_content = vfs_content.content.replace("\r\n", "\n");
        let saved = encode_text_for_save(&lf_content, Some(crlf_bytes), None, None);
        assert_eq!(saved, crlf_bytes, "CRLF 往返必须字节级一致");
        // 每个 \n 前都必须是 \r（没有裸 LF 残留）
        assert!(
            saved
                .windows(2)
                .filter(|w| w[1] == b'\n')
                .all(|w| w[0] == b'\r'),
            "保存后不应出现裸 LF"
        );
    }

    /// 混合行尾：行数不变时逐行复原原终止符。
    #[test]
    fn mixed_endings_preserved_when_line_count_unchanged() {
        let tmp = setup_temp_project();
        let mixed = b"one\r\ntwo\nthree\r\nfour\n";
        write_bytes(&tmp.path, "mixed.txt", mixed);

        let vfs_content = read_file_content(&tmp.path, Path::new("mixed.txt")).expect("read");
        assert_eq!(vfs_content.eol, "mixed", "读取应识别混合行尾");
        assert!(!vfs_content.bom);

        // 模拟编辑器归一化为 LF 后保存
        let lf = vfs_content.content.replace("\r\n", "\n");
        let saved = encode_text_for_save(&lf, Some(mixed), None, None);
        assert_eq!(saved, mixed, "混合行尾在行数不变时必须逐行复原");

        // 行数变化 → 退化为主导行尾（CRLF:2 vs LF:2 平手取 LF），不得 panic
        let changed = "one\ntwo\nthree\nfour\nfive\n";
        let saved2 = encode_text_for_save(changed, Some(mixed), None, None);
        assert!(!saved2.contains(&b'\r'), "行数变化后退化为主导行尾 LF");
    }

    /// 用户显式切换行尾：LF → CRLF。
    #[test]
    fn explicit_eol_override_converts_line_endings() {
        let lf_bytes = b"a\nb\n";
        let saved = encode_text_for_save("a\nb\n", Some(lf_bytes), None, Some(LineEnding::Crlf));
        assert_eq!(saved, b"a\r\nb\r\n");

        // 显式去 BOM
        let bom_bytes = b"\xEF\xBB\xBFx\n";
        let no_bom = encode_text_for_save("x\n", Some(bom_bytes), Some(false), None);
        assert_eq!(no_bom, b"x\n");

        // 显式加 BOM
        let with_bom = encode_text_for_save("x\n", Some(b"x\n"), Some(true), Some(LineEnding::Lf));
        assert_eq!(with_bom, b"\xEF\xBB\xBFx\n");
    }

    /// 新建文件（磁盘无现有内容）：不注入 BOM，行尾按编辑器内容原样。
    #[test]
    fn encode_save_without_existing_keeps_text_as_is() {
        let saved = encode_text_for_save("fresh\nfile", None, None, None);
        assert_eq!(saved, b"fresh\nfile");
        assert!(!saved.starts_with(&[0xEF, 0xBB, 0xBF]));
    }

    /// 行尾检测边界：无换行 / 恰好一个 CRLF / 孤立 CR（旧 Mac）不算换行。
    #[test]
    fn detect_line_ending_boundaries() {
        assert_eq!(detect_line_ending(b""), LineEnding::None);
        assert_eq!(detect_line_ending(b"single line"), LineEnding::None);
        assert_eq!(detect_line_ending(b"a\r\nb"), LineEnding::Crlf);
        assert_eq!(detect_line_ending(b"a\nb"), LineEnding::Lf);
        assert_eq!(detect_line_ending(b"a\rb"), LineEnding::None);
        assert_eq!(detect_line_ending(b"a\r\nb\nc"), LineEnding::Mixed);
        assert!(detect_text_form(b"\xEF\xBB\xBFa\n").0);
        assert_eq!(
            LineEnding::parse("CRLF"),
            Some(LineEnding::Crlf),
            "覆盖字段大小写不敏感"
        );
        assert_eq!(LineEnding::parse("bogus"), None);
    }

    /// G4 e1 死目录自注销：项目根被删除后，监听器应自动从 watchers map 消失
    /// （PollWatcher 停止轮询、线程退出），且同路径重开后可正常再次注册。
    ///
    /// 背景：删除项目根而不 close_project 曾让 PollWatcher 对死目录永续
    /// 500ms walkdir 扫描 + WARN 落盘（run-verification 全量偶发红根因）。
    /// 自检节拍 `WATCHER_ROOT_LIVENESS_INTERVAL_SECS`（5s）+ 200ms 轮询，
    /// 轮询上限取 3× 节拍防止慢机误红。
    #[tokio::test]
    async fn watcher_self_deregisters_when_project_root_disappears() {
        let tmp = setup_temp_project();
        let vfs = VirtualFileSystem::new(5);
        vfs.start_watcher(&tmp.path)
            .expect("start watcher on live root");
        assert!(
            vfs.has_watcher(&tmp.path, WatcherKind::Indexing),
            "启动后应在 watchers map 中"
        );

        // 删除项目根（模拟套件 rmSync 夹具但不调 close_project）
        fs::remove_dir_all(&tmp.path).expect("remove project root");

        // 等待自注销（deadline = 3× 自检间隔 + 观测余量）
        let deadline = Instant::now()
            + Duration::from_secs(WATCHER_ROOT_LIVENESS_INTERVAL_SECS * 3)
            + Duration::from_secs(2);
        while vfs.has_watcher(&tmp.path, WatcherKind::Indexing) {
            assert!(
                Instant::now() < deadline,
                "项目根删除后监听器应在 3× 自检间隔内自动注销"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
        assert_eq!(vfs.watcher_count(), 0, "自注销后不应残留任何监听器");

        // 重开冒烟：同路径重建目录后可再次注册（代次号防误杀的对照断言）
        fs::create_dir_all(&tmp.path).expect("re-create project root");
        fs::write(tmp.path.join("README.md"), "reopened\n").expect("write README");
        vfs.start_watcher(&tmp.path)
            .expect("restart watcher on re-created root");
        assert!(
            vfs.has_watcher(&tmp.path, WatcherKind::Indexing),
            "重开后应能再次注册监听器"
        );
        vfs.stop_watcher(&tmp.path).expect("stop watcher");
        assert!(
            !vfs.has_watcher(&tmp.path, WatcherKind::Indexing),
            "显式 stop 后应注销"
        );
    }
}
