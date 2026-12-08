pub mod claude;
pub mod cline;
pub mod codex;
pub mod deepseek;
pub mod gemini;
pub mod opencode;

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use anyhow::Result;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

use crate::process::ProcessEvent;
use crate::resolver::{ResolutionKind, resolve_cli};

/// Supported external coding CLI backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum BackendKind {
    Opencode,
    Kilo,
    Gemini,
    Claude,
    Codex,
    Cline,
    Deepseek,
}

impl BackendKind {
    /// All supported backends in display order.
    pub fn all() -> &'static [BackendKind] {
        &[
            BackendKind::Opencode,
            BackendKind::Kilo,
            BackendKind::Gemini,
            BackendKind::Claude,
            BackendKind::Codex,
            BackendKind::Cline,
            BackendKind::Deepseek,
        ]
    }

    /// Candidate CLI executable names searched on `PATH`.
    pub fn binary_candidates(self) -> &'static [&'static str] {
        match self {
            BackendKind::Opencode => &["opencode"],
            BackendKind::Kilo => &["kilo", "kilocode"],
            BackendKind::Gemini => &["gemini"],
            BackendKind::Claude => &["claude"],
            BackendKind::Codex => &["codex"],
            BackendKind::Cline => &["cline"],
            BackendKind::Deepseek => &["dsh", "deepseek-harness"],
        }
    }

    /// Lowercase identifier string.
    pub fn as_str(self) -> &'static str {
        match self {
            BackendKind::Opencode => "opencode",
            BackendKind::Kilo => "kilo",
            BackendKind::Gemini => "gemini",
            BackendKind::Claude => "claude",
            BackendKind::Codex => "codex",
            BackendKind::Cline => "cline",
            BackendKind::Deepseek => "deepseek",
        }
    }
}

impl fmt::Display for BackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for BackendKind {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "opencode" => Ok(BackendKind::Opencode),
            "kilo" | "kilocode" => Ok(BackendKind::Kilo),
            "gemini" => Ok(BackendKind::Gemini),
            "claude" | "claude-code" => Ok(BackendKind::Claude),
            "codex" => Ok(BackendKind::Codex),
            "cline" | "cline-cli" => Ok(BackendKind::Cline),
            "deepseek" | "dsh" | "deepseek-harness" => Ok(BackendKind::Deepseek),
            other => Err(format!("Unsupported backend '{other}'")),
        }
    }
}

/// Permission level mapped to each backend's CLI/environment flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionMode {
    #[default]
    ReadOnly,
    SafeEdit,
    Yolo,
}

impl fmt::Display for PermissionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PermissionMode::ReadOnly => f.write_str("read-only"),
            PermissionMode::SafeEdit => f.write_str("safe-edit"),
            PermissionMode::Yolo => f.write_str("yolo"),
        }
    }
}

/// Normalized execution request passed to a backend runner.
#[derive(Debug, Clone)]
pub struct RunRequest {
    pub backend: BackendKind,
    pub agent_name: Option<String>,
    pub system_prompt: Option<String>,
    pub prompt: String,
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub cli_agent: Option<String>,
    pub variant: Option<String>,
    pub permission: PermissionMode,
    pub files: Vec<String>,
    pub session_id: Option<String>,
    pub timeout_sec: u64,
    pub isolate_state: bool,
    /// Optional live output sink (used by the TUI).
    pub events: Option<mpsc::UnboundedSender<ProcessEvent>>,
    /// Optional cancellation channel (used by the TUI).
    pub cancel: Option<watch::Receiver<bool>>,
}

/// Normalized execution result returned to MCP callers and CLI output.
#[derive(Debug, Clone, Serialize)]
pub struct RunResult {
    pub status: String,
    pub backend: BackendKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub result: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub execution_time_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stderr_excerpt: Option<String>,
}

/// Discovery info reported by `doctor` and `list_backends`.
#[derive(Debug, Clone, Serialize)]
pub struct BackendInfo {
    pub backend: BackendKind,
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    pub prefix_args: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution_kind: Option<ResolutionKind>,
}

/// Return true when `path` ends with a common raster image extension.
pub fn is_image_path(path: &str) -> bool {
    let lower = path.trim().to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// Combine optional role system instructions, optional attached file references, and the user's prompt.
pub fn format_prompt_with_files(
    system_prompt: Option<&str>,
    prompt: &str,
    files: &[String],
) -> String {
    let base = format_prompt(system_prompt, prompt);
    if files.is_empty() {
        return base;
    }
    let list = files
        .iter()
        .map(|f| format!("- {f}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "{base}\n\n[Attached Files / Images]\nInspect the following attached paths as context:\n{list}"
    )
}

/// Combine optional role system instructions with the user's task prompt.
pub fn format_prompt(system_prompt: Option<&str>, prompt: &str) -> String {
    match system_prompt {
        Some(sys) if !sys.trim().is_empty() => {
            format!("[System Context]\n{}\n\n[User Prompt]\n{}", sys.trim(), prompt)
        }
        _ => prompt.to_string(),
    }
}

/// Trim stderr down to a concise tail excerpt for diagnostics.
pub fn excerpt_stderr(stderr: &str) -> Option<String> {
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        return None;
    }
    const MAX_CHARS: usize = 600;
    let count = trimmed.chars().count();
    if count <= MAX_CHARS {
        Some(trimmed.to_string())
    } else {
        let skip = count - MAX_CHARS;
        let tail: String = trimmed.chars().skip(skip).collect();
        Some(format!("...{tail}"))
    }
}

/// Probe `PATH` (and known Desktop install locations) for all supported external CLI backends.
pub fn detect_all_backends() -> Vec<BackendInfo> {
    BackendKind::all()
        .iter()
        .map(|&backend| {
            let resolved = match backend {
                BackendKind::Deepseek => deepseek::resolve_deepseek_cli(),
                _ => resolve_cli(backend.binary_candidates()),
            };
            match resolved {
                Some(cmd) => BackendInfo {
                    backend,
                    available: true,
                    program: Some(cmd.program.to_string_lossy().into_owned()),
                    prefix_args: cmd.prefix_args,
                    resolution_kind: Some(cmd.resolution_kind),
                },
                None => BackendInfo {
                    backend,
                    available: false,
                    program: None,
                    prefix_args: Vec::new(),
                    resolution_kind: None,
                },
            }
        })
        .collect()
}

/// Dispatch a normalized request to the selected CLI backend.
pub async fn execute_backend(req: RunRequest) -> Result<RunResult> {
    match req.backend {
        BackendKind::Opencode | BackendKind::Kilo => opencode::run(req).await,
        BackendKind::Gemini => gemini::run(req).await,
        BackendKind::Claude => claude::run(req).await,
        BackendKind::Codex => codex::run(req).await,
        BackendKind::Cline => cline::run(req).await,
        BackendKind::Deepseek => deepseek::run(req).await,
    }
}
