//! Read each CLI's own credential. Values are never logged or stored.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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
    let child = Command::new("gh")
        .args(["auth", "token", "--hostname", "github.com"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    run_with_timeout(child, Duration::from_secs(5))
}

/// Collect stdout of a successful child; kill it and return `None` when it overruns `limit`.
fn run_with_timeout(mut child: std::process::Child, limit: Duration) -> Option<String> {
    use std::io::Read;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    Some(out)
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
