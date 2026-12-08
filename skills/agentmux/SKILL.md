---
name: agentmux
description: Orchestrate external coding CLI subagents and sequential output->input pipelines via agentmux to save premium IDE credits. Use whenever delegating code exploration, second-opinion reviews, tests, docs, isolated git worktree edits, or multi-agent chains across OpenCode, Kilo, Gemini CLI, Claude Code, Codex, Cline, and DeepSeek Harness, or checking installed backends, roles, and pipelines.
---

# agentmux — Multi-Agent Orchestration & Shared Memory

`agentmux` is the orchestration and shared-memory control plane above coding CLIs — not another coding agent. Keep your primary IDE session focused on architecture, tough debugging, and final synthesis while offloading well-scoped tasks or chained workflows to free and low-cost CLI workers.

## When to Delegate via `agentmux`

Delegate when a task is self-contained, parallelizable, repetitive, or well-suited to a specialized/cheaper model:
- Codebase investigation, dependency tracing, or root-cause scans (`permission: "read-only"`)
- Independent code reviews, security audits, or second opinions from another model family
- Writing tests, docstrings, migrations, or scoped refactors inside isolated `git worktree` sandboxes (`worktree: true` / `--worktree`)
- Multi-step output→input pipelines where one agent plans/investigates, another implements, and a third reviews (`run_chain` / `agentmux chain`)

Do **not** delegate tiny 1-file checks that take less time to read directly than to spawn a subprocess.

## 1. Discovery (Run First)

If you have the `agentmux` MCP server connected, prefer MCP tools first; otherwise use the `agentmux` CLI:

- **Available CLIs:** MCP `list_backends` or `agentmux doctor --json`
- **Configured roles (`[agents.*]`):** MCP `list_agents` or `agentmux list --json`
- **Configured pipelines (`[pipelines.*]`):** MCP `list_pipelines` or `agentmux chain --list --json`

Always pick a backend whose status is `ready`. Leave `model` empty to use that CLI's configured default unless a specific model is needed.

## 2. Single-Agent Delegation (`run_agent` / `agentmux run`)

- **MCP:** Call `run_agent` with `{ backend (or agent), prompt, cwd, permission, files, fallback, worktree, session_id }`.
- **CLI:**
  ```bash
  agentmux run --backend opencode --permission read-only --cwd . "Trace how auth tokens are refreshed"
  agentmux run --agent reviewer --fallback kilo,deepseek --cwd . "Audit src/auth.rs for edge cases"
  agentmux run --backend opencode --permission safe-edit --worktree "Fix null check in src/parser.rs"
  ```

### Key Options
- `permission`: Start with `"read-only"` for analysis/review; use `"safe-edit"` or `"yolo"` only for edits (prefer `worktree: true` when editing cleanly without touching the user's working copy).
- `fallback`: Ordered backup backends (e.g. `["kilo", "cline", "deepseek"]`) tried automatically if a free tier rate-limits or errors.
- `files`: Attach relevant file/image paths so workers start grounded instead of searching blindly.
- `session_id`: Pass the returned `session_id` on follow-ups to continue the worker's own conversation.

## 3. Output → Input Agent Pipelines (`run_chain` / `agentmux chain`)

Use pipelines when Step 1's findings or diff should feed directly into Step 2 (and Step 3):

- **MCP `run_chain`:**
  ```json
  {
    "steps": "deepseek->opencode:safe-edit->claude:read-only",
    "prompt": "Find the bug causing stale cache reads and produce a minimal fix",
    "cwd": ".",
    "worktree": true
  }
  ```
- **CLI `agentmux chain`:**
  ```bash
  # Shorthand chain (target[@model][:permission][=prompt template])
  agentmux chain --steps "deepseek->opencode:safe-edit->claude:read-only" --worktree "Fix stale cache bug"

  # Detailed steps with templates
  agentmux chain \
    -s "deepseek:read-only=Investigate: {{input}}" \
    -s "opencode:safe-edit=Implement a minimal patch using these findings:\n{{prev}}" \
    -s "claude:read-only=Review this diff for regressions:\n{{prev_diff}}\n\nNotes:\n{{prev}}" \
    --worktree "Fix stale cache bug"

  # Named TOML pipeline from agentmux.toml ([pipelines.<name>])
  agentmux chain --pipeline review-and-fix "Audit and fix src/cache.rs"
  ```

### Pipeline Template Variables
- `{{input}}`: Original task prompt
- `{{prev}}`: Previous step's text output
- `{{prev_name}}`: Previous step's name
- `{{prev_diff}}`: Previous step's unified `git worktree` diff (if any)
- `{{step.N}}` / `{{steps.<name>}}`: Output from a specific earlier step (1-based index or step name)

When no custom `prompt` is given on step `N > 1`, `agentmux` automatically injects both `{{input}}`, `{{prev}}`, and `{{prev_diff}}` as a structured handoff.

## 4. Dual Memory & Zero-Credit IDE Session Bridge

- `agentmux attach <antigravity|claude|codex> [id|latest]` exports a secret-redacted IDE session snapshot from local disk (zero LLM calls) and launches the TUI (`Ctrl+G` inside the TUI attaches on the fly).
- Project-shared notes live in `.agentmux/memory.md` and persistent cross-CLI threads live in `~/.agentmux/threads/`.

## 5. Installing or Updating This Skill (`agentmux skill`)

- Check status across all CLIs/IDEs: `agentmux skill status`
- Install/update for every detected CLI & IDE: `agentmux skill install --all`
- Install for a single target (`agents`, `antigravity`, `claude`, `codex`, `gemini`, `opencode`, `kilo`, `cline`, `deepseek`): `agentmux skill install opencode claude`
- Install project-locally (`.agents/skills/agentmux/SKILL.md`): `agentmux skill install --project .`
- In the TUI (`agentmux tui`): go to **`F1 Backends`** and press **`s`** to manage/preview/install interactively.

## Safety Rules

1. Never pass API keys, tokens, or secrets inside prompts or `--files`.
2. Default to `read-only` unless file modifications are explicitly requested.
3. For unattended multi-file edits, prefer `--worktree` / `worktree: true` so changes can be reviewed before touching the working tree.
