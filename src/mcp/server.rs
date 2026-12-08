use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::backends::{
    BackendKind, PermissionMode, RunRequest, detect_all_backends, execute_backend,
};
use crate::config::{AppConfig, PipelineStepConfig};
use crate::pipeline::{PipelineRequest, execute_pipeline, parse_chain_spec, parse_step_spec};

const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// Normalized input parameters shared by MCP `run_agent` and CLI `agentmux run`.
#[derive(Debug, Clone, Deserialize)]
pub struct RunAgentArgs {
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub backend: Option<BackendKind>,
    pub prompt: String,
    pub cwd: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub cli_agent: Option<String>,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub permission: Option<PermissionMode>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub timeout_sec: Option<u64>,
    #[serde(default)]
    pub isolate_state: Option<bool>,
    #[serde(default)]
    pub fallback: Vec<BackendKind>,
    #[serde(default)]
    pub worktree: bool,
}

/// Resolve an MCP/CLI invocation against `AppConfig` and validate `cwd`.
pub fn resolve_run_request(
    cfg: &AppConfig,
    args: RunAgentArgs,
) -> std::result::Result<RunRequest, String> {
    if args.prompt.trim().is_empty() {
        return Err("Parameter 'prompt' must not be empty.".to_string());
    }

    let cwd_path = PathBuf::from(&args.cwd);
    if !cwd_path.is_dir() {
        return Err(format!(
            "Working directory does not exist or is not a directory: {}",
            args.cwd
        ));
    }

    let role = match args.agent.as_deref() {
        Some(name) => {
            let found = cfg.agents.get(name).ok_or_else(|| {
                let known: Vec<&str> = cfg.agents.keys().map(String::as_str).collect();
                if known.is_empty() {
                    format!(
                        "Agent role '{name}' not found (no agent roles configured; pass 'backend' directly or provide an agentmux.toml)."
                    )
                } else {
                    format!(
                        "Agent role '{name}' not found. Configured roles: {}",
                        known.join(", ")
                    )
                }
            })?;
            Some(found)
        }
        None => None,
    };

    let backend = match (args.backend, role) {
        (Some(b), _) => b,
        (None, Some(r)) => r.backend,
        (None, None) => {
            return Err("Either 'agent' or 'backend' must be provided.".to_string());
        }
    };

    let system_prompt = match role {
        Some(r) => cfg
            .resolve_role_prompt(r)
            .map_err(|e| format!("Failed to load role prompt: {e}"))?,
        None => None,
    };

    Ok(RunRequest {
        backend,
        agent_name: args.agent,
        system_prompt,
        prompt: args.prompt,
        cwd: cwd_path,
        model: args.model.or_else(|| role.and_then(|r| r.model.clone())),
        cli_agent: args
            .cli_agent
            .or_else(|| role.and_then(|r| r.cli_agent.clone())),
        variant: args
            .variant
            .or_else(|| role.and_then(|r| r.variant.clone())),
        permission: args
            .permission
            .or_else(|| role.and_then(|r| r.permission))
            .unwrap_or(cfg.defaults.permission),
        files: args.files,
        session_id: args.session_id,
        timeout_sec: args
            .timeout_sec
            .or_else(|| role.and_then(|r| r.timeout_sec))
            .unwrap_or(cfg.defaults.timeout_sec),
        isolate_state: args
            .isolate_state
            .or_else(|| role.and_then(|r| r.isolate_state))
            .unwrap_or(cfg.defaults.isolate_state),
        fallback: if !args.fallback.is_empty() {
            args.fallback
        } else if let Some(r) = role
            && !r.fallback.is_empty()
        {
            r.fallback.clone()
        } else {
            cfg.defaults.fallback.clone()
        },
        worktree: args.worktree,
        events: None,
        cancel: None,
    })
}

/// Run the newline-delimited JSON-RPC 2.0 MCP server over stdio.
pub async fn serve_stdio(cfg: AppConfig) -> Result<()> {
    let cfg = Arc::new(cfg);
    let stdin = tokio::io::stdin();
    let mut lines = BufReader::new(stdin).lines();

    let (tx, mut rx) = mpsc::channel::<String>(64);
    let writer_task = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(msg) = rx.recv().await {
            if stdout.write_all(msg.as_bytes()).await.is_err() {
                break;
            }
            if stdout.write_all(b"\n").await.is_err() {
                break;
            }
            if stdout.flush().await.is_err() {
                break;
            }
        }
    });

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
            let err = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": "Parse error" }
            });
            let _ = tx.send(err.to_string()).await;
            continue;
        };

        let cfg_clone = Arc::clone(&cfg);
        let tx_clone = tx.clone();
        tokio::spawn(async move {
            if let Some(resp) = handle_jsonrpc_message(&cfg_clone, req).await {
                let _ = tx_clone.send(resp.to_string()).await;
            }
        });
    }

    drop(tx);
    let _ = writer_task.await;
    Ok(())
}

/// Process one JSON-RPC message. Returns `None` for notifications (requests without `id`).
pub async fn handle_jsonrpc_message(cfg: &AppConfig, req: Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);

    // Notifications carry no `id` and must not receive a response.
    let id = match id {
        Some(v) if !v.is_null() => v,
        _ => return None,
    };

    let result = match method {
        "initialize" => Ok(handle_initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(handle_tools_list()),
        "tools/call" => Ok(handle_tools_call(cfg, &params).await),
        _ => Err((-32601, format!("Method not found: {method}"))),
    };

    Some(match result {
        Ok(res) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": res
        }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        }),
    })
}

fn handle_initialize(params: &Value) -> Value {
    let requested = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or("2024-11-05");
    let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
        requested
    } else {
        "2024-11-05"
    };

    json!({
        "protocolVersion": negotiated,
        "capabilities": {
            "tools": {}
        },
        "serverInfo": {
            "name": "agentmux",
            "version": env!("CARGO_PKG_VERSION")
        }
    })
}

fn handle_tools_list() -> Value {
    json!({
        "tools": [
            {
                "name": "list_backends",
                "description": "Detect installed external coding CLI backends (opencode, kilo, gemini, claude, codex, cline, deepseek) and show how Windows shims/binaries are resolved.",
                "inputSchema": {
                    "type": "object",
                    "properties": {}
                }
            },
            {
                "name": "list_agents",
                "description": "List configured reusable subagent roles from agentmux.toml / agents.toml along with their backends and defaults.",
                "inputSchema": {
                    "type": "object",
                    "properties": {}
                }
            },
            {
                "name": "run_agent",
                "description": "Delegate a task to an external coding CLI subagent (opencode, kilo, gemini, claude, codex, cline, or deepseek) via a configured role (`agent`) and/or explicit `backend`. Supports multi-turn continuation via `session_id`.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "agent": {
                            "type": "string",
                            "description": "Configured role name from list_agents (optional if backend is provided)."
                        },
                        "backend": {
                            "type": "string",
                            "enum": ["opencode", "kilo", "gemini", "claude", "codex", "cline", "deepseek"],
                            "description": "External CLI backend to run (required if agent is omitted, or overrides the role's backend)."
                        },
                        "prompt": {
                            "type": "string",
                            "description": "Task instructions for the external subagent."
                        },
                        "cwd": {
                            "type": "string",
                            "description": "Absolute path to the working directory."
                        },
                        "model": {
                            "type": "string",
                            "description": "Model identifier passed to the backend (e.g. opencode/big-pickle, kilo/~anthropic/claude-sonnet-latest)."
                        },
                        "cli_agent": {
                            "type": "string",
                            "description": "Backend-native agent name (for opencode/kilo --agent)."
                        },
                        "variant": {
                            "type": "string",
                            "description": "Reasoning effort variant (for opencode/kilo --variant or cline --thinking)."
                        },
                        "permission": {
                            "type": "string",
                            "enum": ["read-only", "safe-edit", "yolo"],
                            "description": "Permission mode for the run (defaults to role/global config, usually read-only)."
                        },
                        "files": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Optional file paths to attach (passed via -f on opencode/kilo)."
                        },
                        "session_id": {
                            "type": "string",
                            "description": "Optional session ID from a previous run_agent call to continue the same conversation."
                        },
                        "timeout_sec": {
                            "type": "integer",
                            "minimum": 5,
                            "description": "Optional execution timeout in seconds."
                        },
                        "isolate_state": {
                            "type": "boolean",
                            "description": "Isolate OpenCode XDG data/state directories to avoid DB locks with running desktop instances."
                        },
                        "fallback": {
                            "type": "array",
                            "items": {
                                "type": "string",
                                "enum": ["opencode", "kilo", "gemini", "claude", "codex", "cline", "deepseek"]
                            },
                            "description": "Optional ordered fallback backends tried automatically if the primary backend fails or hits rate limits."
                        },
                        "worktree": {
                            "type": "boolean",
                            "description": "Run the subagent inside a detached temporary git worktree and return the extracted unified diff without modifying the working tree."
                        }
                    },
                    "required": ["prompt", "cwd"]
                }
            },
            {
                "name": "list_pipelines",
                "description": "List configured multi-agent pipelines ([pipelines.<name>]) from agentmux.toml / agents.toml along with their step sequences.",
                "inputSchema": {
                    "type": "object",
                    "properties": {}
                }
            },
            {
                "name": "run_chain",
                "description": "Execute a sequential output->input multi-agent pipeline where each step receives the prior step's output (and worktree diff). Use a configured `pipeline` name or inline `steps` (e.g. \"deepseek->opencode\" or step objects).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "pipeline": {
                            "type": "string",
                            "description": "Named pipeline from list_pipelines (optional if `steps` is provided)."
                        },
                        "steps": {
                            "description": "Inline chain shorthand string (e.g. \"deepseek->opencode:safe-edit\"), array of shorthand strings, or array of step config objects.",
                            "oneOf": [
                                { "type": "string" },
                                {
                                    "type": "array",
                                    "items": { "type": "string" }
                                },
                                {
                                    "type": "array",
                                    "items": {
                                        "type": "object",
                                        "properties": {
                                            "name": { "type": "string" },
                                            "agent": { "type": "string" },
                                            "backend": {
                                                "type": "string",
                                                "enum": ["opencode", "kilo", "gemini", "claude", "codex", "cline", "deepseek"]
                                            },
                                            "model": { "type": "string" },
                                            "permission": {
                                                "type": "string",
                                                "enum": ["read-only", "safe-edit", "yolo"]
                                            },
                                            "prompt": {
                                                "type": "string",
                                                "description": "Optional template with {{input}}, {{prev}}, {{prev_diff}}, {{step.N}}, {{steps.<name>}}."
                                            },
                                            "worktree": { "type": "boolean" }
                                        }
                                    }
                                }
                            ]
                        },
                        "prompt": {
                            "type": "string",
                            "description": "Initial task prompt passed to step 1 and available via {{input}}."
                        },
                        "cwd": {
                            "type": "string",
                            "description": "Absolute path to the working directory."
                        },
                        "files": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Optional shared file paths attached to steps."
                        },
                        "stop_on_error": {
                            "type": "boolean",
                            "description": "Stop the chain immediately if any step fails (defaults to pipeline setting or true)."
                        },
                        "worktree": {
                            "type": "boolean",
                            "description": "Run steps inside isolated git worktrees by default."
                        }
                    },
                    "required": ["prompt", "cwd"]
                }
            }
        ]
    })
}

async fn handle_tools_call(cfg: &AppConfig, params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let raw_args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    match name {
        "list_backends" => {
            let backends = detect_all_backends();
            let payload = json!({ "backends": backends });
            let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
            json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": payload,
                "isError": false
            })
        }
        "list_agents" => {
            let agents: Vec<Value> = cfg
                .agents
                .iter()
                .map(|(role_name, role)| {
                    json!({
                        "name": role_name,
                        "description": role.description,
                        "backend": role.backend,
                        "model": role.model,
                        "permission": role.permission.unwrap_or(cfg.defaults.permission),
                    })
                })
                .collect();
            let payload = json!({
                "loaded_from": cfg.loaded_from,
                "defaults": cfg.defaults,
                "agents": agents
            });
            let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
            json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": payload,
                "isError": false
            })
        }
        "run_agent" => {
            let parsed_args: RunAgentArgs = match serde_json::from_value(raw_args) {
                Ok(a) => a,
                Err(e) => return tool_error(format!("Invalid arguments for run_agent: {e}")),
            };
            let run_req = match resolve_run_request(cfg, parsed_args) {
                Ok(r) => r,
                Err(msg) => return tool_error(msg),
            };

            match execute_backend(run_req).await {
                Ok(res) => {
                    let is_err = res.status != "success";
                    let structured = serde_json::to_value(&res).unwrap_or_else(|_| json!({}));
                    let text = serde_json::to_string_pretty(&structured).unwrap_or_default();
                    let mut response = json!({
                        "content": [{ "type": "text", "text": text }],
                        "structuredContent": structured,
                        "isError": is_err
                    });
                    if let Some(sid) = res.session_id {
                        response["_meta"] = json!({ "session_id": sid });
                    }
                    response
                }
                Err(e) => tool_error(format!("Execution failed: {e}")),
            }
        }
        "list_pipelines" => {
            let pipelines: Vec<Value> = cfg
                .pipelines
                .iter()
                .map(|(pname, pipe)| {
                    json!({
                        "name": pname,
                        "description": pipe.description,
                        "stop_on_error": pipe.stop_on_error,
                        "steps": pipe.steps,
                    })
                })
                .collect();
            let payload = json!({
                "loaded_from": cfg.loaded_from,
                "pipelines": pipelines,
            });
            let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
            json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": payload,
                "isError": false
            })
        }
        "run_chain" => handle_run_chain(cfg, raw_args).await,
        other => tool_error(format!("Unknown tool: {other}")),
    }
}

#[derive(Debug, Deserialize)]
struct RunChainArgs {
    #[serde(default)]
    pipeline: Option<String>,
    #[serde(default)]
    steps: Option<Value>,
    prompt: String,
    cwd: String,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    stop_on_error: Option<bool>,
    #[serde(default)]
    worktree: bool,
}

async fn handle_run_chain(cfg: &AppConfig, raw_args: Value) -> Value {
    let args: RunChainArgs = match serde_json::from_value(raw_args) {
        Ok(a) => a,
        Err(e) => return tool_error(format!("Invalid arguments for run_chain: {e}")),
    };
    if args.prompt.trim().is_empty() {
        return tool_error("Parameter 'prompt' must not be empty.".to_string());
    }
    let cwd_path = PathBuf::from(&args.cwd);
    if !cwd_path.is_dir() {
        return tool_error(format!(
            "Working directory does not exist or is not a directory: {}",
            args.cwd
        ));
    }

    let (pipeline_name, resolved_steps, default_stop) = match (args.pipeline, args.steps) {
        (Some(name), _) => {
            let Some(pipe) = cfg.pipelines.get(&name) else {
                let known: Vec<&str> = cfg.pipelines.keys().map(String::as_str).collect();
                let msg = if known.is_empty() {
                    format!("Pipeline '{name}' not found (no pipelines configured; pass 'steps' instead).")
                } else {
                    format!("Pipeline '{name}' not found. Configured: {}", known.join(", "))
                };
                return tool_error(msg);
            };
            (Some(name), pipe.steps.clone(), pipe.stop_on_error)
        }
        (None, Some(Value::String(spec))) => match parse_chain_spec(cfg, &spec) {
            Ok(s) => (Some(spec), s, true),
            Err(e) => return tool_error(e),
        },
        (None, Some(Value::Array(arr))) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                match item {
                    Value::String(s) => match parse_step_spec(cfg, &s) {
                        Ok(step) => out.push(step),
                        Err(e) => return tool_error(e),
                    },
                    other @ Value::Object(_) => match serde_json::from_value::<PipelineStepConfig>(other) {
                        Ok(step) => out.push(step),
                        Err(e) => return tool_error(format!("Invalid pipeline step object: {e}")),
                    },
                    _ => return tool_error("Each item in 'steps' must be a string spec or step object.".to_string()),
                }
            }
            if out.is_empty() {
                return tool_error("Parameter 'steps' must contain at least one step.".to_string());
            }
            (None, out, true)
        }
        (None, Some(_)) => {
            return tool_error("Parameter 'steps' must be a string shorthand or an array.".to_string());
        }
        (None, None) => {
            return tool_error("Either 'pipeline' or 'steps' must be provided.".to_string());
        }
    };

    let req = PipelineRequest {
        pipeline_name,
        steps: resolved_steps,
        initial_prompt: args.prompt,
        cwd: cwd_path,
        files: args.files,
        stop_on_error: args.stop_on_error.unwrap_or(default_stop),
        default_worktree: args.worktree,
        events: None,
        cancel: None,
    };

    match execute_pipeline(cfg, req).await {
        Ok(res) => {
            let is_err = res.status != "success";
            let structured = serde_json::to_value(&res).unwrap_or_else(|_| json!({}));
            let text = serde_json::to_string_pretty(&structured).unwrap_or_default();
            json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": structured,
                "isError": is_err
            })
        }
        Err(e) => tool_error(format!("Chain execution failed: {e}")),
    }
}

fn tool_error(message: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn handles_initialize_ping_and_tools_list() {
        let cfg = AppConfig::default();

        let init = handle_jsonrpc_message(
            &cfg,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}),
        )
        .await
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(init["result"]["serverInfo"]["name"], "agentmux");

        let notif = handle_jsonrpc_message(
            &cfg,
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        )
        .await;
        assert!(notif.is_none());

        let ping = handle_jsonrpc_message(&cfg, json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}))
            .await
            .unwrap();
        assert_eq!(ping["result"], json!({}));

        let list = handle_jsonrpc_message(
            &cfg,
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": {}}),
        )
        .await
        .unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 5);
        assert!(tools.iter().any(|t| t["name"] == "list_pipelines"));
        assert!(tools.iter().any(|t| t["name"] == "run_chain"));
    }

    #[tokio::test]
    async fn lists_pipelines_and_validates_run_chain() {
        use crate::config::PipelineConfig;
        let mut cfg = AppConfig::default();
        cfg.pipelines.insert(
            "demo".to_string(),
            PipelineConfig {
                description: Some("Demo chain".to_string()),
                stop_on_error: true,
                steps: vec![PipelineStepConfig {
                    backend: Some(BackendKind::Deepseek),
                    ..Default::default()
                }],
            },
        );

        let listed = handle_jsonrpc_message(
            &cfg,
            json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": { "name": "list_pipelines", "arguments": {} }
            }),
        )
        .await
        .unwrap();
        assert_eq!(listed["result"]["isError"], false);
        assert_eq!(listed["result"]["structuredContent"]["pipelines"][0]["name"], "demo");

        let invalid = handle_jsonrpc_message(
            &cfg,
            json!({
                "jsonrpc": "2.0",
                "id": 12,
                "method": "tools/call",
                "params": {
                    "name": "run_chain",
                    "arguments": {
                        "prompt": "hello",
                        "cwd": std::env::current_dir().unwrap().to_string_lossy()
                    }
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(invalid["result"]["isError"], true);
    }

    #[tokio::test]
    async fn returns_method_not_found_and_validates_run_agent() {
        let cfg = AppConfig::default();

        let unknown = handle_jsonrpc_message(
            &cfg,
            json!({"jsonrpc": "2.0", "id": 9, "method": "nonexistent/method"}),
        )
        .await
        .unwrap();
        assert_eq!(unknown["error"]["code"], -32601);

        let missing_backend = handle_jsonrpc_message(
            &cfg,
            json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": {
                    "name": "run_agent",
                    "arguments": {
                        "prompt": "hello",
                        "cwd": std::env::current_dir().unwrap().to_string_lossy()
                    }
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(missing_backend["result"]["isError"], true);
    }
}
