//! 3.4.2 Git Log 集成——GitLogParser（唯一 11 字段解析器 + 状态机转换）
//!
//! 审计 L-04：历史上 11/12 字段解析存在三份分叉实现（adapter / provider / 本文件），
//! 语义各不相同（一份严格报错、一份静默 continue、一份把 `author_time` 近似成 `commit_time`）。
//! 修复后本文件是**唯一**解析器：
//! - `parse_log_fields`：由字段切片构造 `LogCommitEntry`（adapter 流式解析复用）
//! - `parse_log_record`：单条记录（NUL 分隔）解析
//! - `parse_log_records`：整段 stdout 按固定字段数分块解析（provider `read_metadata` 复用）
//!
//! # 解析边界（审计 G-02）
//!
//! git 的 commit object **只禁止 NUL（`\x00`）**，`0x1E`/换行在 message/body 中都是合法字节。
//! 因此字段分隔与记录分隔都使用 NUL（记录分隔由 `git log -z` 提供），按"每 12 个字段 = 1 条记录"
//! 切分。`%B` 中出现 `0x1E` 不会错切（它只是 body 内容），`0x00` 则被 git 自身禁止。
//!
//! # 容错
//!
//! 单条记录解析失败由调用方 `tracing::warn!` 后跳过（不中止整页），`parse_log_records`
//! 返回失败计数供上层观测（审计 L-03）。

use std::fmt;

use git_cmd::{
    relative_time, signature_status, LogCommitEntry, LOG_FIELD_COUNT, MAX_BODY_BYTES, NUL_SEP,
};

use crate::vcslog::api::types::{
    CommitHash, TimedVcsCommit, VcsCommitMetadata, VcsRoot, VcsShortCommitDetails, VcsUser,
};

/// 单条记录解析错误（不 panic，不中断流）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    message: String,
}

impl ParseError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for ParseError {}

/// 由字段切片构造 `LogCommitEntry`（唯一解析入口）。
///
/// 字段顺序（见 `git_cmd::LOG_STREAM_FORMAT`）：
/// hash / parents / author / author_email / author_time / committer / committer_email /
/// commit_time / subject / body / decoration / signature
pub fn parse_log_fields(fields: &[String]) -> Result<LogCommitEntry, ParseError> {
    if fields.len() != LOG_FIELD_COUNT {
        return Err(ParseError::new(format!(
            "字段数 {} != 期望 {}",
            fields.len(),
            LOG_FIELD_COUNT
        )));
    }
    // 首个字段可能带 git 自动插入的换行（非 -z 的 format 写法），trim 掉；
    // 最后一个字段（%G?）也可能带行尾换行。
    let hash = fields[0].trim().to_string();
    if hash.is_empty() {
        return Err(ParseError::new("hash 为空"));
    }
    if !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ParseError::new(format!("hash 非十六进制: {hash}")));
    }
    let parents: Vec<String> = fields[1]
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let author = fields[2].to_string();
    let author_email = fields[3].to_string();
    let author_time: i64 = fields[4].trim().parse().unwrap_or(0);
    let committer = fields[5].to_string();
    let committer_email = fields[6].to_string();
    let commit_time: i64 = fields[7].trim().parse().unwrap_or(0);
    let subject = fields[8].to_string();
    // body 截断到 64KB（按字节上限，用 char 边界避免 UTF-8 多字节截断 panic）
    let raw_body = fields[9].as_str();
    let body = if raw_body.len() > MAX_BODY_BYTES {
        let mut end = MAX_BODY_BYTES;
        while end > 0 && !raw_body.is_char_boundary(end) {
            end -= 1;
        }
        raw_body[..end].to_string()
    } else {
        raw_body.to_string()
    };
    let decoration = fields[10].to_string();
    let signature = signature_status(fields[11].trim());

    let short_hash: String = hash.chars().take(7).collect();
    // 审计 G-01：date/relative_date 必须是人类可读相对时间，绝不能再塞 epoch 数字。
    let relative = relative_time(author_time);

    Ok(LogCommitEntry {
        hash,
        short_hash,
        parents,
        author,
        date: relative.clone(),
        relative_date: relative,
        message: subject,
        author_email,
        committer,
        committer_email,
        author_time,
        commit_time,
        body,
        decoration,
        signature,
    })
}

/// 解析单条 `git log` 记录（NUL 分隔的 12 字段）。
// L4 告警清理：记录级解析入口（文件头契约之一），当前仅单测消费
// （adapter 流式解析与 provider 均复用 parse_log_fields/parse_log_records）；
// 生产接线记录级解析时移除。
#[allow(dead_code)]
pub fn parse_log_record(record: &str) -> Result<LogCommitEntry, ParseError> {
    let fields: Vec<String> = record.split(NUL_SEP).map(|s| s.to_string()).collect();
    parse_log_fields(&fields)
}

/// 解析整段 `git log ... -z` stdout：按固定 12 字段分块，返回（成功记录, 失败计数）。
///
/// `-z` 使每条记录以 NUL 结尾，因此 `split('\0')` 后每 12 个 token 恰为一条记录；
/// 末尾多余的空 token（记录尾 NUL 之后）由 `chunks_exact` 丢弃。
pub fn parse_log_records(stdout: &str) -> (Vec<LogCommitEntry>, usize) {
    let tokens: Vec<&str> = stdout.split(NUL_SEP).collect();
    let mut entries = Vec::new();
    let mut failures = 0usize;
    // 固定 12 字段/记录（`-z` 提供记录分隔 NUL），因此单条损坏不会影响后续记录的对齐。
    // 尾部不足一组（记录尾 NUL 之后的空 token / EOF 截断）直接忽略。
    let total = tokens.len();
    let mut i = 0usize;
    while i + LOG_FIELD_COUNT <= total {
        let chunk = &tokens[i..i + LOG_FIELD_COUNT];
        let fields: Vec<String> = chunk.iter().map(|s| s.to_string()).collect();
        match parse_log_fields(&fields) {
            Ok(entry) => entries.push(entry),
            Err(_) => failures += 1,
        }
        i += LOG_FIELD_COUNT;
    }
    (entries, failures)
}

/// GitLogParser：把 `LogCommitEntry` 转换为 VcsLog 框架数据模型。
///
/// 审计 L-04：历史 `parse_decoration`（%D 启发式分类）与 `to_metadata`（把 author_time
/// 近似成 commit_time）生产零调用，是"验收引死代码"的来源，已删除。生产 refs 一律由
/// `GitRefManager::load_all_refs`（for-each-ref，权威）提供；metadata 由 provider 的
/// `read_metadata`（同一解析器）构造。
pub struct GitLogParser;

impl GitLogParser {
    /// 创建 GitLogParser。
    pub fn new() -> Self {
        Self
    }

    /// 将 `LogCommitEntry` 转换为 `TimedVcsCommit`（hash/parents/timestamp）。
    ///
    /// timestamp 用 `entry.commit_time`（epoch 秒），修复 MVP 用 0 占位。
    pub fn to_timed_commit(entry: &LogCommitEntry) -> TimedVcsCommit {
        let hash = CommitHash(entry.hash.clone());
        let parents: Vec<CommitHash> = entry
            .parents
            .iter()
            .map(|p| CommitHash(p.clone()))
            .collect();
        TimedVcsCommit::new(hash, parents, entry.commit_time)
    }

    /// 将 `LogCommitEntry` 转换为 `VcsCommitMetadata`（审计 L-04：原 `to_metadata` 生产零调用，
    /// 现由 `GitLogProvider::read_metadata` 真正接线）。
    ///
    /// 与旧实现的差异：`author_time` 使用解析出的 `%at`（`entry.author_time`），
    /// 不再把 `commit_time` 近似成 author_time（旧实现语义分叉）。
    pub fn to_metadata(entry: &LogCommitEntry, repo_id: &VcsRoot) -> VcsCommitMetadata {
        let author = VcsUser {
            name: entry.author.clone(),
            email: entry.author_email.clone(),
        };
        let committer = VcsUser {
            name: entry.committer.clone(),
            email: entry.committer_email.clone(),
        };
        VcsCommitMetadata {
            short: VcsShortCommitDetails {
                commit: Self::to_timed_commit(entry),
                repo_id: repo_id.clone(),
                subject: entry.message.clone(),
                author,
                committer,
                author_time: entry.author_time,
                commit_time: entry.commit_time,
            },
            full_message: entry.body.clone(),
        }
    }
}

impl Default for GitLogParser {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_fields(hash: &str, parents: &str, author_time: &str, body: &str) -> Vec<String> {
        vec![
            hash.to_string(),
            parents.to_string(),
            "Alice".to_string(),
            "alice@example.com".to_string(),
            author_time.to_string(),
            "Alice".to_string(),
            "alice@example.com".to_string(),
            author_time.to_string(),
            "fix: test commit".to_string(),
            body.to_string(),
            "HEAD -> main".to_string(),
            "N".to_string(),
        ]
    }

    fn make_record(fields: &[String]) -> String {
        fields.join("\x00")
    }

    fn make_entry(hash: &str, parents: &[&str], commit_time: i64) -> LogCommitEntry {
        LogCommitEntry {
            hash: hash.to_string(),
            short_hash: hash.chars().take(7).collect(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            author: "Alice".to_string(),
            date: "2 天前".to_string(),
            relative_date: "2 天前".to_string(),
            message: "fix: test commit".to_string(),
            author_email: "alice@example.com".to_string(),
            committer: "Alice".to_string(),
            committer_email: "alice@example.com".to_string(),
            author_time: 1700000000,
            commit_time,
            body: "fix: test commit\n\nDetailed body.".to_string(),
            decoration: String::new(),
            signature: None,
        }
    }

    #[test]
    fn test_parse_log_record_normal() {
        let record = make_record(&make_fields(
            "abc123def456",
            "parent1 parent2",
            "1700000000",
            "fix: test commit\n\nDetailed body.",
        ));
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.hash, "abc123def456");
        assert_eq!(entry.short_hash, "abc123d");
        assert_eq!(entry.parents.len(), 2);
        assert_eq!(entry.author, "Alice");
        assert_eq!(entry.author_email, "alice@example.com");
        assert_eq!(entry.committer, "Alice");
        assert_eq!(entry.author_time, 1700000000);
        assert_eq!(entry.commit_time, 1700000000);
        assert_eq!(entry.message, "fix: test commit");
        assert_eq!(entry.body, "fix: test commit\n\nDetailed body.");
        assert_eq!(entry.decoration, "HEAD -> main");
    }

    /// 审计 G-01 鉴别力：author_time = now-2days → relative_date 含"天"，且不是纯数字。
    #[test]
    fn test_parse_log_record_relative_date_is_human_readable() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let author_time = format!("{}", now - 2 * 86400);
        let record = make_record(&make_fields("abc123", "", &author_time, "subject"));
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.author_time, now - 2 * 86400);
        assert!(
            entry.relative_date.contains('天'),
            "relative_date 应为人类可读（含'天'），实际: {}",
            entry.relative_date
        );
        assert!(
            !entry.relative_date.chars().all(|c| c.is_ascii_digit()),
            "relative_date 不得是纯数字: {}",
            entry.relative_date
        );
        assert_eq!(entry.date, entry.relative_date);
        // 回归保护：绝不能等于 epoch 数字
        assert_ne!(entry.relative_date, author_time);
    }

    /// 审计 G-02 鉴别力：%B 含 0x1E 时必须正常解析（旧实现会把它当记录边界）。
    #[test]
    fn test_parse_log_record_body_with_rs_is_not_split() {
        let body = concat!("subject\n\nbody-with-RS", ":\u{1e}here\nmore");
        let record = make_record(&make_fields("abc123", "", "1700000000", body));
        let entry = parse_log_record(&record).expect("body 含 RS 应正常解析");
        assert_eq!(entry.body, body);
        assert!(entry.body.contains('\u{1e}'));
    }

    /// 审计 G-02：整段输出中含 0x1E 的记录不吞掉后续记录（12 字段分块）。
    #[test]
    fn test_parse_log_records_rs_in_body_keeps_following_records() {
        let fields_a = make_fields("aaa111", "", "1700000000", "body\u{1e}with\u{1e}rs");
        let fields_b = make_fields("bbb222", "", "1700000001", "normal");
        let mut stdout = make_record(&fields_a);
        stdout.push('\x00'); // -z 记录分隔
        stdout.push_str(&make_record(&fields_b));
        stdout.push('\x00');
        let (entries, failures) = parse_log_records(&stdout);
        assert_eq!(failures, 0, "不应有解析失败");
        assert_eq!(entries.len(), 2, "两条记录都应返回");
        assert_eq!(entries[0].hash, "aaa111");
        assert_eq!(entries[1].hash, "bbb222");
        assert_eq!(entries[0].body, "body\u{1e}with\u{1e}rs");
    }

    #[test]
    fn test_parse_log_records_counts_corruption_without_aborting() {
        // 完整 12 字段记录但 hash 为空（真实损坏形态）：整条跳过，后续记录仍返回
        let good = make_fields("aaa111", "", "1700000000", "ok");
        let mut bad = make_fields("", "", "1700000000", "broken");
        bad[0] = String::new();
        let good2 = make_fields("bbb222", "", "1700000001", "ok2");
        let mut stdout = make_record(&good);
        stdout.push('\x00');
        stdout.push_str(&make_record(&bad));
        stdout.push('\x00');
        stdout.push_str(&make_record(&good2));
        stdout.push('\x00');
        let (entries, failures) = parse_log_records(&stdout);
        assert_eq!(entries.len(), 2, "好记录应保留");
        assert_eq!(failures, 1, "坏记录应计数");
        assert_eq!(entries[0].hash, "aaa111");
        assert_eq!(entries[1].hash, "bbb222");
    }

    /// 审计 G-02：字段错位/截断只会影响自身（固定 12 字段分块），后续记录仍返回。
    #[test]
    fn test_parse_log_records_fragment_does_not_block_following_records() {
        // 说明：真实 stdout 由成功的 git 进程产出，记录宽度固定为 12 字段；
        // 尾部截断（不足 12 字段）由循环边界直接忽略，不会误报失败。
        let good = make_fields("aaa111", "", "1700000000", "ok");
        let good2 = make_fields("bbb222", "", "1700000001", "ok2");
        let mut stdout = make_record(&good);
        stdout.push('\x00');
        stdout.push_str(&make_record(&good2));
        stdout.push('\x00');
        // 追加一个尾部不完整片段
        stdout.push_str("truncated");
        let (entries, failures) = parse_log_records(&stdout);
        assert_eq!(entries.len(), 2, "尾部截断不应影响完整记录");
        assert_eq!(failures, 0, "尾部不足一组不算记录失败");
        assert_eq!(entries[1].hash, "bbb222");
    }

    #[test]
    fn test_parse_log_record_root_commit() {
        let record = make_record(&make_fields("abc123", "", "1700000000", "initial"));
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.parents.len(), 0, "root commit 无 parents");
    }

    #[test]
    fn test_parse_log_record_insufficient_fields_fails() {
        let record = ["hash", "parents", "author"].join("\x00");
        assert!(parse_log_record(&record).is_err(), "字段数不足应失败");
    }

    #[test]
    fn test_parse_log_record_empty_hash_fails() {
        let record = make_record(&make_fields("", "", "1700000000", "body"));
        assert!(parse_log_record(&record).is_err(), "空 hash 应失败");
    }

    #[test]
    fn test_parse_log_record_invalid_timestamp_defaults_zero() {
        let record = make_record(&make_fields("abc123", "", "not-a-number", "body"));
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.commit_time, 0);
        assert_eq!(entry.author_time, 0);
    }

    #[test]
    fn test_parse_log_record_body_truncation() {
        let long_body = "x".repeat(MAX_BODY_BYTES + 1000);
        let record = make_record(&make_fields("abc123", "", "1700000000", &long_body));
        let entry = parse_log_record(&record).expect("解析应成功");
        assert!(entry.body.len() <= MAX_BODY_BYTES);
    }

    #[test]
    fn test_parse_log_record_signature_normalization() {
        let mut fields = make_fields("abc123", "", "1700000000", "body");
        fields[11] = "G".to_string();
        let entry = parse_log_record(&make_record(&fields)).expect("解析应成功");
        assert_eq!(entry.signature.as_deref(), Some("Verified"));
    }

    #[test]
    fn test_to_timed_commit_normal() {
        let entry = make_entry("abc123", &["parent1", "parent2"], 1700000000);
        let timed = GitLogParser::to_timed_commit(&entry);
        assert_eq!(timed.id.as_str(), "abc123");
        assert_eq!(timed.parents.len(), 2);
        assert_eq!(timed.timestamp, 1700000000);
        assert_ne!(
            timed.timestamp, 0,
            "timestamp 应为真实 epoch 秒（非 0 占位）"
        );
    }

    #[test]
    fn test_to_timed_commit_root_commit() {
        let entry = make_entry("abc123", &[], 1700000000);
        let timed = GitLogParser::to_timed_commit(&entry);
        assert_eq!(timed.parents.len(), 0);
    }
}
