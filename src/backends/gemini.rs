use std::time::Duration;

use anyhow::{Result, anyhow};
use serde_json::Value;

use crate::backends::{
    BackendKind, PermissionMode, RunRequest, RunResult, excerpt_stderr, format_prompt_with_files,
};
use crate::process::{SpawnSpec, run_process};
use crate::resolver::resolve_cli;

const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedGeminiOutput {
    pub text: String,
    pub session_id: Option<String>,
    pub error: Option<String>,
}

pub async fn run(req: RunRequest) -> Result<RunResult> {
    let resolved = resolve_cli(BackendKind::Gemini.binary_candidates())
        .ok_or_else(|| anyhow!("CLI for backend 'gemini' not found on PATH"))?;

    let formatted_prompt =
        format_prompt_with_files(req.system_prompt.as_deref(), &req.prompt, &req.files);

    let mut args = Vec::new();
    if let Some(model) = &req.model {
        args.push("-m".to_string());
        args.push(model.clone());
    }
    args.push("--approval-mode".to_string());
    args.push(
        match req.permission {
            PermissionMode::ReadOnly => "plan",
            PermissionMode::SafeEdit => "auto_edit",
            PermissionMode::Yolo => "yolo",
        }
        .to_string(),
    );
    if let Some(session_id) = &req.session_id {
        args.push("--resume".to_string());
        args.push(session_id.clone());
    }
    args.push("--skip-trust".to_string());
    args.push("--output-format".to_string());
    args.push("stream-json".to_string());
    args.push("-p".to_string());
    args.push(formatted_prompt);

    let output = run_process(SpawnSpec {
        command: resolved,
        args,
        cwd: req.cwd,
        env: Vec::new(),
        timeout: Duration::from_secs(req.timeout_sec),
        max_output_bytes: MAX_OUTPUT_BYTES,
        events: req.events.clone(),
        cancel: req.cancel.clone(),
    })
    .await?;

    let parsed = parse_gemini_stream_json(&output.stdout);
    let stderr_excerpt = excerpt_stderr(&output.stderr);

    if output.timed_out {
        return Ok(RunResult {
            status: "timeout".to_string(),
            backend: BackendKind::Gemini,
            agent: req.agent_name,
            model: req.model,
            result: if parsed.text.is_empty() {
                format!("Timed out after {}s", req.timeout_sec)
            } else {
                format!(
                    "Timed out after {}s. Partial output:\n{}",
                    req.timeout_sec, parsed.text
                )
            },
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
        backend: BackendKind::Gemini,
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

/// Parse stream-json lines produced by `gemini --output-format stream-json`.
pub fn parse_gemini_stream_json(stdout: &str) -> ParsedGeminiOutput {
    let mut parsed = ParsedGeminiOutput::default();
    let mut chunks = Vec::new();
    let mut final_response: Option<String> = None;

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
                .get("session_id")
                .or_else(|| val.get("sessionId"))
                .and_then(Value::as_str)
                .map(str::to_string);
        }

        if let Some(resp) = val.get("response").and_then(Value::as_str) {
            final_response = Some(resp.to_string());
        }

        match val.get("type").and_then(Value::as_str) {
            Some("message") => {
                let role = val.get("role").and_then(Value::as_str).unwrap_or("");
                if role == "assistant"
                    && let Some(content) = val.get("content").and_then(Value::as_str) {
                        chunks.push(content.to_string());
                    }
            }
            Some("error") => {
                if let Some(msg) = val
                    .get("error")
                    .and_then(|e| e.get("message").or(Some(e)))
                    .and_then(Value::as_str)
                {
                    parsed.error = Some(msg.to_string());
                } else if let Some(msg) = val.get("message").and_then(Value::as_str) {
                    parsed.error = Some(msg.to_string());
                }
            }
            _ => {}
        }
    }

    parsed.text = if !chunks.is_empty() {
        chunks.concat()
    } else {
        final_response.unwrap_or_default()
    };
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gemini_assistant_messages_and_session() {
        let stream = r#"{"type":"init","session_id":"gem-42"}
{"type":"message","role":"user","content":"hi"}
{"type":"message","role":"assistant","content":"Hello "}
{"type":"message","role":"assistant","content":"world"}
{"type":"result","status":"success"}"#;
        let parsed = parse_gemini_stream_json(stream);
        assert_eq!(parsed.session_id.as_deref(), Some("gem-42"));
        assert_eq!(parsed.text, "Hello world");
        assert!(parsed.error.is_none());
    }
}
