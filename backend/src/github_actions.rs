//! GitHub Actions 文件校验（`action.yml` / `.github/workflows/*.yml`）。
//!
//! 背景：完整 JSON Schema 校验需要 `jsonschema` + schemastore 下载，会显著增加
//! 二进制体积且引入网络依赖；这里实现**内置 schema 子集**的严格结构校验：
//! - YAML 语法错误；
//! - workflow：顶层键白名单、`on`/`jobs` 必填、job 的 `runs-on`/`uses`、step 的 `uses`/`run`；
//! - action：`name`/`description`/`runs` 必填、`runs.using` 枚举、composite 必须带 steps。
//!
//! 输出与 schemastore 对齐的 `schema_url`，便于后续切换到完整 JSON Schema 校验。

use serde_yaml::Value;

/// 校验结果。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ActionsValidation {
    /// `workflow` / `action` / `unknown`
    pub kind: &'static str,
    pub valid: bool,
    pub errors: Vec<String>,
    /// 对应 schemastore schema 地址（参考信息）
    pub schema_url: Option<&'static str>,
}

/// 根据文件路径判断类型并校验内容。
pub fn validate(path: &str, content: &str) -> ActionsValidation {
    let normalized = path.replace('\\', "/");
    let file_name = normalized.rsplit('/').next().unwrap_or(normalized.as_str());
    let is_action_file = file_name == "action.yml" || file_name == "action.yaml";
    let (kind, schema_url) = if is_action_file {
        (
            "action",
            Some("https://json.schemastore.org/github-action.json"),
        )
    } else if normalized.contains(".github/workflows/")
        && (normalized.ends_with(".yml") || normalized.ends_with(".yaml"))
    {
        (
            "workflow",
            Some("https://json.schemastore.org/github-workflow.json"),
        )
    } else {
        ("unknown", None)
    };

    let value: Value = match serde_yaml::from_str(content) {
        Ok(value) => value,
        Err(err) => {
            return ActionsValidation {
                kind,
                valid: false,
                errors: vec![format!("YAML 语法错误：{err}")],
                schema_url,
            }
        }
    };
    let mut errors = Vec::new();
    match kind {
        "workflow" => validate_workflow(&value, &mut errors),
        "action" => validate_action(&value, &mut errors),
        _ => errors
            .push("该文件不在 .github/workflows/ 下，也不是 action.yml/action.yaml".to_string()),
    }
    ActionsValidation {
        kind,
        valid: errors.is_empty(),
        errors,
        schema_url,
    }
}

/// workflow 的常用键（schemas 允许的不完整子集；未列出的键按“未知键”提示）。
const WORKFLOW_KEYS: &[&str] = &[
    "name",
    "run-name",
    "on",
    "permissions",
    "env",
    "defaults",
    "concurrency",
    "jobs",
];

fn validate_workflow(value: &Value, errors: &mut Vec<String>) {
    let Some(map) = value.as_mapping() else {
        errors.push("workflow 顶层必须是映射（key: value）".to_string());
        return;
    };
    for key in map.keys() {
        let Some(name) = key.as_str() else {
            errors.push("workflow 顶层存在非字符串键".to_string());
            continue;
        };
        if !WORKFLOW_KEYS.contains(&name) {
            errors.push(format!(
                "workflow 顶层存在未知键 `{name}`（参考 github-workflow schema）"
            ));
        }
    }
    if !map.contains_key(Value::String("on".to_string())) {
        errors.push("workflow 缺少必填键 `on`".to_string());
    }
    let Some(jobs) = map.get(Value::String("jobs".to_string())) else {
        errors.push("workflow 缺少必填键 `jobs`".to_string());
        return;
    };
    let Some(jobs) = jobs.as_mapping() else {
        errors.push("`jobs` 必须是映射".to_string());
        return;
    };
    if jobs.is_empty() {
        errors.push("`jobs` 不能为空".to_string());
    }
    for (job_id, job) in jobs {
        let job_name = job_id.as_str().unwrap_or("<非字符串>");
        let Some(job_map) = job.as_mapping() else {
            errors.push(format!("job `{job_name}` 必须是映射"));
            continue;
        };
        let has_runs_on = job_map.contains_key(Value::String("runs-on".to_string()));
        let has_uses = job_map.contains_key(Value::String("uses".to_string()));
        if !has_runs_on && !has_uses {
            errors.push(format!(
                "job `{job_name}` 缺少 `runs-on`（或可复用的 `uses`）"
            ));
        }
        if let Some(steps) = job_map.get(Value::String("steps".to_string())) {
            validate_steps(job_name, steps, errors);
        } else if !has_uses {
            errors.push(format!("job `{job_name}` 缺少 `steps`"));
        }
    }
}

fn validate_steps(job_name: &str, steps: &Value, errors: &mut Vec<String>) {
    let Some(steps) = steps.as_sequence() else {
        errors.push(format!("job `{job_name}` 的 `steps` 必须是数组"));
        return;
    };
    if steps.is_empty() {
        errors.push(format!("job `{job_name}` 的 `steps` 不能为空"));
    }
    for (index, step) in steps.iter().enumerate() {
        let Some(step_map) = step.as_mapping() else {
            errors.push(format!("job `{job_name}` 的第 {index} 个 step 必须是映射"));
            continue;
        };
        let has_uses = step_map.contains_key(Value::String("uses".to_string()));
        let has_run = step_map.contains_key(Value::String("run".to_string()));
        if !has_uses && !has_run {
            errors.push(format!(
                "job `{job_name}` 的第 {index} 个 step 必须包含 `uses` 或 `run`"
            ));
        }
        if has_uses && has_run {
            errors.push(format!(
                "job `{job_name}` 的第 {index} 个 step 不能同时包含 `uses` 与 `run`"
            ));
        }
    }
}

fn validate_action(value: &Value, errors: &mut Vec<String>) {
    let Some(map) = value.as_mapping() else {
        errors.push("action 顶层必须是映射（key: value）".to_string());
        return;
    };
    for required in ["name", "description", "runs"] {
        if !map.contains_key(Value::String(required.to_string())) {
            errors.push(format!("action 缺少必填键 `{required}`"));
        }
    }
    let Some(runs) = map.get(Value::String("runs".to_string())) else {
        return;
    };
    let Some(runs_map) = runs.as_mapping() else {
        errors.push("`runs` 必须是映射".to_string());
        return;
    };
    let using = runs_map
        .get(Value::String("using".to_string()))
        .and_then(Value::as_str);
    match using {
        Some("composite") => {
            if !runs_map.contains_key(Value::String("steps".to_string())) {
                errors.push("composite action 必须提供 `runs.steps`".to_string());
            } else if let Some(steps) = runs_map.get(Value::String("steps".to_string())) {
                validate_steps("composite", steps, errors);
            }
        }
        Some("node20") | Some("node16") | Some("node12") | Some("docker") => {}
        Some(other) => errors.push(format!(
            "`runs.using` 取值 `{other}` 不受支持（node12/node16/node20/docker/composite）"
        )),
        None => errors.push("`runs.using` 缺失".to_string()),
    }
    if matches!(using, Some("node20") | Some("node16") | Some("node12"))
        && !runs_map.contains_key(Value::String("main".to_string()))
    {
        errors.push("JavaScript action 必须提供 `runs.main`".to_string());
    }
    if using == Some("docker") && !runs_map.contains_key(Value::String("image".to_string())) {
        errors.push("Docker action 必须提供 `runs.image`".to_string());
    }
}

/// 从仓库相对路径判断是否属于 Actions 文件（编辑器/面板提示用）。
pub fn is_actions_file(path: &str) -> bool {
    let normalized = path.replace('\\', "/");
    let file_name = normalized.rsplit('/').next().unwrap_or(normalized.as_str());
    file_name == "action.yml"
        || file_name == "action.yaml"
        || (normalized.contains(".github/workflows/")
            && (normalized.ends_with(".yml") || normalized.ends_with(".yaml")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_workflow_passes() {
        // 注：YAML 夹具用原始字符串真实换行书写——转义写法里「冒号+反斜杠 n+缩进」
        // 的序列会被 githooks 泄漏黑名单的「盘符冒号反斜杠」正则误判为本地盘符路径。
        let yaml = r"name: CI
on: [push]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - run: cargo test
";
        let result = validate(".github/workflows/ci.yml", yaml);
        assert!(result.valid, "{:?}", result.errors);
        assert_eq!(result.kind, "workflow");
        assert!(result.schema_url.unwrap().contains("github-workflow"));
    }

    #[test]
    fn workflow_missing_jobs_fails() {
        let result = validate(".github/workflows/ci.yml", "name: CI\non: push\n");
        assert!(!result.valid);
        assert!(result.errors.iter().any(|error| error.contains("jobs")));
    }

    #[test]
    fn workflow_unknown_key_and_bad_step_fail() {
        let yaml = r"on: push
bogus: 1
jobs:
  b:
    runs-on: ubuntu-latest
    steps:
      - name: nope
";
        let result = validate(".github/workflows/ci.yml", yaml);
        assert!(!result.valid);
        assert!(result.errors.iter().any(|error| error.contains("未知键")));
        assert!(result
            .errors
            .iter()
            .any(|error| error.contains("uses") && error.contains("run")));
    }

    #[test]
    fn yaml_syntax_error_is_reported() {
        let result = validate(".github/workflows/ci.yml", "on: [push\n");
        assert!(!result.valid);
        assert!(result.errors[0].contains("YAML 语法错误"));
    }

    #[test]
    fn composite_action_requires_steps() {
        let yaml = r"name: a
description: d
runs:
  using: composite
";
        let result = validate("action.yml", yaml);
        assert!(!result.valid);
        assert!(result
            .errors
            .iter()
            .any(|error| error.contains("composite")));
    }

    #[test]
    fn javascript_action_requires_main() {
        let yaml = r"name: a
description: d
runs:
  using: node20
";
        let result = validate("action.yml", yaml);
        assert!(!result.valid);
        assert!(result
            .errors
            .iter()
            .any(|error| error.contains("runs.main")));
    }

    #[test]
    fn unknown_file_is_reported() {
        let result = validate("README.md", "hello");
        assert!(!result.valid);
        assert_eq!(result.kind, "unknown");
        assert!(!is_actions_file("README.md"));
    }
}
