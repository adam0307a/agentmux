# Per-backend Quota Visibility Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show every backend's own quota or balance in the TUI, `agentmux doctor` and MCP `list_backends`, and skip backends whose quota is known to be exhausted.

**Architecture:** A new `src/quota/` module holds one small provider file per quota source, a process-wide in-memory store with a broadcast channel, and display helpers. Fetches are event-driven: once at startup, after each backend run, on the Backends-tab `r` key, and when MCP `list_backends` finds data older than 60 s. `execute_backend` asks the store before each candidate and skips exhausted ones.

**Tech Stack:** Rust 2024, tokio, serde/serde_json, `ureq` 3 (rustls + json) for HTTP, ratatui for the TUI.

**Spec:** [docs/superpowers/specs/2026-12-09-agent-quota-design.md](../specs/2026-12-09-agent-quota-design.md) (revision 2)

## Prerequisite

The working tree holds uncommitted work in files this plan edits (`src/backends/mod.rs`, `src/main.rs`, `src/mcp/server.rs`, `src/tui/app.rs`, `src/tui/ui.rs` and others). Commit or stash that work **before Task 1**, so each task's commit contains only quota changes. Check with:

```bash
git status --short
```

Expected: no ` M` lines for files under `src/`.

## Global Constraints

- New dependency: `ureq = { version = "3", default-features = false, features = ["rustls", "json"] }`. No other new runtime dependency (no `chrono`, no `reqwest`, no `futures`).
- No test performs a network call or runs an external CLI. `quota::refresh` returns local data under `cfg!(test)`.
- Credentials never appear in `QuotaStatus`, logs, errors, JSON or TUI. Credential structs do not derive `Debug`.
- Each credential is sent only to its own provider's host.
- HTTP timeout 5 s per request. CLI probe timeout 10 s, with `kill_on_drop(true)`.
- `Unknown` never blocks a run. Only `Exhausted` is skipped.
- Balances never make a backend `Exhausted`. `<= 0` is `Low`.
- Rate-limit mark: 15 min (`DEFAULT_MARK_SECS = 900`), not cleared by fetches, cleared by `STORE.clear_marks()` (Backends-tab `r`).
- UI and CLI strings are English, matching the rest of agentmux.
- Every commit message ends with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Run tests with `cargo test`. Single test: `cargo test <name>`.

## File Structure

| File | Responsibility |
|---|---|
| `src/quota/mod.rs` (create) | Types, level rules, `FetchError`, dispatcher (`refresh`, `refresh_many`, `after_run`), `looks_rate_limited`, `exhausted_hint` |
| `src/quota/time.rs` (create) | `now_unix`, RFC 3339 parse/format, `format_until`, serde helper |
| `src/quota/store.rs` (create) | `QuotaStore` + global `STORE`: cache, run counter, marks, broadcast |
| `src/quota/http.rs` (create) | `get_json`, `post_json` with ureq, error mapping |
| `src/quota/creds.rs` (create) | Read each CLI's credential |
| `src/quota/display.rs` (create) | Table cell text, doctor cell, detail rows |
| `src/quota/{claude,codex,gemini,copilot,kilo,deepseek}.rs` (create) | HTTP providers: `SOURCE`, `parse`, `fetch` |
| `src/quota/kiro.rs` (create) | CLI probe provider |
| `src/main.rs` (modify) | `mod quota;`, doctor `QUOTA` column and `--no-quota` |
| `src/backends/mod.rs` (modify) | `BackendInfo.quota`, skip exhausted candidates, `after_run` hook |
| `src/skills.rs` (modify) | Add `quota: None` to its `BackendInfo` literal |
| `src/mcp/server.rs` (modify) | `list_backends` refresh + description, `serve` prefetch |
| `src/tui/mod.rs` (modify) | Quota forwarder, startup refresh |
| `src/tui/app.rs` (modify) | `RunEvent::QuotaUpdated`, `apply_quota`, `start_quota_refresh`, `r` key |
| `src/tui/ui.rs` (modify) | `QUOTA` column, Detail rows, hero count, footer hint |
| `Cargo.toml` (modify) | `ureq` dependency |

---

### Task 1: Quota types, level rules and time helpers

**Files:**
- Create: `src/quota/mod.rs`, `src/quota/time.rs`
- Modify: `src/main.rs:1-14` (module list)

**Interfaces:**
- Consumes: nothing.
- Produces:
  - `quota::QuotaLevel { Ok, Low, Exhausted, Unknown }` (Serialize lowercase, `Copy`, `PartialEq`)
  - `quota::QuotaWindow { label: String, used_percent: Option<f64>, resets_at_unix: Option<i64> }`
  - `quota::Balance { amount: f64, currency: String }`
  - `quota::QuotaStatus { level, windows, balance, runs_today: u32, source: String, fetched_at: Option<i64>, stale: bool, error: Option<String> }` + `QuotaStatus::unknown(source: &str, error: Option<String>, fetched_at: Option<i64>) -> QuotaStatus`
  - `quota::ProviderData { windows, balance, limit_reached: bool, exhaust_when_all: bool }` (`Default`)
  - `quota::FetchError { NotLoggedIn, TokenExpired, Http(u16), Network, Format, Unsupported }` + `reason(self, cli: &str) -> String`
  - `quota::compute_level(&ProviderData) -> QuotaLevel`
  - `quota::time::{now_unix() -> i64, parse_rfc3339(&str) -> Option<i64>, format_rfc3339(i64) -> String, format_until(reset: i64, now: i64) -> String, ser_opt_rfc3339}`
  - `quota::now_unix` re-export

- [ ] **Step 1: Register the module**

In `src/main.rs`, add `mod quota;` to the module list, keeping alphabetical order (between `mod process;` and `mod resolver;`):

```rust
mod process;
mod quota;
mod resolver;
```

- [ ] **Step 2: Write `src/quota/time.rs` with failing tests**

```rust
//! Small time helpers so the quota module needs no date-time crate.

use std::time::{SystemTime, UNIX_EPOCH};

/// Current time as unix seconds (0 if the clock is before 1970).
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Parse `YYYY-MM-DD`, or `YYYY-MM-DDTHH:MM:SS[.frac](Z|±HH:MM)`, into unix seconds.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let s = s.trim();
    let date = s.get(0..10)?;
    let mut parts = date.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let days = days_from_civil(y, m, d);
    let rest = &s[10..];
    if rest.is_empty() {
        return Some(days * 86_400);
    }
    let rest = rest.strip_prefix('T').or_else(|| rest.strip_prefix(' '))?;
    let hh: i64 = rest.get(0..2)?.parse().ok()?;
    let mm: i64 = rest.get(3..5)?.parse().ok()?;
    let ss: i64 = rest.get(6..8)?.parse().ok()?;
    let mut tail = rest.get(8..)?;
    if let Some(frac) = tail.strip_prefix('.') {
        let digits = frac.find(|c: char| !c.is_ascii_digit()).unwrap_or(frac.len());
        tail = &frac[digits..];
    }
    let offset = if tail.is_empty() || tail.eq_ignore_ascii_case("z") {
        0
    } else {
        let sign = match tail.as_bytes()[0] {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        let oh: i64 = tail.get(1..3)?.parse().ok()?;
        let om: i64 = tail.get(4..6)?.parse().ok()?;
        sign * (oh * 3600 + om * 60)
    };
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss - offset)
}

/// Format unix seconds as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn format_rfc3339(t: i64) -> String {
    let (y, m, d) = civil_from_days(t.div_euclid(86_400));
    let secs = t.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

/// Short "time until" text: `3d4h`, `2h14m`, `41m`, `now`.
pub fn format_until(reset: i64, now: i64) -> String {
    let secs = reset - now;
    if secs <= 0 {
        return "now".to_string();
    }
    let (d, h, m) = (secs / 86_400, (secs % 86_400) / 3600, (secs % 3600) / 60);
    if d > 0 {
        format!("{d}d{h}h")
    } else if h > 0 {
        format!("{h}h{m:02}m")
    } else {
        format!("{}m", m.max(1))
    }
}

/// Serde helper: `Option<i64>` unix seconds → RFC 3339 string or null.
pub fn ser_opt_rfc3339<S: serde::Serializer>(v: &Option<i64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(t) => s.serialize_some(&format_rfc3339(*t)),
        None => s.serialize_none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JAN_22_0900: i64 = 1_769_072_400; // 2026-01-22T09:00:00Z

    #[test]
    fn parses_utc_offset_fraction_and_date_only() {
        assert_eq!(parse_rfc3339("2026-01-22T09:00:00Z"), Some(JAN_22_0900));
        assert_eq!(parse_rfc3339("2026-01-22T12:00:00+03:00"), Some(JAN_22_0900));
        assert_eq!(parse_rfc3339("2026-01-22T09:00:00.123456+00:00"), Some(JAN_22_0900));
        assert_eq!(parse_rfc3339("2027-01-01"), Some(1_798_761_600));
        assert_eq!(parse_rfc3339("garbage"), None);
        assert_eq!(parse_rfc3339("2026-13-01"), None);
    }

    #[test]
    fn formats_round_trip() {
        assert_eq!(format_rfc3339(JAN_22_0900), "2026-01-22T09:00:00Z");
        assert_eq!(parse_rfc3339(&format_rfc3339(JAN_22_0900)), Some(JAN_22_0900));
    }

    #[test]
    fn formats_time_until() {
        assert_eq!(format_until(100, 100), "now");
        assert_eq!(format_until(130, 100), "1m");
        assert_eq!(format_until(100 + 41 * 60, 100), "41m");
        assert_eq!(format_until(100 + 2 * 3600 + 14 * 60, 100), "2h14m");
        assert_eq!(format_until(100 + 3 * 86_400 + 4 * 3600, 100), "3d4h");
    }
}
```

- [ ] **Step 3: Write `src/quota/mod.rs` with types and failing level tests**

```rust
//! Per-backend quota visibility.
//! Design: docs/superpowers/specs/2026-12-09-agent-quota-design.md

pub mod time;

use serde::Serialize;

pub use time::now_unix;

/// Traffic-light level for one backend's quota.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QuotaLevel {
    Ok,
    Low,
    Exhausted,
    Unknown,
}

/// One usage window (5h, 7d, monthly, a model bucket, ...).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QuotaWindow {
    pub label: String,
    pub used_percent: Option<f64>,
    #[serde(rename = "resets_at", serialize_with = "time::ser_opt_rfc3339")]
    pub resets_at_unix: Option<i64>,
}

/// Prepaid balance (Kilo, DeepSeek). Informational only.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Balance {
    pub amount: f64,
    pub currency: String,
}

/// What agentmux knows about one backend's quota. Holds no credential.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QuotaStatus {
    pub level: QuotaLevel,
    pub windows: Vec<QuotaWindow>,
    pub balance: Option<Balance>,
    pub runs_today: u32,
    pub source: String,
    #[serde(serialize_with = "time::ser_opt_rfc3339")]
    pub fetched_at: Option<i64>,
    pub stale: bool,
    pub error: Option<String>,
}

impl QuotaStatus {
    pub fn unknown(source: &str, error: Option<String>, fetched_at: Option<i64>) -> Self {
        Self {
            level: QuotaLevel::Unknown,
            windows: Vec::new(),
            balance: None,
            runs_today: 0,
            source: source.to_string(),
            fetched_at,
            stale: false,
            error,
        }
    }
}

/// Raw data one provider returned, before level rules are applied.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProviderData {
    pub windows: Vec<QuotaWindow>,
    pub balance: Option<Balance>,
    /// The provider says the limit is reached even if no window shows 100%.
    pub limit_reached: bool,
    /// Exhausted only when every window is at 100% (per-model buckets, e.g. Gemini).
    pub exhaust_when_all: bool,
}

/// Why a quota fetch produced no data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    NotLoggedIn,
    TokenExpired,
    Http(u16),
    Network,
    Format,
    Unsupported,
}

impl FetchError {
    /// Short human reason shown in the Detail panel and JSON `error`.
    pub fn reason(self, cli: &str) -> String {
        match self {
            FetchError::NotLoggedIn => "not logged in".to_string(),
            FetchError::TokenExpired => format!("token expired, run `{cli}` once"),
            FetchError::Http(code) => format!("http {code}"),
            FetchError::Network => "network error or timeout".to_string(),
            FetchError::Format => "format changed".to_string(),
            FetchError::Unsupported => "no quota data available".to_string(),
        }
    }
}

/// Apply the spec's level rules to one provider result.
pub fn compute_level(data: &ProviderData) -> QuotaLevel {
    if data.limit_reached {
        return QuotaLevel::Exhausted;
    }
    let used: Vec<f64> = data.windows.iter().filter_map(|w| w.used_percent).collect();
    if used.is_empty() {
        return match &data.balance {
            Some(b) if b.amount <= 0.0 => QuotaLevel::Low,
            Some(_) => QuotaLevel::Ok,
            None => QuotaLevel::Unknown,
        };
    }
    let max = used.iter().copied().fold(f64::MIN, f64::max);
    let min = used.iter().copied().fold(f64::MAX, f64::min);
    let exhausted = if data.exhaust_when_all { min >= 100.0 } else { max >= 100.0 };
    if exhausted {
        QuotaLevel::Exhausted
    } else if max >= 80.0 {
        QuotaLevel::Low
    } else {
        QuotaLevel::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(pct: f64) -> QuotaWindow {
        QuotaWindow { label: "5h".into(), used_percent: Some(pct), resets_at_unix: None }
    }

    fn data(windows: Vec<QuotaWindow>) -> ProviderData {
        ProviderData { windows, ..Default::default() }
    }

    #[test]
    fn level_thresholds() {
        assert_eq!(compute_level(&data(vec![win(0.0)])), QuotaLevel::Ok);
        assert_eq!(compute_level(&data(vec![win(79.0)])), QuotaLevel::Ok);
        assert_eq!(compute_level(&data(vec![win(80.0)])), QuotaLevel::Low);
        assert_eq!(compute_level(&data(vec![win(100.0)])), QuotaLevel::Exhausted);
        assert_eq!(compute_level(&data(vec![win(10.0), win(100.0)])), QuotaLevel::Exhausted);
        assert_eq!(compute_level(&ProviderData::default()), QuotaLevel::Unknown);
    }

    #[test]
    fn limit_reached_and_all_windows_rule() {
        let mut d = data(vec![win(5.0)]);
        d.limit_reached = true;
        assert_eq!(compute_level(&d), QuotaLevel::Exhausted);

        let mut per_model = data(vec![win(100.0), win(40.0)]);
        per_model.exhaust_when_all = true;
        assert_eq!(compute_level(&per_model), QuotaLevel::Low);
        per_model.windows[1] = win(100.0);
        assert_eq!(compute_level(&per_model), QuotaLevel::Exhausted);
    }

    #[test]
    fn balance_is_informational() {
        let mut d = ProviderData::default();
        d.balance = Some(Balance { amount: 0.0, currency: "USD".into() });
        assert_eq!(compute_level(&d), QuotaLevel::Low);
        d.balance = Some(Balance { amount: 4.2, currency: "USD".into() });
        assert_eq!(compute_level(&d), QuotaLevel::Ok);
    }

    #[test]
    fn serializes_level_lowercase_and_times_as_rfc3339() {
        let mut s = QuotaStatus::unknown("oauth/usage", None, Some(1_769_072_400));
        s.level = QuotaLevel::Exhausted;
        s.windows.push(QuotaWindow {
            label: "5h".into(),
            used_percent: Some(100.0),
            resets_at_unix: Some(1_769_072_400),
        });
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["level"], "exhausted");
        assert_eq!(json["fetched_at"], "2026-01-22T09:00:00Z");
        assert_eq!(json["windows"][0]["resets_at"], "2026-01-22T09:00:00Z");
    }
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test quota::`
Expected: all tests in `quota::tests` and `quota::time::tests` PASS. Dead-code warnings for unused items are expected until later tasks.

- [ ] **Step 5: Commit**

```bash
git add src/main.rs src/quota/mod.rs src/quota/time.rs
git commit -m "feat(quota): add quota types, level rules and time helpers

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 2: Quota store (cache, run counter, rate-limit marks, broadcast)

**Files:**
- Create: `src/quota/store.rs`
- Modify: `src/quota/mod.rs` (add `pub mod store;`, `pub use store::STORE;`, `cli_name`)

**Interfaces:**
- Consumes: Task 1 types, `compute_level`, `FetchError::reason`.
- Produces:
  - `quota::store::DEFAULT_MARK_SECS: i64 = 900`
  - `quota::store::QuotaStore` with:
    - `new() -> Self`
    - `subscribe(&self) -> tokio::sync::broadcast::Receiver<(BackendKind, QuotaStatus)>`
    - `record_run(&self, backend: BackendKind, now: i64)`
    - `mark_exhausted(&self, backend: BackendKind, reset_at: Option<i64>, now: i64)`
    - `clear_marks(&self)`
    - `apply_fetch(&self, backend: BackendKind, source: &str, result: Result<ProviderData, FetchError>, now: i64) -> QuotaStatus`
    - `apply_local(&self, backend: BackendKind, now: i64) -> QuotaStatus`
    - `current(&self, backend: BackendKind, now: i64) -> Option<QuotaStatus>`
    - `needs_refresh(&self, backend: BackendKind, now: i64, max_age_secs: i64) -> bool`
  - `quota::STORE: LazyLock<QuotaStore>` (global)
  - `quota::cli_name(BackendKind) -> &'static str`

- [ ] **Step 1: Add module lines and `cli_name` to `src/quota/mod.rs`**

Below `pub mod time;`:

```rust
pub mod store;
```

Below `pub use time::now_unix;`:

```rust
pub use store::STORE;

use crate::backends::BackendKind;

/// The executable name a user would run to re-login (`claude`, `kiro-cli`, ...).
pub fn cli_name(backend: BackendKind) -> &'static str {
    backend.binary_candidates().first().copied().unwrap_or("cli")
}
```

- [ ] **Step 2: Write `src/quota/store.rs` with failing tests**

```rust
//! Process-wide quota cache. In memory only, never written to disk.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use tokio::sync::broadcast;

use super::{FetchError, ProviderData, QuotaLevel, QuotaStatus, QuotaWindow, cli_name, compute_level};
use crate::backends::BackendKind;

/// How long a rate-limit error locks a backend out when no reset time is known.
pub const DEFAULT_MARK_SECS: i64 = 15 * 60;

#[derive(Debug, Default)]
struct Entry {
    fetched: Option<QuotaStatus>,
    marked_until: Option<i64>,
    runs_day: i64,
    runs: u32,
}

pub struct QuotaStore {
    entries: Mutex<HashMap<BackendKind, Entry>>,
    tx: broadcast::Sender<(BackendKind, QuotaStatus)>,
}

pub static STORE: LazyLock<QuotaStore> = LazyLock::new(QuotaStore::new);

impl Default for QuotaStore {
    fn default() -> Self {
        Self::new()
    }
}

impl QuotaStore {
    pub fn new() -> Self {
        let (tx, _rx) = broadcast::channel(64);
        Self { entries: Mutex::new(HashMap::new()), tx }
    }

    /// Every status change is broadcast here (the TUI forwards it to its event loop).
    pub fn subscribe(&self) -> broadcast::Receiver<(BackendKind, QuotaStatus)> {
        self.tx.subscribe()
    }

    pub fn record_run(&self, backend: BackendKind, now: i64) {
        let mut map = self.lock();
        let e = map.entry(backend).or_default();
        let day = now.div_euclid(86_400);
        if e.runs_day != day {
            e.runs_day = day;
            e.runs = 0;
        }
        e.runs += 1;
    }

    pub fn mark_exhausted(&self, backend: BackendKind, reset_at: Option<i64>, now: i64) {
        let status = {
            let mut map = self.lock();
            let e = map.entry(backend).or_default();
            e.marked_until = Some(reset_at.filter(|t| *t > now).unwrap_or(now + DEFAULT_MARK_SECS));
            view(e, now)
        };
        let _ = self.tx.send((backend, status));
    }

    pub fn clear_marks(&self) {
        for e in self.lock().values_mut() {
            e.marked_until = None;
        }
    }

    pub fn apply_fetch(
        &self,
        backend: BackendKind,
        source: &str,
        result: Result<ProviderData, FetchError>,
        now: i64,
    ) -> QuotaStatus {
        let status = {
            let mut map = self.lock();
            let e = map.entry(backend).or_default();
            let fetched = match result {
                Ok(data) => QuotaStatus {
                    level: compute_level(&data),
                    windows: data.windows,
                    balance: data.balance,
                    runs_today: 0,
                    source: source.to_string(),
                    fetched_at: Some(now),
                    stale: false,
                    error: None,
                },
                Err(err) => {
                    let reason = err.reason(cli_name(backend));
                    match e.fetched.take() {
                        Some(prev) if !prev.windows.is_empty() || prev.balance.is_some() => {
                            QuotaStatus { stale: true, error: Some(reason), ..prev }
                        }
                        _ => QuotaStatus::unknown(source, Some(reason), Some(now)),
                    }
                }
            };
            e.fetched = Some(fetched);
            view(e, now)
        };
        let _ = self.tx.send((backend, status.clone()));
        status
    }

    /// Backends without a quota API: keep only the local counter and marks.
    pub fn apply_local(&self, backend: BackendKind, now: i64) -> QuotaStatus {
        let status = {
            let mut map = self.lock();
            let e = map.entry(backend).or_default();
            e.fetched = Some(QuotaStatus::unknown("local", None, Some(now)));
            view(e, now)
        };
        let _ = self.tx.send((backend, status.clone()));
        status
    }

    /// `None` until anything is known about `backend` in this process.
    pub fn current(&self, backend: BackendKind, now: i64) -> Option<QuotaStatus> {
        self.lock().get(&backend).map(|e| view(e, now))
    }

    pub fn needs_refresh(&self, backend: BackendKind, now: i64, max_age_secs: i64) -> bool {
        match self.lock().get(&backend).and_then(|e| e.fetched.as_ref()).and_then(|s| s.fetched_at) {
            Some(t) => now - t >= max_age_secs,
            None => true,
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<BackendKind, Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The status a reader sees: fetched data + today's counter + an active mark.
fn view(e: &Entry, now: i64) -> QuotaStatus {
    let mut s = e.fetched.clone().unwrap_or_else(|| QuotaStatus::unknown("local", None, None));
    s.runs_today = if e.runs_day == now.div_euclid(86_400) { e.runs } else { 0 };
    if let Some(until) = e.marked_until.filter(|u| *u > now) {
        s.level = QuotaLevel::Exhausted;
        s.windows.insert(
            0,
            QuotaWindow {
                label: "rate-limit".to_string(),
                used_percent: Some(100.0),
                resets_at_unix: Some(until),
            },
        );
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quota::Balance;

    const NOW: i64 = 1_769_072_400;

    fn ok_data(pct: f64) -> ProviderData {
        ProviderData {
            windows: vec![QuotaWindow { label: "5h".into(), used_percent: Some(pct), resets_at_unix: None }],
            ..Default::default()
        }
    }

    #[test]
    fn counts_runs_per_day() {
        let store = QuotaStore::new();
        assert!(store.current(BackendKind::Claude, NOW).is_none());
        store.record_run(BackendKind::Claude, NOW);
        store.record_run(BackendKind::Claude, NOW + 10);
        assert_eq!(store.current(BackendKind::Claude, NOW + 10).unwrap().runs_today, 2);
        assert_eq!(store.current(BackendKind::Claude, NOW + 86_400).unwrap().runs_today, 0);
        store.record_run(BackendKind::Claude, NOW + 86_400);
        assert_eq!(store.current(BackendKind::Claude, NOW + 86_400).unwrap().runs_today, 1);
    }

    #[test]
    fn mark_expires_and_survives_successful_fetch() {
        let store = QuotaStore::new();
        store.mark_exhausted(BackendKind::Codex, None, NOW);
        let s = store.current(BackendKind::Codex, NOW).unwrap();
        assert_eq!(s.level, QuotaLevel::Exhausted);
        assert_eq!(s.windows[0].resets_at_unix, Some(NOW + DEFAULT_MARK_SECS));

        let after_fetch = store.apply_fetch(BackendKind::Codex, "wham/usage", Ok(ok_data(30.0)), NOW + 5);
        assert_eq!(after_fetch.level, QuotaLevel::Exhausted);

        let later = store.current(BackendKind::Codex, NOW + DEFAULT_MARK_SECS + 1).unwrap();
        assert_eq!(later.level, QuotaLevel::Ok);
    }

    #[test]
    fn clear_marks_unblocks() {
        let store = QuotaStore::new();
        store.mark_exhausted(BackendKind::Gemini, Some(NOW + 3600), NOW);
        store.clear_marks();
        assert_eq!(store.current(BackendKind::Gemini, NOW).unwrap().level, QuotaLevel::Unknown);
    }

    #[test]
    fn error_keeps_previous_data_as_stale() {
        let store = QuotaStore::new();
        store.apply_fetch(BackendKind::Claude, "oauth/usage", Ok(ok_data(62.0)), NOW);
        let s = store.apply_fetch(BackendKind::Claude, "oauth/usage", Err(FetchError::Network), NOW + 60);
        assert!(s.stale);
        assert_eq!(s.windows[0].used_percent, Some(62.0));
        assert_eq!(s.error.as_deref(), Some("network error or timeout"));
    }

    #[test]
    fn error_without_previous_data_is_unknown_with_reason() {
        let store = QuotaStore::new();
        let s = store.apply_fetch(BackendKind::Claude, "oauth/usage", Err(FetchError::TokenExpired), NOW);
        assert_eq!(s.level, QuotaLevel::Unknown);
        assert_eq!(s.error.as_deref(), Some("token expired, run `claude` once"));
    }

    #[test]
    fn balance_fetch_and_refresh_age() {
        let store = QuotaStore::new();
        assert!(store.needs_refresh(BackendKind::Kilo, NOW, 60));
        let data = ProviderData { balance: Some(Balance { amount: 4.2, currency: "USD".into() }), ..Default::default() };
        store.apply_fetch(BackendKind::Kilo, "profile/balance", Ok(data), NOW);
        assert!(!store.needs_refresh(BackendKind::Kilo, NOW + 59, 60));
        assert!(store.needs_refresh(BackendKind::Kilo, NOW + 60, 60));
    }

    #[test]
    fn broadcasts_updates() {
        let store = QuotaStore::new();
        let mut rx = store.subscribe();
        store.apply_local(BackendKind::Opencode, NOW);
        let (backend, status) = rx.try_recv().unwrap();
        assert_eq!(backend, BackendKind::Opencode);
        assert_eq!(status.source, "local");
    }
}
```

- [ ] **Step 3: Run the tests**

Run: `cargo test quota::store`
Expected: 7 tests PASS.

- [ ] **Step 4: Commit**

```bash
git add src/quota/mod.rs src/quota/store.rs
git commit -m "feat(quota): add in-memory quota store with run counter and rate-limit marks

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 3: HTTP helper and credential readers

**Files:**
- Modify: `Cargo.toml` (`[dependencies]`)
- Create: `src/quota/http.rs`, `src/quota/creds.rs`
- Modify: `src/quota/mod.rs` (add `pub mod http;`, `pub mod creds;`)

**Interfaces:**
- Consumes: `FetchError`.
- Produces:
  - `quota::http::get_json(url: &str, headers: &[(&str, &str)]) -> Result<serde_json::Value, FetchError>`
  - `quota::http::post_json(url: &str, headers: &[(&str, &str)], body: &serde_json::Value) -> Result<serde_json::Value, FetchError>`
  - `quota::creds::claude_token(home: &Path, now: i64) -> Result<String, FetchError>`
  - `quota::creds::CodexAuth { access_token: String, account_id: Option<String> }` + `codex_auth(home: &Path) -> Result<CodexAuth, FetchError>`
  - `quota::creds::gemini_token(home: &Path, now: i64) -> Result<String, FetchError>`
  - `quota::creds::kilo_token(home: &Path, now: i64) -> Result<String, FetchError>`
  - `quota::creds::copilot_token(env: impl Fn(&str) -> Option<String>, gh: impl FnOnce() -> Option<String>) -> Result<String, FetchError>`
  - `quota::creds::gh_auth_token() -> Option<String>`
  - `quota::creds::deepseek_key(env: impl Fn(&str) -> Option<String>) -> Result<String, FetchError>`
  - `quota::creds::real_env(key: &str) -> Option<String>`

- [ ] **Step 1: Record the release binary size before the new dependency**

Run: `cargo build --release` then `ls -l target/release/agentmux.exe` (or `target/release/agentmux` on Unix).
Write the byte count down; Task 12 compares against it.

- [ ] **Step 2: Add `ureq` to `Cargo.toml`**

In `[dependencies]`, after `uuid`:

```toml
ureq = { version = "3", default-features = false, features = ["rustls", "json"] }
```

Run: `cargo build`
Expected: builds.

- [ ] **Step 3: Write `src/quota/http.rs`**

```rust
//! Blocking JSON HTTP helpers. Call only inside `tokio::task::spawn_blocking`.

use std::time::Duration;

use serde_json::Value;

use super::FetchError;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into()
}

fn map_err(err: ureq::Error) -> FetchError {
    match err {
        ureq::Error::StatusCode(401 | 403) => FetchError::TokenExpired,
        ureq::Error::StatusCode(code) => FetchError::Http(code),
        _ => FetchError::Network,
    }
}

pub fn get_json(url: &str, headers: &[(&str, &str)]) -> Result<Value, FetchError> {
    let mut req = agent().get(url);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut resp = req.call().map_err(map_err)?;
    resp.body_mut().read_json::<Value>().map_err(|_| FetchError::Format)
}

pub fn post_json(url: &str, headers: &[(&str, &str)], body: &Value) -> Result<Value, FetchError> {
    let mut req = agent().post(url);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut resp = req.send_json(body).map_err(map_err)?;
    resp.body_mut().read_json::<Value>().map_err(|_| FetchError::Format)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_auth_failures_to_token_expired() {
        assert_eq!(map_err(ureq::Error::StatusCode(401)), FetchError::TokenExpired);
        assert_eq!(map_err(ureq::Error::StatusCode(403)), FetchError::TokenExpired);
        assert_eq!(map_err(ureq::Error::StatusCode(500)), FetchError::Http(500));
    }
}
```

If `ureq` 3's builder or error names differ in the resolved version, check them with `cargo doc -p ureq --open` and adjust only these two functions; keep the public signatures above unchanged.

- [ ] **Step 4: Write `src/quota/creds.rs` with failing tests**

```rust
//! Read each CLI's own credential. Values are never logged or stored.

use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

use super::FetchError;

fn read_json(path: &Path) -> Result<Value, FetchError> {
    let text = std::fs::read_to_string(path).map_err(|_| FetchError::NotLoggedIn)?;
    serde_json::from_str(&text).map_err(|_| FetchError::Format)
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for key in path {
        cur = cur.get(*key)?;
    }
    cur.as_str().filter(|s| !s.is_empty())
}

/// Accepts seconds or milliseconds since the epoch.
fn check_expiry(raw: Option<i64>, now: i64) -> Result<(), FetchError> {
    let Some(raw) = raw else { return Ok(()) };
    let secs = if raw > 100_000_000_000 { raw / 1000 } else { raw };
    if secs <= now { Err(FetchError::TokenExpired) } else { Ok(()) }
}

fn clean(v: Option<String>) -> Option<String> {
    v.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

pub fn claude_token(home: &Path, now: i64) -> Result<String, FetchError> {
    let v = read_json(&home.join(".claude").join(".credentials.json"))?;
    let oauth = v.get("claudeAiOauth").ok_or(FetchError::NotLoggedIn)?;
    check_expiry(oauth.get("expiresAt").and_then(Value::as_i64), now)?;
    str_at(oauth, &["accessToken"]).map(String::from).ok_or(FetchError::NotLoggedIn)
}

/// Codex ChatGPT login. No `Debug`, so it cannot be printed by accident.
pub struct CodexAuth {
    pub access_token: String,
    pub account_id: Option<String>,
}

pub fn codex_auth(home: &Path) -> Result<CodexAuth, FetchError> {
    let v = read_json(&home.join(".codex").join("auth.json"))?;
    // API-key logins have no `tokens`; wham/usage only serves ChatGPT logins.
    let access_token = str_at(&v, &["tokens", "access_token"]).ok_or(FetchError::Unsupported)?.to_string();
    Ok(CodexAuth {
        access_token,
        account_id: str_at(&v, &["tokens", "account_id"]).map(String::from),
    })
}

pub fn gemini_token(home: &Path, now: i64) -> Result<String, FetchError> {
    let v = read_json(&home.join(".gemini").join("oauth_creds.json"))?;
    check_expiry(v.get("expiry_date").and_then(Value::as_i64), now)?;
    str_at(&v, &["access_token"]).map(String::from).ok_or(FetchError::NotLoggedIn)
}

pub fn kilo_token(home: &Path, now: i64) -> Result<String, FetchError> {
    let v = read_json(&home.join(".local").join("share").join("kilo").join("auth.json"))?;
    let kilo = v.get("kilo").ok_or(FetchError::NotLoggedIn)?;
    check_expiry(kilo.get("expires").and_then(Value::as_i64), now)?;
    str_at(kilo, &["access"]).map(String::from).ok_or(FetchError::NotLoggedIn)
}

/// Copilot CLI token order: COPILOT_GITHUB_TOKEN, GH_TOKEN, GITHUB_TOKEN, then `gh auth token`.
pub fn copilot_token(
    env: impl Fn(&str) -> Option<String>,
    gh: impl FnOnce() -> Option<String>,
) -> Result<String, FetchError> {
    for key in ["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"] {
        if let Some(t) = clean(env(key)) {
            return Ok(t);
        }
    }
    clean(gh()).ok_or(FetchError::NotLoggedIn)
}

pub fn gh_auth_token() -> Option<String> {
    let out = Command::new("gh")
        .args(["auth", "token"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn deepseek_key(env: impl Fn(&str) -> Option<String>) -> Result<String, FetchError> {
    clean(env("DEEPSEEK_API_KEY")).ok_or(FetchError::NotLoggedIn)
}

pub fn real_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_769_072_400;

    fn write(home: &Path, rel: &[&str], body: &str) {
        let mut path = home.to_path_buf();
        for part in rel {
            path.push(part);
        }
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    #[test]
    fn claude_token_reads_and_checks_expiry() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(claude_token(dir.path(), NOW).unwrap_err(), FetchError::NotLoggedIn);
        let future_ms = (NOW + 3600) * 1000;
        write(dir.path(), &[".claude", ".credentials.json"],
            &format!(r#"{{"claudeAiOauth":{{"accessToken":"tok-a","expiresAt":{future_ms}}}}}"#));
        assert_eq!(claude_token(dir.path(), NOW).unwrap(), "tok-a");
        assert_eq!(claude_token(dir.path(), NOW + 7200).unwrap_err(), FetchError::TokenExpired);
    }

    #[test]
    fn codex_api_key_login_is_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &[".codex", "auth.json"], r#"{"auth_mode":"apikey","OPENAI_API_KEY":"x"}"#);
        assert_eq!(codex_auth(dir.path()).err(), Some(FetchError::Unsupported));
        write(dir.path(), &[".codex", "auth.json"],
            r#"{"tokens":{"access_token":"tok-c","account_id":"acct"}}"#);
        let auth = codex_auth(dir.path()).ok().unwrap();
        assert_eq!(auth.access_token, "tok-c");
        assert_eq!(auth.account_id.as_deref(), Some("acct"));
    }

    #[test]
    fn kilo_expiry_accepts_seconds_and_millis() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &[".local", "share", "kilo", "auth.json"],
            &format!(r#"{{"kilo":{{"type":"oauth","access":"tok-k","expires":{}}}}}"#, NOW + 60));
        assert_eq!(kilo_token(dir.path(), NOW).unwrap(), "tok-k");
        write(dir.path(), &[".local", "share", "kilo", "auth.json"],
            &format!(r#"{{"kilo":{{"type":"oauth","access":"tok-k","expires":{}}}}}"#, (NOW - 60) * 1000));
        assert_eq!(kilo_token(dir.path(), NOW).unwrap_err(), FetchError::TokenExpired);
    }

    #[test]
    fn gemini_token_reads_access_token() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &[".gemini", "oauth_creds.json"],
            &format!(r#"{{"access_token":"tok-g","expiry_date":{}}}"#, (NOW + 60) * 1000));
        assert_eq!(gemini_token(dir.path(), NOW).unwrap(), "tok-g");
    }

    #[test]
    fn copilot_token_order_and_gh_fallback() {
        let env = |k: &str| (k == "GH_TOKEN").then(|| " tok-gh-env ".to_string());
        assert_eq!(copilot_token(env, || None).unwrap(), "tok-gh-env");
        assert_eq!(copilot_token(|_| None, || Some("tok-cli\n".into())).unwrap(), "tok-cli");
        assert_eq!(copilot_token(|_| None, || None).unwrap_err(), FetchError::NotLoggedIn);
    }

    #[test]
    fn deepseek_key_from_env() {
        assert_eq!(deepseek_key(|_| Some("sk-1".into())).unwrap(), "sk-1");
        assert_eq!(deepseek_key(|_| None).unwrap_err(), FetchError::NotLoggedIn);
    }
}
```

- [ ] **Step 5: Register modules**

In `src/quota/mod.rs`, below `pub mod store;`:

```rust
pub mod creds;
pub mod http;
```

- [ ] **Step 6: Run the tests**

Run: `cargo test quota::`
Expected: all quota tests PASS, including `quota::http::tests` and `quota::creds::tests`.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml Cargo.lock src/quota/mod.rs src/quota/http.rs src/quota/creds.rs
git commit -m "feat(quota): add ureq JSON helpers and per-CLI credential readers

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 4: Claude and Codex providers

**Files:**
- Create: `src/quota/claude.rs`, `src/quota/codex.rs`
- Modify: `src/quota/mod.rs` (add `pub mod claude;`, `pub mod codex;`)

**Interfaces:**
- Consumes: `ProviderData`, `QuotaWindow`, `FetchError`, `time::parse_rfc3339`, `http::get_json`, `creds::{claude_token, codex_auth}`.
- Produces (each provider file uses this same shape):
  - `pub const SOURCE: &str`
  - `pub fn parse(v: &serde_json::Value, now: i64) -> Result<ProviderData, FetchError>`
  - `pub fn fetch(home: &std::path::Path, now: i64) -> Result<ProviderData, FetchError>` (blocking)

- [ ] **Step 1: Write `src/quota/claude.rs` with failing tests**

```rust
//! Claude Code subscription usage (5h / 7d windows).

use std::path::Path;

use serde_json::Value;

use super::time::parse_rfc3339;
use super::{FetchError, ProviderData, QuotaWindow, creds, http};

pub const SOURCE: &str = "oauth/usage";
const URL: &str = "https://api.anthropic.com/api/oauth/usage";

pub fn parse(v: &Value, _now: i64) -> Result<ProviderData, FetchError> {
    let obj = v.as_object().ok_or(FetchError::Format)?;
    let mut windows = Vec::new();
    for (key, label) in [
        ("five_hour", "5h"),
        ("seven_day", "7d"),
        ("seven_day_opus", "7d opus"),
        ("seven_day_sonnet", "7d sonnet"),
    ] {
        let Some(w) = obj.get(key).filter(|w| w.is_object()) else { continue };
        windows.push(QuotaWindow {
            label: label.to_string(),
            used_percent: w.get("utilization").and_then(Value::as_f64),
            resets_at_unix: w.get("resets_at").and_then(Value::as_str).and_then(parse_rfc3339),
        });
    }
    if windows.is_empty() {
        // Enterprise plans answer with no windows.
        return Err(FetchError::Unsupported);
    }
    Ok(ProviderData { windows, ..Default::default() })
}

pub fn fetch(home: &Path, now: i64) -> Result<ProviderData, FetchError> {
    let token = creds::claude_token(home, now)?;
    let auth = format!("Bearer {token}");
    let v = http::get_json(
        URL,
        &[
            ("Authorization", auth.as_str()),
            ("anthropic-beta", "oauth-2025-04-20"),
            ("Accept", "application/json"),
            ("User-Agent", "agentmux"),
        ],
    )?;
    parse(&v, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_windows_and_skips_null_ones() {
        let v = json!({
            "five_hour": {"utilization": 8.0, "resets_at": "2026-01-22T09:00:00Z"},
            "seven_day": {"utilization": 77.0, "resets_at": "2026-01-25T00:00:00Z"},
            "seven_day_opus": null,
            "extra_usage": {"is_enabled": false}
        });
        let d = parse(&v, 0).unwrap();
        assert_eq!(d.windows.len(), 2);
        assert_eq!(d.windows[0].label, "5h");
        assert_eq!(d.windows[0].used_percent, Some(8.0));
        assert_eq!(d.windows[0].resets_at_unix, Some(1_769_072_400));
        assert_eq!(d.windows[1].used_percent, Some(77.0));
    }

    #[test]
    fn empty_or_wrong_shape() {
        assert_eq!(parse(&json!({}), 0).unwrap_err(), FetchError::Unsupported);
        assert_eq!(parse(&json!([1, 2]), 0).unwrap_err(), FetchError::Format);
    }
}
```

- [ ] **Step 2: Write `src/quota/codex.rs` with failing tests**

```rust
//! Codex (ChatGPT login) rate limits: primary (5h) and secondary (weekly) windows.

use std::path::Path;

use serde_json::Value;

use super::{FetchError, ProviderData, QuotaWindow, creds, http};

pub const SOURCE: &str = "wham/usage";
const URL: &str = "https://chatgpt.com/backend-api/wham/usage";

fn window_label(secs: i64) -> String {
    if secs >= 86_400 { format!("{}d", secs / 86_400) } else { format!("{}h", (secs / 3600).max(1)) }
}

pub fn parse(v: &Value, now: i64) -> Result<ProviderData, FetchError> {
    let rl = v.get("rate_limit").filter(|r| r.is_object()).ok_or(FetchError::Format)?;
    let mut windows = Vec::new();
    for (key, default_label) in [("primary_window", "5h"), ("secondary_window", "weekly")] {
        let Some(w) = rl.get(key).filter(|w| w.is_object()) else { continue };
        let label = w
            .get("limit_window_seconds")
            .and_then(Value::as_i64)
            .map(window_label)
            .unwrap_or_else(|| default_label.to_string());
        let reset = w
            .get("reset_at")
            .and_then(Value::as_i64)
            .or_else(|| w.get("reset_after_seconds").and_then(Value::as_i64).map(|s| now + s));
        windows.push(QuotaWindow {
            label,
            used_percent: w.get("used_percent").and_then(Value::as_f64),
            resets_at_unix: reset,
        });
    }
    if windows.is_empty() {
        return Err(FetchError::Unsupported);
    }
    Ok(ProviderData {
        windows,
        limit_reached: rl.get("limit_reached").and_then(Value::as_bool).unwrap_or(false),
        ..Default::default()
    })
}

pub fn fetch(home: &Path, now: i64) -> Result<ProviderData, FetchError> {
    let auth = creds::codex_auth(home)?;
    let bearer = format!("Bearer {}", auth.access_token);
    let mut headers: Vec<(&str, &str)> = vec![
        ("Authorization", bearer.as_str()),
        ("Accept", "application/json"),
        ("User-Agent", "agentmux"),
    ];
    if let Some(id) = auth.account_id.as_deref() {
        headers.push(("chatgpt-account-id", id));
    }
    let v = http::get_json(URL, &headers)?;
    parse(&v, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_primary_and_secondary() {
        let v = json!({
            "plan_type": "plus",
            "rate_limit": {
                "allowed": true,
                "limit_reached": false,
                "primary_window": {"used_percent": 42, "limit_window_seconds": 18000, "reset_after_seconds": 600, "reset_at": 1769072400},
                "secondary_window": {"used_percent": 12.5, "limit_window_seconds": 604800, "reset_after_seconds": 3600}
            }
        });
        let d = parse(&v, 1_000).unwrap();
        assert_eq!(d.windows[0].label, "5h");
        assert_eq!(d.windows[0].used_percent, Some(42.0));
        assert_eq!(d.windows[0].resets_at_unix, Some(1_769_072_400));
        assert_eq!(d.windows[1].label, "7d");
        assert_eq!(d.windows[1].resets_at_unix, Some(4_600));
        assert!(!d.limit_reached);
    }

    #[test]
    fn limit_reached_flag_and_missing_shape() {
        let v = json!({"rate_limit": {"limit_reached": true, "primary_window": {"used_percent": 99}}});
        assert!(parse(&v, 0).unwrap().limit_reached);
        assert_eq!(parse(&json!({"plan_type": "free"}), 0).unwrap_err(), FetchError::Format);
        assert_eq!(parse(&json!({"rate_limit": {}}), 0).unwrap_err(), FetchError::Unsupported);
    }
}
```

- [ ] **Step 3: Register modules**

In `src/quota/mod.rs`, below `pub mod time;`:

```rust
pub mod claude;
pub mod codex;
```

- [ ] **Step 4: Run the tests**

Run: `cargo test quota::claude quota::codex` (run them as two commands if your cargo accepts only one filter: `cargo test quota::claude` then `cargo test quota::codex`)
Expected: 4 tests PASS.

- [ ] **Step 5: Commit**

```bash
git add src/quota/mod.rs src/quota/claude.rs src/quota/codex.rs
git commit -m "feat(quota): add Claude and Codex usage providers

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 5: Gemini and Copilot providers

**Files:**
- Create: `src/quota/gemini.rs`, `src/quota/copilot.rs`
- Modify: `src/quota/mod.rs` (add `pub mod gemini;`, `pub mod copilot;`)

**Interfaces:**
- Consumes: same as Task 4, plus `http::post_json`, `creds::{gemini_token, copilot_token, gh_auth_token, real_env}`.
- Produces: `gemini::{SOURCE, parse, parse_project, fetch}`, `copilot::{SOURCE, parse, fetch}` with the provider shape from Task 4. `gemini::parse_project(v: &Value) -> Option<String>`.

- [ ] **Step 1: Write `src/quota/gemini.rs` with failing tests**

```rust
//! Gemini CLI (Google login) per-model request quota via the Code Assist API.

use std::path::Path;

use serde_json::{Value, json};

use super::time::parse_rfc3339;
use super::{FetchError, ProviderData, QuotaWindow, creds, http};

pub const SOURCE: &str = "retrieveUserQuota";
const BASE: &str = "https://cloudcode-pa.googleapis.com/v1internal";

/// `cloudaicompanionProject` is a string or an object with `id`.
pub fn parse_project(v: &Value) -> Option<String> {
    match v.get("cloudaicompanionProject")? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        other => other.get("id").and_then(Value::as_str).map(String::from),
    }
}

pub fn parse(v: &Value, _now: i64) -> Result<ProviderData, FetchError> {
    let buckets = v.get("buckets").and_then(Value::as_array).ok_or(FetchError::Format)?;
    let mut windows = Vec::new();
    for b in buckets {
        let (Some(model), Some(frac)) = (
            b.get("modelId").and_then(Value::as_str),
            b.get("remainingFraction").and_then(Value::as_f64),
        ) else {
            continue;
        };
        windows.push(QuotaWindow {
            label: model.to_string(),
            used_percent: Some(((1.0 - frac) * 100.0).clamp(0.0, 100.0)),
            resets_at_unix: b.get("resetTime").and_then(Value::as_str).and_then(parse_rfc3339),
        });
    }
    if windows.is_empty() {
        return Err(FetchError::Unsupported);
    }
    // Gemini falls back to another model when one bucket is empty.
    Ok(ProviderData { windows, exhaust_when_all: true, ..Default::default() })
}

pub fn fetch(home: &Path, now: i64) -> Result<ProviderData, FetchError> {
    let token = creds::gemini_token(home, now)?;
    let bearer = format!("Bearer {token}");
    let headers = [("Authorization", bearer.as_str()), ("User-Agent", "agentmux")];
    let env_project = creds::real_env("GOOGLE_CLOUD_PROJECT")
        .or_else(|| creds::real_env("GOOGLE_CLOUD_PROJECT_ID"))
        .filter(|p| !p.trim().is_empty());
    let load = http::post_json(
        &format!("{BASE}:loadCodeAssist"),
        &headers,
        &json!({
            "cloudaicompanionProject": env_project,
            "metadata": {
                "ideType": "IDE_UNSPECIFIED",
                "platform": "PLATFORM_UNSPECIFIED",
                "pluginType": "GEMINI",
                "duetProject": env_project
            }
        }),
    )?;
    let project = parse_project(&load).or(env_project).ok_or(FetchError::Unsupported)?;
    let quota = http::post_json(&format!("{BASE}:retrieveUserQuota"), &headers, &json!({ "project": project }))?;
    parse(&quota, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_model_buckets() {
        let v = json!({"buckets": [
            {"modelId": "gemini-2.5-pro", "remainingFraction": 0.25, "resetTime": "2026-01-22T09:00:00Z", "tokenType": "REQUESTS"},
            {"modelId": "gemini-2.5-flash", "remainingFraction": 1.0},
            {"tokenType": "REQUESTS"}
        ]});
        let d = parse(&v, 0).unwrap();
        assert_eq!(d.windows.len(), 2);
        assert_eq!(d.windows[0].label, "gemini-2.5-pro");
        assert_eq!(d.windows[0].used_percent, Some(75.0));
        assert_eq!(d.windows[0].resets_at_unix, Some(1_769_072_400));
        assert_eq!(d.windows[1].used_percent, Some(0.0));
        assert!(d.exhaust_when_all);
    }

    #[test]
    fn project_id_string_or_object() {
        assert_eq!(parse_project(&json!({"cloudaicompanionProject": "p-1"})).as_deref(), Some("p-1"));
        assert_eq!(parse_project(&json!({"cloudaicompanionProject": {"id": "p-2"}})).as_deref(), Some("p-2"));
        assert_eq!(parse_project(&json!({})), None);
    }

    #[test]
    fn missing_buckets() {
        assert_eq!(parse(&json!({}), 0).unwrap_err(), FetchError::Format);
        assert_eq!(parse(&json!({"buckets": []}), 0).unwrap_err(), FetchError::Unsupported);
    }
}
```

- [ ] **Step 2: Write `src/quota/copilot.rs` with failing tests**

```rust
//! GitHub Copilot premium-request quota.

use std::path::Path;

use serde_json::Value;

use super::time::parse_rfc3339;
use super::{FetchError, ProviderData, QuotaWindow, creds, http};

pub const SOURCE: &str = "copilot_internal/user";
const URL: &str = "https://api.github.com/copilot_internal/user";

pub fn parse(v: &Value, _now: i64) -> Result<ProviderData, FetchError> {
    let snaps = v.get("quota_snapshots").filter(|s| s.is_object()).ok_or(FetchError::Unsupported)?;
    let reset = v.get("quota_reset_date").and_then(Value::as_str).and_then(parse_rfc3339);
    let mut windows = Vec::new();
    let mut any_unlimited = false;
    for (key, label) in [("premium_interactions", "premium"), ("chat", "chat")] {
        let Some(s) = snaps.get(key).filter(|s| s.is_object()) else { continue };
        if s.get("unlimited").and_then(Value::as_bool).unwrap_or(false) {
            any_unlimited = true;
            continue;
        }
        let Some(remaining) = s.get("percent_remaining").and_then(Value::as_f64) else { continue };
        windows.push(QuotaWindow {
            label: label.to_string(),
            used_percent: Some((100.0 - remaining).clamp(0.0, 100.0)),
            resets_at_unix: reset,
        });
    }
    if windows.is_empty() && any_unlimited {
        windows.push(QuotaWindow { label: "unlimited".to_string(), used_percent: Some(0.0), resets_at_unix: None });
    }
    if windows.is_empty() {
        return Err(FetchError::Unsupported);
    }
    Ok(ProviderData { windows, ..Default::default() })
}

pub fn fetch(_home: &Path, now: i64) -> Result<ProviderData, FetchError> {
    let token = creds::copilot_token(creds::real_env, creds::gh_auth_token)?;
    let auth = format!("token {token}");
    let v = http::get_json(
        URL,
        &[
            ("Authorization", auth.as_str()),
            ("Accept", "application/json"),
            ("Editor-Version", "vscode/1.96.2"),
            ("X-Github-Api-Version", "2025-04-01"),
            ("User-Agent", "agentmux"),
        ],
    )?;
    parse(&v, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_premium_and_skips_unlimited_chat() {
        let v = json!({
            "quota_reset_date": "2027-01-01",
            "quota_snapshots": {
                "premium_interactions": {"entitlement": 300, "remaining": 90, "percent_remaining": 30.0, "unlimited": false},
                "chat": {"unlimited": true},
                "completions": {"unlimited": true}
            }
        });
        let d = parse(&v, 0).unwrap();
        assert_eq!(d.windows.len(), 1);
        assert_eq!(d.windows[0].label, "premium");
        assert_eq!(d.windows[0].used_percent, Some(70.0));
        assert_eq!(d.windows[0].resets_at_unix, Some(1_798_761_600));
    }

    #[test]
    fn all_unlimited_and_missing() {
        let v = json!({"quota_snapshots": {"premium_interactions": {"unlimited": true}}});
        assert_eq!(parse(&v, 0).unwrap().windows[0].label, "unlimited");
        assert_eq!(parse(&json!({}), 0).unwrap_err(), FetchError::Unsupported);
    }
}
```

- [ ] **Step 3: Register modules**

In `src/quota/mod.rs`, below `pub mod codex;`:

```rust
pub mod copilot;
pub mod gemini;
```

- [ ] **Step 4: Run the tests**

Run: `cargo test quota::gemini` then `cargo test quota::copilot`
Expected: 5 tests PASS.

- [ ] **Step 5: Commit**

```bash
git add src/quota/mod.rs src/quota/gemini.rs src/quota/copilot.rs
git commit -m "feat(quota): add Gemini and Copilot quota providers

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 6: Kilo, DeepSeek and Kiro providers

**Files:**
- Create: `src/quota/kilo.rs`, `src/quota/deepseek.rs`, `src/quota/kiro.rs`
- Modify: `src/quota/mod.rs` (add `pub mod kilo;`, `pub mod deepseek;`, `pub mod kiro;`)

**Interfaces:**
- Consumes: Task 1–3 items, `crate::backends::kiro::resolve_kiro_cli() -> Option<ResolvedCommand>` (fields `program: PathBuf`, `prefix_args: Vec<String>`).
- Produces:
  - `kilo::{SOURCE, parse, fetch}`, `deepseek::{SOURCE, parse, fetch}` (provider shape from Task 4)
  - `kiro::SOURCE`, `kiro::parse(text: &str) -> Result<ProviderData, FetchError>`, `kiro::fetch() -> impl Future<Output = Result<ProviderData, FetchError>>` (async)

- [ ] **Step 1: Write `src/quota/kilo.rs` with failing tests**

```rust
//! Kilo gateway balance (USD). Informational: free models still run at $0.

use std::path::Path;

use serde_json::Value;

use super::{Balance, FetchError, ProviderData, creds, http};

pub const SOURCE: &str = "profile/balance";

fn base_url() -> String {
    creds::real_env("KILO_API_URL")
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "https://api.kilo.ai".to_string())
}

pub fn parse(v: &Value, _now: i64) -> Result<ProviderData, FetchError> {
    let amount = v.get("balance").and_then(Value::as_f64).ok_or(FetchError::Format)?;
    Ok(ProviderData { balance: Some(Balance { amount, currency: "USD".to_string() }), ..Default::default() })
}

pub fn fetch(home: &Path, now: i64) -> Result<ProviderData, FetchError> {
    let token = creds::kilo_token(home, now)?;
    let bearer = format!("Bearer {token}");
    let v = http::get_json(
        &format!("{}/api/profile/balance", base_url()),
        &[("Authorization", bearer.as_str()), ("User-Agent", "agentmux")],
    )?;
    parse(&v, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_balance() {
        let d = parse(&json!({"balance": 4.2}), 0).unwrap();
        assert_eq!(d.balance, Some(Balance { amount: 4.2, currency: "USD".into() }));
        assert_eq!(parse(&json!({}), 0).unwrap_err(), FetchError::Format);
    }
}
```

- [ ] **Step 2: Write `src/quota/deepseek.rs` with failing tests**

```rust
//! DeepSeek account balance (official API). Informational.

use std::path::Path;

use serde_json::Value;

use super::{Balance, FetchError, ProviderData, creds, http};

pub const SOURCE: &str = "user/balance";
const URL: &str = "https://api.deepseek.com/user/balance";

pub fn parse(v: &Value, _now: i64) -> Result<ProviderData, FetchError> {
    let info = v
        .get("balance_infos")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .ok_or(FetchError::Format)?;
    let amount = info
        .get("total_balance")
        .and_then(|t| t.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| t.as_f64()))
        .ok_or(FetchError::Format)?;
    let currency = info.get("currency").and_then(Value::as_str).unwrap_or("USD").to_string();
    Ok(ProviderData { balance: Some(Balance { amount, currency }), ..Default::default() })
}

pub fn fetch(_home: &Path, now: i64) -> Result<ProviderData, FetchError> {
    let key = creds::deepseek_key(creds::real_env)?;
    let bearer = format!("Bearer {key}");
    let v = http::get_json(URL, &[("Authorization", bearer.as_str()), ("Accept", "application/json")])?;
    parse(&v, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_first_balance_entry() {
        let v = json!({"is_available": true, "balance_infos": [
            {"currency": "CNY", "total_balance": "110.00", "granted_balance": "10.00", "topped_up_balance": "100.00"}
        ]});
        let d = parse(&v, 0).unwrap();
        assert_eq!(d.balance, Some(Balance { amount: 110.0, currency: "CNY".into() }));
        assert_eq!(parse(&json!({"balance_infos": []}), 0).unwrap_err(), FetchError::Format);
    }
}
```

- [ ] **Step 3: Write `src/quota/kiro.rs` with failing tests**

The sample text below is the real `kiro-cli chat --no-interactive /usage` output captured on 2026-12-09.

```rust
//! Kiro monthly credits, read from `kiro-cli chat --no-interactive /usage`.

use std::process::Stdio;
use std::time::Duration;

use super::time::parse_rfc3339;
use super::{FetchError, ProviderData, QuotaWindow};

pub const SOURCE: &str = "kiro-cli /usage";

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Parses lines like `Estimated Usage | resets on 2027-01-01 | KIRO FREE`
/// and `Credits (0.59 of 50 covered in plan), 1.2%`.
pub fn parse(text: &str) -> Result<ProviderData, FetchError> {
    let clean = strip_ansi(text);
    let (mut reset, mut used, mut limit, mut pct) = (None, None, None, None);
    for line in clean.lines().map(str::trim) {
        if let Some(idx) = line.find("resets on ") {
            reset = line[idx + "resets on ".len()..]
                .split(|c: char| c.is_whitespace() || c == '|')
                .next()
                .and_then(parse_rfc3339);
        }
        if line.to_ascii_lowercase().starts_with("credits") {
            if let Some(open) = line.find('(') {
                let mut words = line[open + 1..].split_whitespace();
                used = words.next().and_then(|s| s.parse::<f64>().ok());
                if words.next() == Some("of") {
                    limit = words.next().and_then(|s| s.trim_end_matches(')').parse::<f64>().ok());
                }
            }
            pct = line.rsplit(',').next().and_then(|s| s.trim().trim_end_matches('%').parse::<f64>().ok());
        }
    }
    let used_percent = match (used, limit) {
        (Some(u), Some(l)) if l > 0.0 => Some(u / l * 100.0),
        _ => pct,
    }
    .ok_or(FetchError::Format)?;
    Ok(ProviderData {
        windows: vec![QuotaWindow { label: "monthly".to_string(), used_percent: Some(used_percent), resets_at_unix: reset }],
        ..Default::default()
    })
}

pub async fn fetch() -> Result<ProviderData, FetchError> {
    let cmd = crate::backends::kiro::resolve_kiro_cli().ok_or(FetchError::NotLoggedIn)?;
    let mut c = tokio::process::Command::new(&cmd.program);
    c.args(&cmd.prefix_args)
        .args(["chat", "--no-interactive", "/usage"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(10), c.output())
        .await
        .map_err(|_| FetchError::Network)?
        .map_err(|_| FetchError::Network)?;
    parse(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Estimated Usage | resets on 2027-01-01 | KIRO FREE\n\
        \u{1b}[1mCredits (0.59 of 50 covered in plan), 1.2%\u{1b}[0m\n\
        Manage your plan at https://app.kiro.dev/account/usage\n";

    #[test]
    fn parses_real_usage_output() {
        let d = parse(SAMPLE).unwrap();
        let w = &d.windows[0];
        assert_eq!(w.label, "monthly");
        assert!((w.used_percent.unwrap() - 1.18).abs() < 0.01);
        assert_eq!(w.resets_at_unix, Some(1_798_761_600));
    }

    #[test]
    fn falls_back_to_percent_and_rejects_noise() {
        assert_eq!(parse("Credits used, 85%").unwrap().windows[0].used_percent, Some(85.0));
        assert_eq!(parse("That path doesn't exist.").unwrap_err(), FetchError::Format);
    }
}
```

- [ ] **Step 4: Register modules**

In `src/quota/mod.rs`, keeping alphabetical order with the other provider modules:

```rust
pub mod deepseek;
pub mod kilo;
pub mod kiro;
```

- [ ] **Step 5: Run the tests**

Run: `cargo test quota::kilo`, `cargo test quota::deepseek`, `cargo test quota::kiro`
Expected: 4 tests PASS.

- [ ] **Step 6: Commit**

```bash
git add src/quota/mod.rs src/quota/kilo.rs src/quota/deepseek.rs src/quota/kiro.rs
git commit -m "feat(quota): add Kilo and DeepSeek balance and Kiro credit providers

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 7: Dispatcher, rate-limit detection and display helpers

**Files:**
- Modify: `src/quota/mod.rs`
- Create: `src/quota/display.rs`

**Interfaces:**
- Consumes: all providers, `STORE`, `time::format_until`, `time::format_rfc3339`.
- Produces:
  - `quota::refresh(backend: BackendKind) -> impl Future<Output = QuotaStatus>` (`Send + 'static`)
  - `quota::refresh_many(backends: &[BackendKind]) -> impl Future<Output = ()>`
  - `quota::after_run(backend: BackendKind, failure: Option<&str>)`
  - `quota::looks_rate_limited(text: &str) -> bool`
  - `quota::exhausted_hint(status: &QuotaStatus, now: i64) -> Option<String>` (e.g. `Some("resets in 2h14m")`)
  - `quota::display::cell(status: &QuotaStatus, now: i64) -> String`
  - `quota::display::doctor_cell(status: Option<&QuotaStatus>, now: i64) -> String`
  - `quota::display::detail(status: &QuotaStatus, now: i64) -> Vec<(String, String)>`

- [ ] **Step 1: Add the dispatcher to `src/quota/mod.rs`**

Add `pub mod display;` to the module list. Add these imports near the top:

```rust
use std::path::Path;
```

Add after `compute_level`:

```rust
type FetchFn = fn(&Path, i64) -> Result<ProviderData, FetchError>;

/// Fetch raw data for `backend`. `None` for backends without a quota API.
async fn fetch_provider(backend: BackendKind) -> Option<(&'static str, Result<ProviderData, FetchError>)> {
    let now = now_unix();
    let (source, f): (&'static str, FetchFn) = match backend {
        BackendKind::Claude => (claude::SOURCE, claude::fetch),
        BackendKind::Codex => (codex::SOURCE, codex::fetch),
        BackendKind::Gemini => (gemini::SOURCE, gemini::fetch),
        BackendKind::Copilot => (copilot::SOURCE, copilot::fetch),
        BackendKind::Kilo => (kilo::SOURCE, kilo::fetch),
        BackendKind::Deepseek => (deepseek::SOURCE, deepseek::fetch),
        BackendKind::Kiro => return Some((kiro::SOURCE, kiro::fetch().await)),
        BackendKind::Opencode | BackendKind::Cline | BackendKind::Devin => return None,
    };
    let result = match crate::config::home_dir() {
        Some(home) => tokio::task::spawn_blocking(move || f(&home, now))
            .await
            .unwrap_or(Err(FetchError::Network)),
        None => Err(FetchError::NotLoggedIn),
    };
    Some((source, result))
}

/// Fetch one backend's quota and store it. Tests never touch the network.
pub async fn refresh(backend: BackendKind) -> QuotaStatus {
    if cfg!(test) {
        return STORE.apply_local(backend, now_unix());
    }
    match fetch_provider(backend).await {
        Some((source, result)) => STORE.apply_fetch(backend, source, result, now_unix()),
        None => STORE.apply_local(backend, now_unix()),
    }
}

/// Refresh several backends in parallel; each fetch has its own timeout.
pub async fn refresh_many(backends: &[BackendKind]) {
    let mut set = tokio::task::JoinSet::new();
    for &backend in backends {
        set.spawn(refresh(backend));
    }
    while set.join_next().await.is_some() {}
}

const RATE_LIMIT_MARKERS: &[&str] = &[
    "429",
    "rate limit",
    "rate_limit",
    "ratelimit",
    "too many requests",
    "quota exceeded",
    "usage limit",
    "insufficient balance",
    "insufficient_quota",
    "payment required",
    "credit balance is too low",
];

pub fn looks_rate_limited(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    RATE_LIMIT_MARKERS.iter().any(|m| t.contains(m))
}

/// Called after every backend attempt: count it, mark rate limits, refresh in background.
pub fn after_run(backend: BackendKind, failure: Option<&str>) {
    let now = now_unix();
    STORE.record_run(backend, now);
    if failure.is_some_and(looks_rate_limited) {
        STORE.mark_exhausted(backend, None, now);
    }
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(refresh(backend));
    }
}

/// `Some("resets in 2h14m")` when the status blocks the backend.
pub fn exhausted_hint(status: &QuotaStatus, now: i64) -> Option<String> {
    if status.level != QuotaLevel::Exhausted {
        return None;
    }
    let reset = status
        .windows
        .iter()
        .filter(|w| w.used_percent.is_some_and(|p| p >= 100.0))
        .filter_map(|w| w.resets_at_unix)
        .min();
    Some(match reset {
        Some(t) => format!("resets in {}", time::format_until(t, now)),
        None => "reset time unknown".to_string(),
    })
}
```

Add tests to the existing `#[cfg(test)] mod tests` in `src/quota/mod.rs`:

```rust
    #[test]
    fn detects_rate_limit_text() {
        assert!(looks_rate_limited("Error: 429 Too Many Requests"));
        assert!(looks_rate_limited("Claude usage limit reached. Resets 5pm"));
        assert!(looks_rate_limited("API error: Insufficient Balance"));
        assert!(!looks_rate_limited("compile error in main.rs"));
    }

    #[test]
    fn exhausted_hint_uses_earliest_full_window() {
        let mut s = QuotaStatus::unknown("x", None, None);
        assert_eq!(exhausted_hint(&s, 0), None);
        s.level = QuotaLevel::Exhausted;
        assert_eq!(exhausted_hint(&s, 0).as_deref(), Some("reset time unknown"));
        s.windows = vec![
            QuotaWindow { label: "7d".into(), used_percent: Some(100.0), resets_at_unix: Some(7200) },
            QuotaWindow { label: "5h".into(), used_percent: Some(100.0), resets_at_unix: Some(2460) },
            QuotaWindow { label: "x".into(), used_percent: Some(10.0), resets_at_unix: Some(60) },
        ];
        assert_eq!(exhausted_hint(&s, 0).as_deref(), Some("resets in 41m"));
    }

    #[tokio::test]
    async fn refresh_in_tests_stays_local() {
        let s = refresh(BackendKind::Claude).await;
        assert_eq!(s.source, "local");
    }
```

- [ ] **Step 2: Write `src/quota/display.rs` with failing tests**

```rust
//! Text shown in the TUI Backends table, its Detail panel, and `agentmux doctor`.

use std::cmp::Ordering;

use super::time::{format_rfc3339, format_until};
use super::{Balance, QuotaStatus};

fn bar(pct: f64) -> String {
    let filled = ((pct.clamp(0.0, 100.0) / 100.0) * 5.0).round() as usize;
    format!("{}{}", "▰".repeat(filled), "▱".repeat(5 - filled))
}

pub fn format_balance(b: &Balance) -> String {
    match b.currency.as_str() {
        "USD" => format!("${:.2}", b.amount),
        "CNY" => format!("¥{:.2}", b.amount),
        other => format!("{:.2} {other}", b.amount),
    }
}

/// One-line summary: most-used window, else balance, else run counter, else `?`.
pub fn cell(status: &QuotaStatus, now: i64) -> String {
    let worst = status
        .windows
        .iter()
        .filter(|w| w.used_percent.is_some())
        .max_by(|a, b| a.used_percent.partial_cmp(&b.used_percent).unwrap_or(Ordering::Equal));
    if let Some(w) = worst {
        let pct = w.used_percent.unwrap_or(0.0);
        let mut s = format!("{} {:.0}%", bar(pct), pct);
        if let Some(t) = w.resets_at_unix {
            s.push(' ');
            s.push_str(&format_until(t, now));
        }
        return s;
    }
    if let Some(b) = &status.balance {
        return format_balance(b);
    }
    if status.runs_today > 0 {
        return format!("{} runs today", status.runs_today);
    }
    "?".to_string()
}

/// Doctor column: `-` when quota was skipped (`--no-quota`) or the backend is missing.
pub fn doctor_cell(status: Option<&QuotaStatus>, now: i64) -> String {
    status.map(|s| cell(s, now)).unwrap_or_else(|| "-".to_string())
}

/// Key/value rows for the TUI Detail panel.
pub fn detail(status: &QuotaStatus, now: i64) -> Vec<(String, String)> {
    let mut out = vec![("quota".to_string(), format!("{:?}", status.level).to_lowercase())];
    for w in &status.windows {
        let pct = w.used_percent.map(|p| format!("{p:.0}% used")).unwrap_or_else(|| "-".to_string());
        let reset = w
            .resets_at_unix
            .map(|t| format!(" · resets in {} ({})", format_until(t, now), format_rfc3339(t)))
            .unwrap_or_default();
        out.push((format!("  {}", w.label), format!("{pct}{reset}")));
    }
    if let Some(b) = &status.balance {
        out.push(("  balance".to_string(), format_balance(b)));
    }
    out.push(("  runs today".to_string(), status.runs_today.to_string()));
    out.push(("  source".to_string(), status.source.clone()));
    let updated = match status.fetched_at {
        Some(t) => format!("{}s ago{}", (now - t).max(0), if status.stale { " (stale)" } else { "" }),
        None => "never".to_string(),
    };
    out.push(("  updated".to_string(), updated));
    if let Some(e) = &status.error {
        out.push(("  error".to_string(), e.clone()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quota::{QuotaLevel, QuotaWindow};

    fn status() -> QuotaStatus {
        QuotaStatus::unknown("oauth/usage", None, Some(1_000))
    }

    #[test]
    fn cell_prefers_worst_window_then_balance_then_runs() {
        let mut s = status();
        assert_eq!(cell(&s, 1_000), "?");
        s.runs_today = 12;
        assert_eq!(cell(&s, 1_000), "12 runs today");
        s.balance = Some(Balance { amount: 4.2, currency: "USD".into() });
        assert_eq!(cell(&s, 1_000), "$4.20");
        s.windows = vec![
            QuotaWindow { label: "7d".into(), used_percent: Some(20.0), resets_at_unix: None },
            QuotaWindow { label: "5h".into(), used_percent: Some(62.0), resets_at_unix: Some(1_000 + 8_040) },
        ];
        assert_eq!(cell(&s, 1_000), "▰▰▰▱▱ 62% 2h14m");
    }

    #[test]
    fn doctor_cell_dash_when_absent() {
        assert_eq!(doctor_cell(None, 0), "-");
    }

    #[test]
    fn detail_lists_windows_source_and_error() {
        let mut s = status();
        s.level = QuotaLevel::Low;
        s.stale = true;
        s.error = Some("network error or timeout".into());
        s.windows.push(QuotaWindow { label: "5h".into(), used_percent: Some(85.0), resets_at_unix: Some(1_769_072_400) });
        let rows = detail(&s, 1_030);
        assert_eq!(rows[0], ("quota".into(), "low".into()));
        assert!(rows[1].1.starts_with("85% used · resets in"));
        assert!(rows[1].1.ends_with("(2026-01-22T09:00:00Z)"));
        assert!(rows.iter().any(|(k, v)| k == "  updated" && v == "30s ago (stale)"));
        assert!(rows.iter().any(|(k, v)| k == "  error" && v == "network error or timeout"));
    }
}
```

- [ ] **Step 3: Add the credential leak test to `src/quota/mod.rs` tests**

```rust
    #[test]
    fn status_never_contains_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let secret = "sk-ant-oat01-SECRET-TOKEN-VALUE";
        let path = dir.path().join(".claude");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join(".credentials.json"),
            format!(r#"{{"claudeAiOauth":{{"accessToken":"{secret}","expiresAt":1}}}}"#),
        )
        .unwrap();
        let err = creds::claude_token(dir.path(), now_unix()).unwrap_err();
        let store = store::QuotaStore::new();
        let status = store.apply_fetch(BackendKind::Claude, claude::SOURCE, Err(err), now_unix());
        let json = serde_json::to_string(&status).unwrap();
        assert!(!json.contains(secret));
        assert!(!format!("{status:?}").contains(secret));
    }
```

- [ ] **Step 4: Run the tests**

Run: `cargo test quota::`
Expected: all quota tests PASS.

- [ ] **Step 5: Commit**

```bash
git add src/quota/mod.rs src/quota/display.rs
git commit -m "feat(quota): add refresh dispatcher, rate-limit detection and display helpers

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 8: Fallback integration and `BackendInfo.quota`

**Files:**
- Modify: `src/backends/mod.rs:194-202` (`BackendInfo`), `src/backends/mod.rs:299-327` (`detect_all_backends`), `src/backends/mod.rs:353-410` (`execute_backend` loop and result handling)
- Modify: `src/skills.rs:295` (`BackendInfo` literal)

**Interfaces:**
- Consumes: `quota::{STORE, now_unix, exhausted_hint, after_run, QuotaStatus}`.
- Produces:
  - `BackendInfo.quota: Option<crate::quota::QuotaStatus>`
  - `fn run_failure_text(outcome: &Result<RunResult>) -> Option<String>` (private, in `backends/mod.rs`)
  - `fn no_candidate_message(skipped: &[String]) -> String` (private, in `backends/mod.rs`)

- [ ] **Step 1: Write failing tests in `src/backends/mod.rs` tests module**

```rust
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
    fn no_candidate_message_lists_skipped_backends() {
        assert_eq!(no_candidate_message(&[]), "no backend in the chain could be run");
        assert_eq!(
            no_candidate_message(&["claude (resets in 2h14m)".into(), "codex (resets in 41m)".into()]),
            "every backend in the chain is out of quota: claude (resets in 2h14m), codex (resets in 41m)"
        );
    }
```

Run: `cargo test backends::tests`
Expected: FAIL to compile with "cannot find function `run_failure_text`".

- [ ] **Step 2: Add the helpers above `execute_single_backend`**

```rust
/// Text to scan for rate-limit markers; `None` for successful runs.
fn run_failure_text(outcome: &Result<RunResult>) -> Option<String> {
    match outcome {
        Ok(res) if res.status == "success" => None,
        Ok(res) => Some(format!("{}\n{}", res.stderr_excerpt.as_deref().unwrap_or(""), res.result)),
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
```

- [ ] **Step 3: Add the `quota` field to `BackendInfo`**

```rust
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
```

In `detect_all_backends`, add `let now = crate::quota::now_unix();` as the first line of the function body, and add this field to **both** `BackendInfo { … }` literals:

```rust
                    quota: crate::quota::STORE.current(backend, now),
```

In `src/skills.rs` near line 295, add to its `BackendInfo { … }` literal:

```rust
                quota: None,
```

Run: `grep -rn "BackendInfo {" src` — every literal must now have a `quota` field.

- [ ] **Step 4: Skip exhausted candidates and hook `after_run` in `execute_backend`**

Replace the loop body start and the attempt call. The loop currently begins with `for (idx, &candidate) in chain.iter().enumerate() {`. Add `let mut skipped: Vec<String> = Vec::new();` next to `let mut attempted = Vec::new();`, then make the loop body:

```rust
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
        crate::quota::after_run(candidate, run_failure_text(&outcome).as_deref());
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
```

Replace the `(None, None) => unreachable!(…)` arm with:

```rust
        (None, None) => {
            if let Some(ref wt) = wt_handle {
                let _ = worktree::remove_worktree(&wt.repo_root, &wt.worktree_dir);
            }
            return Err(anyhow::anyhow!(no_candidate_message(&skipped)));
        }
```

Change `if attempted.len() > 1 {` to:

```rust
    if attempted.len() > 1 || !skipped.is_empty() {
```

- [ ] **Step 5: Run all tests**

Run: `cargo test`
Expected: all tests PASS (existing fallback tests unchanged).

- [ ] **Step 6: Commit**

```bash
git add src/backends/mod.rs src/skills.rs
git commit -m "feat(quota): skip exhausted backends in the fallback chain and track runs

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 9: `agentmux doctor` quota column

**Files:**
- Modify: `src/main.rs:63-67` (`Commands::Doctor`), `src/main.rs:295-316` (doctor handler)

**Interfaces:**
- Consumes: `quota::{refresh_many, STORE, now_unix, display::doctor_cell}`, `BackendInfo.quota`.
- Produces: `agentmux doctor [--json] [--no-quota]`.

- [ ] **Step 1: Add the flag**

```rust
    /// Probe installed external CLI backends and show Windows shim resolution
    Doctor {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
        /// Skip quota lookups (no network calls)
        #[arg(long)]
        no_quota: bool,
    },
```

- [ ] **Step 2: Replace the doctor handler**

```rust
        Some(Commands::Doctor { json: as_json, no_quota }) => {
            let mut backends = detect_all_backends();
            if !no_quota {
                let ready: Vec<BackendKind> =
                    backends.iter().filter(|b| b.available).map(|b| b.backend).collect();
                crate::quota::refresh_many(&ready).await;
                let now = crate::quota::now_unix();
                for b in &mut backends {
                    b.quota = crate::quota::STORE.current(b.backend, now);
                }
            }
            if as_json {
                println!("{}", serde_json::to_string_pretty(&json!({ "backends": backends }))?);
            } else {
                let now = crate::quota::now_unix();
                println!(
                    "{:<10} {:<10} {:<22} {:<24} COMMAND",
                    "BACKEND", "STATUS", "QUOTA", "RESOLUTION"
                );
                for b in backends {
                    let status = if b.available { "ready" } else { "missing" };
                    let quota = crate::quota::display::doctor_cell(b.quota.as_ref(), now);
                    let res = b
                        .resolution_kind
                        .map(|r| format!("{r:?}"))
                        .unwrap_or_else(|| "-".to_string());
                    let cmd = match (&b.program, b.prefix_args.is_empty()) {
                        (Some(p), true) => p.clone(),
                        (Some(p), false) => format!("{p} {}", b.prefix_args.join(" ")),
                        (None, _) => "-".to_string(),
                    };
                    println!("{:<10} {:<10} {:<22} {:<24} {}", b.backend, status, quota, res, cmd);
                }
            }
        }
```

- [ ] **Step 3: Build and smoke-test without network**

Run: `cargo run -- doctor --no-quota`
Expected: table with a `QUOTA` column showing `-` for every row, same backends as before.

Run: `cargo run -- doctor --no-quota --json`
Expected: JSON without any `quota` keys.

- [ ] **Step 4: Run all tests**

Run: `cargo test`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/main.rs
git commit -m "feat(cli): show per-backend quota in agentmux doctor (--no-quota to skip)

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 10: MCP `list_backends` quota

**Files:**
- Modify: `src/mcp/server.rs:163` (`serve_stdio` start), `src/mcp/server.rs:270-281` (tool description), `src/mcp/server.rs:530-539` (`list_backends` handler), `src/mcp/server.rs:910+` (tests)

**Interfaces:**
- Consumes: `quota::{refresh_many, STORE, now_unix}`, `detect_all_backends`.
- Produces: `list_backends` entries with `quota`, updated description.

- [ ] **Step 1: Write the failing test** (in the existing `#[cfg(test)] mod tests` at the end of `src/mcp/server.rs`)

```rust
    #[test]
    fn list_backends_description_mentions_quota() {
        let tools = handle_tools_list();
        let desc = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "list_backends")
            .unwrap()["description"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(desc.contains("quota.level"));
    }
```

Run: `cargo test list_backends_description_mentions_quota`
Expected: FAIL.

- [ ] **Step 2: Update the description**

```rust
                "description": "Detect installed external coding CLI backends (opencode, kilo, gemini, claude, codex, cline, deepseek, copilot, devin, kiro) and show how Windows shims/binaries are resolved. Each entry has a `quota` object; avoid backends whose quota.level is \"exhausted\".",
```

- [ ] **Step 3: Refresh stale quota in `list_backends`**

```rust
        "list_backends" => {
            let now = crate::quota::now_unix();
            let due: Vec<BackendKind> = detect_all_backends()
                .into_iter()
                .filter(|b| b.available && crate::quota::STORE.needs_refresh(b.backend, now, 60))
                .map(|b| b.backend)
                .collect();
            crate::quota::refresh_many(&due).await;
            let backends = detect_all_backends();
            let payload = json!({ "backends": backends });
            let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
            json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": payload,
                "isError": false
            })
        }
```

- [ ] **Step 4: Prefetch when the server starts**

At the top of `serve_stdio`, after `let cfg = Arc::new(cfg);`:

```rust
    tokio::spawn(async {
        let ready: Vec<BackendKind> = detect_all_backends()
            .into_iter()
            .filter(|b| b.available)
            .map(|b| b.backend)
            .collect();
        crate::quota::refresh_many(&ready).await;
    });
```

- [ ] **Step 5: Run all tests**

Run: `cargo test`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add src/mcp/server.rs
git commit -m "feat(mcp): include per-backend quota in list_backends

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 11: TUI quota column, Detail rows and live updates

**Files:**
- Modify: `src/tui/app.rs:444-452` (`RunEvent`), `src/tui/app.rs:1697-1700` (`r` key), `src/tui/app.rs:3994-4006` (`handle_run_event`), `src/tui/app.rs` (new methods near `refresh_backends`, tests)
- Modify: `src/tui/mod.rs:78-79` (startup)
- Modify: `src/tui/ui.rs:276-285` (footer hints), `src/tui/ui.rs:791-805` (Backends layout), `src/tui/ui.rs:812-858` (table), `src/tui/ui.rs:869-897` (hero), `src/tui/ui.rs:899-935` (detail), tests

**Interfaces:**
- Consumes: `quota::{STORE, QuotaStatus, QuotaLevel, now_unix, refresh_many, display::{cell, detail}}`, `BackendInfo.quota`.
- Produces: `RunEvent::QuotaUpdated(BackendKind, QuotaStatus)`, `App::apply_quota(&mut self, BackendKind, QuotaStatus)`, `App::start_quota_refresh(&self)`.

- [ ] **Step 1: Write failing tests**

In `src/tui/app.rs` tests module:

```rust
    #[test]
    fn quota_event_updates_backend_row() {
        let mut app = test_app();
        let status = crate::quota::QuotaStatus::unknown("local", None, None);
        app.handle_run_event(RunEvent::QuotaUpdated(BackendKind::Codex, status.clone()));
        let row = app.backends.iter().find(|b| b.backend == BackendKind::Codex).unwrap();
        assert_eq!(row.quota.as_ref(), Some(&status));
    }
```

In `src/tui/ui.rs` tests module:

```rust
    #[test]
    fn backends_tab_shows_quota_column_and_detail() {
        let mut app = test_app();
        app.tab = Tab::Backends;
        let idx = app.backends.iter().position(|b| b.backend == BackendKind::Claude).unwrap();
        app.backend_sel = idx;
        app.backends[idx].available = true;
        let mut status = crate::quota::QuotaStatus::unknown("oauth/usage", None, Some(crate::quota::now_unix()));
        status.level = crate::quota::QuotaLevel::Ok;
        status.windows.push(crate::quota::QuotaWindow {
            label: "5h".into(),
            used_percent: Some(62.0),
            resets_at_unix: None,
        });
        app.apply_quota(BackendKind::Claude, status);
        let text = render(&mut app, 140, 40);
        assert!(text.contains("QUOTA"));
        assert!(text.contains("62%"));

        let detail: String = backend_detail_lines(&app)
            .iter()
            .flat_map(|l| l.spans.iter().map(|s| s.content.to_string()))
            .collect();
        assert!(detail.contains("62% used"));
        assert!(detail.contains("oauth/usage"));
    }
```

Run: `cargo test quota_event_updates_backend_row backends_tab_shows_quota_column_and_detail` (or each name separately)
Expected: FAIL to compile (`QuotaUpdated` / `apply_quota` missing).

- [ ] **Step 2: Add the event and handlers in `src/tui/app.rs`**

Add a variant to `RunEvent`:

```rust
    /// A backend's quota changed (startup fetch, after a run, `r`, or a rate-limit mark).
    QuotaUpdated(BackendKind, crate::quota::QuotaStatus),
```

In `handle_run_event`, add an arm:

```rust
            RunEvent::QuotaUpdated(backend, status) => self.apply_quota(backend, status),
```

Next to `refresh_backends`, add:

```rust
    pub fn apply_quota(&mut self, backend: BackendKind, status: crate::quota::QuotaStatus) {
        if let Some(info) = self.backends.iter_mut().find(|b| b.backend == backend) {
            info.quota = Some(status);
        }
    }

    /// Fetch quota for every installed backend in the background.
    pub fn start_quota_refresh(&self) {
        if cfg!(test) {
            return;
        }
        let ready: Vec<BackendKind> =
            self.backends.iter().filter(|b| b.available).map(|b| b.backend).collect();
        tokio::spawn(async move {
            crate::quota::refresh_many(&ready).await;
        });
    }
```

Replace the Backends-tab `r` arm:

```rust
            KeyCode::Char('r') => {
                crate::quota::STORE.clear_marks();
                self.refresh_backends();
                self.start_quota_refresh();
                self.set_status("Backends re-detected; refreshing quota…", MsgKind::Info);
            }
```

If any test asserts the old text `"Backends re-detected."`, update it to the new text (`grep -rn "Backends re-detected" src`).

- [ ] **Step 3: Forward store updates in `src/tui/mod.rs`**

Replace:

```rust
    let (run_tx, mut run_rx) = mpsc::unbounded_channel::<RunEvent>();
    let mut app = App::new(cfg, run_tx);
```

with:

```rust
    let (run_tx, mut run_rx) = mpsc::unbounded_channel::<RunEvent>();
    spawn_quota_forwarder(run_tx.clone());
    let mut app = App::new(cfg, run_tx);
    app.start_quota_refresh();
```

Add at the end of `src/tui/mod.rs`:

```rust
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
```

- [ ] **Step 4: Render the column, detail rows, hero count and hint in `src/tui/ui.rs`**

Add a helper near `kv`:

```rust
fn quota_color(level: crate::quota::QuotaLevel) -> Color {
    match level {
        crate::quota::QuotaLevel::Ok => th().ok,
        crate::quota::QuotaLevel::Low => th().warn,
        crate::quota::QuotaLevel::Exhausted => th().err,
        crate::quota::QuotaLevel::Unknown => th().dim,
    }
}
```

Table header in `draw_backends`:

```rust
        format!(
            "  {:<11}{:<9}{:<22}{:<24}{}",
            "BACKEND", "STATUS", "QUOTA", "RESOLUTION", "COMMAND"
        ),
```

Before the `for (i, b) in …` loop add `let now = crate::quota::now_unix();`. Inside the loop, after `command` is computed:

```rust
        let (quota_text, quota_fg) = match &b.quota {
            Some(q) => (crate::quota::display::cell(q, now), quota_color(q.level)),
            None if b.available => ("…".to_string(), th().dim),
            None => ("-".to_string(), th().dim),
        };
        let cmd_width = width.saturating_sub(1 + 2 + 11 + 9 + 22 + 24 + 1);
```

(remove the old `let cmd_width = …` line) and insert this span between the STATUS span and the RESOLUTION span:

```rust
                Span::styled(
                    format!("{:<22}", truncate_end(&quota_text, 21)),
                    Style::default().fg(quota_fg),
                ),
```

In `draw_logo_hero`, replace the `lines.push(Line::from(vec![ … ]));` call with:

```rust
    let limited = app
        .backends
        .iter()
        .filter(|b| b.quota.as_ref().is_some_and(|q| q.level == crate::quota::QuotaLevel::Exhausted))
        .count();
    let mut spans = vec![
        Span::styled(
            "Save premium IDE credits",
            Style::default().fg(th().text).add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ·  ", Style::default().fg(th().dim)),
        Span::styled(
            format!("● {ready}/{total} CLIs ready"),
            Style::default().fg(th().ok).add_modifier(Modifier::BOLD),
        ),
    ];
    if limited > 0 {
        spans.push(Span::styled("  ·  ", Style::default().fg(th().dim)));
        spans.push(Span::styled(
            format!("● {limited} limited"),
            Style::default().fg(th().err).add_modifier(Modifier::BOLD),
        ));
    }
    spans.push(Span::styled("  ·  ", Style::default().fg(th().dim)));
    spans.push(Span::styled("Ctrl+G ", Style::default().fg(th().accent_alt).add_modifier(Modifier::BOLD)));
    spans.push(Span::styled("shared IDE memory", Style::default().fg(th().text_muted)));
    lines.push(Line::from(spans));
```

In `backend_detail_lines`, right after the `let mut lines = vec![ … ];` statement (so quota rows sit directly under the backend name line, above `resolution`):

```rust
    if let Some(q) = &b.quota {
        let rows = crate::quota::display::detail(q, crate::quota::now_unix());
        for (offset, (k, v)) in rows.into_iter().enumerate() {
            lines.insert(1 + offset, kv(&k, v));
        }
    }
```

The Detail panel is only 8 rows tall today, so the quota rows would push everything else out of view. In `draw_backends`, change **both** detail-panel constraints from `Constraint::Length(8)` to `Constraint::Length(12)`: the third entry of the `show_hero` layout and the second entry of the non-hero layout. Leave `Constraint::Min(8)` (the list) unchanged.

In the Backends footer hints, change `("r", "re-detect"),` to:

```rust
                ("r", "re-detect + quota"),
```

- [ ] **Step 5: Run all tests**

Run: `cargo test`
Expected: PASS, including `all_themes_render_cleanly_and_backends_pad` and the two new tests.

- [ ] **Step 6: Commit**

```bash
git add src/tui/app.rs src/tui/mod.rs src/tui/ui.rs
git commit -m "feat(tui): show per-backend quota column, detail rows and live updates

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 12: Verification, binary size and real-machine check

**Files:**
- Modify (only if findings require it): provider files from Tasks 4–6

- [ ] **Step 1: Lint and full test run**

Run: `cargo clippy --all-targets -- -D warnings`
Expected: no warnings. Fix any (dead code from earlier tasks should now be used).

Run: `cargo test`
Expected: all PASS.

- [ ] **Step 2: Binary size**

Run: `cargo build --release` and `ls -l target/release/agentmux.exe`
Expected: compare with the size recorded in Task 3 Step 1 and report the difference in MB.

- [ ] **Step 3: Real doctor output**

Run: `cargo run --release -- doctor`
Expected: every installed backend shows a value or `?` in QUOTA within about 10 s. Then run `cargo run --release -- doctor --json` and check that no token-like value appears (`grep -i -E "sk-|eyJ|ghp_|gho_"` on the output finds nothing).

Cross-check each value against the CLI's own view:
- claude: `/usage` in Claude Code
- codex: `/status` in Codex
- gemini: `/stats model` in Gemini CLI
- kiro: `kiro-cli chat --no-interactive /usage`
- copilot: GitHub Copilot settings page

If a provider shows `format changed`, capture the response shape (field names only, never values), fix that provider's `parse`, add the shape as a test, and commit it as `fix(quota): adjust <provider> response parsing`.

- [ ] **Step 4: TUI check**

Run: `cargo run --release` → Backends tab (F-key per footer). Confirm the QUOTA column fills in after startup, `r` refreshes, the Detail panel shows windows/source/updated, and running a short task on one backend refreshes only that row.

- [ ] **Step 5: Commit any fixes, then report**

Report: test results, clippy result, binary size change, and the doctor table (quota column only).
