//! `freemux`: MCP stdio server (default), CLI and TUI.

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    freemux::run(freemux::Entry::Freemux).await
}
