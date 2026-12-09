# Per-backend quota visibility — design

Date: 2026-12-09
Status: approved (brainstorming), pending implementation plan

## Goal

Show each backend's own remaining quota (or balance) separately, in the TUI, the
CLI (`agentmux doctor`) and MCP (`list_backends`), and automatically skip a backend
whose quota is known to be exhausted. Keep agentmux simple: no new screen, no new
menu, no background polling.

## Non-goals (YAGNI)

- Account switching
- Quota history or charts
- Desktop notifications
- Refreshing other CLIs' OAuth tokens

## Quota sources

Except for DeepSeek, every remote source below is an undocumented internal
endpoint, so each provider gets its own module. One failing provider only turns its
own row into `Unknown`.

| Backend | Source | Credential | Shows |
|---|---|---|---|
| claude | `GET https://api.anthropic.com/api/oauth/usage`, header `anthropic-beta: oauth-2025-04-20` | `~/.claude/.credentials.json` → `claudeAiOauth.accessToken` | `five_hour`, `seven_day` (+ optional `seven_day_opus`/`seven_day_sonnet`) utilization 0–100 and `resets_at` |
| codex | `GET https://chatgpt.com/backend-api/wham/usage`, `ChatGPT-Account-ID` header | `~/.codex/auth.json` → `tokens` | `primary_window` (5h) and `secondary_window` (weekly) `used_percent`, `reset_at` |
| gemini | `POST https://cloudcode-pa.googleapis.com/v1internal:retrieveUserQuota` (body carries the Code Assist project id) | `~/.gemini/oauth_creds.json` | daily request quota per model |
| copilot | `GET https://api.github.com/copilot_internal/user` | Copilot CLI GitHub token (`~/.copilot/config.json`) | `quota_snapshots.premium_interactions` percent remaining. The API gives no reset date |
| kilo | `GET /api/profile/balance` on the Kilo API host (host taken from the Kilo CLI source during implementation) | `~/.local/share/kilo/auth.json` | USD balance |
| deepseek | `GET https://api.deepseek.com/user/balance` (official) | DeepSeek API key used by `dsh` | balance per currency, `is_available` |
| kiro | CLI probe: `kiro-cli chat --no-interactive "/usage"` | none (CLI uses its own login) | monthly credits used / remaining |
| devin | CLI probe: `devin` `/usage` | none | ACU summary |
| opencode, cline | no own quota. Local counter only | none | runs today, last rate-limit hit |

The exact credential field paths are confirmed during implementation against the
real files on disk. The table records the intent.

## Architecture

New module `src/quota/`:

```
quota/
  mod.rs        QuotaStatus, QuotaWindow, QuotaLevel, QuotaSource
                fetch(backend) -> QuotaStatus
                cache (process lifetime, in memory only)
                mark_exhausted(backend, reset_at: Option<SystemTime>)  // no chrono dep
                record_run(backend)              // local counter
  claude.rs codex.rs gemini.rs copilot.rs kilo.rs deepseek.rs   // HTTP providers
  cli_probe.rs  // kiro, devin: run CLI, parse text
  local.rs      // opencode, cline, and fallback counter for everyone
```

### Types

```rust
pub enum QuotaLevel { Ok, Low, Exhausted, Unknown }

pub struct QuotaWindow {
    pub label: String,              // "5h", "7d", "monthly", "premium"
    pub used_percent: Option<f64>,  // 0..=100
    pub resets_at: Option<String>,  // RFC 3339
}

pub struct QuotaStatus {
    pub level: QuotaLevel,
    pub windows: Vec<QuotaWindow>,
    pub balance: Option<Balance>,   // { amount: f64, currency: String }
    pub runs_today: u32,            // local counter, always present
    pub source: String,             // "oauth/usage", "wham/usage", "/usage", "local", ...
    pub fetched_at: Option<String>,
    pub stale: bool,                // value is from cache after a failed refresh
    pub error: Option<String>,      // short human reason, never raw response
}
```

`QuotaStatus` has no field that can hold a credential.

### Level rules

- `Exhausted`: any window at `used_percent >= 100`, balance `<= 0`, DeepSeek
  `is_available == false`, or a rate-limit mark that is still active.
- `Low`: highest window `>= 80`.
- `Ok`: data present, below 80.
- `Unknown`: no data (no login, error, unsupported). **Never blocks a run.**

### HTTP client

`ureq` with rustls and only the default TLS features, called inside
`tokio::task::spawn_blocking`. Timeout: 5 s per request. The binary size increase is
measured and reported after implementation.

## Refresh model (event-driven, no polling)

1. **Startup** (TUI): one `tokio::spawn` per backend fetches quota in the background.
   Startup does not wait for it.
2. **After a run**: when a backend run finishes, refresh that backend only.
   Hooked after `execute_single_backend` returns, so single runs, parallel runs and
   pipelines are all covered.
3. **Rate-limit detection**: if the run's stderr matches `429`, `rate limit`,
   `rate_limit`, or `quota exceeded` (case-insensitive), call `mark_exhausted` first.
   If the reset time is unknown it defaults to now + 15 min. The next successful fetch
   clears the mark.
4. **Manual**: the existing Backends-tab `r` key (re-detect) also refreshes all quotas.
   No new key.

## Fallback integration

In `execute_backend` ([src/backends/mod.rs](../../../src/backends/mod.rs)), before each
candidate, the primary included:

- If cached level is `Exhausted`, skip it and emit
  `[quota] <backend> exhausted (resets HH:MM) → <next>` on the event stream.
- If every candidate is skipped, return an error listing each backend with its reset
  time. No backend process is spawned.
- `Unknown`, `Low` and `Ok` run normally.

## Surfaces

`BackendInfo` gains `quota: Option<QuotaStatus>` (`skip_serializing_if = None`), so
doctor, MCP and TUI share one shape.

### TUI

The Backends table gets a `QUOTA` column between STATUS and RESOLUTION:

```
  BACKEND    STATUS   QUOTA               RESOLUTION   COMMAND
 ● claude     ready    ▰▰▰▱▱ 62%  2h14m    Path         claude
 ● codex      ready    ▰▰▰▰▰ 100% 41m      Path         codex
 ● deepseek   ready    $4.20               Path         dsh
 ● opencode   ready    12 runs today       Path         opencode
 ● kiro       ready    ?                   Path         kiro-cli
```

- The cell shows the most-used window. Balance-based backends show the amount, and
  local-only backends show the counter.
- Colors come from the theme (`ok`, `warn`, `err`, `dim`), so all 12 themes work.
- The Detail panel lists every window with its reset time, plus the source, "updated
  N s ago", `(stale)` and the error reason.
- The logo hero line gets `· N limited` next to "CLIs ready", shown only when N > 0.
- Data reaches the TUI through a new `RunEvent::QuotaUpdated(BackendKind, QuotaStatus)`
  on the existing `run_tx` channel.

### CLI

- The `agentmux doctor` table gets a `QUOTA` column. Fetches run in parallel, and the
  total wait is capped at 5 s.
- `doctor --json` includes the `quota` object per backend.
- `doctor --no-quota` skips all network calls and keeps the old fast behavior.

### MCP

- Each entry in the `list_backends` result carries `quota`:
  ```json
  "quota": { "level": "exhausted", "windows": [...], "balance": null,
             "runs_today": 3, "source": "wham/usage",
             "fetched_at": "...", "stale": false, "error": null }
  ```
- The tool description gains: "Avoid backends whose quota.level is `exhausted`."

## Error handling

| Case | Result |
|---|---|
| Credential file missing or field absent | `Unknown`, "not logged in", no network call |
| HTTP 401/403 | `Unknown`, "token expired, run `<cli>` once". No refresh attempted |
| Timeout / network down | `Unknown`. If a cached value exists it is shown with `stale = true` |
| Unexpected JSON | `Unknown`, "format changed". Raw body is never logged |
| CLI probe unparsable | `Unknown`. Probe timeout 10 s, then the process is killed |
| Rate-limit text in stderr | `Exhausted` until reset (default +15 min) |
| All chain candidates exhausted | error with per-backend reset times, nothing spawned |

### Security rules

- Credentials are read into memory only for the request and never stored in
  `QuotaStatus`, logs, errors, JSON or TUI.
- Each credential is only sent to its own provider's host.
- The quota cache is in memory and never written to disk.

## Testing

No test performs network calls.

- **Parser tests**: recorded sample payloads per provider (claude, codex, gemini,
  copilot, kilo, deepseek JSON, plus kiro and devin `/usage` text). Includes malformed
  and missing-field variants.
- **Level tests**: 0, 79, 80 and 100 percent give Ok, Ok, Low and Exhausted. Balance
  `<= 0` gives Exhausted. An expired rate-limit mark gives the fetched level.
- **Fallback tests**: primary exhausted means the secondary is called and a `[quota]`
  event is emitted. All exhausted means an error and no spawn. Unknown is not skipped.
- **Rate-limit detection test**: stderr samples trigger `mark_exhausted`.
- **Leak test**: serializing a `QuotaStatus` built from a fixture with a known token
  string must not contain that string.
- **Manual end-to-end**: run `agentmux doctor` on the developer machine and check
  every installed backend's real output.
