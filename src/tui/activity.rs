//! Turn raw backend stdout/stderr lines into compact activity log entries.
//!
//! Every supported backend emits newline-delimited JSON events; showing them
//! verbatim would drown the log, so each event is reduced to one short line.

use serde_json::Value;

const MAX_LINE_CHARS: usize = 220;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    Info,
    Event,
    Text,
    Tool,
    Warn,
    Error,
}

/// Summarize one line of backend stdout. Returns `None` for blank lines.
pub fn summarize_stdout_line(line: &str) -> Option<(ActivityKind, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.starts_with('{') {
        return Some((ActivityKind::Event, truncate(trimmed)));
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(val) => Some(summarize_json(&val)),
        Err(_) => Some((ActivityKind::Event, truncate(trimmed))),
    }
}

/// Summarize one line of backend stderr.
pub fn summarize_stderr_line(line: &str) -> Option<(ActivityKind, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let kind = if lower.contains("error") || lower.contains("fatal") {
        ActivityKind::Error
    } else {
        ActivityKind::Warn
    };
    Some((kind, truncate(trimmed)))
}

fn summarize_json(val: &Value) -> (ActivityKind, String) {
    let ty = val.get("type").and_then(Value::as_str).unwrap_or("event");

    // opencode / kilo wrap payloads in `part`.
    if let Some(part) = val.get("part") {
        if let Some(text) = part.get("text").and_then(Value::as_str)
            && !text.trim().is_empty() {
                return (ActivityKind::Text, truncate(text.trim()));
            }
        if let Some(tool) = part.get("tool").and_then(Value::as_str) {
            let state = part.get("state");
            let status = state
                .and_then(|s| s.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let title = state
                .and_then(|s| s.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut line = format!("tool: {tool}");
            if !status.is_empty() {
                line.push_str(&format!(" [{status}]"));
            }
            if !title.is_empty() {
                line.push(' ');
                line.push_str(title);
            }
            return (ActivityKind::Tool, truncate(&line));
        }
    }

    match ty {
        "error" => (
            ActivityKind::Error,
            truncate(&format!("error: {}", error_message(val))),
        ),
        "step_start" => (ActivityKind::Info, "step start".to_string()),
        "step_finish" => {
            let reason = val
                .get("part")
                .and_then(|p| p.get("reason"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if reason.is_empty() {
                (ActivityKind::Info, "step finish".to_string())
            } else {
                (ActivityKind::Info, format!("step finish ({reason})"))
            }
        }
        "message" => {
            let role = val.get("role").and_then(Value::as_str).unwrap_or("");
            if role == "assistant"
                && let Some(content) = val.get("content").and_then(Value::as_str)
                    && !content.trim().is_empty() {
                        return (ActivityKind::Text, truncate(content.trim()));
                    }
            (ActivityKind::Info, format!("message ({role})"))
        }
        "assistant" => {
            let text = val
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|i| i.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            if text.trim().is_empty() {
                (ActivityKind::Event, "assistant".to_string())
            } else {
                (ActivityKind::Text, truncate(text.trim()))
            }
        }
        "result" => {
            let is_error = val.get("is_error").and_then(Value::as_bool).unwrap_or(false);
            let text = val.get("result").and_then(Value::as_str).unwrap_or("");
            let kind = if is_error {
                ActivityKind::Error
            } else {
                ActivityKind::Info
            };
            (kind, truncate(&format!("result: {text}")))
        }
        "item.completed" => summarize_codex_item(val),
        "thread.started" | "session.created" | "init" => {
            let sid = val
                .get("thread_id")
                .or_else(|| val.get("session_id"))
                .or_else(|| val.get("sessionID"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if sid.is_empty() {
                (ActivityKind::Info, ty.to_string())
            } else {
                (ActivityKind::Info, format!("{ty}: {sid}"))
            }
        }
        other => (
            ActivityKind::Event,
            truncate(&format!("{other}: {}", compact(val))),
        ),
    }
}

fn summarize_codex_item(val: &Value) -> (ActivityKind, String) {
    let item = val.get("item");
    let item_type = item
        .and_then(|i| i.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("");
    match item_type {
        "agent_message" => {
            let text = item
                .and_then(|i| i.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            (ActivityKind::Text, truncate(text.trim()))
        }
        "command_execution" => {
            let command = item
                .and_then(|i| i.get("command"))
                .and_then(Value::as_str)
                .unwrap_or("");
            (ActivityKind::Tool, truncate(&format!("tool: {command}")))
        }
        other => (
            ActivityKind::Event,
            truncate(&format!("item.completed: {other}")),
        ),
    }
}

fn error_message(val: &Value) -> String {
    if let Some(err) = val.get("error") {
        if let Some(msg) = err
            .get("data")
            .and_then(|d| d.get("message"))
            .and_then(Value::as_str)
        {
            return msg.to_string();
        }
        if let Some(msg) = err.get("message").and_then(Value::as_str) {
            return msg.to_string();
        }
        if let Some(s) = err.as_str() {
            return s.to_string();
        }
        return compact(err);
    }
    val.get("message")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| compact(val))
}

fn compact(val: &Value) -> String {
    serde_json::to_string(val).unwrap_or_default()
}

fn truncate(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= MAX_LINE_CHARS {
        return trimmed.to_string();
    }
    let kept: String = trimmed.chars().take(MAX_LINE_CHARS - 1).collect();
    format!("{kept}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarizes_opencode_events() {
        let (kind, text) =
            summarize_stdout_line(r#"{"type":"text","part":{"text":"Merhaba"}}"#).unwrap();
        assert_eq!(kind, ActivityKind::Text);
        assert_eq!(text, "Merhaba");

        let (kind, text) = summarize_stdout_line(
            r#"{"type":"tool_use","part":{"tool":"read","state":{"status":"completed","title":"src/main.rs"}}}"#,
        )
        .unwrap();
        assert_eq!(kind, ActivityKind::Tool);
        assert_eq!(text, "tool: read [completed] src/main.rs");

        let (kind, text) = summarize_stdout_line(
            r#"{"type":"error","error":{"data":{"message":"Invalid key"}}}"#,
        )
        .unwrap();
        assert_eq!(kind, ActivityKind::Error);
        assert_eq!(text, "error: Invalid key");
    }

    #[test]
    fn summarizes_claude_gemini_and_codex_events() {
        let (kind, text) = summarize_stdout_line(
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"draft"}]}}"#,
        )
        .unwrap();
        assert_eq!(kind, ActivityKind::Text);
        assert_eq!(text, "draft");

        let (kind, text) = summarize_stdout_line(
            r#"{"type":"message","role":"assistant","content":"hello"}"#,
        )
        .unwrap();
        assert_eq!(kind, ActivityKind::Text);
        assert_eq!(text, "hello");

        let (kind, text) = summarize_stdout_line(
            r#"{"type":"item.completed","item":{"type":"agent_message","text":"done"}}"#,
        )
        .unwrap();
        assert_eq!(kind, ActivityKind::Text);
        assert_eq!(text, "done");
    }

    #[test]
    fn handles_plain_lines_and_stderr() {
        assert!(summarize_stdout_line("   ").is_none());
        let (kind, text) = summarize_stdout_line("plain output").unwrap();
        assert_eq!(kind, ActivityKind::Event);
        assert_eq!(text, "plain output");

        let (kind, _) = summarize_stderr_line("Error: model not found").unwrap();
        assert_eq!(kind, ActivityKind::Error);
        let (kind, _) = summarize_stderr_line("warning: slow").unwrap();
        assert_eq!(kind, ActivityKind::Warn);
        assert!(summarize_stderr_line("").is_none());
    }

    #[test]
    fn truncates_long_lines() {
        let long = "x".repeat(MAX_LINE_CHARS + 50);
        let (_, text) = summarize_stdout_line(&long).unwrap();
        assert_eq!(text.chars().count(), MAX_LINE_CHARS);
        assert!(text.ends_with('…'));
    }
}
