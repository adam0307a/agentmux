//! Blocking JSON HTTP helpers. Call only inside `tokio::task::spawn_blocking`.

use std::time::Duration;

use serde_json::Value;

use super::FetchError;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        // Never follow redirects: credential headers must reach only the provider host.
        .max_redirects(0)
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
