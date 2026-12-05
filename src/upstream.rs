//! The two services galata-mcp reads from, galata-markets and the voice
//! service, and what a caller is told when one is down or refuses.

use std::time::Duration;

use serde_json::Value;

/// One upstream service: its name as callers are told it, where it is, and
/// the token presented to it.
#[derive(Clone)]
pub struct Upstream {
    pub name: &'static str,
    base: String,
    token: String,
    http: reqwest::Client,
}

/// What went wrong asking a source.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    /// It could not be reached, or did not answer in time.
    Unreachable { source: &'static str, why: String },
    /// It answered, and the answer was a refusal.
    Refused { source: &'static str, status: u16, body: Value },
}

impl Fault {
    pub fn status(&self) -> Option<u16> {
        match self {
            Fault::Refused { status, .. } => Some(*status),
            Fault::Unreachable { .. } => None,
        }
    }

    /// The fault as a caller is told it. Holds no token: the token travels in
    /// a header, and no address or header is quoted here.
    pub fn told(&self) -> String {
        match self {
            Fault::Unreachable { source, why } => format!("{source} cannot be reached: {why}"),
            Fault::Refused { source, status: 401 | 403, body } => {
                format!("{source} refused galata-mcp ({}): {}", self.status().unwrap_or(0), said(body))
            }
            Fault::Refused { source, status, body } => format!("{source} answered {status}: {}", said(body)),
        }
    }
}

fn said(body: &Value) -> String {
    match body {
        Value::String(text) => text.chars().take(600).collect(),
        Value::Null => "no reason given".to_string(),
        other => other.to_string().chars().take(600).collect(),
    }
}

/// A path segment, with everything but the unreserved characters escaped.
pub fn seg(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl Upstream {
    pub fn new(name: &'static str, base: &str, token: &str) -> Upstream {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).connect_timeout(Duration::from_secs(5)).build().expect("an HTTP client");
        Upstream { name, base: base.trim_end_matches('/').to_string(), token: token.to_string(), http }
    }

    /// Ask, and answer with the status and the body as JSON (or as text where it is not JSON).
    pub async fn ask(&self, method: reqwest::Method, path: &str, query: &[(&str, String)], body: Option<&Value>) -> Result<(u16, Value), Fault> {
        let mut request = self.http.request(method, format!("{}{path}", self.base)).bearer_auth(&self.token);
        if !query.is_empty() {
            request = request.query(query);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let unreachable = |e: reqwest::Error| Fault::Unreachable {
            source: self.name,
            why: if e.is_timeout() { "it did not answer in time".to_string() } else { "the connection failed".to_string() },
        };
        let response = request.send().await.map_err(unreachable)?;
        let status = response.status().as_u16();
        let text = response.text().await.map_err(unreachable)?;
        let value = if text.trim().is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::String(text)) };
        if (200..300).contains(&status) { Ok((status, value)) } else { Err(Fault::Refused { source: self.name, status, body: value }) }
    }

    pub async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, Fault> {
        self.ask(reqwest::Method::GET, path, query, None).await.map(|(_, body)| body)
    }
}
