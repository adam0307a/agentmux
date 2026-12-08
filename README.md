# agentmux

**Save your premium AI IDE credits.** Turn powerful manager environments (**Antigravity**, **Claude Desktop**, **Codex**, **Claude Code**, **Cursor**) into the **architect & lead coder**, while offloading simple and medium tasks to external coding CLI agents (**OpenCode**, **Kilo**, **Gemini CLI**, **Claude Code**, **Codex**, **Cline**, and **DeepSeek Harness**) through one single-binary Rust MCP server, CLI, and terminal UI.



https://github.com/user-attachments/assets/ad7d42f1-98bb-4c5c-b5d9-1a0c66260a18



## The Core Idea: Manager IDE + Worker Subagents

Top-tier AI IDEs like **Antigravity**, **Claude Desktop**, and **Codex** shine at architecture, planning, complex debugging, and core feature implementation — but using their premium quotas on routine repo searches, boilerplate edits, code reviews, docs, or unit tests burns credits fast.

`agentmux` splits the workload cleanly over MCP:

| Layer | Examples | What it handles | Why |
| --- | --- | --- | --- |
| **Manager IDE** *(heavy thinking)* | **Antigravity**, **Claude Desktop**, **Codex**, **Claude Code**, **Cursor** | System architecture, planning, multi-file core code, final decisions | Spend premium credits only where top reasoning matters |
| **Worker Subagents** *(via `agentmux`)* | **OpenCode**, **Kilo**, **Gemini CLI**, **Claude**, **Codex**, **Cline**, **DeepSeek Harness** | Code reviews, codebase investigation, unit tests, docs, boilerplate & scoped refactors | Offload simple & medium work to lower-cost or free-tier providers |
| **Quick Q&A & Ask-Only** *(MCP, CLI, or TUI)* | Built-in **`qa`** role via `agentmux tui` / `agentmux run` / MCP | *"Where is auth handled?"*, *"Explain this function"*, error explanations, quick second opinions | Get instant read-only answers without burning heavy IDE quota or launching a bloated IDE |

## Why `agentmux`?

- **Credit-smart delegation over MCP:** Your main IDE stays in charge and calls `run_agent` on named roles (`qa`, `reviewer`, `investigator`, `test-writer`, `doc-writer`, etc.) backed by whichever external CLI & model you choose in `agentmux.toml`.
- **Fast standalone Q&A:** Need to just ask a question about a file, error, or concept? Run `agentmux tui` or `agentmux run` directly in your terminal (~8 MB RAM) with optional file context (`-f`) and multi-turn `session_id` continuity — no premium IDE credits needed.
- **Multi-backend in one Rust binary:** Route different roles or ad-hoc calls to `opencode`, `kilo`, `gemini`, `claude`, `codex`, `cline`, or `deepseek` (`dsh`) with zero Node/Python runtime overhead.
- **Windows-first CLI & shim resolution:** Unwraps npm `.cmd` wrappers directly to native `.exe` binaries (`opencode.exe`) or `node.exe <script>` without spawning `cmd.exe` or failing with `ENOENT`.
- **No `stdin` deadlocks:** Spawns child CLIs with `stdin = null`, bounded async pipe readers, and full process-tree termination on timeout.
- **Smart OpenCode state isolation:** Isolates `XDG_DATA_HOME` / `XDG_STATE_HOME` per run (preserving `auth.json` and `model.json`) so background worker subagents do not collide with a running OpenCode Desktop database lock.
- **Session continuity:** Returns `session_id` in MCP metadata so multi-turn worker tasks can resume cleanly.
- **Pure Rust terminal UI:** `agentmux tui` gives a full `ratatui` dashboard (backends, roles, templates, Markdown import, run form with live streaming activity, run history) with zero webviews and ~5–15 MB RAM.

## Quick Start

### 1. Download a prebuilt binary (or build from source)

Download the prebuilt single binary for **Windows (x86_64)**, **macOS (Apple Silicon & Intel)**, or **Linux (x86_64 & ARM64)** from the [GitHub Releases](https://github.com/adam0307a/agentmux/releases/latest) page, or build from source:

```bash
cargo build --release
```

The single binary is produced at `target/release/agentmux.exe` (or `target/release/agentmux` on macOS/Linux).

> The TUI is a default cargo feature. For a headless MCP-only binary, build with
> `cargo build --release --no-default-features`.

### 2. Verify installed worker backends

```bash
./target/release/agentmux.exe doctor
```

### 3. Configure worker roles (optional)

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

Even without a config file, `run_agent` works out of the box when your manager IDE passes `backend` directly.

### 4. Or use the terminal UI

```bash
./target/release/agentmux.exe tui
```

## Terminal UI

Pure Rust (`ratatui` + `crossterm`) — no webview, no browser, works over SSH on Windows, macOS and Linux.

| Tab | What it shows |
| --- | --- |
| **Backends** | All seven CLIs with `ready`/`missing` status, how each npm/Desktop shim was resolved, and the exact command. `r` re-detects, `Enter` sends the backend to the Run form. |
| **Roles** | Roles from `agentmux.toml` plus a scrollable detail pane (model, permission, timeout, isolation, resolved system prompt). `Enter` loads the role into the Run form, `n` creates a role, `t` adds from built-in role templates, `i` imports `.md` role files/folders, `e` edits the selected one, `d` deletes it (asks for confirmation). |
| **Run** | Form (role, backend, model, permission, cwd, files with `@` autocomplete picker, session, multi-line prompt) next to a live **Activity** log (backend JSON events summarized to one line each) and the final **Result** pane. |
| **History** | Every run in the session with status, elapsed time and session id. `s` continues a session in the Run form, `w` writes the result to `agentmux-run-NN-<label>.md`. |

Key bindings:

| Key | Action |
| --- | --- |
| `F1`–`F4` / `Alt+1`–`Alt+4` | Switch tab |
| `Tab` / `Shift+Tab` / `↑` `↓` | Next / previous field (Run tab, role editor), toggle detail focus (Roles, History). Inside the multi-line prompt `↑` `↓` move the cursor. |
| `←` `→` or `Space` | Change a selector field (role, backend, permission, isolate state) |
| `Ctrl+A` / `Ctrl+D` | Select all text in the active input/prompt / clear the entire field instantly |
| `Ctrl+Backspace` / `Ctrl+W` | Delete word backwards (`Ctrl+U` / `Ctrl+K` delete to start / end of line) |
| `@` (in `Files` or `Prompt`) | Open live file & image picker for `Cwd` (fuzzy filter, `[IMG]` badges, `↑` `↓` select, `Enter`/`Tab` insert & attach, `Esc` close) |
| `Ctrl+G` | Open **Attach IDE Session** picker (Antigravity, Claude Code, Codex) — extracts clean recent turns locally with zero LLM calls and automatic API-key redaction |
| Drag & drop / `Alt+V` (`Ctrl+V`) | Drop files/images directly into `Prompt`/`Files`, or paste a clipboard screenshot (`Win+Shift+S`) as a temporary PNG attachment |
| `Ctrl+R` or `F5` | Start a run |
| `Ctrl+X` | Cancel the active run (kills the whole process tree) |
| `Ctrl+L` | Clear activity log and result |
| `Ctrl+C` | Cancel the active run, or quit when idle |
| `Ctrl+Q` / `q` | Quit (`q` works everywhere except while typing in a text field) |
| Mouse wheel | Scroll the activity log, result or detail pane under the pointer |

### Managing roles from the UI

- Press `n` on the **Roles** tab to open the role editor (name, description, backend, model, CLI agent, variant, permission, timeout, state isolation, prompt file, multi-line system prompt) and `Ctrl+S` to save. `e` edits the selected role — changing the name renames it — and `d` deletes it after a second `d`.
- Press `t` to open the **Built-in Role Templates** picker (`reviewer`, `investigator`, `implementer`, `security-auditor`, `test-writer`, `architect`, `refactorer`, `doc-writer`, `qa`): press `a` to add immediately or `Enter` to customize in the Role Editor first.
- Press `i` to **Import Roles from Markdown**: point to a single `.md` file or a directory of `.md` files (YAML frontmatter such as `name`, `description`, `backend`, `model`, `permission`, `tools`, `timeout_sec` + Markdown system prompt body). Press `a` to import one, `A` to import all, or `Enter` to edit before saving.
- Multi-line prompt fields support bracketed paste, `Ctrl+A` select-all, `Ctrl+D` instant clear, `Ctrl+Backspace`/`Ctrl+W` word deletion, and `Ctrl+Left`/`Ctrl+Right`/`PgUp`/`PgDn` navigation.

Saving writes the whole configuration back to the file it was loaded from; when no config file exists yet, `agentmux.toml` is created in the current working directory (or at `AGENTMUX_CONFIG` when that variable is set). The file is rewritten from the in-memory config, so comments in a hand-written `agentmux.toml` are not preserved.

## CLI Commands

| Command | Purpose |
| --- | --- |
| `agentmux` / `agentmux serve` | MCP stdio server |
| `agentmux doctor [--json]` | Probe installed backends and shim resolution |
| `agentmux list [--json]` | List configured roles |
| `agentmux run --backend opencode "<prompt>"` | One-shot subagent run or quick Q&A from the shell (`-f <file>` attaches context) |
| `agentmux tui [--attach antigravity]` | Interactive terminal UI (optionally pre-attaching an IDE session) |
| `agentmux attach <antigravity\|claude\|codex> [id\|latest]` | Extract a clean redacted context snapshot locally (0 IDE credits) and open the TUI ready to ask follow-up questions |
| `agentmux sessions [ide] [--json]` | List recent local IDE sessions with short IDs and titles |

## Connect to Your Manager IDE

### Antigravity (`~/.gemini/config/mcp_config.json`) or Claude Desktop (`claude_desktop_config.json`)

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
- `list_agents` — Lists configured worker roles from `agentmux.toml`.
- `run_agent` — Delegates a task to a configured `agent` role and/or explicit `backend`, supporting `model`, `permission` (`read-only`, `safe-edit`, `yolo`), `files`, `session_id`, and `timeout_sec`.

## Roadmap (`v0.2`)

- `run_batch` for parallel fan-out and multi-model second opinions
- Automatic `git worktree` isolation + diff extraction for edit tasks
- `agentmux setup <antigravity|claude-desktop|claude-code|cursor>` one-command host installer
- Persistent ACP (`opencode acp` / `kilo acp` / `gemini --acp`) worker pool

## License

MIT
