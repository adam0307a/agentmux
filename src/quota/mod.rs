//! Per-backend quota visibility.
//! Design: docs/superpowers/specs/2026-12-09-agent-quota-design.md

pub mod creds;
pub mod http;
pub mod store;
pub mod time;
pub mod claude;
pub mod codex;
pub mod copilot;
pub mod deepseek;
pub mod gemini;
pub mod kilo;
pub mod kiro;

use serde::Serialize;

pub use time::now_unix;

pub use store::STORE;

use crate::backends::BackendKind;

/// The executable name a user would run to re-login (`claude`, `kiro-cli`, ...).
pub fn cli_name(backend: BackendKind) -> &'static str {
    backend.binary_candidates().first().copied().unwrap_or("cli")
}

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
