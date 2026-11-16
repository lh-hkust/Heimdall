//! 课程定义 — 7 节 Git 课程的完整任务序列。
//!
//! 对齐 Rebased `GitLearningCourse.modules()` 的 7 节课程：
//! 每节课定义一组 `TaskStep`，前端按步骤渲染文字说明、UI 高亮、气泡提示，
//! 并通过后端状态查询 API 验证操作是否完成。

use super::{BalloonPosition, CourseDefinition, CourseId, HighlightStyle, TaskStep};

/// 获取所有课程定义。
pub fn all_courses() -> Vec<CourseDefinition> {
    CourseId::all().iter().map(course_def).collect()
}

/// 获取单节课程定义。
pub fn get_course(id: &CourseId) -> CourseDefinition {
    course_def(id)
}

fn course_def(id: &CourseId) -> CourseDefinition {
    let steps = match id {
        CourseId::QuickStart => quick_start_steps(),
        CourseId::ProjectHistory => project_history_steps(),
        CourseId::Commit => commit_steps(),
        CourseId::FeatureBranchWorkflow => feature_branch_workflow_steps(),
        CourseId::InteractiveRebase => interactive_rebase_steps(),
        CourseId::ChangelistsAndShelf => changelists_and_shelf_steps(),
        CourseId::Annotate => annotate_steps(),
    };
    CourseDefinition {
        id: id.as_str().to_string(),
        title: id.title().to_string(),
        description: id.description().to_string(),
        help_link: id.help_link().to_string(),
        prerequisites: id
            .prerequisites()
            .iter()
            .map(|p| p.as_str().to_string())
            .collect(),
        steps,
        sample_branch: sample_branch_for(id),
    }
}

fn sample_branch_for(id: &CourseId) -> String {
    match id {
        CourseId::QuickStart => "main".to_string(),
        CourseId::ProjectHistory => "main".to_string(),
        CourseId::Commit => "main".to_string(),
        CourseId::FeatureBranchWorkflow => "feature".to_string(),
        CourseId::InteractiveRebase => "feature".to_string(),
        CourseId::ChangelistsAndShelf => "main".to_string(),
        CourseId::Annotate => "main".to_string(),
    }
}

// ===== Git.QuickStart =====

fn quick_start_steps() -> Vec<TaskStep> {
    vec![
        TaskStep::Text {
            text: "欢迎使用 Git 快速入门教程！本教程将引导你完成克隆项目、创建分支、提交变更和推送的全流程。点击「下一步」开始。".to_string(),
            highlight: None,
        },
        TaskStep::GotIt {
            text: "首先，让我们从克隆一个远程仓库开始。你可以使用「克隆」功能从远程仓库获取代码。".to_string(),
            target: "clone-dialog".to_string(),
            position: BalloonPosition::Right,
        },
        TaskStep::Action {
            text: "在欢迎页面或工具栏中找到「克隆仓库」按钮，点击打开克隆对话框。".to_string(),
            action: "open-clone-dialog".to_string(),
            target: Some("btn-clone".to_string()),
        },
        TaskStep::Text {
            text: "很好！现在我们已经有了远程仓库。接下来让我们创建一个新分支来进行开发。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "点击分支选择器，然后选择「新建分支」选项。".to_string(),
            target: "branch-selector".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "在弹出的对话框中输入分支名「newBranch」，然后点击确认创建并检出新分支。".to_string(),
            action: "create-branch".to_string(),
            target: Some("new-branch-input".to_string()),
        },
        TaskStep::Text {
            text: "分支创建成功！现在让我们修改一个文件。打开示例项目中的文件，将「green」改为「yellow」。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "在编辑器中修改文件内容，将颜色值从「green」改为「yellow」。".to_string(),
            action: "edit-file".to_string(),
            target: None,
        },
        TaskStep::Highlight {
            text: "修改完成后，打开提交工具窗口来暂存和提交你的变更。".to_string(),
            target: "commit-toolwindow".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "勾选修改的文件，输入提交信息「Edit eyes color of puss in boots」，然后点击提交按钮。".to_string(),
            action: "commit-changes".to_string(),
            target: Some("commit-message-input".to_string()),
        },
        TaskStep::Highlight {
            text: "提交完成！现在让我们将变更推送到远程仓库。点击推送按钮打开推送对话框。".to_string(),
            target: "push-button".to_string(),
            style: HighlightStyle::Full,
        },
        TaskStep::Action {
            text: "在推送对话框中确认推送的分支和提交，然后点击推送。".to_string(),
            action: "push-changes".to_string(),
            target: Some("push-confirm".to_string()),
        },
        TaskStep::Complete {
            text: "恭喜！你已完成 Git 快速入门教程！你已经学会了克隆、创建分支、提交和推送的基本流程。".to_string(),
        },
    ]
}

// ===== Git.ProjectHistory =====

fn project_history_steps() -> Vec<TaskStep> {
    vec![
        TaskStep::Text {
            text: "欢迎学习项目历史教程！本教程将教你如何浏览 Git Log、过滤提交记录、查看 commit 详情。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "打开 Git Log 工具窗口，你将看到项目的提交历史列表。".to_string(),
            target: "vcslog-toolwindow".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::GotIt {
            text: "提交历史以时间线方式展示，每条记录显示提交信息、作者、日期和哈希值。你可以滚动浏览所有提交。".to_string(),
            target: "vcslog-commit-list".to_string(),
            position: BalloonPosition::Right,
        },
        TaskStep::Action {
            text: "尝试点击列表中的任意一条提交记录，查看该提交的详细信息。".to_string(),
            action: "select-commit".to_string(),
            target: Some("vcslog-commit-list".to_string()),
        },
        TaskStep::Text {
            text: "很好！提交详情面板显示了该提交修改的文件列表和具体变更内容。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "现在尝试使用过滤功能，按分支、作者或消息关键词过滤提交记录。".to_string(),
            target: "vcslog-filter-bar".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "在过滤栏中输入作者名称或提交消息关键词，观察列表如何变化。".to_string(),
            action: "filter-commits".to_string(),
            target: Some("vcslog-filter-input".to_string()),
        },
        TaskStep::Text {
            text: "你还可以使用分支过滤功能，只显示特定分支上的提交。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "在分支过滤下拉中选择一个分支，查看该分支独有的提交。".to_string(),
            action: "filter-by-branch".to_string(),
            target: Some("vcslog-branch-filter".to_string()),
        },
        TaskStep::Complete {
            text: "恭喜！你已完成项目历史教程！现在你可以熟练浏览 Git 提交历史并使用过滤功能了。".to_string(),
        },
    ]
}

// ===== Git.Commit =====

fn commit_steps() -> Vec<TaskStep> {
    vec![
        TaskStep::Text {
            text: "欢迎学习提交教程！本教程将深入讲解提交工作流：选择文件、配置提交选项、reformat code 和 amend。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "首先，修改一个文件以产生变更。你可以在编辑器中修改示例文件的内容。".to_string(),
            target: "editor-area".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "在编辑器中修改文件内容（例如添加一行注释），然后保存。".to_string(),
            action: "edit-file".to_string(),
            target: None,
        },
        TaskStep::Highlight {
            text: "修改后，打开提交工具窗口，你会看到变更文件列表。".to_string(),
            target: "commit-toolwindow".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "在变更文件列表中勾选需要提交的文件。注意可以只选择部分文件进行提交。".to_string(),
            action: "select-files".to_string(),
            target: Some("change-file-list".to_string()),
        },
        TaskStep::Text {
            text: "选择文件后，在提交信息输入框中输入清晰的提交信息。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "输入提交信息「Add a comment to the file」，然后查看提交选项区域。".to_string(),
            action: "enter-commit-message".to_string(),
            target: Some("commit-message-input".to_string()),
        },
        TaskStep::GotIt {
            text: "提交选项区提供了多种选项：Amend（修改上一次提交）、Signed-off（签名）等。我们先使用普通提交。".to_string(),
            target: "commit-options".to_string(),
            position: BalloonPosition::Bottom,
        },
        TaskStep::Action {
            text: "点击提交按钮完成提交。".to_string(),
            action: "commit-changes".to_string(),
            target: Some("commit-button".to_string()),
        },
        TaskStep::Text {
            text: "提交成功！现在让我们尝试 amend 操作——修改上一次的提交信息。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "再次修改文件，然后在提交选项中勾选「Amend」选项。".to_string(),
            target: "commit-options".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "勾选 Amend 选项，修改提交信息后提交。这会将新变更合并到上一次提交中。".to_string(),
            action: "amend-commit".to_string(),
            target: Some("amend-checkbox".to_string()),
        },
        TaskStep::Complete {
            text: "恭喜！你已完成提交教程！你学会了选择文件、配置提交选项和 amend 操作。".to_string(),
        },
    ]
}

// ===== Git.FeatureBranchWorkflow =====

fn feature_branch_workflow_steps() -> Vec<TaskStep> {
    vec![
        TaskStep::Text {
            text: "欢迎学习特性分支工作流教程！本教程将教你检出特性分支、更新分支、rebase 和 force push。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "首先，从主分支创建一个特性分支。点击分支选择器。".to_string(),
            target: "branch-selector".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "从 main 分支创建新分支「feature/my-feature」并检出。".to_string(),
            action: "create-branch".to_string(),
            target: Some("new-branch-input".to_string()),
        },
        TaskStep::Text {
            text: "特性分支已创建并检出！在特性分支上做一些修改并提交。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "修改文件并提交变更到特性分支。".to_string(),
            action: "commit-changes".to_string(),
            target: None,
        },
        TaskStep::Text {
            text: "现在，main 分支可能已经有了新的提交。我们需要将特性分支 rebase 到最新的 main 上。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "先切回 main 分支并拉取最新代码。点击分支选择器切换到 main。".to_string(),
            target: "branch-selector".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "切回 main 分支，然后拉取远程更新。".to_string(),
            action: "checkout-and-pull".to_string(),
            target: None,
        },
        TaskStep::Text {
            text: "main 分支已更新。现在切回特性分支并进行 rebase。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "切回特性分支，然后使用 rebase 将特性分支变基到 main 上。".to_string(),
            action: "rebase-onto-main".to_string(),
            target: None,
        },
        TaskStep::Text {
            text: "Rebase 完成后，由于历史已改变，需要使用 force push 更新远程分支。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "点击推送按钮，在推送对话框中选择 force push 选项。".to_string(),
            target: "push-button".to_string(),
            style: HighlightStyle::Full,
        },
        TaskStep::Action {
            text: "在推送对话框中选择「Force Push」选项并确认推送。".to_string(),
            action: "force-push".to_string(),
            target: Some("push-confirm".to_string()),
        },
        TaskStep::Complete {
            text: "恭喜！你已完成特性分支工作流教程！你学会了创建特性分支、rebase 和 force push。".to_string(),
        },
    ]
}

// ===== Git.InteractiveRebase =====

fn interactive_rebase_steps() -> Vec<TaskStep> {
    vec![
        TaskStep::Text {
            text: "欢迎学习交互式 Rebase 教程！本教程将教你 reorder（重排）、fixup、squash 和 reword 操作。".to_string(),
            highlight: None,
        },
        TaskStep::Text {
            text: "首先，确保你在特性分支上有多个提交。如果没有，请先做一些修改并提交几次。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "在特性分支上创建 2-3 个提交（修改文件并提交）。".to_string(),
            action: "create-multiple-commits".to_string(),
            target: None,
        },
        TaskStep::Highlight {
            text: "打开 Git Log，找到你需要 rebase 的提交范围。右键点击起始提交，选择「Interactive Rebase」。".to_string(),
            target: "vcslog-toolwindow".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "在 Git Log 中右键点击需要 rebase 的提交，选择交互式 rebase 操作。".to_string(),
            action: "start-interactive-rebase".to_string(),
            target: Some("vcslog-commit-list".to_string()),
        },
        TaskStep::GotIt {
            text: "交互式 rebase 编辑器显示了提交列表。每行前面的单词（pick/reword/squash/fixup/drop）决定该提交的操作。".to_string(),
            target: "rebase-editor".to_string(),
            position: BalloonPosition::Right,
        },
        TaskStep::Text {
            text: "让我们先尝试 reorder——通过拖动调整提交顺序。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "在 rebase 编辑器中拖动提交行，调整顺序后应用。".to_string(),
            action: "reorder-commits".to_string(),
            target: Some("rebase-editor".to_string()),
        },
        TaskStep::Text {
            text: "顺序已调整！现在尝试 squash——将多个提交合并为一个。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "将一个提交的 pick 改为 squash，将其合并到前一个提交中。".to_string(),
            action: "squash-commits".to_string(),
            target: Some("rebase-editor".to_string()),
        },
        TaskStep::Text {
            text: "Squash 操作会将两个提交合并，你需要为合并后的提交编写新的提交信息。".to_string(),
            highlight: None,
        },
        TaskStep::Text {
            text: "现在尝试 fixup——类似 squash 但丢弃被合并提交的提交信息。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "将一个提交的 pick 改为 fixup，将其变更合并到前一个提交但不保留提交信息。".to_string(),
            action: "fixup-commit".to_string(),
            target: Some("rebase-editor".to_string()),
        },
        TaskStep::Text {
            text: "最后尝试 reword——只修改提交信息而不改变提交内容。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "将一个提交的 pick 改为 reword，修改提交信息后应用。".to_string(),
            action: "reword-commit".to_string(),
            target: Some("rebase-editor".to_string()),
        },
        TaskStep::Complete {
            text: "恭喜！你已完成交互式 Rebase 教程！你学会了 reorder、squash、fixup 和 reword 操作。".to_string(),
        },
    ]
}

// ===== Git.ChangelistsAndShelf =====

fn changelists_and_shelf_steps() -> Vec<TaskStep> {
    vec![
        TaskStep::Text {
            text: "欢迎学习变更列表与暂存教程！本教程将教你创建变更列表（changelist）和 stash/unstash 操作。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "首先，修改两个不同的文件以产生变更。".to_string(),
            action: "edit-files".to_string(),
            target: None,
        },
        TaskStep::Highlight {
            text: "在提交工具窗口中，所有变更默认在「Default」变更列表中。你可以创建新的变更列表来分组管理。".to_string(),
            target: "commit-toolwindow".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "右键点击一个变更文件，选择「Move to Changelist → New Changelist」，输入名称创建新的变更列表。".to_string(),
            action: "create-changelist".to_string(),
            target: Some("change-file-list".to_string()),
        },
        TaskStep::GotIt {
            text: "变更列表帮助你组织变更——你可以按功能模块或优先级将变更文件分组到不同的列表中。".to_string(),
            target: "commit-toolwindow".to_string(),
            position: BalloonPosition::Right,
        },
        TaskStep::Text {
            text: "现在让我们学习 Stash 操作。Stash 可以临时保存你的变更，让你可以切换到其他分支工作。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "在提交工具窗口的工具栏中找到 Stash 按钮。".to_string(),
            target: "stash-button".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "点击 Stash 按钮，输入 stash 消息并确认，将当前变更暂存起来。".to_string(),
            action: "stash-changes".to_string(),
            target: Some("stash-button".to_string()),
        },
        TaskStep::Text {
            text: "Stash 成功！你的工作区现在干净了。你可以在其他分支上工作，之后再恢复 stash。".to_string(),
            highlight: None,
        },
        TaskStep::Text {
            text: "现在让我们恢复之前 stash 的变更。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "打开 Stash 列表，选择之前保存的 stash，点击 Unstash 恢复变更。".to_string(),
            action: "unstash-changes".to_string(),
            target: Some("stash-list".to_string()),
        },
        TaskStep::Complete {
            text: "恭喜！你已完成变更列表与暂存教程！你学会了创建变更列表和 stash/unstash 操作。".to_string(),
        },
    ]
}

// ===== Git.Annotate =====

fn annotate_steps() -> Vec<TaskStep> {
    vec![
        TaskStep::Text {
            text: "欢迎学习 Git Blame 注释教程！本教程将教你使用 Annotate 功能调查文件历史和跳转到提交。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "首先，在编辑器中打开一个有提交历史的文件。".to_string(),
            target: "editor-area".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "在项目树中打开一个示例文件，或双击编辑器中已打开的文件。".to_string(),
            action: "open-file".to_string(),
            target: None,
        },
        TaskStep::Text {
            text: "文件已打开。现在让我们启用 Annotate 功能。".to_string(),
            highlight: None,
        },
        TaskStep::Highlight {
            text: "在编辑器左侧边栏区域右键，选择「Annotate」选项。或者在编辑器工具栏中找到 Annotate 按钮。".to_string(),
            target: "editor-gutter".to_string(),
            style: HighlightStyle::Border,
        },
        TaskStep::Action {
            text: "右键点击编辑器左侧边栏，选择 Annotate 选项启用 Blame 注释。".to_string(),
            action: "enable-annotate".to_string(),
            target: Some("editor-gutter".to_string()),
        },
        TaskStep::GotIt {
            text: "Annotate 启用后，编辑器左侧边栏会显示每行代码最后修改的作者和日期。悬停可以看到更多详情。".to_string(),
            target: "editor-gutter".to_string(),
            position: BalloonPosition::Left,
        },
        TaskStep::Action {
            text: "悬停在某行的注释上，查看该行最后修改的详细信息（提交哈希、作者、日期、提交信息）。".to_string(),
            action: "hover-annotate".to_string(),
            target: Some("editor-gutter".to_string()),
        },
        TaskStep::Text {
            text: "很好！现在让我们尝试跳转到该提交。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "点击注释中的提交哈希，跳转到 Git Log 中该提交的详情。".to_string(),
            action: "jump-to-commit".to_string(),
            target: Some("editor-gutter".to_string()),
        },
        TaskStep::Text {
            text: "你还可以通过 Annotate 查看文件的历史变更——右键注释行选择「Show Diff」查看该行修改的具体变更。".to_string(),
            highlight: None,
        },
        TaskStep::Action {
            text: "右键点击某行的注释，选择 Show Diff 查看该行的修改历史。".to_string(),
            action: "show-annotate-diff".to_string(),
            target: Some("editor-gutter".to_string()),
        },
        TaskStep::Complete {
            text: "恭喜！你已完成 Git Blame 注释教程！你学会了使用 Annotate 调查文件历史和跳转到提交。".to_string(),
        },
    ]
}
