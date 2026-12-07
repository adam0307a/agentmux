mod backends;
mod config;
mod mcp;
mod process;
mod resolver;
mod roles;
#[cfg(feature = "tui")]
mod tui;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use serde_json::json;
use tracing_subscriber::EnvFilter;

use crate::backends::{BackendKind, PermissionMode, detect_all_backends, execute_backend};
use crate::config::AppConfig;
use crate::mcp::server::{RunAgentArgs, resolve_run_request, serve_stdio};

#[derive(Parser, Debug)]
#[command(
    name = "agentmux",
    version,
    about = "Single-binary Rust MCP orchestrator for external coding CLI subagents"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
// `Run` carries every CLI flag inline; boxing it would only complicate the clap derive.
#[allow(clippy::large_enum_variant)]
enum Commands {
    /// Start the MCP stdio server (default when no subcommand is given)
    Serve {
        /// Path to agentmux.toml / agents.toml
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Probe installed external CLI backends and show Windows shim resolution
    Doctor {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// List configured agent roles
    List {
        /// Path to agentmux.toml / agents.toml
        #[arg(long)]
        config: Option<PathBuf>,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Execute a single subagent task directly from the CLI
    Run {
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        backend: Option<BackendKind>,
        #[arg(short, long)]
        model: Option<String>,
        #[arg(long)]
        cli_agent: Option<String>,
        #[arg(long)]
        variant: Option<String>,
        #[arg(long)]
        permission: Option<PermissionMode>,
        #[arg(long)]
        cwd: Option<PathBuf>,
        #[arg(short = 'f', long = "file")]
        files: Vec<String>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        timeout: Option<u64>,
        #[arg(long)]
        no_isolate: bool,
        #[arg(long)]
        json: bool,
        #[arg(required = true)]
        prompt: Vec<String>,
    },
    /// Launch the interactive terminal UI
    Tui {
        /// Path to agentmux.toml / agents.toml
        #[arg(long)]
        config: Option<PathBuf>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing();
    let cli = Cli::parse();

    match cli.command {
        None => {
            let cfg = AppConfig::load(None)?;
            serve_stdio(cfg).await?;
        }
        Some(Commands::Serve { config }) => {
            let cfg = AppConfig::load(config.as_deref())?;
            serve_stdio(cfg).await?;
        }
        Some(Commands::Doctor { json: as_json }) => {
            let backends = detect_all_backends();
            if as_json {
                println!("{}", serde_json::to_string_pretty(&json!({ "backends": backends }))?);
            } else {
                println!(
                    "{:<10} {:<10} {:<24} COMMAND",
                    "BACKEND", "STATUS", "RESOLUTION"
                );
                for b in backends {
                    let status = if b.available { "ready" } else { "missing" };
                    let res = b
                        .resolution_kind
                        .map(|r| format!("{r:?}"))
                        .unwrap_or_else(|| "-".to_string());
                    let cmd = match (&b.program, b.prefix_args.is_empty()) {
                        (Some(p), true) => p.clone(),
                        (Some(p), false) => format!("{p} {}", b.prefix_args.join(" ")),
                        (None, _) => "-".to_string(),
                    };
                    println!("{:<10} {:<10} {:<24} {}", b.backend, status, res, cmd);
                }
            }
        }
        Some(Commands::List {
            config,
            json: as_json,
        }) => {
            let cfg = AppConfig::load(config.as_deref())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&cfg)?);
            } else if cfg.agents.is_empty() {
                println!("No agent roles configured. Pass --backend directly or create agentmux.toml.");
            } else {
                println!("{:<16} {:<10} {:<28} DESCRIPTION", "ROLE", "BACKEND", "MODEL");
                for (name, role) in &cfg.agents {
                    println!(
                        "{:<16} {:<10} {:<28} {}",
                        name,
                        role.backend,
                        role.model.as_deref().unwrap_or("(default)"),
                        role.description.as_deref().unwrap_or("")
                    );
                }
            }
        }
        Some(Commands::Run {
            config,
            agent,
            backend,
            model,
            cli_agent,
            variant,
            permission,
            cwd,
            files,
            session,
            timeout,
            no_isolate,
            json: as_json,
            prompt,
        }) => {
            let cfg = AppConfig::load(config.as_deref())?;
            let resolved_cwd = match cwd {
                Some(p) => p,
                None => std::env::current_dir()?,
            };
            let req = resolve_run_request(
                &cfg,
                RunAgentArgs {
                    agent,
                    backend,
                    prompt: prompt.join(" "),
                    cwd: resolved_cwd.to_string_lossy().into_owned(),
                    model,
                    cli_agent,
                    variant,
                    permission,
                    files,
                    session_id: session,
                    timeout_sec: timeout,
                    isolate_state: if no_isolate { Some(false) } else { None },
                },
            )
            .map_err(anyhow::Error::msg)?;

            let result = execute_backend(req).await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("{}", result.result);
                if let Some(sid) = result.session_id {
                    eprintln!("[agentmux] status={} session_id={} elapsed_ms={}", result.status, sid, result.execution_time_ms);
                }
            }
            if result.status != "success" {
                std::process::exit(result.exit_code.unwrap_or(1));
            }
        }
        Some(Commands::Tui { config }) => {
            #[cfg(feature = "tui")]
            {
                let cfg = AppConfig::load(config.as_deref())?;
                crate::tui::run(cfg).await?;
            }
            #[cfg(not(feature = "tui"))]
            {
                let _ = config;
                anyhow::bail!(
                    "This build was compiled without the `tui` feature. Rebuild with: cargo build --features tui"
                );
            }
        }
    }

    Ok(())
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}
