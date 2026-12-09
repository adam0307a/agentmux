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
            // A bucket without a reading may be the one that still has room, so it must
            // keep the "every bucket is empty" rule from firing.
            if let Some(model) = b.get("modelId").and_then(Value::as_str) {
                windows.push(QuotaWindow { label: model.to_string(), used_percent: None, resets_at_unix: None });
            }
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
    fn bucket_without_reading_blocks_all_rule() {
        use crate::quota::{QuotaLevel, compute_level};
        let v = json!({"buckets": [
            {"modelId": "gemini-2.5-pro", "remainingFraction": 0.0},
            {"modelId": "gemini-2.5-flash"}
        ]});
        assert_ne!(compute_level(&parse(&v, 0).unwrap()), QuotaLevel::Exhausted);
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
