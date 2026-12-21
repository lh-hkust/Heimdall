use axum::http::StatusCode;

/// Unified error type: carries a stable code and an HTTP status mapping.
///
/// Serialized as `{ "error": { "code": "...", "message": "...", "detail": "..." } }`
/// （`detail` 可选，仅在原始错误细节与用户可见摘要不同时出现）。
///
/// 契约（02-Audit M-02/M-04）：
/// - `code` 稳定枚举值，前端按码分流交互与文案；
/// - `message` 用户可见稳定中文摘要，**禁止**承载 git stderr 原文、绝对路径、凭证；
/// - `detail` 供日志/详情展开，保留排障信息（凭证仍脱敏）。
#[derive(Debug, Clone)]
pub struct AppError {
    code: &'static str,
    message: String,
    /// 显式携带的排障细节（与 `message` 分离）。未设置时由响应层从
    /// 原始 `message` 推导（见 [`AppError::response_detail`]）。
    detail: Option<String>,
    /// 结构化附加字段（3.4.12/3.4.13）：`{ "challenge": {...} }`（认证挑战）、
    /// `{ "hooks": [...] }`（hook 执行结果）。序列化时并入 `error` 对象，
    /// 不改变既有 `code/message/detail` 契约。
    extra: Option<serde_json::Value>,
    status: StatusCode,
}

// 双编译上下文说明：下方构造器/链式方法在 bin 编译中被 api.rs、github_api.rs、
// gitlab_api.rs 等大量消费；backend/tests/* 经 #[path] 仅引入部分 src 模块独立
// 编译（不含上述消费方），dead_code 会误报 never used。待 tests 与 bin 统一为
// lib target 编译后移除本 allow。
#[allow(dead_code)]
impl AppError {
    fn new(code: &'static str, message: impl Into<String>, status: StatusCode) -> Self {
        Self {
            code,
            message: message.into(),
            detail: None,
            extra: None,
            status,
        }
    }

    /// 附加结构化字段（合并进 `error` 对象）。
    pub fn with_extra(mut self, extra: serde_json::Value) -> Self {
        self.extra = Some(extra);
        self
    }

    /// 显式设置诊断 detail（响应层仍会脱敏 URL userinfo/超长截断）。
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn invalid_path(msg: impl Into<String>) -> Self {
        Self::new("INVALID_PATH", msg, StatusCode::BAD_REQUEST)
    }
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new("BAD_REQUEST", msg, StatusCode::BAD_REQUEST)
    }
    /// 文件过大——413 Payload Too Large（编辑器读取超限文件时使用，
    /// 与前端 400/413 双状态码兜底兼容）
    pub fn payload_too_large(msg: impl Into<String>) -> Self {
        Self::new("PAYLOAD_TOO_LARGE", msg, StatusCode::PAYLOAD_TOO_LARGE)
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new("NOT_FOUND", msg, StatusCode::NOT_FOUND)
    }
    /// R5 M8：错误 HTTP 方法（405），返回 JSON 而非空 body，便于前端识别。
    pub fn method_not_allowed(msg: impl Into<String>) -> Self {
        Self::new("METHOD_NOT_ALLOWED", msg, StatusCode::METHOD_NOT_ALLOWED)
    }
    pub fn not_a_git_repo(msg: impl Into<String>) -> Self {
        Self::new("NOT_A_GIT_REPO", msg, StatusCode::UNPROCESSABLE_ENTITY)
    }
    pub fn empty_repo(msg: impl Into<String>) -> Self {
        Self::new("EMPTY_REPO", msg, StatusCode::UNPROCESSABLE_ENTITY)
    }
    pub fn branch_not_found(msg: impl Into<String>) -> Self {
        Self::new("BRANCH_NOT_FOUND", msg, StatusCode::NOT_FOUND)
    }
    pub fn branch_exists(msg: impl Into<String>) -> Self {
        Self::new("BRANCH_EXISTS", msg, StatusCode::CONFLICT)
    }
    pub fn tag_exists(msg: impl Into<String>) -> Self {
        Self::new("TAG_EXISTS", msg, StatusCode::CONFLICT)
    }
    pub fn tag_invalid(msg: impl Into<String>) -> Self {
        Self::new("TAG_INVALID", msg, StatusCode::BAD_REQUEST)
    }
    pub fn index_locked(msg: impl Into<String>) -> Self {
        Self::new("INDEX_LOCKED", msg, StatusCode::CONFLICT)
    }
    pub fn merge_in_progress(msg: impl Into<String>) -> Self {
        Self::new("MERGE_IN_PROGRESS", msg, StatusCode::CONFLICT)
    }
    pub fn branch_in_use(msg: impl Into<String>) -> Self {
        Self::new("BRANCH_IN_USE", msg, StatusCode::BAD_REQUEST)
    }
    pub fn branch_unmerged(msg: impl Into<String>) -> Self {
        Self::new("BRANCH_UNMERGED", msg, StatusCode::CONFLICT)
    }
    pub fn detached_head(msg: impl Into<String>) -> Self {
        Self::new("DETACHED_HEAD", msg, StatusCode::UNPROCESSABLE_ENTITY)
    }
    pub fn workspace_dirty(msg: impl Into<String>) -> Self {
        Self::new("WORKSPACE_DIRTY", msg, StatusCode::CONFLICT)
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::new("CONFLICT", msg, StatusCode::CONFLICT)
    }
    pub fn no_remote(msg: impl Into<String>) -> Self {
        Self::new("NO_REMOTE", msg, StatusCode::NOT_FOUND)
    }
    pub fn push_rejected(msg: impl Into<String>) -> Self {
        Self::new("PUSH_REJECTED", msg, StatusCode::CONFLICT)
    }
    /// 3.4.3：提交前检查失败（无暂存/冲突未解决等），HTTP 409。
    pub fn pre_check_failed(msg: impl Into<String>) -> Self {
        Self::new("PRE_CHECK_FAILED", msg, StatusCode::CONFLICT)
    }
    /// 3.4.3：Git Hook（pre-commit/commit-msg）拒绝提交，HTTP 409。
    /// `detail` 保留 hook 的 stderr，供前端“详情”展示。
    pub fn hook_failed(msg: impl Into<String>) -> Self {
        let msg = msg.into();
        let mut err = Self::new("HOOK_FAILED", msg.clone(), StatusCode::CONFLICT);
        // Hook output is the actionable detail: keep it in `detail`, not just `message`.
        err.detail = Some(msg);
        err
    }
    pub fn git_timeout(msg: impl Into<String>) -> Self {
        Self::new("GIT_TIMEOUT", msg, StatusCode::GATEWAY_TIMEOUT)
    }
    pub fn git_error(msg: impl Into<String>) -> Self {
        Self::new("GIT_ERROR", msg, StatusCode::INTERNAL_SERVER_ERROR)
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new("INTERNAL_ERROR", msg, StatusCode::INTERNAL_SERVER_ERROR)
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::new("FORBIDDEN", msg, StatusCode::FORBIDDEN)
    }
    pub fn remote_exists(msg: impl Into<String>) -> Self {
        Self::new("REMOTE_EXISTS", msg, StatusCode::CONFLICT)
    }
    pub fn revert_merge_commit(msg: impl Into<String>) -> Self {
        Self::new("REVERT_MERGE_COMMIT", msg, StatusCode::BAD_REQUEST)
    }
    pub fn root_commit(msg: impl Into<String>) -> Self {
        Self::new("ROOT_COMMIT", msg, StatusCode::BAD_REQUEST)
    }
    pub fn cherry_pick_merge_commit(msg: impl Into<String>) -> Self {
        Self::new("CHERRY_PICK_MERGE_COMMIT", msg, StatusCode::BAD_REQUEST)
    }
    pub fn empty_commit(msg: impl Into<String>) -> Self {
        Self::new("EMPTY_COMMIT", msg, StatusCode::CONFLICT)
    }
    pub fn worktree_locked(msg: impl Into<String>) -> Self {
        Self::new("WORKTREE_LOCKED", msg, StatusCode::CONFLICT)
    }
    /// T0: 3.1.5 凭证存储——认证失败（401/凭证过期）
    pub fn authentication_failed(msg: impl Into<String>) -> Self {
        Self::new("AUTHENTICATION_FAILED", msg, StatusCode::UNAUTHORIZED)
    }

    /// 3.5.1 GitHub 集成——上游限流（429）。
    ///
    /// `retry_after_secs` 由调用方通过 `with_extra` 附加，前端可展示倒计时。
    pub fn rate_limited(msg: impl Into<String>) -> Self {
        Self::new("RATE_LIMITED", msg, StatusCode::TOO_MANY_REQUESTS)
    }

    /// 3.5.1 GitHub 集成——上游服务不可用 / 网络错误（502）。
    pub fn upstream_unavailable(msg: impl Into<String>) -> Self {
        Self::new("UPSTREAM_UNAVAILABLE", msg, StatusCode::BAD_GATEWAY)
    }

    /// 3.4.13：需要交互式认证。响应体额外携带 `challenge{kind,host,...}`，
    /// 前端写凭证后带 `auth_retry=1` 重试一次；再失败返回 `AUTHENTICATION_FAILED`。
    pub fn authentication_required(msg: impl Into<String>, challenge: serde_json::Value) -> Self {
        Self::new("AUTHENTICATION_REQUIRED", msg, StatusCode::UNAUTHORIZED)
            .with_extra(serde_json::json!({ "challenge": challenge }))
    }

    /// 3.4.12：签名已开启但未配置 `user.signingkey`（400 + 配置指引）。
    pub fn signing_not_configured(msg: impl Into<String>) -> Self {
        Self::new("SIGNING_NOT_CONFIGURED", msg, StatusCode::BAD_REQUEST)
    }

    /// 3.4.12：当前 git/签名格式不支持（如 git <2.34 的 SSH 签名）。
    pub fn signing_not_supported(msg: impl Into<String>) -> Self {
        Self::new("SIGNING_NOT_SUPPORTED", msg, StatusCode::BAD_REQUEST)
    }

    /// 3.4.12：签名失败（key 缺失/passphrase/gpg 程序错误），detail 保留原始 stderr。
    pub fn signing_failed(msg: impl Into<String>) -> Self {
        let msg = msg.into();
        let mut err = Self::new("SIGNING_FAILED", msg.clone(), StatusCode::BAD_REQUEST);
        err.detail = Some(msg);
        err
    }

    /// 3.4.12：签名超时（gpg/ssh 等待 pinentry/passphrase）。
    pub fn signing_timeout(msg: impl Into<String>) -> Self {
        Self::new("SIGNING_TIMEOUT", msg, StatusCode::GATEWAY_TIMEOUT)
    }

    /// 3.4.12：Hook 超时（60s），不残留子进程。
    pub fn hook_timeout(msg: impl Into<String>) -> Self {
        let msg = msg.into();
        let mut err = Self::new("HOOK_TIMEOUT", msg.clone(), StatusCode::CONFLICT);
        err.detail = Some(msg);
        err
    }

    /// 3.4.12：Hook 解释器缺失（python/pwsh/cmd 不存在），不得静默跳过。
    pub fn hook_interpreter_missing(msg: impl Into<String>) -> Self {
        let msg = msg.into();
        let mut err = Self::new(
            "HOOK_INTERPRETER_MISSING",
            msg.clone(),
            StatusCode::CONFLICT,
        );
        err.detail = Some(msg);
        err
    }

    /// 3.4.13：受保护分支/强制推送需要显式确认。
    pub fn confirm_required(msg: impl Into<String>) -> Self {
        Self::new("CONFIRM_REQUIRED", msg, StatusCode::CONFLICT)
    }

    /// 3.4.13：拒绝非 lease 的强制推送（只允许 --force-with-lease）。
    pub fn force_not_allowed(msg: impl Into<String>) -> Self {
        Self::new("FORCE_NOT_ALLOWED", msg, StatusCode::BAD_REQUEST)
    }

    /// git-cmd-framework：子进程被信号终止（exit_code=None）。
    /// 与 `git_error`（exit_code != 0）分离，表达 `status.code()` 返回 `None`
    /// 的场景（SIGKILL/SIGTERM/Windows TerminateProcess）。
    pub fn signal_terminated(msg: impl Into<String>) -> Self {
        Self::new("SIGNAL_TERMINATED", msg, StatusCode::INTERNAL_SERVER_ERROR)
    }

    /// git-cmd-framework：磁盘满（stderr 含 `No space left` / `disk full`）。
    pub fn disk_full(msg: impl Into<String>) -> Self {
        Self::new("DISK_FULL", msg, StatusCode::INSUFFICIENT_STORAGE)
    }

    /// git-cmd-framework：仓库损坏（stderr 含 `bad ref` / `corrupt` / `not a git repository`）。
    pub fn repo_corrupt(msg: impl Into<String>) -> Self {
        Self::new("REPO_CORRUPT", msg, StatusCode::UNPROCESSABLE_ENTITY)
    }

    /// git-cmd-framework：网络重置（stderr 含 `Connection reset` / `SSL` / `RPC failed`）。
    /// 与 `git_timeout`（超时）分离，表达网络中断但未超时的场景。
    pub fn network_reset(msg: impl Into<String>) -> Self {
        Self::new("NETWORK_RESET", msg, StatusCode::BAD_GATEWAY)
    }

    /// git-cmd-framework：文件系统权限拒绝（stderr 含 `Permission denied`）。
    /// 审视修正：文件系统权限 ≠ 认证失败（`AuthenticationFailed`），
    /// `.git/index.lock` 无写权限不应归为认证失败。
    pub fn permission_denied(msg: impl Into<String>) -> Self {
        Self::new("PERMISSION_DENIED", msg, StatusCode::FORBIDDEN)
    }

    /// 3.3.4-a VcsLog 框架——PermanentGraph 内存超限（507 Insufficient Storage）。
    /// PermanentGraph 节点数超过 PERMANENT_GRAPH_MAX_NODES 时触发，降级为最近 N 条子图。
    #[allow(dead_code)]
    pub fn vcs_log_permanent_graph_overflow(msg: impl Into<String>) -> Self {
        Self::new(
            "VCS_LOG_PERMANENT_GRAPH_OVERFLOW",
            msg,
            StatusCode::INSUFFICIENT_STORAGE,
        )
    }

    /// 3.3.4-a VcsLog 框架——ref 解析失败（404 Not Found）。
    /// resolve_reference 无法解析 ref 名称到 commit hash 时触发。
    #[allow(dead_code)]
    pub fn vcs_log_ref_resolution_failed(msg: impl Into<String>) -> Self {
        Self::new("VCS_LOG_REF_RESOLUTION_FAILED", msg, StatusCode::NOT_FOUND)
    }

    pub fn code(&self) -> &'static str {
        self.code
    }
    /// 原始 `message`（内部使用：既有控制流/测试仍依赖其原文）。
    ///
    /// **不要**直接把它放进 HTTP 响应或 UI——用户可见文案须走
    /// [`AppError::user_message`]（分类 + 脱敏）。
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn status(&self) -> StatusCode {
        self.status
    }

    /// 用户可见文案：git stderr 原文归类为稳定中文摘要，并脱敏绝对路径/URL 凭证。
    ///
    /// 02-Audit M-04：stderr 原文不得直通 UI；排障细节改走 [`AppError::response_detail`]。
    pub fn user_message(&self) -> String {
        present_user_message(&self.message)
    }

    /// 响应 `detail`：显式 detail 优先；否则当原始 message 被改写（分类/脱敏）时
    /// 返回原文（URL 凭证仍脱敏），供日志与前端“详情展开”使用。
    pub fn response_detail(&self) -> Option<String> {
        if let Some(d) = &self.detail {
            return Some(truncate_chars(&redact_userinfo(d), DETAIL_MAX_CHARS));
        }
        let presented = present_user_message(&self.message);
        if presented == self.message {
            return None;
        }
        Some(truncate_chars(
            &redact_userinfo(&self.message),
            DETAIL_MAX_CHARS,
        ))
    }

    /// 统一错误响应体（`{ "error": { code, message, detail? } }`）。
    ///
    /// 与 [`axum::response::IntoResponse`] 共用，便于单测直接断言 JSON 契约。
    pub fn to_payload(&self) -> serde_json::Value {
        let mut error = serde_json::json!({
            "code": self.code(),
            "message": self.user_message(),
        });
        if let Some(detail) = self.response_detail() {
            error["detail"] = serde_json::Value::String(detail);
        }
        // R5 U7：给用户下一步动作（前端优先展示，避免只看到裸错误码）。
        if let Some(action) = action_for_code(self.code()) {
            error["action"] = serde_json::Value::String(action.to_string());
        }
        if let Some(extra) = &self.extra {
            if let Some(obj) = extra.as_object() {
                for (k, v) in obj {
                    error[k] = v.clone();
                }
            }
        }
        serde_json::json!({ "error": error })
    }
}

/// R5 U7：稳定错误码 → 可执行的下一步动作。
fn action_for_code(code: &str) -> Option<&'static str> {
    if code.starts_with("SIGNING_") {
        return Some("检查 GPG/SSH 签名配置后重试，或取消签名再提交");
    }
    Some(match code {
        "PAYLOAD_TOO_LARGE" => "点击「仅显示变更行」查看变更，或缩小文件后重试",
        "CONFLICT" => "在变更面板解决冲突后点击继续",
        "AUTHENTICATION_REQUIRED" | "AUTHENTICATION_FAILED" => "在认证对话框输入凭据后重试",
        "HOOK_FAILED" | "HOOK_TIMEOUT" | "HOOK_INTERPRETER_MISSING" => {
            "修复 Git Hook 或勾选「跳过 Git Hooks」后重试"
        }
        "PUSH_REJECTED" => "先 Pull 或使用 force-with-lease 后重试",
        "NETWORK_RESET" | "NETWORK_ERROR" | "GIT_TIMEOUT" => "检查网络/远程地址后重试",
        "PERMISSION_DENIED" => "检查目录权限或以有权限的用户运行后重试",
        "INDEX_LOCKED" => "关闭占用 Git 的进程（或删除 index.lock）后重试",
        "DISK_FULL" => "清理磁盘空间后重试",
        "NOT_FOUND" | "BRANCH_NOT_FOUND" => "刷新列表并确认目标仍存在后重试",
        "WORKSPACE_DIRTY" => "先提交/暂存或丢弃工作区改动后重试",
        "EMPTY_COMMIT" => "选择「跳过」或补充变更后重试",
        "INVALID_PATH" | "BAD_REQUEST" => "检查输入后重试",
        "RATE_LIMITED" => "等待提示的时间后重试，或稍后再刷新",
        "UPSTREAM_UNAVAILABLE" => "检查网络或代理设置后重试，稍后也可再试",
        _ => return None,
    })
}

/// 用户可见文案上限（字符数，非字节，避免截断 UTF-8）。
const USER_MESSAGE_MAX_CHARS: usize = 300;
/// `detail` 上限——既保留排障信息，又避免响应体被超长 stderr 撑爆。
const DETAIL_MAX_CHARS: usize = 4000;

/// 原始 message → 用户可见摘要。
///
/// 规则：
/// 1. 形如 `git xxx 失败: <stderr>` 的原始 stderr 直通串 → 归类为稳定中文摘要；
/// 2. 其余文案保持原文（不改变既有中文措辞，避免破坏既有断言）；
/// 3. 统一脱敏绝对路径与 URL userinfo，并做字符边界安全的长度截断。
fn present_user_message(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return "操作失败".to_string();
    }
    // 兼容 "git 失败: fatal: ..." 这类带中文前缀的原始 stderr：先剥离前缀再分类，
    // 否则 detail 会被丢弃（audit-i18n-fix E2：pathspec 排障信息丢失）。
    let raw_for_classify = raw
        .strip_prefix("git 失败:")
        .map(str::trim_start)
        .unwrap_or(raw);
    let classified = if looks_like_raw_git_output(raw_for_classify) {
        classify_git_summary(raw_for_classify).to_string()
    } else {
        raw.to_string()
    };
    let redacted = redact_abs_paths(&redact_userinfo(&classified));
    let redacted = redacted.trim();
    if redacted.is_empty() {
        "操作失败".to_string()
    } else {
        truncate_chars(redacted, USER_MESSAGE_MAX_CHARS)
    }
}

/// 判定是否为 git 原始输出直通（而非应用层已整理的中文摘要）。
fn looks_like_raw_git_output(raw: &str) -> bool {
    // 应用层已构造的中文摘要（含 CJK）不得被英文 stderr 分类器二次改写；
    // 典型：HOOK_FAILED 的 "Git Hook rejected ... error: ..." 曾被误判为「文件不存在」。
    if raw
        .chars()
        .take(64)
        .any(|c| (0x4e00..=0x9fff).contains(&(c as u32)))
    {
        return false;
    }
    let trimmed = raw.trim_start();
    let lower = trimmed.to_lowercase();
    // 只有**以 git 标记开头**的原始 stderr 才进入二次分类；
    // 应用层摘要（"Git Hook rejected ..."、"合并冲突：..."、"git rebase 失败: ..."）保持原文。
    let starts_with_marker = lower.starts_with("fatal:")
        || lower.starts_with("error:")
        || lower.starts_with("hint:")
        || lower.starts_with("warning:")
        || lower.starts_with("remote:")
        || lower.starts_with("git:");
    if !starts_with_marker {
        return false;
    }
    true
}

/// git stderr → 稳定中文摘要（按特异性排序）。
fn classify_git_summary(raw: &str) -> &'static str {
    let lower = raw.to_lowercase();
    if lower.contains("authentication failed")
        || lower.contains("invalid username or password")
        || lower.contains("could not read username")
        || lower.contains("permission denied (publickey)")
        || lower.contains("terminal prompts disabled")
    {
        return "认证失败";
    }
    if lower.contains("not a git repository")
        || lower.contains("does not appear to be a git repository")
        || lower.contains("not a git repo")
    {
        return "不是 Git 仓库";
    }
    if lower.contains("could not read from remote repository")
        || lower.contains("connection reset")
        || lower.contains("connection refused")
        || lower.contains("failed to connect")
        || lower.contains("could not resolve host")
        || lower.contains("rpc failed")
        || lower.contains("network is unreachable")
        || lower.contains("ssl")
        || lower.contains("timed out")
        || lower.contains("timeout")
    {
        return "网络访问失败";
    }
    if lower.contains("no space left") || lower.contains("disk full") {
        return "磁盘空间不足";
    }
    if lower.contains("permission denied") {
        return "权限不足";
    }
    if lower.contains("pathspec") && lower.contains("did not match") {
        return "文件未匹配到任何路径";
    }
    if lower.contains("no such path")
        || lower.contains("no such file")
        || lower.contains("does not exist")
    {
        return "文件不存在";
    }
    if lower.contains("conflict") {
        return "操作产生冲突";
    }
    "Git 操作失败"
}

/// 脱敏 URL 中的 userinfo（`https://user:token@host/...` → `https://***@host/...`）。
fn redact_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find("://") {
        out.push_str(&rest[..idx + 3]);
        let after = &rest[idx + 3..];
        let end = after
            .find(|c: char| {
                c == '/' || c == '?' || c == '#' || c.is_whitespace() || c == '\'' || c == '"'
            })
            .unwrap_or(after.len());
        let authority = &after[..end];
        if let Some(at) = authority.rfind('@') {
            out.push_str("***@");
            out.push_str(&authority[at + 1..]);
        } else {
            out.push_str(authority);
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// 脱敏绝对路径：Windows 盘符路径 / UNC / 常见 POSIX 绝对路径 → `<path>`。
///
/// 只改“用户可见 message”的兜底；`detail` 保留路径供排障（凭证仍脱敏）。
fn redact_abs_paths(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        let boundary_before = i == 0 || is_path_boundary(chars[i - 1]);
        // Windows 盘符形态（冒号+分隔符）
        if boundary_before
            && chars[i].is_ascii_alphabetic()
            && i + 2 < chars.len()
            && chars[i + 1] == ':'
            && (chars[i + 2] == '\\' || chars[i + 2] == '/')
        {
            out.push_str("<path>");
            i = consume_path(&chars, i);
            continue;
        }
        // UNC：\\server\share
        if boundary_before && chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1] == '\\' {
            out.push_str("<path>");
            i = consume_path(&chars, i);
            continue;
        }
        // 常见 POSIX 绝对路径前缀
        if boundary_before && chars[i] == '/' {
            let tail: String = chars[i..chars.len().min(i + 12)].iter().collect();
            if [
                "/home/",
                "/Users/",
                "/root/",
                "/tmp/",
                "/var/",
                "/opt/",
                "/mnt/",
                "/private/",
            ]
            .iter()
            .any(|p| tail.starts_with(p))
            {
                out.push_str("<path>");
                i = consume_path(&chars, i);
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn is_path_boundary(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\'' | '"' | '(' | '[' | '{' | '=' | ',' | ';' | '，' | '。' | '：' | '（'
        )
}

/// 消费一个路径 token（遇到空白/引号/中文标点/右括号结束），返回下一字符下标。
fn consume_path(chars: &[char], start: usize) -> usize {
    let mut i = start;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace()
            || matches!(
                c,
                '\'' | '"' | ')' | ']' | '}' | ',' | ';' | '，' | '。' | '：' | '）' | '、'
            )
        {
            break;
        }
        i += 1;
    }
    i
}

/// 字符边界安全的截断（按 char 数，避免 UTF-8 切片 panic）。
fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, c) in s.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}

pub type AppResult<T> = Result<T, AppError>;

impl axum::response::IntoResponse for AppError {
    fn into_response(self) -> axum::response::Response {
        let status = self.status();
        // 审计 P1-4（02-Audit）/ 02-Audit M-02：错误响应记录 ERROR 级日志，
        // 含 code/status/用户可见 message/detail，便于按错误码检索追溯。
        let message = self.user_message();
        let detail = self.response_detail();
        // 审计 P1-4（02-Audit）/ 02-Audit M-02：错误响应记录 ERROR 级日志，
        // 含 code/status/用户可见 message/detail，便于按错误码检索追溯。
        // 注意：此模块被 backend/tests/* 通过 #[path] 引入独立测试 crate，
        // 不能引用 `crate::logging`（该 crate 无此模块），故直接使用 tracing。
        tracing::error!(
            code = %self.code(),
            status = status.as_u16(),
            message = %message,
            detail = detail.as_deref().unwrap_or(""),
            "请求失败"
        );
        (status, axum::Json(self.to_payload())).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_git_stderr_moves_to_detail_and_gets_stable_summary() {
        // 02-Audit 附录 A 实测样本：多行 stderr + 本地绝对路径
        let err = AppError::git_error(
            "git 失败: fatal: 'C:/Users/developer/repo' does not appear to be a git repository\n\
             fatal: Could not read from remote repository.\n\nPlease make sure you have the correct access rights",
        );
        assert_eq!(err.user_message(), "不是 Git 仓库");
        let payload = err.to_payload();
        let message = payload["error"]["message"].as_str().unwrap();
        assert_eq!(payload["error"]["code"], "GIT_ERROR");
        assert_eq!(message, "不是 Git 仓库");
        assert!(
            !message.contains("C:/Users") && !message.contains("fatal:"),
            "用户可见 message 不得含 stderr/绝对路径，实际: {message}"
        );
        let detail = payload["error"]["detail"].as_str().unwrap();
        assert!(
            detail.contains("C:/Users/developer/repo") && detail.contains("fatal:"),
            "detail 应保留 stderr 原文供排障，实际: {detail}"
        );
        // 内部 message() 保持原文（既有控制流/测试仍可读）
        assert!(err.message().contains("fatal:"));
    }

    #[test]
    fn normal_chinese_message_is_preserved_verbatim() {
        let err = AppError::branch_not_found("分支 no-such-branch 不存在");
        assert_eq!(err.user_message(), "分支 no-such-branch 不存在");
        let payload = err.to_payload();
        assert_eq!(payload["error"]["message"], "分支 no-such-branch 不存在");
        assert!(
            payload["error"].get("detail").is_none(),
            "未改写/未脱敏时不应凭空产生 detail"
        );
    }

    #[test]
    fn absolute_path_and_url_credentials_are_redacted_from_message() {
        let err = AppError::invalid_path(
            "无法访问 C:\\Users\\alice\\secret\\repo 与 https://user:token@example.com/x.git",
        );
        let message = err.user_message();
        assert!(!message.contains("C:\\Users"), "实际: {message}");
        assert!(message.contains("<path>"));
        assert!(
            !message.contains("token"),
            "凭证不得进入用户可见文案: {message}"
        );
        assert!(
            message.contains("https://***@example.com/x.git"),
            "实际: {message}"
        );
        // detail 保留路径（凭证仍脱敏）
        let detail = err.response_detail().unwrap();
        assert!(detail.contains("C:\\Users\\alice\\secret\\repo"));
        assert!(!detail.contains("token"));
    }

    #[test]
    fn unknown_stderr_falls_back_to_generic_git_summary() {
        let err = AppError::git_error("git 失败: fatal: something utterly unexpected happened");
        assert_eq!(err.user_message(), "Git 操作失败");
    }

    #[test]
    fn multiline_stderr_classification_is_order_sensitive() {
        // 网络错误优先于“not a git repository”——git 的 remote 提示常同时出现两者，
        // 此处验证先命中“不是 Git 仓库”分支（更具体、用户可行动）。
        let err = AppError::git_error(
            "git 失败: fatal: not a git repository (or any of the parent directories): .git",
        );
        assert_eq!(err.user_message(), "不是 Git 仓库");
    }
    #[test]
    fn app_summary_not_reclassified_as_git_output() {
        let msg = "Git Hook rejected the commit: error: cannot spawn .git/hooks/pre-commit: No such file or directory";
        assert_eq!(present_user_message(msg), msg);
        let err = AppError::hook_failed(msg);
        assert_eq!(err.user_message(), msg);
    }

    #[test]
    fn raw_git_stderr_is_classified() {
        assert_eq!(
            present_user_message("fatal: No such file or directory"),
            "文件不存在"
        );
        assert_eq!(
            present_user_message("fatal: Authentication failed"),
            "认证失败"
        );
    }
}
