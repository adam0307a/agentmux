# agentmux

**Single-binary Rust MCP server, CLI, and TUI orchestrator** for delegating tasks from **Antigravity**, **Claude Code**, **Cursor**, and other MCP hosts to external coding CLI agents (**OpenCode**, **Kilo**, **Gemini CLI**, **Claude Code**, and **Codex**).

## Why `agentmux`?

- **Multi-backend in one MCP server:** Route different roles or ad-hoc calls to `opencode`, `kilo`, `gemini`, `claude`, or `codex` from a single config (`agentmux.toml`).
- **Windows-first CLI & shim resolution:** Unwraps npm `.cmd` wrappers directly to native `.exe` binaries (`opencode.exe`) or `node.exe <script>` without spawning `cmd.exe` or failing with `ENOENT`.
- **No `stdin` deadlocks:** Spawns child CLIs with `stdin = null`, bounded async pipe readers, and full process-tree termination on timeout.
- **Smart OpenCode state isolation:** Isolates `XDG_DATA_HOME` / `XDG_STATE_HOME` per run (preserving `auth.json` and `model.json`) so background subagents do not collide with a running OpenCode Desktop database lock.
- **Session continuity:** Returns `session_id` in MCP metadata so multi-turn tasks can resume cleanly.
- **Interactive terminal UI:** `agentmux tui` gives a full ratatui dashboard (backends, roles, run form with live streaming output, run history) with no webview and ~5–15 MB RAM.

## Quick Start

### 1. Build

```bash
cargo build --release
```

The single binary is produced at `target/release/agentmux.exe` (or `target/release/agentmux` on macOS/Linux).

> The TUI is a default cargo feature. For a headless MCP-only binary, build with
> `cargo build --release --no-default-features`.

### 2. Verify installed backends

```bash
./target/release/agentmux.exe doctor
```

### 3. Configure reusable roles (optional)

Copy `agents.example.toml` to `agentmux.toml` in your project root (or `%APPDATA%\agentmux\agentmux.toml` / `~/.config/agentmux/agentmux.toml`):

```toml
[defaults]
permission = "read-only"
timeout_sec = 180
isolate_state = true

[agents.reviewer]
description = "Read-only senior code reviewer"
backend = "opencode"
# model = "opencode/big-pickle"
permission = "read-only"
prompt_file = "examples/agents/reviewer.md"
```

Even without a config file, `run_agent` works out of the box when you pass `backend` directly.

### 4. Or use the terminal UI

```bash
./target/release/agentmux.exe tui
```

## Terminal UI

Pure Rust (`ratatui` + `crossterm`) — no webview, no browser, works over SSH on Windows, macOS and Linux.

| Tab | What it shows |
| --- | --- |
| **Backends** | All five CLIs with `ready`/`missing` status, how each npm shim was resolved, and the exact command. `r` re-detects, `Enter` sends the backend to the Run form. |
| **Roles** | Roles from `agentmux.toml` plus a scrollable detail pane (model, permission, timeout, isolation, resolved system prompt). `Enter` loads the role into the Run form, `n` creates a role, `t` adds from built-in role templates, `i` imports `.md` role files/folders, `e` edits the selected one, `d` deletes it (asks for confirmation). |
| **Run** | Form (role, backend, model, permission, cwd, files, session, multi-line prompt) next to a live **Activity** log (backend JSON events summarized to one line each) and the final **Result** pane. |
| **History** | Every run in the session with status, elapsed time and session id. `s` continues a session in the Run form, `w` writes the result to `agentmux-run-NN-<label>.md`. |

Key bindings:

| Key | Action |
| --- | --- |
| `F1`–`F4` / `Alt+1`–`Alt+4` | Switch tab |
| `Tab` / `Shift+Tab` / `↑` `↓` | Next / previous field (Run tab, role editor), toggle detail focus (Roles, History). Inside the multi-line prompt `↑` `↓` move the cursor. |
| `←` `→` or `Space` | Change a selector field (role, backend, permission, isolate state) |
| `Ctrl+A` / `Ctrl+D` | Select all text in the active input/prompt / clear the entire field instantly |
| `Ctrl+Backspace` / `Ctrl+W` | Delete word backwards (`Ctrl+U` / `Ctrl+K` delete to start / end of line) |
| `Ctrl+R` or `F5` | Start a run |
| `Ctrl+X` | Cancel the active run (kills the whole process tree) |
| `Ctrl+L` | Clear activity log and result |
| `Ctrl+C` | Cancel the active run, or quit when idle |
| `Ctrl+Q` / `q` | Quit (`q` works everywhere except while typing in a text field) |
| Mouse wheel | Scroll the activity log, result or detail pane under the pointer |

### Managing roles from the UI

- Press `n` on the **Roles** tab to open the role editor (name, description, backend, model, CLI agent, variant, permission, timeout, state isolation, prompt file, multi-line system prompt) and `Ctrl+S` to save. `e` edits the selected role — changing the name renames it — and `d` deletes it after a second `d`.
- Press `t` to open the **Built-in Role Templates** picker (`reviewer`, `investigator`, `implementer`, `security-auditor`, `test-writer`, `architect`, `refactorer`, `doc-writer`): press `a` to add immediately or `Enter` to customize in the Role Editor first.
- Press `i` to **Import Roles from Markdown**: point to a single `.md` file or a directory of `.md` files (YAML frontmatter such as `name`, `description`, `backend`, `model`, `permission`, `tools`, `timeout_sec` + Markdown system prompt body). Press `a` to import one, `A` to import all, or `Enter` to edit before saving.
- Multi-line prompt fields support bracketed paste, `Ctrl+A` select-all, `Ctrl+D` instant clear, `Ctrl+Backspace`/`Ctrl+W` word deletion, and `Ctrl+Left`/`Ctrl+Right`/`PgUp`/`PgDn` navigation.

Saving writes the whole configuration back to the file it was loaded from; when no config file exists yet, `agentmux.toml` is created in the current working directory (or at `AGENTMUX_CONFIG` when that variable is set). The file is rewritten from the in-memory config, so comments in a hand-written `agentmux.toml` are not preserved.

## CLI Commands

| Command | Purpose |
| --- | --- |
| `agentmux` / `agentmux serve` | MCP stdio server |
| `agentmux doctor [--json]` | Probe installed backends and shim resolution |
| `agentmux list [--json]` | List configured roles |
| `agentmux run --backend opencode "<prompt>"` | One-shot subagent run from the shell |
| `agentmux tui` | Interactive terminal UI |

## Connect to MCP Hosts

### Antigravity (`~/.gemini/config/mcp_config.json`)

```json
{
  "mcpServers": {
    "agentmux": {
      "command": "/path/to/agentmux",
      "args": ["serve"]
    }
  }
}
```

### Claude Code

```bash
claude mcp add agentmux -- /path/to/agentmux serve
```

## MCP Tools

- `list_backends` — Detects installed CLI backends and how each binary/shim is resolved.
- `list_agents` — Lists configured roles from `agentmux.toml`.
- `run_agent` — Runs a task via a configured `agent` role and/or explicit `backend`, supporting `model`, `permission` (`read-only`, `safe-edit`, `yolo`), `files`, `session_id`, and `timeout_sec`.

## Roadmap (`v0.2`)

- `run_batch` for parallel fan-out and multi-model second opinions
- Automatic `git worktree` isolation + diff extraction for edit tasks
- `agentmux setup <antigravity|claude-code|cursor>` one-command host installer
- Persistent ACP (`opencode acp` / `kilo acp` / `gemini --acp`) worker pool

## License

MIT
