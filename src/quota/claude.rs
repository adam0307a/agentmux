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
