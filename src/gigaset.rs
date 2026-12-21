//! Tells the Gigaset device to load the phonebook again.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use ureq::Agent;
use ureq::http::Uri;
use ureq::tls::{TlsConfig, TlsProvider};

use crate::files::parse_json;

const TIMEOUT: Duration = Duration::from_secs(10);

type Result<T> = std::result::Result<T, String>;

struct Device {
    agent: Agent,
    /// Scheme, host and port
    origin: String,
}

struct Answer {
    status: u16,
    data: Value,
}

impl Answer {
    fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    fn message(&self) -> String {
        let message = self.data["message"]
            .as_str()
            .filter(|text| !text.is_empty());
        message.map_or_else(|| format!("HTTP {}", self.status), str::to_owned)
    }
}

fn origin(device_url: &str) -> Result<String> {
    let url = device_url.trim();
    let url = if url.starts_with("http://") || url.starts_with("https://") {
        url.to_owned()
    } else {
        format!("https://{url}")
    };
    let invalid = |_| "Invalid device URL".to_owned();
    let uri: Uri = url.parse().map_err(invalid)?;
    let host = uri.host().filter(|host| !host.is_empty());
    let host = host.ok_or("Invalid device URL")?;
    let port = uri
        .port()
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    Ok(format!(
        "{}://{host}{port}",
        uri.scheme_str().unwrap_or("https")
    ))
}

fn describe(error: ureq::Error) -> String {
    match error {
        ureq::Error::HostNotFound => "Device not found - check hostname".into(),
        ureq::Error::Timeout(_) => "Request timeout - device not responding".into(),
        // The standard library has no error kind for this
        ureq::Error::Io(e) if e.to_string().contains("failed to lookup address") => {
            "Device not found - check hostname".into()
        }
        ureq::Error::Io(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
            "Connection refused - check device URL".into()
        }
        ureq::Error::Io(e) if e.kind() == io::ErrorKind::TimedOut => {
            "Request timeout - device not responding".into()
        }
        e => format!("Network error: {e}"),
    }
}

impl Device {
    fn new(device_url: &str) -> Result<Self> {
        // Deprecated only because it has no post-quantum algorithms. The devices
        // don't have them either.
        #[expect(deprecated)]
        let crypto = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(crypto))
            // The devices have self-signed certificates
            .disable_verification(true)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(TIMEOUT))
            .build();
        Ok(Self {
            agent: config.new_agent(),
            origin: origin(device_url)?,
        })
    }

    fn post(&self, path: &str, body: Option<Value>, token: Option<&str>) -> Result<Answer> {
        let mut request = self
            .agent
            .post(format!("{}{path}", self.origin))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json");
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let response = match body {
            Some(body) => request.send(body.to_string()),
            None => request.send_empty(),
        };
        let mut response = response.map_err(describe)?;
        let content = response.body_mut().read_to_vec().map_err(describe)?;
        Ok(Answer {
            status: response.status().as_u16(),
            // Some answers are no JSON
            data: parse_json(&content).unwrap_or_default(),
        })
    }

    fn login(&self, username: &str, password: &str) -> Result<String> {
        let credentials = json!({ "username": username, "password": password });
        let answer = self.post("/api/auth/login", Some(credentials), None)?;
        match answer.status {
            401 => return Err("Invalid username or password".into()),
            409 => return Err("Another admin session is active on the device".into()),
            _ if !answer.is_ok() => return Err(format!("Login failed: {}", answer.message())),
            _ => {}
        }
        let token = answer.data["token"]
            .as_str()
            .filter(|token| !token.is_empty());
        token
            .map(str::to_owned)
            .ok_or_else(|| "Login succeeded but no token received".into())
    }

    /// Log in, do something and log out again.
    fn with_login(
        &self,
        username: &str,
        password: &str,
        action: impl FnOnce(&str) -> Result<()>,
    ) -> Result<()> {
        let token = self.login(username, password)?;
        let result = action(&token);
        // The session expires anyway
        let _ = self.post("/api/auth/logout", None, Some(&token));
        result
    }
}

pub fn test(device_url: &str, username: &str, password: &str) -> Result<()> {
    Device::new(device_url)?.with_login(username, password, |_| Ok(()))
}

pub fn refresh(device_url: &str, username: &str, password: &str) -> Result<()> {
    let device = Device::new(device_url)?;
    device.with_login(username, password, |token| {
        let path = "/api/system/central-phonebook?action=refreshPhonebook";
        let answer = device.post(path, None, Some(token))?;
        if !answer.is_ok() {
            return Err(format!("Refresh failed: {}", answer.message()));
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_origin() {
        assert_eq!(origin(" 10.0.0.5 ").unwrap(), "https://10.0.0.5");
        assert_eq!(origin("http://box:8080/admin/").unwrap(), "http://box:8080");
        assert_eq!(origin("https://[fe80::1]/").unwrap(), "https://[fe80::1]");
        assert!(origin("https://").is_err());
        assert!(origin("my box").is_err());
    }
}
