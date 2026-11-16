//! Git Features Trainer — 交互式 Git 教程框架（阶段 4 · 3.5.4）。
//!
//! 对齐 Rebased `intellij.vcs.git.featuresTrainer` 模块的用户感知行为：
//! - 7 节交互式 Git 课程（QuickStart / ProjectHistory / Commit / FeatureBranchWorkflow /
//!   InteractiveRebase / ChangelistsAndShelf / Annotate）
//! - 课程准备（检查 Git 可执行文件、还原示例项目状态）
//! - 任务序列（文字说明、UI 高亮、状态触发器、测试脚本）
//! - 教学引导（Got It 气泡、进度链接）
//! - 课程进度持久化（`<config_dir>/trainer-progress.json`）
//!
//! 架构决策：
//! 1. Git 课程专用框架（不重建通用 IDE Features Trainer 扩展点）
//! 2. 任务完成检测采用 UI 事件监听 + 状态查询 API（前端轮询后端状态判断任务完成）
//! 3. UI 高亮由前端 CSS 覆盖层实现（border / overlay）
//! 4. 示例项目动态生成（git init + 提交预设文件）
//! 5. 课程文案中文优先（项目中文优先原则）
//! 6. 进度持久化到 config_dir（尊重 HEIMDALL_CONFIG_PATH 隔离）

pub mod courses;
pub mod progress;
pub mod sample_project;

use serde::{Deserialize, Serialize};

/// 课程 ID（与前端 store 中的课程定义一一对应）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "PascalCase")]
pub enum CourseId {
    QuickStart,
    ProjectHistory,
    Commit,
    FeatureBranchWorkflow,
    InteractiveRebase,
    ChangelistsAndShelf,
    Annotate,
}

impl CourseId {
    /// 所有课程 ID（按学习顺序）。
    pub fn all() -> Vec<CourseId> {
        vec![
            CourseId::QuickStart,
            CourseId::ProjectHistory,
            CourseId::Commit,
            CourseId::FeatureBranchWorkflow,
            CourseId::InteractiveRebase,
            CourseId::ChangelistsAndShelf,
            CourseId::Annotate,
        ]
    }

    /// 课程标识字符串（与前端 API 通信用）。
    pub fn as_str(&self) -> &'static str {
        match self {
            CourseId::QuickStart => "Git.QuickStart",
            CourseId::ProjectHistory => "Git.ProjectHistory",
            CourseId::Commit => "Git.Commit",
            CourseId::FeatureBranchWorkflow => "Git.FeatureBranchWorkflow",
            CourseId::InteractiveRebase => "Git.InteractiveRebase",
            CourseId::ChangelistsAndShelf => "Git.ChangelistsAndShelf",
            CourseId::Annotate => "Git.Annotate",
        }
    }

    /// 从字符串解析课程 ID。
    pub fn from_str_lossy(s: &str) -> Option<CourseId> {
        match s {
            "Git.QuickStart" => Some(CourseId::QuickStart),
            "Git.ProjectHistory" => Some(CourseId::ProjectHistory),
            "Git.Commit" => Some(CourseId::Commit),
            "Git.FeatureBranchWorkflow" => Some(CourseId::FeatureBranchWorkflow),
            "Git.InteractiveRebase" => Some(CourseId::InteractiveRebase),
            "Git.ChangelistsAndShelf" => Some(CourseId::ChangelistsAndShelf),
            "Git.Annotate" => Some(CourseId::Annotate),
            _ => None,
        }
    }

    /// 课程中文标题。
    pub fn title(&self) -> &'static str {
        match self {
            CourseId::QuickStart => "快速入门",
            CourseId::ProjectHistory => "项目历史",
            CourseId::Commit => "提交",
            CourseId::FeatureBranchWorkflow => "特性分支工作流",
            CourseId::InteractiveRebase => "交互式 Rebase",
            CourseId::ChangelistsAndShelf => "变更列表与暂存",
            CourseId::Annotate => "Git Blame 注释",
        }
    }

    /// 课程描述。
    pub fn description(&self) -> &'static str {
        match self {
            CourseId::QuickStart => "克隆项目、创建分支、提交变更并推送到远程仓库",
            CourseId::ProjectHistory => "浏览 Git Log、按分支/作者/消息过滤、查看 commit 详情",
            CourseId::Commit => "选择文件、配置提交选项、reformat code、amend 修改",
            CourseId::FeatureBranchWorkflow => {
                "检出特性分支、更新分支、rebase 交互式变基、force push"
            }
            CourseId::InteractiveRebase => "交互式 rebase 操作：reorder、fixup、squash、reword",
            CourseId::ChangelistsAndShelf => "创建变更列表、stash/unstash 暂存与恢复",
            CourseId::Annotate => "Git Blame 注释、调查文件历史、跳转到对应 commit",
        }
    }

    /// 帮助链接（指向 Git 官方文档）。
    pub fn help_link(&self) -> &'static str {
        match self {
            CourseId::QuickStart => "https://git-scm.com/docs/git-clone",
            CourseId::ProjectHistory => "https://git-scm.com/docs/git-log",
            CourseId::Commit => "https://git-scm.com/docs/git-commit",
            CourseId::FeatureBranchWorkflow => "https://git-scm.com/docs/git-checkout",
            CourseId::InteractiveRebase => "https://git-scm.com/docs/git-rebase",
            CourseId::ChangelistsAndShelf => "https://git-scm.com/docs/git-stash",
            CourseId::Annotate => "https://git-scm.com/docs/git-blame",
        }
    }

    /// 课程依赖（前置课程）。
    pub fn prerequisites(&self) -> Vec<CourseId> {
        match self {
            CourseId::QuickStart => vec![],
            CourseId::ProjectHistory => vec![CourseId::QuickStart],
            CourseId::Commit => vec![CourseId::QuickStart],
            CourseId::FeatureBranchWorkflow => vec![CourseId::Commit],
            CourseId::InteractiveRebase => vec![CourseId::FeatureBranchWorkflow],
            CourseId::ChangelistsAndShelf => vec![CourseId::Commit],
            CourseId::Annotate => vec![CourseId::ProjectHistory],
        }
    }
}

/// 任务步骤类型。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum TaskStep {
    /// 文字说明步骤（用户阅读后点击"下一步"继续）。
    Text {
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        highlight: Option<String>,
    },
    /// UI 高亮步骤（高亮指定 UI 元素并等待用户操作）。
    Highlight {
        text: String,
        target: String,
        style: HighlightStyle,
    },
    /// Got It 气泡步骤（弹出气泡提示，用户点击"知道了"继续）。
    GotIt {
        text: String,
        target: String,
        position: BalloonPosition,
    },
    /// 操作验证步骤（等待用户完成指定操作后自动继续）。
    Action {
        text: String,
        action: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    },
    /// 完成步骤（课程结束祝贺语）。
    Complete { text: String },
}

/// 高亮样式。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HighlightStyle {
    /// 边框高亮（对应 triggerAndBorderHighlight）。
    Border,
    /// 全覆盖高亮（对应 triggerAndFullHighlight）。
    Full,
}

/// 气泡位置（对应 Balloon.Position）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BalloonPosition {
    Left,
    Right,
    Top,
    Bottom,
}

/// 课程定义（返回给前端的完整课程数据）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CourseDefinition {
    pub id: String,
    pub title: String,
    pub description: String,
    pub help_link: String,
    pub prerequisites: Vec<String>,
    pub steps: Vec<TaskStep>,
    /// 示例项目分支名（用于还原示例项目状态）。
    pub sample_branch: String,
}

/// 课程进度摘要。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CourseProgressSummary {
    pub course_id: String,
    pub completed: bool,
    pub current_step: usize,
    pub total_steps: usize,
}

/// 全部课程进度。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AllProgress {
    pub courses: Vec<CourseProgressSummary>,
}
