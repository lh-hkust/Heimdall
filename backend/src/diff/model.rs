//! Diff 框架数据模型（3.3.3 Diff Framework）
//!
//! 参考自 Rebased `platform/diff-api/`：
//! - `DiffContent` 抽象（FileContent / DocumentContent / EmptyContent）
//! - `ContentRevision` 版本化内容（CurrentContentRevision / ByteBackedContentRevision）
//! - `DiffRequest` / `ContentDiffRequest` / `SimpleDiffRequest` 等
//! - `DiffRequestChain` / `DiffRequestProducer` 多文件 Diff
//! - `DiffFragment` / `LineFragment` 字符级与行级差异片段
//! - `ComparisonPolicy` / `HighlightPolicy` / `MergeResult` 策略与结果

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// 比较策略（对应 Rebased `ComparisonPolicy`）。
///
/// - `Default`：原字符逐字节比较
/// - `TrimWhitespaces`：比较前 trim 行尾与行首空白
/// - `IgnoreWhitespaces`：比较时忽略所有空白字符
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComparisonPolicy {
    Default,
    TrimWhitespaces,
    IgnoreWhitespaces,
}

impl Default for ComparisonPolicy {
    fn default() -> Self {
        ComparisonPolicy::Default
    }
}

/// 高亮策略（对应 Rebased `HighlightPolicy`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HighlightPolicy {
    /// 整行背景色变化
    ByLine,
    /// 行内 word 级别标记
    ByWord,
    /// 字符级别精确标记
    ByChar,
    /// 不高亮
    DoNotHighlight,
}

impl Default for HighlightPolicy {
    fn default() -> Self {
        HighlightPolicy::ByWord
    }
}

/// 合并结果（对应 Rebased `MergeResult`，仅定义数据模型供下游 3.4.7 使用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeResult {
    Cancel,
    Left,
    Right,
    Resolved,
}

/// Diff 内容类型标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffContentType {
    File,
    Document,
    Empty,
    Directory,
}

/// Diff 内容抽象（对应 Rebased `DiffContent`）。
///
/// 持有文件内容的字节切片（`Arc<Vec<u8>>` 共享避免拷贝），
/// 通过 `content_type()` 区分 File / Document / Empty。
#[derive(Debug, Clone)]
pub enum DiffContent {
    /// 文件系统内容
    File {
        path: PathBuf,
        bytes: Arc<Vec<u8>>,
    },
    /// 文档内容（已加载到内存，含编码与 BOM 元信息）
    Document {
        bytes: Arc<Vec<u8>>,
        charset: String,
        has_bom: bool,
        highlight_file: Option<PathBuf>,
    },
    /// 缺失侧（新增文件的 before / 删除文件的 after）
    Empty,
}

impl DiffContent {
    /// 对应 Rebased `DiffContent.getContentType()`
    pub fn content_type(&self) -> DiffContentType {
        match self {
            DiffContent::File { .. } => DiffContentType::File,
            DiffContent::Document { .. } => DiffContentType::Document,
            DiffContent::Empty => DiffContentType::Empty,
        }
    }

    /// 对应 Rebased `DiffContent.getContent()`（返回字节切片）
    pub fn get_content(&self) -> &[u8] {
        match self {
            DiffContent::File { bytes, .. } => bytes,
            DiffContent::Document { bytes, .. } => bytes,
            DiffContent::Empty => &[],
        }
    }

    /// 对应 Rebased `DocumentContent.hasBom()`
    pub fn has_bom(&self) -> bool {
        matches!(self, DiffContent::Document { has_bom, .. } if *has_bom)
    }

    /// 对应 Rebased `DocumentContent.getCharset()`
    pub fn charset(&self) -> &str {
        match self {
            DiffContent::Document { charset, .. } => charset,
            _ => "utf-8",
        }
    }

    /// 对应 Rebased `FileContent.getFile()`
    pub fn get_file(&self) -> Option<&Path> {
        match self {
            DiffContent::File { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// 内容版本化抽象（对应 Rebased `ContentRevision`）。
///
/// `CurrentContentRevision` 表示当前工作区文件内容；
/// `ByteBackedContentRevision` 表示已序列化为字节的版本化内容（含完整 SHA）。
#[derive(Debug, Clone)]
pub enum ContentRevision {
    /// 当前工作区文件内容（无版本号）
    Current {
        path: PathBuf,
    },
    /// 字节级版本化内容（含完整 SHA-256）
    ByteBacked {
        path: PathBuf,
        sha: String,
        bytes: Arc<Vec<u8>>,
    },
}

impl ContentRevision {
    /// 对应 Rebased `ContentRevision.getFile()`
    pub fn get_file(&self) -> &Path {
        match self {
            ContentRevision::Current { path } => path,
            ContentRevision::ByteBacked { path, .. } => path,
        }
    }

    /// 对应 Rebased `ContentRevision.getRevisionNumber()`
    pub fn get_revision_number(&self) -> Option<&str> {
        match self {
            ContentRevision::Current { .. } => None,
            ContentRevision::ByteBacked { sha, .. } => Some(sha),
        }
    }

    /// 对应 Rebased `ContentRevision.getContent()`
    pub fn get_content(&self) -> &[u8] {
        match self {
            ContentRevision::Current { .. } => &[],
            ContentRevision::ByteBacked { bytes, .. } => bytes,
        }
    }

    /// 对应 Rebased `ByteBackedContentRevision.getContentAsBytes()`
    pub fn get_content_as_bytes(&self) -> &[u8] {
        self.get_content()
    }
}

/// 字符级 Diff 片段（对应 Rebased `DiffFragment`）。
///
/// `start_offset1/end_offset1` 是 text1 的字符偏移；
/// `start_offset2/end_offset2` 是 text2 的字符偏移。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffFragment {
    pub start_offset1: usize,
    pub end_offset1: usize,
    pub start_offset2: usize,
    pub end_offset2: usize,
}

/// 行级 Diff 片段（对应 Rebased `LineFragment`）。
///
/// `start1/end1` 是 text1 的行号（0-based）；
/// `start2/end2` 是 text2 的行号（0-based）。
/// `inner_fragments` 是该行块内的字符级 / word 级片段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineFragment {
    pub start1: usize,
    pub end1: usize,
    pub start2: usize,
    pub end2: usize,
    pub inner_fragments: Vec<DiffFragment>,
}

/// Diff 请求类型标识（用于前端序列化区分）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffRequestKind {
    Simple,
    Error,
    Loading,
    NoDiff,
    Message,
}

/// Diff 请求抽象（对应 Rebased `DiffRequest`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiffRequest {
    /// 默认实现（2-way 或 3-way）
    Simple {
        title: String,
        /// 2 个 content 为 2-way，3 个为 3-way（合并）
        contents: Vec<DiffContentRef>,
        /// 行级 fragments（按 contents 顺序：[0]↔[1] 或 [0]↔[1]↔[2]）
        #[serde(default)]
        fragments: Vec<LineFragment>,
        /// 高亮策略
        #[serde(default)]
        highlight_policy: HighlightPolicy,
    },
    /// 错误占位（加载失败等）
    Error {
        title: String,
        error: String,
    },
    /// 加载中占位（异步加载 DiffRequestChain 时）
    Loading {
        title: String,
    },
    /// 无 Diff（两侧相同或未跟踪文件）
    NoDiff {
        title: String,
    },
    /// 消息提示（如二进制文件）
    Message {
        title: String,
        message: String,
    },
}

/// DiffContent 序列化引用（避免序列化整个字节切片，仅传路径或哈希引用）。
///
/// 实际内容字节通过 `DiffResponse.left_lines/right_lines` 传递。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffContentRef {
    pub content_type: DiffContentType,
    /// 文件路径（FileContent / CurrentContentRevision）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// 完整 SHA-256（ByteBackedContentRevision）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    /// 是否 BOM（DocumentContent）
    #[serde(default)]
    pub has_bom: bool,
    /// 字符集（DocumentContent，默认 "utf-8"）
    #[serde(default = "default_charset")]
    pub charset: String,
}

fn default_charset() -> String {
    "utf-8".to_string()
}

impl DiffRequest {
    pub fn title(&self) -> &str {
        match self {
            DiffRequest::Simple { title, .. }
            | DiffRequest::Error { title, .. }
            | DiffRequest::Loading { title }
            | DiffRequest::NoDiff { title }
            | DiffRequest::Message { title, .. } => title,
        }
    }

    pub fn kind(&self) -> DiffRequestKind {
        match self {
            DiffRequest::Simple { .. } => DiffRequestKind::Simple,
            DiffRequest::Error { .. } => DiffRequestKind::Error,
            DiffRequest::Loading { .. } => DiffRequestKind::Loading,
            DiffRequest::NoDiff { .. } => DiffRequestKind::NoDiff,
            DiffRequest::Message { .. } => DiffRequestKind::Message,
        }
    }
}

/// DiffRequestChain 多文件 Diff 请求链（对应 Rebased `DiffRequestChain`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffRequestChain {
    pub title: String,
    pub producers: Vec<DiffRequestProducerSpec>,
}

/// 运行时 DiffRequestChain（持有 producer 实例，对应 Rebased `DiffRequestChain`）。
///
/// 与声明式 `DiffRequestChain`（序列化用）并存：
/// - 声明式用于跨进程传递（`Vec<DiffRequestProducerSpec>`）
/// - 运行时用于进程内按序加载（`Vec<Box<dyn DiffRequestProducer>>`）
pub struct RuntimeDiffRequestChain {
    title: String,
    producers: Vec<Box<dyn DiffRequestProducer>>,
}

impl RuntimeDiffRequestChain {
    /// 对应 Rebased `DiffRequestChain.new(producers)`。
    pub fn new(title: impl Into<String>, producers: Vec<Box<dyn DiffRequestProducer>>) -> Self {
        Self {
            title: title.into(),
            producers,
        }
    }

    /// 对应 Rebased `DiffRequestChain.getSize()`。
    pub fn len(&self) -> usize {
        self.producers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.producers.is_empty()
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// 按序加载第 N 个 producer（对应 `producer.process()`）。
    pub fn process_at(&self, index: usize) -> Option<Result<DiffRequest, DiffProducerError>> {
        self.producers.get(index).map(|p| p.process())
    }

    /// 链级容错加载：`Err` → `DiffRequest::Error` 占位，不影响后续（spec A5）。
    pub fn process_at_or_placeholder(&self, index: usize) -> Option<DiffRequest> {
        let producer = self.producers.get(index)?;
        Some(match producer.process() {
            Ok(req) => req,
            Err(e) => DiffRequest::Error {
                title: producer.title().to_string(),
                error: e.to_string(),
            },
        })
    }
}

/// 异步 DiffRequestChain（对应 Rebased `AsyncDiffRequestChain`）。
///
/// 文件列表需异步加载时（大 commit），先返回 Loading 占位（spec A4）。
pub struct AsyncDiffRequestChain {
    title: String,
    loading: Vec<String>,
}

impl AsyncDiffRequestChain {
    pub fn new(title: impl Into<String>, pending_titles: Vec<String>) -> Self {
        Self {
            title: title.into(),
            loading: pending_titles,
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn size(&self) -> usize {
        self.loading.len()
    }

    /// 第 N 项在加载完成前返回 `DiffRequest::Loading` 占位（spec A4）。
    pub fn placeholder_at(&self, index: usize) -> Option<DiffRequest> {
        self.loading
            .get(index)
            .map(|t| DiffRequest::Loading { title: t.clone() })
    }
}

/// DiffRequestProducer 规格（声明式描述，实际加载由 `DiffManager` 执行）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffRequestProducerSpec {
    pub title: String,
    /// 关联文件路径（用于后端定位内容）
    pub path: String,
    /// 提交 SHA（可选，用于 commit vs parent 的 Diff）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    /// 父提交 SHA（可选）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_sha: Option<String>,
    /// 模式：unstaged / staged / commit / working_tree
    #[serde(default = "default_mode")]
    pub mode: String,
}

fn default_mode() -> String {
    "unstaged".to_string()
}

/// DiffRequestProducer 抽象（对应 Rebased `DiffRequestProducer`）。
///
/// 懒加载一个 `DiffRequest`。生产端实现此 trait；
/// 消费端通过 `process()` 在需要时才触发加载。
pub trait DiffRequestProducer: Send + Sync {
    /// 加载并返回 DiffRequest。
    ///
    /// 对应 Rebased `DiffRequestProducer.process()`。
    fn process(&self) -> Result<DiffRequest, DiffProducerError>;
    /// 标题（用于链浏览前显示）
    fn title(&self) -> &str;
}

/// DiffRequestProducer 错误。
#[derive(Debug, Clone)]
pub enum DiffProducerError {
    Load(String),
    TooBig { threshold: usize, actual: usize },
    PathViolation(String),
}

impl std::fmt::Display for DiffProducerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiffProducerError::Load(msg) => write!(f, "加载 DiffRequest 失败: {}", msg),
            DiffProducerError::TooBig { threshold, actual } => write!(
                f,
                "文件过大，已超过 {} 行阈值（实际 {} 行）",
                threshold, actual
            ),
            DiffProducerError::PathViolation(msg) => write!(f, "路径越界: {}", msg),
        }
    }
}

impl std::error::Error for DiffProducerError {}

/// SimpleDiffRequestProducer 默认实现（对应 Rebased `SimpleDiffRequestProducer`）。
///
/// 通过闭包包装构造逻辑；调用 `process()` 时执行闭包返回 `DiffRequest`。
pub struct SimpleDiffRequestProducer {
    title: String,
    factory: Box<dyn Fn() -> Result<DiffRequest, DiffProducerError> + Send + Sync>,
}

impl SimpleDiffRequestProducer {
    pub fn new<F>(title: impl Into<String>, factory: F) -> Self
    where
        F: Fn() -> Result<DiffRequest, DiffProducerError> + Send + Sync + 'static,
    {
        Self {
            title: title.into(),
            factory: Box::new(factory),
        }
    }
}

impl DiffRequestProducer for SimpleDiffRequestProducer {
    fn process(&self) -> Result<DiffRequest, DiffProducerError> {
        (self.factory)()
    }
    fn title(&self) -> &str {
        &self.title
    }
}

/// 行级 Diff 输出（与现有 `model::DiffLine` / `DiffResponse` 兼容）。
///
/// `kind`: ' ' context / '+' add / '-' delete
/// `left_number` / `right_number` 是 1-based 行号（None 表示该侧无此行）。
/// `inner_fragments` 是该行的字符级 / word 级片段（可选）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: char,
    pub left_number: Option<u32>,
    pub right_number: Option<u32>,
    pub text: String,
    /// 该行内的字符级 / word 级片段（HighlightPolicy = BY_WORD/BY_CHAR 时填充）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inner_fragments: Vec<DiffFragment>,
}

impl DiffLine {
    pub fn new(kind: char, text: impl Into<String>) -> Self {
        Self {
            kind,
            left_number: None,
            right_number: None,
            text: text.into(),
            inner_fragments: Vec::new(),
        }
    }
}

/// DiffResponse 与现有 `model::DiffResponse` 完全兼容（向后兼容）。
///
/// 新增字段 `inner_fragments` 通过 `skip_serializing_if = "Vec::is_empty"` 保证旧响应格式不变。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffResponse {
    pub path: String,
    pub binary: bool,
    pub left_lines: Vec<DiffLine>,
    pub right_lines: Vec<DiffLine>,
}

impl DiffResponse {
    pub fn empty(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            binary: false,
            left_lines: Vec::new(),
            right_lines: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_content_file_type() {
        let c = DiffContent::File {
            path: PathBuf::from("/tmp/a.txt"),
            bytes: Arc::new(b"hello".to_vec()),
        };
        assert_eq!(c.content_type(), DiffContentType::File);
        assert_eq!(c.get_content(), b"hello");
        assert_eq!(c.get_file(), Some(std::path::Path::new("/tmp/a.txt")));
    }

    #[test]
    fn diff_content_empty() {
        let c = DiffContent::Empty;
        assert_eq!(c.content_type(), DiffContentType::Empty);
        assert!(c.get_content().is_empty());
    }

    #[test]
    fn diff_content_document_bom() {
        let c = DiffContent::Document {
            bytes: Arc::new(vec![0xEF, 0xBB, 0xBF, b'a']),
            charset: "utf-8".to_string(),
            has_bom: true,
            highlight_file: None,
        };
        assert_eq!(c.content_type(), DiffContentType::Document);
        assert!(c.has_bom());
        assert_eq!(c.charset(), "utf-8");
    }

    #[test]
    fn content_revision_current_no_sha() {
        let r = ContentRevision::Current {
            path: PathBuf::from("/tmp/a.txt"),
        };
        assert_eq!(r.get_file(), std::path::Path::new("/tmp/a.txt"));
        assert!(r.get_revision_number().is_none());
        assert!(r.get_content().is_empty());
    }

    #[test]
    fn content_revision_byte_backed_with_sha() {
        let r = ContentRevision::ByteBacked {
            path: PathBuf::from("/tmp/a.txt"),
            sha: "abc123".to_string(),
            bytes: Arc::new(b"hello".to_vec()),
        };
        assert_eq!(r.get_revision_number(), Some("abc123"));
        assert_eq!(r.get_content_as_bytes(), b"hello");
    }

    #[test]
    fn simple_diff_request_2_way() {
        let req = DiffRequest::Simple {
            title: "test".to_string(),
            contents: vec![DiffContentRef {
                content_type: DiffContentType::File,
                path: Some("/tmp/a.txt".to_string()),
                sha: None,
                has_bom: false,
                charset: "utf-8".to_string(),
            }],
            fragments: Vec::new(),
            highlight_policy: HighlightPolicy::ByWord,
        };
        assert_eq!(req.title(), "test");
        assert_eq!(req.kind(), DiffRequestKind::Simple);
    }

    #[test]
    fn simple_diff_request_producer_lazy_load() {
        let counter = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let counter_inner = counter.clone();
        let producer = SimpleDiffRequestProducer::new("test", move || {
            counter_inner.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(DiffRequest::NoDiff {
                title: "lazy".to_string(),
            })
        });
        assert_eq!(producer.title(), "test");
        assert_eq!(counter.load(std::sync::atomic::Ordering::SeqCst), 0);
        let _ = producer.process().unwrap();
        assert_eq!(counter.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn comparison_policy_default() {
        assert_eq!(ComparisonPolicy::default(), ComparisonPolicy::Default);
    }

    #[test]
    fn highlight_policy_default_by_word() {
        assert_eq!(HighlightPolicy::default(), HighlightPolicy::ByWord);
    }

    #[test]
    fn merge_result_variants() {
        assert_ne!(MergeResult::Left, MergeResult::Right);
        assert_ne!(MergeResult::Cancel, MergeResult::Resolved);
    }

    #[test]
    fn diff_response_empty() {
        let r = DiffResponse::empty("/tmp/a.txt");
        assert_eq!(r.path, "/tmp/a.txt");
        assert!(!r.binary);
        assert!(r.left_lines.is_empty());
        assert!(r.right_lines.is_empty());
    }

    #[test]
    fn diff_request_chain_serialize() {
        let chain = DiffRequestChain {
            title: "commit abc".to_string(),
            producers: vec![DiffRequestProducerSpec {
                title: "a.txt".to_string(),
                path: "a.txt".to_string(),
                sha: Some("abc123".to_string()),
                parent_sha: None,
                mode: "unstaged".to_string(),
            }],
        };
        let json = serde_json::to_string(&chain).unwrap();
        assert!(json.contains("\"title\":\"commit abc\""));
        assert!(json.contains("\"a.txt\""));
    }

    // ---- A4/A5：运行时 chain 与 Error 占位语义（R3 独立验收补齐） ----

    fn producer(title: &'static str, ok: bool) -> Box<dyn DiffRequestProducer> {
        Box::new(SimpleDiffRequestProducer::new(title, move || {
            if ok {
                Ok(DiffRequest::NoDiff { title: title.to_string() })
            } else {
                Err(DiffProducerError::Load("boom".to_string()))
            }
        }))
    }

    #[test]
    fn runtime_chain_new_len_and_ordered_process() {
        let chain = RuntimeDiffRequestChain::new("commit", vec![producer("a", true), producer("b", true), producer("c", true)]);
        assert_eq!(chain.len(), 3);
        assert!(!chain.is_empty());
        assert_eq!(chain.title(), "commit");
        for i in 0..3 {
            let r = chain.process_at(i).expect("producer exists");
            assert!(r.is_ok(), "第 {} 个 producer 应成功", i);
        }
        assert!(chain.process_at(3).is_none());
    }

    #[test]
    fn runtime_chain_error_becomes_error_placeholder() {
        let chain = RuntimeDiffRequestChain::new("c", vec![producer("bad", false), producer("good", true)]);
        let first = chain.process_at_or_placeholder(0).unwrap();
        assert!(matches!(first, DiffRequest::Error { .. }), "Err 应转 Error 占位: {:?}", first);
        let second = chain.process_at_or_placeholder(1).unwrap();
        assert!(matches!(second, DiffRequest::NoDiff { .. }), "后续不受影响");
    }

    #[test]
    fn async_chain_returns_loading_placeholder() {
        let chain = AsyncDiffRequestChain::new("big commit", vec!["a".into(), "b".into()]);
        assert_eq!(chain.size(), 2);
        assert_eq!(chain.title(), "big commit");
        let p0 = chain.placeholder_at(0).unwrap();
        assert!(matches!(p0, DiffRequest::Loading { .. }), "应返回 Loading 占位");
        assert!(chain.placeholder_at(2).is_none());
    }
}
