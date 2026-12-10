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

/// One-line summary: most-used window, else balance, else message count, else run counter,
/// else `?`.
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
    if let Some(u) = &status.usage {
        return format!("{} msgs {}", u.total, u.period);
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
    let mut out = vec![("quota".to_string(), format!("{:?}", super::effective_level(status, now)).to_lowercase())];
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
    if let Some(u) = &status.usage {
        out.push((format!("  msgs {}", u.period), u.total.to_string()));
        for (model, n) in &u.by_model {
            out.push((String::new(), format!("{n:>4}  {model}")));
        }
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
    use crate::quota::{MessageUsage, QuotaLevel, QuotaWindow};

    fn status() -> QuotaStatus {
        QuotaStatus::unknown("oauth/usage", None, Some(1_000))
    }

    #[test]
    fn cell_prefers_worst_window_then_balance_then_runs() {
        let mut s = status();
        assert_eq!(cell(&s, 1_000), "?");
        s.runs_today = 12;
        assert_eq!(cell(&s, 1_000), "12 runs today");
        s.usage = Some(MessageUsage { period: "7d".into(), total: 6, by_model: vec![] });
        assert_eq!(cell(&s, 1_000), "6 msgs 7d");
        s.balance = Some(Balance { amount: 4.2, currency: "USD".into() });
        assert_eq!(cell(&s, 1_000), "$4.20");
        s.windows = vec![
            QuotaWindow { label: "7d".into(), used_percent: Some(20.0), resets_at_unix: None },
            QuotaWindow { label: "5h".into(), used_percent: Some(62.0), resets_at_unix: Some(1_000 + 8_040) },
        ];
        assert_eq!(cell(&s, 1_000), "▰▰▰▱▱ 62% 2h14m");
    }

    #[test]
    fn detail_lists_message_counts_per_model() {
        let mut s = status();
        s.usage = Some(MessageUsage {
            period: "7d".into(),
            total: 6,
            by_model: vec![("opencode/big-pickle".into(), 2), ("evren/glm-5.3".into(), 1)],
        });
        let rows = detail(&s, 1_000);
        let at = rows.iter().position(|(k, _)| k == "  msgs 7d").unwrap();
        assert_eq!(rows[at].1, "6");
        assert_eq!(rows[at + 1], (String::new(), "   2  opencode/big-pickle".into()));
        assert_eq!(rows[at + 2], (String::new(), "   1  evren/glm-5.3".into()));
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
