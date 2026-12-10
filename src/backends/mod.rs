pub mod agy;
pub mod claude;
pub mod cline;
pub mod codex;
pub mod copilot;
pub mod deepseek;
pub mod devin;
pub mod kiro;
pub mod opencode;
pub mod opencode_bridge;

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
    Claude,
    Codex,
    Cline,
    Deepseek,
    Copilot,
    Devin,
    Kiro,
    /// Antigravity CLI. `gemini` / `gemini-cli` are accepted as aliases (Gemini CLI was sunset).
    #[value(alias = "gemini", alias = "gemini-cli")]
    #[serde(alias = "gemini", alias = "gemini-cli")]
    Agy,
}

impl BackendKind {
    /// All supported backends in display order.
    pub fn all() -> &'static [BackendKind] {
        &[
            BackendKind::Opencode,
            BackendKind::Kilo,
            BackendKind::Claude,
            BackendKind::Codex,
            BackendKind::Cline,
            BackendKind::Deepseek,
            BackendKind::Copilot,
            BackendKind::Devin,
            BackendKind::Kiro,
            BackendKind::Agy,
        ]
    }

    /// Candidate CLI executable names searched on `PATH`.
    pub fn binary_candidates(self) -> &'static [&'static str] {
        match self {
            BackendKind::Opencode => &["opencode"],
            BackendKind::Kilo => &["kilo", "kilocode"],
            BackendKind::Claude => &["claude"],
            BackendKind::Codex => &["codex"],
            BackendKind::Cline => &["cline"],
            BackendKind::Deepseek => &["dsh", "deepseek-harness"],
            BackendKind::Copilot => &["copilot"],
            BackendKind::Devin => &["devin"],
            // Only the CLI: plain `kiro` is the IDE launcher, which cannot run headless.
            BackendKind::Kiro => &["kiro-cli"],
            // Antigravity CLI; the installer does not add it to PATH (see agy::resolve_agy_cli).
            BackendKind::Agy => &["agy"],
        }
    }

    /// Lowercase identifier string.
    pub fn as_str(self) -> &'static str {
        match self {
            BackendKind::Opencode => "opencode",
            BackendKind::Kilo => "kilo",
            BackendKind::Claude => "claude",
            BackendKind::Codex => "codex",
            BackendKind::Cline => "cline",
            BackendKind::Deepseek => "deepseek",
            BackendKind::Copilot => "copilot",
            BackendKind::Devin => "devin",
            BackendKind::Kiro => "kiro",
            BackendKind::Agy => "agy",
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
            "claude" | "claude-code" => Ok(BackendKind::Claude),
            "codex" => Ok(BackendKind::Codex),
            "cline" | "cline-cli" => Ok(BackendKind::Cline),
            "deepseek" | "dsh" | "deepseek-harness" => Ok(BackendKind::Deepseek),
            "copilot" | "copilot-cli" | "github-copilot" => Ok(BackendKind::Copilot),
            "devin" | "devin-cli" => Ok(BackendKind::Devin),
            "kiro" | "kiro-cli" => Ok(BackendKind::Kiro),
            "agy" | "antigravity" | "antigravity-cli" | "agy-cli" | "gemini" | "gemini-cli" => Ok(BackendKind::Agy),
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
    /// Optional sink for questions the agent asks mid-run (used by the TUI).
    /// Backends that cannot surface questions ignore it.
    pub questions: Option<crate::question::QuestionSink>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota: Option<crate::quota::QuotaStatus>,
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
    let now = crate::quota::now_unix();
    BackendKind::all()
        .iter()
        .map(|&backend| {
            let resolved = match backend {
                BackendKind::Deepseek => deepseek::resolve_deepseek_cli(),
                BackendKind::Devin => devin::resolve_devin_cli(),
                BackendKind::Kiro => kiro::resolve_kiro_cli(),
                BackendKind::Agy => agy::resolve_agy_cli(),
                _ => resolve_cli(backend.binary_candidates()),
            };
            match resolved {
                Some(cmd) => BackendInfo {
                    backend,
                    available: true,
                    program: Some(cmd.program.to_string_lossy().into_owned()),
                    prefix_args: cmd.prefix_args,
                    resolution_kind: Some(cmd.resolution_kind),
                    quota: crate::quota::STORE.current(backend, now),
                },
                None => BackendInfo {
                    backend,
                    available: false,
                    program: None,
                    prefix_args: Vec::new(),
                    resolution_kind: None,
                    quota: crate::quota::STORE.current(backend, now),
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
        BackendKind::Agy => agy::resolve_agy_cli().is_some(),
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
    let mut skipped: Vec<String> = Vec::new();
    let mut last_result: Option<RunResult> = None;
    let mut last_err: Option<anyhow::Error> = None;

    for (idx, &candidate) in chain.iter().enumerate() {
        let now = crate::quota::now_unix();
        if let Some(hint) = crate::quota::STORE
            .current(candidate, now)
            .and_then(|s| crate::quota::exhausted_hint(&s, now))
        {
            if let Some(tx) = &req.events {
                let _ = tx.send(ProcessEvent::Stderr(format!(
                    "[quota] {candidate} exhausted ({hint}) — skipping\n"
                )));
            }
            skipped.push(format!("{candidate} ({hint})"));
            continue;
        }
        if idx > 0 {
            if req.cancel.as_ref().is_some_and(|c| *c.borrow()) {
                break;
            }
            if !is_backend_available(candidate) {
                continue;
            }
            if let Some(tx) = &req.events
                && let Some(prev) = attempted.last()
            {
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

        let outcome = execute_single_backend(attempt_req).await;
        let cancelled_run = req.cancel.as_ref().is_some_and(|c| *c.borrow());
        let failure = if cancelled_run { None } else { run_failure_text(&outcome) };
        crate::quota::after_run(candidate, failure.as_deref());
        match outcome {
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
        (None, None) => {
            if let Some(ref wt) = wt_handle {
                let _ = worktree::remove_worktree(&wt.repo_root, &wt.worktree_dir);
            }
            return Err(anyhow::anyhow!(no_candidate_message(&skipped)));
        }
    };

    if attempted.len() > 1 || !skipped.is_empty() {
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

/// Text to scan for rate-limit markers: the tail of stderr (or the error text) of a failed
/// run. Model output is never scanned, and timeouts/cancellations say nothing about quota.
fn run_failure_text(outcome: &Result<RunResult>) -> Option<String> {
    match outcome {
        Ok(res) if matches!(res.status.as_str(), "success" | "timeout" | "cancelled") => None,
        Ok(res) => {
            let stderr = res.stderr_excerpt.as_deref().unwrap_or("");
            let lines: Vec<&str> = stderr.lines().collect();
            Some(lines[lines.len().saturating_sub(20)..].join("\n"))
        }
        Err(err) => Some(format!("{err:#}")),
    }
}

fn no_candidate_message(skipped: &[String]) -> String {
    if skipped.is_empty() {
        "no backend in the chain could be run".to_string()
    } else {
        format!("every backend in the chain is out of quota: {}", skipped.join(", "))
    }
}

async fn execute_single_backend(req: RunRequest) -> Result<RunResult> {
    match req.backend {
        BackendKind::Opencode | BackendKind::Kilo => opencode::run(req).await,
        BackendKind::Claude => claude::run(req).await,
        BackendKind::Codex => codex::run(req).await,
        BackendKind::Cline => cline::run(req).await,
        BackendKind::Deepseek => deepseek::run(req).await,
        BackendKind::Copilot => copilot::run(req).await,
        BackendKind::Devin => devin::run(req).await,
        BackendKind::Kiro => kiro::run(req).await,
        BackendKind::Agy => agy::run(req).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemini_is_an_alias_of_agy() {
        for s in ["gemini", "gemini-cli", "Gemini"] {
            assert_eq!(s.parse::<BackendKind>().unwrap(), BackendKind::Agy, "{s}");
            assert_eq!(
                <BackendKind as ValueEnum>::from_str(s, true).unwrap(),
                BackendKind::Agy,
                "clap {s}"
            );
        }
        let k: BackendKind = serde_json::from_str("\"gemini\"").unwrap();
        assert_eq!(k, BackendKind::Agy);
        let k: BackendKind = serde_json::from_str("\"gemini-cli\"").unwrap();
        assert_eq!(k, BackendKind::Agy);
    }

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

    fn result_with(status: &str, stderr: Option<&str>) -> RunResult {
        RunResult {
            status: status.to_string(),
            backend: BackendKind::Claude,
            agent: None,
            model: None,
            result: String::new(),
            session_id: None,
            exit_code: None,
            execution_time_ms: 0,
            stderr_excerpt: stderr.map(String::from),
            fallback_from: None,
            attempted_backends: Vec::new(),
            worktree: None,
        }
    }

    #[test]
    fn failure_text_only_for_failed_runs() {
        assert_eq!(run_failure_text(&Ok(result_with("success", Some("429")))), None);
        let text = run_failure_text(&Ok(result_with("error", Some("429 Too Many Requests")))).unwrap();
        assert!(crate::quota::looks_rate_limited(&text));
        let err: Result<RunResult> = Err(anyhow::anyhow!("rate limit hit"));
        assert!(crate::quota::looks_rate_limited(&run_failure_text(&err).unwrap()));
    }

    #[test]
    fn timeout_and_model_output_are_never_scanned() {
        let mut timeout = result_with("timeout", Some("rate limit"));
        timeout.result = "partial output: rate limit".to_string();
        assert_eq!(run_failure_text(&Ok(timeout)), None);
        assert_eq!(run_failure_text(&Ok(result_with("cancelled", Some("429")))), None);

        let mut error = result_with("error", Some("tool crashed"));
        error.result = "the API returned HTTP 429".to_string();
        let text = run_failure_text(&Ok(error)).unwrap();
        assert!(!crate::quota::looks_rate_limited(&text));
    }

    #[test]
    fn only_last_20_stderr_lines_are_scanned() {
        let mut stderr = String::from("429 Too Many Requests\n");
        for i in 0..20 {
            stderr.push_str(&format!("line {i}\n"));
        }
        let text = run_failure_text(&Ok(result_with("error", Some(&stderr)))).unwrap();
        assert!(!crate::quota::looks_rate_limited(&text));
    }

    #[tokio::test]
    async fn exhausted_primary_is_skipped_without_spawning() {
        // Kiro is touched by no other test, so the global store mark cannot leak elsewhere.
        let kind = BackendKind::Kiro;
        crate::quota::STORE.mark_exhausted(kind, None, crate::quota::now_unix());
        let (tx, mut rx) = mpsc::unbounded_channel::<ProcessEvent>();
        let req = RunRequest {
            backend: kind,
            agent_name: None,
            system_prompt: None,
            prompt: "hi".to_string(),
            cwd: PathBuf::from("."),
            model: None,
            cli_agent: None,
            variant: None,
            permission: PermissionMode::ReadOnly,
            files: Vec::new(),
            session_id: None,
            timeout_sec: 5,
            isolate_state: false,
            fallback: Vec::new(),
            worktree: false,
            verify: None,
            events: Some(tx),
            cancel: None,
            questions: None,
        };
        let err = execute_backend(req).await.unwrap_err().to_string();
        assert!(err.contains("out of quota"), "{err}");
        let mut saw_skip = false;
        while let Ok(ev) = rx.try_recv() {
            if let ProcessEvent::Stderr(line) = ev {
                saw_skip |= line.contains("[quota]") && line.contains("skipping");
            }
        }
        assert!(saw_skip);
    }

    #[test]
    fn no_candidate_message_lists_skipped_backends() {
        assert_eq!(no_candidate_message(&[]), "no backend in the chain could be run");
        assert_eq!(
            no_candidate_message(&["claude (resets in 2h14m)".into(), "codex (resets in 41m)".into()]),
            "every backend in the chain is out of quota: claude (resets in 2h14m), codex (resets in 41m)"
        );
    }
}
