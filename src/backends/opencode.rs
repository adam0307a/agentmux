use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, anyhow};
use serde_json::Value;
use uuid::Uuid;

use crate::backends::{
    BackendKind, PermissionMode, RunRequest, RunResult, excerpt_stderr, format_prompt,
};
use crate::config::home_dir;
use crate::process::{SpawnSpec, run_process};
use crate::resolver::resolve_cli;

const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedOpenCodeOutput {
    pub text: String,
    pub error: Option<String>,
    pub session_id: Option<String>,
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub async fn run(req: RunRequest) -> Result<RunResult> {
    let resolved = resolve_cli(req.backend.binary_candidates()).ok_or_else(|| {
        anyhow!(
            "CLI for backend '{}' not found on PATH (searched: {})",
            req.backend,
            req.backend.binary_candidates().join(", ")
        )
    })?;

    let formatted_prompt = format_prompt(req.system_prompt.as_deref(), &req.prompt);

    let mut args = vec!["run".to_string()];
    if let Some(model) = &req.model {
        args.push("-m".to_string());
        args.push(model.clone());
    }
    if let Some(cli_agent) = &req.cli_agent {
        args.push("--agent".to_string());
        args.push(cli_agent.clone());
    }
    if let Some(variant) = &req.variant {
        args.push("--variant".to_string());
        args.push(variant.clone());
    }
    if let Some(session_id) = &req.session_id {
        args.push("--session".to_string());
        args.push(session_id.clone());
    }

    args.push("--format".to_string());
    args.push("json".to_string());
    // Emit `reasoning` events so the TUI can show the model's thinking.
    args.push("--thinking".to_string());
    args.push("--auto".to_string());
    // Prompt MUST precede `-f` because yargs treats `-f` as a variadic array.
    args.push(formatted_prompt);

    for file in &req.files {
        args.push("-f".to_string());
        args.push(file.clone());
    }

    let mut env = vec![
        (
            "PWD".to_string(),
            req.cwd.to_string_lossy().into_owned(),
        ),
        (
            "OPENCODE_PERMISSION".to_string(),
            permission_json(req.permission),
        ),
    ];

    let _isolation_guard = if req.isolate_state && req.backend == BackendKind::Opencode {
        prepare_isolated_opencode_env(&mut env)?
    } else {
        None
    };

    let output = run_process(SpawnSpec {
        command: resolved,
        args,
        cwd: req.cwd,
        env,
        timeout: Duration::from_secs(req.timeout_sec),
        max_output_bytes: MAX_OUTPUT_BYTES,
        events: req.events.clone(),
        cancel: req.cancel.clone(),
    })
    .await?;

    let parsed = parse_opencode_json_output(&output.stdout);
    let stderr_excerpt = excerpt_stderr(&output.stderr);

    if output.timed_out {
        let msg = if parsed.text.is_empty() {
            format!("Timed out after {}s", req.timeout_sec)
        } else {
            format!(
                "Timed out after {}s. Partial output:\n{}",
                req.timeout_sec, parsed.text
            )
        };
        return Ok(RunResult {
            status: "timeout".to_string(),
            backend: req.backend,
            agent: req.agent_name,
            model: req.model,
            result: msg,
            session_id: parsed.session_id.or(req.session_id),
            exit_code: output.exit_code,
            execution_time_ms: output.elapsed_ms,
            stderr_excerpt,
            fallback_from: None,
            attempted_backends: Vec::new(),
            worktree: None,
        });
    }

    let succeeded = output.exit_code == Some(0) && parsed.error.is_none();
    let result_text = if let Some(err) = parsed.error {
        err
    } else if !parsed.text.is_empty() {
        parsed.text
    } else if !output.stdout.trim().is_empty() {
        output.stdout.trim().to_string()
    } else if let Some(ref err_tail) = stderr_excerpt {
        err_tail.clone()
    } else {
        format!(
            "Process exited with code {:?}",
            output.exit_code.unwrap_or(-1)
        )
    };

    Ok(RunResult {
        status: if succeeded { "success" } else { "error" }.to_string(),
        backend: req.backend,
        agent: req.agent_name,
        model: req.model,
        result: result_text,
        session_id: parsed.session_id.or(req.session_id),
        exit_code: output.exit_code,
        execution_time_ms: output.elapsed_ms,
        stderr_excerpt,
        fallback_from: None,
        attempted_backends: Vec::new(),
        worktree: None,
    })
}

fn permission_json(mode: PermissionMode) -> String {
    match mode {
        PermissionMode::ReadOnly => {
            r#"{"edit":"deny","bash":"deny","task":"deny","external_directory":"deny","question":"deny"}"#
                .to_string()
        }
        PermissionMode::SafeEdit => {
            r#"{"edit":"allow","bash":"allow","task":"deny","external_directory":"deny","question":"deny"}"#
                .to_string()
        }
        PermissionMode::Yolo => r#""allow""#.to_string(),
    }
}

fn prepare_isolated_opencode_env(env: &mut Vec<(String, String)>) -> Result<Option<TempDirGuard>> {
    let root = std::env::temp_dir().join(format!("agentmux-opencode-{}", Uuid::new_v4()));
    let data_home = root.join("data");
    let state_home = root.join("state");
    let isolated_data = data_home.join("opencode");
    let isolated_state = state_home.join("opencode");

    std::fs::create_dir_all(&isolated_data)?;
    std::fs::create_dir_all(&isolated_state)?;

    if let Some(base_data) = default_xdg_dir("XDG_DATA_HOME", ".local/share") {
        copy_if_exists(
            &base_data.join("opencode").join("auth.json"),
            &isolated_data.join("auth.json"),
        );
    }
    if let Some(base_state) = default_xdg_dir("XDG_STATE_HOME", ".local/state") {
        copy_if_exists(
            &base_state.join("opencode").join("model.json"),
            &isolated_state.join("model.json"),
        );
    }

    env.push((
        "XDG_DATA_HOME".to_string(),
        data_home.to_string_lossy().into_owned(),
    ));
    env.push((
        "XDG_STATE_HOME".to_string(),
        state_home.to_string_lossy().into_owned(),
    ));

    Ok(Some(TempDirGuard(root)))
}

fn default_xdg_dir(env_key: &str, relative_home: &str) -> Option<PathBuf> {
    if let Some(val) = std::env::var_os(env_key)
        && !val.is_empty() {
            return Some(PathBuf::from(val));
        }
    let home = home_dir()?;
    let mut path = home;
    for seg in relative_home.split('/') {
        path.push(seg);
    }
    Some(path)
}

fn copy_if_exists(src: &Path, dst: &Path) {
    if src.is_file() {
        let _ = std::fs::copy(src, dst);
    }
}

/// Parse newline-delimited JSON events emitted by `opencode run --format json` / `kilo run --format json`.
pub fn parse_opencode_json_output(stdout: &str) -> ParsedOpenCodeOutput {
    let mut parsed = ParsedOpenCodeOutput::default();
    let mut texts = Vec::new();
    let mut errors = Vec::new();

    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };

        if parsed.session_id.is_none() {
            parsed.session_id = val
                .get("sessionID")
                .or_else(|| val.get("session_id"))
                .or_else(|| val.get("part").and_then(|p| p.get("sessionID")))
                .and_then(Value::as_str)
                .map(str::to_string);
        }

        match val.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = val
                    .get("part")
                    .and_then(|p| p.get("text"))
                    .and_then(Value::as_str)
                {
                    texts.push(t.to_string());
                }
            }
            Some("error") => {
                if let Some(msg) = extract_error_message(&val) {
                    errors.push(msg);
                }
            }
            _ => {}
        }
    }

    parsed.text = texts.concat();
    if !errors.is_empty() {
        parsed.error = Some(errors.join("\n"));
    }
    parsed
}

fn extract_error_message(val: &Value) -> Option<String> {
    if let Some(err) = val.get("error") {
        if let Some(msg) = err
            .get("data")
            .and_then(|d| d.get("message"))
            .and_then(Value::as_str)
        {
            return Some(msg.to_string());
        }
        if let Some(msg) = err.get("message").and_then(Value::as_str) {
            return Some(msg.to_string());
        }
        if let Some(s) = err.as_str() {
            return Some(s.to_string());
        }
        return Some(err.to_string());
    }
    val.get("message")
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_opencode_text_and_session_id() {
        let jsonl = r#"{"type":"step_start","sessionID":"ses_123"}
{"type":"text","sessionID":"ses_123","part":{"text":"Merhaba "}}
{"type":"text","part":{"sessionID":"ses_123","text":"dünya!"}}
"#;
        let out = parse_opencode_json_output(jsonl);
        assert_eq!(out.session_id.as_deref(), Some("ses_123"));
        assert_eq!(out.text, "Merhaba dünya!");
        assert!(out.error.is_none());
    }

    #[test]
    fn parses_opencode_error_event() {
        let jsonl = r#"{"type":"error","sessionID":"ses_err","error":{"name":"APIError","data":{"message":"Invalid key"}}}"#;
        let out = parse_opencode_json_output(jsonl);
        assert_eq!(out.session_id.as_deref(), Some("ses_err"));
        assert_eq!(out.error.as_deref(), Some("Invalid key"));
    }
}
