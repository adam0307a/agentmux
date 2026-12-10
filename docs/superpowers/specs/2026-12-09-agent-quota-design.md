# Per-backend quota visibility — design

Date: 2026-12-09
Status: approved (brainstorming). Revision 2 adds findings from planning research
(see "Revision 2 changes" at the end).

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
| claude | `GET https://api.anthropic.com/api/oauth/usage`, header `anthropic-beta: oauth-2025-04-20` | `~/.claude/.credentials.json` → `claudeAiOauth.accessToken` (`expiresAt` ms) | `five_hour`, `seven_day` (+ optional `seven_day_opus`/`seven_day_sonnet`) `utilization` 0–100 and `resets_at` |
| codex | `GET https://chatgpt.com/backend-api/wham/usage`, header `chatgpt-account-id` | `~/.codex/auth.json` → `tokens.access_token`, `tokens.account_id` | `rate_limit.primary_window` / `secondary_window`: `used_percent`, `reset_at` (unix) or `reset_after_seconds`, `limit_window_seconds` |
| gemini | `POST https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist` → `cloudaicompanionProject`, then `POST …/v1internal:retrieveUserQuota` with `{"project": id}` | `~/.gemini/oauth_creds.json` → `access_token` (`expiry_date` ms) | `buckets[]`: `modelId`, `remainingFraction`, `resetTime`, one window per model |
| copilot | `GET https://api.github.com/copilot_internal/user` | env `COPILOT_GITHUB_TOKEN`, `GH_TOKEN`, `GITHUB_TOKEN`, else `gh auth token` | `quota_snapshots.premium_interactions` / `chat` `percent_remaining`, `unlimited`. Top-level `quota_reset_date` when present |
| kilo | `GET https://api.kilo.ai/api/profile/balance` (`KILO_API_URL` overrides the host) | `~/.local/share/kilo/auth.json` → `kilo.access` (`kilo.expires`) | `balance` (USD), informational |
| deepseek | `GET https://api.deepseek.com/user/balance` (official) | env `DEEPSEEK_API_KEY` | `balance_infos[0].total_balance` + `currency`, informational |
| kiro | CLI probe: `kiro-cli chat --no-interactive /usage` | none (CLI uses its own login) | `Credits (0.59 of 50 covered in plan), 1.2%` and `resets on 2027-01-01` |
| cline | `GET https://api.cline.bot/api/v1/users/{accountId}/balance` | `~/.cline/data/settings/providers.json` → `providers.cline.settings.auth.accessToken` (kept with its `workos:` prefix), `accountId`, `expiresAt` ms | `data.balance` in millionths of a USD, informational |
| devin | `POST {api_server_url}/exa.seat_management_pb.SeatManagementService/GetUserStatus` (Connect JSON, body `{"metadata":{"apiKey":…,"ideName":"windsurf",…}}`) | `credentials.toml` in the config dir + `devin` (`%APPDATA%\devin` on Windows) → `windsurf_api_key`; `api_server_url` only when https, else `https://server.codeium.com` | `userStatus.planStatus`: `daily`/`weeklyQuotaRemainingPercent` (omitted when 0), `*QuotaResetAtUnix`, `overageBalanceMicros`; `planInfo.hideDaily`/`hideWeeklyQuota` hide a window. Overage left makes both windows soft |
| opencode | CLI probe: `opencode stats --days 7 --tools 0 --models` | none (local OpenCode database) | model replies per `provider/model` under MODEL USAGE; total = their sum (the OVERVIEW `Messages` row also counts user prompts). Informational `usage`, never changes the level. Free Zen models have no queryable quota |

## Architecture

New module `src/quota/`:

```
quota/
  mod.rs        types, level rules, FetchError, refresh(), refresh_many(), after_run(),
                looks_rate_limited(), exhausted_hint()
  time.rs       unix time helpers, RFC 3339 parse/format, "2h14m" formatting (no chrono)
  store.rs      in-memory cache, local run counter, rate-limit marks, broadcast channel
  http.rs       ureq GET/POST JSON helpers, 5 s timeout, status → FetchError
  creds.rs      read each CLI's credential, never logged
  display.rs    table cell text and detail-panel rows, shared by TUI and doctor
  claude.rs codex.rs gemini.rs copilot.rs kilo.rs deepseek.rs   HTTP providers
  kiro.rs       CLI probe provider
```

### Types

```rust
pub enum QuotaLevel { Ok, Low, Exhausted, Unknown }      // serialized lowercase

pub struct QuotaWindow {
    pub label: String,              // "5h", "7d", "monthly", "premium", model id
    pub used_percent: Option<f64>,  // 0..=100
    pub resets_at_unix: Option<i64>,// serialized as "resets_at": RFC 3339 string
}

pub struct QuotaStatus {
    pub level: QuotaLevel,
    pub windows: Vec<QuotaWindow>,
    pub balance: Option<Balance>,   // { amount: f64, currency: String }
    pub runs_today: u32,            // local counter, always present
    pub source: String,             // "oauth/usage", "wham/usage", "kiro-cli /usage", "local", ...
    pub fetched_at: Option<i64>,    // serialized as RFC 3339 string
    pub stale: bool,                // value is from cache after a failed refresh
    pub error: Option<String>,      // short human reason, never raw response
}
```

`QuotaStatus` has no field that can hold a credential.

### Level rules

- `Exhausted`: any window at `used_percent >= 100` (for per-model buckets such as
  Gemini: **every** window at 100), the provider's `limit_reached` flag, or an active
  rate-limit mark.
- `Low`: highest window `>= 80`, or a balance `<= 0`.
- `Ok`: data present, below 80, or a positive balance.
- `Unknown`: no data (no login, error, unsupported). **Never blocks a run.**
- A balance never makes a backend `Exhausted` on its own, because Kilo and DeepSeek
  can still run free models or other providers' keys with a zero balance. A real
  "insufficient balance" failure is caught by the rate-limit mark instead.

### HTTP client

`ureq` 3 with rustls and the `json` feature only, called inside
`tokio::task::spawn_blocking`. Timeout: 5 s per request. The binary size increase is
measured and reported after implementation.

## Refresh model (event-driven, no polling)

1. **Startup** (TUI and `agentmux serve`): one background fetch per installed
   backend. Startup does not wait for it.
2. **After a run**: when a backend run finishes, refresh that backend only.
   Hooked right after `execute_single_backend` returns, so single runs, parallel runs
   and pipelines are all covered.
3. **Rate-limit detection**: if a failed run's stderr or error text matches `429`,
   `rate limit`, `rate_limit`, `ratelimit`, `too many requests`, `quota exceeded`,
   `usage limit`, `insufficient balance`, `insufficient_quota`, `payment required` or
   `credit balance is too low` (case-insensitive), mark the backend exhausted first.
   The mark lasts 15 min. A fetch does not clear it. It expires on its own, or the
   user clears it with the Backends-tab `r` key.
4. **Manual**: the existing Backends-tab `r` key (re-detect) clears marks and
   refreshes all quotas. No new key.
5. **MCP**: `list_backends` refreshes installed backends whose cached value is older
   than 60 s before answering.

## Fallback integration

In `execute_backend` ([src/backends/mod.rs](../../../src/backends/mod.rs)), before each
candidate, the primary included:

- If the cached level is `Exhausted`, skip it and emit
  `[quota] <backend> exhausted (resets in 2h14m) — skipping` on the event stream.
- If no candidate ran, return an error listing each skipped backend with its reset
  time. No backend process is spawned.
- `Unknown`, `Low` and `Ok` run normally.

The cache is per process, so a one-shot `agentmux run` only skips backends it has
seen fail in the same process. The long-lived TUI and MCP server get the full
benefit.

## Surfaces

`BackendInfo` gains `quota: Option<QuotaStatus>` (`skip_serializing_if = None`), so
doctor, MCP and TUI share one shape.

### TUI

The Backends table gets a `QUOTA` column between STATUS and RESOLUTION:

```
  BACKEND    STATUS   QUOTA                 RESOLUTION   COMMAND
 ● claude     ready    ▰▰▰▱▱ 62% 2h14m       Path         claude
 ● codex      ready    ▰▰▰▰▰ 100% 41m        Path         codex
 ● deepseek   ready    $4.20                 Path         dsh
 ● opencode   ready    12 runs today         Path         opencode
 ● kiro       ready    ?                     Path         kiro-cli
```

- The cell shows the most-used window. Balance-based backends show the amount, and
  local-only backends show the counter. While the first fetch is pending the cell
  shows `…`.
- Colors come from the theme (`ok`, `warn`, `err`, `dim`), so all 12 themes work.
- The Detail panel lists every window with its reset time, plus the balance, runs
  today, source, "updated N s ago", `(stale)` and the error reason.
- The logo hero line gets `· N limited` next to "CLIs ready", shown only when N > 0.
- Data reaches the TUI through a new `RunEvent::QuotaUpdated(BackendKind, QuotaStatus)`
  on the existing `run_tx` channel. A forwarder task relays the store's broadcast
  channel into it.

### CLI

- The `agentmux doctor` table gets a `QUOTA` column. Fetches run in parallel. Each
  has its own timeout (5 s HTTP, 10 s CLI probe), so doctor waits at most about 10 s.
- `doctor --json` includes the `quota` object per backend.
- `doctor --no-quota` skips all network calls and keeps the old fast behavior.

### MCP

- Each entry in the `list_backends` result carries `quota`:
  ```json
  "quota": { "level": "exhausted", "windows": [...], "balance": null,
             "runs_today": 3, "source": "wham/usage",
             "fetched_at": "...", "stale": false, "error": null }
  ```
- The tool description gains: "Each entry has a `quota` object; avoid backends
  whose quota.level is \"exhausted\"."

## Error handling

| Case | Result |
|---|---|
| Credential file missing or field absent | `Unknown`, "not logged in", no network call |
| Token past its expiry, or HTTP 401/403 | `Unknown`, "token expired, run `<cli>` once". No refresh attempted |
| Timeout / network down | `Unknown`. If a cached value exists it is shown with `stale = true` |
| Unexpected JSON | `Unknown`, "format changed". Raw body is never logged |
| Provider returns no quota data (e.g. enterprise plan, API-key login) | `Unknown`, "no quota data available" |
| CLI probe unparsable | `Unknown`. Probe timeout 10 s, then the process is killed |
| Rate-limit text in a failed run | `Exhausted` for 15 min |
| No chain candidate could run | error with per-backend reset times, nothing spawned |

### Security rules

- Credentials are read into memory only for the request and never stored in
  `QuotaStatus`, logs, errors, JSON or TUI. Credential structs do not derive `Debug`.
- Each credential is only sent to its own provider's host.
- The quota cache is in memory and never written to disk.

## Testing

No test performs network calls. `quota::refresh` returns local data under
`cfg!(test)`.

- **Parser tests**: sample payloads per provider (claude, codex, gemini, copilot,
  kilo, deepseek JSON, plus kiro `/usage` text). Includes malformed and missing-field
  variants.
- **Level tests**: 0, 79, 80 and 100 percent give Ok, Ok, Low and Exhausted. Balance
  `<= 0` gives Low. Gemini-style buckets are exhausted only when all are at 100.
- **Store tests**: run counter and day rollover, mark expiry, stale-on-error, mark
  survives a successful fetch, broadcast delivery.
- **Fallback tests**: `exhausted_hint`, failure-text extraction and the
  no-candidate error message.
- **Rate-limit detection test**: stderr samples are recognised.
- **Leak test**: serializing a `QuotaStatus` built after reading a fixture credential
  must not contain the credential string.
- **Manual end-to-end**: run `agentmux doctor` on the developer machine and check
  every installed backend's real output.

## Revision 2 changes

Research during planning changed these points from revision 1:

- **devin**: the CLI has no non-interactive usage command. `devin -p "/usage"` could
  be sent to the model and cost ACUs, so devin is local-counter only. *(Superseded in revision 3.)*
- **Balances are informational**: a zero balance shows yellow (`Low`) and never
  causes a skip. Kilo and DeepSeek can run free models with a zero balance.
  Insufficient-balance errors are caught by the rate-limit mark.
- **Rate-limit mark**: lasts 15 min and is not cleared by a fetch, because a
  provider can report spare quota while the CLI is still blocked. `r` clears it.
- **Doctor wait**: per-fetch timeouts instead of a 5 s total, so the 10 s kiro probe
  can finish.
- **Credentials**: copilot uses env tokens or `gh auth token`, deepseek uses
  `DEEPSEEK_API_KEY`, kilo host is `api.kilo.ai`.
- **MCP**: `serve` prefetches at startup, and `list_backends` refreshes values
  older than 60 s.

## Revision 3 changes

- **devin**: `/usage` reads the seat-management `GetUserStatus` RPC, which answers
  without a model call, so devin now shows daily/weekly windows and the extra-usage
  balance (see the table).
- **cline**: the account screen's credit balance comes from the Cline API with the
  token Cline stores in `providers.json`; shown as an informational balance.
- **opencode**: no quota exists for anonymous Zen models, so the row shows the model
  replies of the last 7 days from `opencode stats` as past usage (`used N msgs/7d`,
  never read as messages left). Detail says `no quota (usage only)` and names the top
  three models on one `models` line so its last rows stay visible. Stored as `QuotaStatus.usage`.
