//! Interactive terminal UI (`agentmux tui`).

mod activity;
mod app;
mod text;
mod theme;
mod ui;

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use crate::config::AppConfig;

use app::{App, RunEvent};

const TICK: Duration = Duration::from_millis(120);

/// Optional IDE session context pre-attached via `agentmux attach <ide> [id]`.
#[derive(Debug, Clone)]
pub struct StartupAttach {
    pub ide_label: String,
    pub short_id: String,
    pub title: String,
    pub mode_label: String,
    pub context_file: PathBuf,
    pub cwd: Option<PathBuf>,
}

/// Run the interactive terminal UI until the user quits.
pub async fn run(cfg: AppConfig, startup_attach: Option<StartupAttach>) -> Result<()> {
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            DisableBracketedPaste
        );
        previous_hook(info);
    }));

    enable_raw_mode().context("Failed to enable raw mode")?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )
    .context("Failed to enter alternate screen")?;

    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))
        .context("Failed to initialize terminal backend")?;

    let (term_tx, mut term_rx) = mpsc::unbounded_channel::<Event>();
    std::thread::spawn(move || {
        while let Ok(event) = crossterm::event::read() {
            if term_tx.send(event).is_err() {
                break;
            }
        }
    });

    let (run_tx, mut run_rx) = mpsc::unbounded_channel::<RunEvent>();
    crate::quota::enable_background_refresh();
    spawn_quota_forwarder(run_tx.clone());
    let mut app = App::new(cfg, run_tx);
    app.start_quota_refresh();
    if let Some(attach) = startup_attach {
        app.apply_startup_attach(attach);
    }

    let result = event_loop(&mut terminal, &mut app, &mut term_rx, &mut run_rx).await;

    disable_raw_mode().ok();
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture,
        DisableBracketedPaste
    )
    .ok();
    terminal.show_cursor().ok();

    result
}

async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    term_rx: &mut mpsc::UnboundedReceiver<Event>,
    run_rx: &mut mpsc::UnboundedReceiver<RunEvent>,
) -> Result<()> {
    let mut ticker = tokio::time::interval(TICK);

    loop {
        terminal.draw(|frame| ui::draw(frame, app))?;
        if app.should_quit {
            return Ok(());
        }

        tokio::select! {
            maybe_event = term_rx.recv() => {
                match maybe_event {
                    Some(event) => app.handle_event(event),
                    None => return Ok(()),
                }
            }
            maybe_run = run_rx.recv() => {
                if let Some(event) = maybe_run {
                    app.handle_run_event(event);
                }
            }
            _ = ticker.tick() => app.on_tick(),
        }
    }
}

/// Relay quota store updates into the UI event loop.
fn spawn_quota_forwarder(tx: mpsc::UnboundedSender<RunEvent>) {
    let mut rx = crate::quota::STORE.subscribe();
    tokio::spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match rx.recv().await {
                Ok((backend, status)) => {
                    if tx.send(RunEvent::QuotaUpdated(backend, status)).is_err() {
                        break;
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            }
        }
    });
}
