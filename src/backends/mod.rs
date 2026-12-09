pub mod claude;
pub mod cline;
pub mod codex;
pub mod copilot;
pub mod deepseek;
pub mod devin;
pub mod gemini;
pub mod kiro;
pub mod opencode;

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use anyhow::Result;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

use crate::process::ProcessEvent;
use crate::resolver::{ResolutionKind, ResolvedCommand, resolve_cli};
use crate::worktree::{self, WorktreeDiff};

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
    Copilot,
    Devin,
    Kiro,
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
            BackendKind::Copilot,
            BackendKind::Devin,
            BackendKind::Kiro,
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
            BackendKind::Copilot => &["copilot"],
            BackendKind::Devin => &["devin"],
            // Only the CLI: plain `kiro` is the IDE launcher, which cannot run headless.
            BackendKind::Kiro => &["kiro-cli"],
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
            BackendKind::Copilot => "copilot",
            BackendKind::Devin => "devin",
            BackendKind::Kiro => "kiro",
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
            "copilot" | "copilot-cli" | "github-copilot" => Ok(BackendKind::Copilot),
            "devin" | "devin-cli" => Ok(BackendKind::Devin),
            "kiro" | "kiro-cli" => Ok(BackendKind::Kiro),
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
    /// Ordered fallback backends tried automatically when the primary backend fails.
    pub fallback: Vec<BackendKind>,
    /// Run inside a detached temporary `git worktree` and extract a unified diff without touching `cwd`.
    pub worktree: bool,
    /// Shell command run inside the worktree after a successful worker run (e.g. `cargo test`).
    /// A failing check turns the run into `verify_failed`. Only used with `worktree`; it gets
    /// its own `timeout_sec` budget, so a run can take up to twice the timeout in total.
    pub verify: Option<String>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_from: Option<BackendKind>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attempted_backends: Vec<BackendKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorktreeDiff>,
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

/// Resolve a backend from `PATH`, then from the file named by `env_var`, then from per-user
/// install locations that installers do not always add to `PATH`. Each entry of `install_paths`
/// is a path relative to `%LOCALAPPDATA%` (Windows) and to the home directory; the first
/// existing file wins.
pub fn resolve_cli_or_install_dir(
    backend: BackendKind,
    env_var: &str,
    install_paths: &[&[&str]],
) -> Option<ResolvedCommand> {
    if let Some(cmd) = resolve_cli(backend.binary_candidates()) {
        return Some(cmd);
    }

    let mut roots: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local));
    }
    if let Some(home) = crate::config::home_dir() {
        roots.push(home);
    }

    let mut candidates: Vec<PathBuf> = std::env::var_os(env_var).map(PathBuf::from).into_iter().collect();
    for root in &roots {
        for parts in install_paths {
            candidates.push(parts.iter().fold(root.clone(), |acc, part| acc.join(part)));
        }
    }

    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(|program| ResolvedCommand {
            program,
            prefix_args: Vec::new(),
            resolution_kind: ResolutionKind::DirectBinary,
        })
}

/// Probe `PATH` (and known Desktop install locations) for all supported external CLI backends.
pub fn detect_all_backends() -> Vec<BackendInfo> {
    BackendKind::all()
        .iter()
        .map(|&backend| {
            let resolved = match backend {
                BackendKind::Deepseek => deepseek::resolve_deepseek_cli(),
                BackendKind::Devin => devin::resolve_devin_cli(),
                BackendKind::Kiro => kiro::resolve_kiro_cli(),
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

/// Probe whether a single backend is currently installed/available.
pub fn is_backend_available(backend: BackendKind) -> bool {
    match backend {
        BackendKind::Deepseek => deepseek::resolve_deepseek_cli().is_some(),
        BackendKind::Devin => devin::resolve_devin_cli().is_some(),
        BackendKind::Kiro => kiro::resolve_kiro_cli().is_some(),
        _ => resolve_cli(backend.binary_candidates()).is_some(),
    }
}

/// Build the deduplicated execution chain: primary backend first, followed by
/// any unique fallback backends.
pub fn build_fallback_chain(primary: BackendKind, fallbacks: &[BackendKind]) -> Vec<BackendKind> {
    let mut chain = vec![primary];
    for &b in fallbacks {
        if !chain.contains(&b) {
            chain.push(b);
        }
    }
    chain
}

/// Dispatch a normalized request to the selected CLI backend, optionally inside
/// an isolated `git worktree` and with automatic fallback on failure.
pub async fn execute_backend(mut req: RunRequest) -> Result<RunResult> {
    let wt_handle = if req.worktree {
        let handle = worktree::create_worktree(&req.cwd)?;
        if let Some(tx) = &req.events {
            let _ = tx.send(ProcessEvent::Stdout(format!(
                "[worktree] isolated at {}\n",
                handle.worktree_dir.display()
            )));
        }
        req.cwd = handle.effective_cwd();
        Some(handle)
    } else {
        None
    };

    let primary = req.backend;
    let chain = build_fallback_chain(primary, &req.fallback);
    let mut attempted = Vec::new();
    let mut last_result: Option<RunResult> = None;
    let mut last_err: Option<anyhow::Error> = None;

    for (idx, &candidate) in chain.iter().enumerate() {
        if idx > 0 {
            if req.cancel.as_ref().is_some_and(|c| *c.borrow()) {
                break;
            }
            if !is_backend_available(candidate) {
                continue;
            }
            if let Some(tx) = &req.events {
                let prev = attempted.last().copied().unwrap_or(primary);
                let _ = tx.send(ProcessEvent::Stderr(format!(
                    "[fallback] {prev} failed — retrying with {candidate} (auto default model)\n"
                )));
            }
        }

        attempted.push(candidate);
        let mut attempt_req = req.clone();
        attempt_req.backend = candidate;
        if idx > 0 {
            // Avoid sending incompatible model IDs or session IDs across different CLIs.
            attempt_req.model = None;
            attempt_req.session_id = None;
        }

        match execute_single_backend(attempt_req).await {
            Ok(res) if res.status == "success" => {
                last_result = Some(res);
                last_err = None;
                break;
            }
            Ok(res) => {
                last_result = Some(res);
                last_err = None;
            }
            Err(err) => {
                last_err = Some(err);
            }
        }
    }

    let mut final_result = match (last_result, last_err) {
        (Some(res), _) => res,
        (None, Some(err)) => {
            if let Some(ref wt) = wt_handle {
                let _ = worktree::remove_worktree(&wt.repo_root, &wt.worktree_dir);
            }
            return Err(err);
        }
        (None, None) => unreachable!("fallback chain always contains primary backend"),
    };

    if attempted.len() > 1 {
        final_result.attempted_backends = attempted;
        if final_result.backend != primary {
            final_result.fallback_from = Some(primary);
        }
    }

    let cancelled = req.cancel.as_ref().is_some_and(|c| *c.borrow());
    if let Some(ref wt) = wt_handle
        && cancelled
    {
        // A cancelled run's half-finished edits are never returned; drop the worktree.
        let _ = worktree::remove_worktree(&wt.repo_root, &wt.worktree_dir);
    } else if let Some(ref wt) = wt_handle {
        match worktree::collect_worktree_diff(wt) {
            Ok(Some(mut diff)) => {
                if let Some(tx) = &req.events {
                    let _ = tx.send(ProcessEvent::Stdout(format!(
                        "[worktree] diff ready: {} file(s) (+{} -{}) — press F6 to review & apply\n",
                        diff.files_changed, diff.insertions, diff.deletions
                    )));
                }
                if let Some(command) = req.verify.as_deref()
                    && final_result.status == "success"
                {
                    if let Some(tx) = &req.events {
                        let _ = tx.send(ProcessEvent::Stdout(format!(
                            "[verify] running `{command}` in worktree\n"
                        )));
                    }
                    let verdict = worktree::run_verify(
                        &wt.effective_cwd(),
                        command,
                        req.timeout_sec,
                        req.cancel.clone(),
                    )
                    .await;
                    if let Some(tx) = &req.events {
                        let _ = tx.send(ProcessEvent::Stdout(format!(
                            "[verify] {} ({} ms)\n",
                            if verdict.passed { "passed" } else { "FAILED" },
                            verdict.elapsed_ms
                        )));
                    }
                    if !verdict.passed {
                        final_result.status = "verify_failed".to_string();
                    }
                    diff.verify = Some(verdict);
                }
                final_result.worktree = Some(diff);
            }
            Ok(None) => {
                let _ = worktree::remove_worktree(&wt.repo_root, &wt.worktree_dir);
            }
            Err(e) => {
                if let Some(tx) = &req.events {
                    let _ = tx.send(ProcessEvent::Stderr(format!(
                        "[worktree] warning: failed to collect diff: {e}\n"
                    )));
                }
            }
        }
    }

    Ok(final_result)
}

async fn execute_single_backend(req: RunRequest) -> Result<RunResult> {
    match req.backend {
        BackendKind::Opencode | BackendKind::Kilo => opencode::run(req).await,
        BackendKind::Gemini => gemini::run(req).await,
        BackendKind::Claude => claude::run(req).await,
        BackendKind::Codex => codex::run(req).await,
        BackendKind::Cline => cline::run(req).await,
        BackendKind::Deepseek => deepseek::run(req).await,
        BackendKind::Copilot => copilot::run(req).await,
        BackendKind::Devin => devin::run(req).await,
        BackendKind::Kiro => kiro::run(req).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_chain_deduplicates_preserving_primary_first() {
        let chain = build_fallback_chain(
            BackendKind::Opencode,
            &[
                BackendKind::Kilo,
                BackendKind::Opencode,
                BackendKind::Cline,
                BackendKind::Kilo,
                BackendKind::Deepseek,
            ],
        );
        assert_eq!(
            chain,
            vec![
                BackendKind::Opencode,
                BackendKind::Kilo,
                BackendKind::Cline,
                BackendKind::Deepseek,
            ]
        );
    }
}
