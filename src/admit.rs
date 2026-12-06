//! Who is calling.
//!
//! Two kinds of caller. A **tailnet login** is whoever Tailscale Serve says
//! sent the request; a **local client** is a program on this machine that
//! presents its own credential on a request that did not come through Serve.
//!
//! **The Mac account is the trust boundary**: a process running here as the
//! owner can read the service's own secrets, so nothing in this module tries
//! to tell such a process from Serve.

use http::HeaderMap;
use subtle::ConstantTimeEq;

use crate::config::{Config, Grant, Secrets};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// A tailnet login, as Tailscale Serve stated it.
    Login(String),
    /// A local client, by the name the allow-list gives it.
    Client(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub who: Who,
    pub grant: Grant,
    /// The tailnet address Tailscale Serve says the request came from: the
    /// device. A local client has none; it runs on the service's own machine.
    pub from: Option<String>,
}

impl Caller {
    pub fn name(&self) -> &str {
        match &self.who {
            Who::Login(login) => login,
            Who::Client(name) => name,
        }
    }

    pub fn is_login(&self) -> bool {
        matches!(self.who, Who::Login(_))
    }

    pub fn kind(&self) -> &'static str {
        if self.is_login() { "login" } else { "local client" }
    }

    /// The caller as the log names it: who, what kind, and from which tailnet address.
    pub fn described(&self) -> String {
        match &self.from {
            Some(from) => format!("{} ({}, from {from})", self.name(), self.kind()),
            None => format!("{} ({})", self.name(), self.kind()),
        }
    }
}

/// What admission made of a request that named the right address.
#[derive(Clone, Debug)]
pub enum Admission {
    Admitted(Caller),
    /// Not admitted: who it claimed to be, as far as that is known, and why.
    Refused { who: String, reason: String },
}

/// A request that is answered before any caller is looked up.
#[derive(Debug, PartialEq, Eq)]
pub struct Misdirected {
    pub status: u16,
    pub reason: String,
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim).filter(|v| !v.is_empty())
}

/// Whether Tailscale Serve forwarded this request: it adds these, and a
/// request made straight to the loopback port bears none of them.
pub fn through_serve(headers: &HeaderMap) -> bool {
    ["x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "tailscale-user-login", "tailscale-headers-info"]
        .iter()
        .any(|name| headers.contains_key(*name))
}

/// The address Tailscale Serve says a request came from. Serve writes it, so
/// only the last address of the header is its own; anything that is not the
/// text of an address is not repeated in a log or a record.
pub fn stated_address(headers: &HeaderMap) -> Option<String> {
    let last = header(headers, "x-forwarded-for")?.rsplit(',').next()?.trim();
    let plain = !last.is_empty() && last.len() <= 45 && last.chars().all(|c| c.is_ascii_hexdigit() || c == '.' || c == ':');
    plain.then(|| last.to_string())
}

/// The address a request names is checked first, then who sent it.
pub fn admit(headers: &HeaderMap, config: &Config, secrets: &Secrets) -> Result<Admission, Misdirected> {
    let served = through_serve(headers);
    let host = header(headers, "host").unwrap_or("").to_ascii_lowercase();
    let port = config.listen.port();
    let named_right = if served {
        host == config.address
    } else {
        host == config.listen.to_string() || host == format!("localhost:{port}") || host == format!("127.0.0.1:{port}")
    };
    if !named_right {
        return Err(Misdirected { status: 421, reason: "this request names an address galata-mcp does not answer".to_string() });
    }
    if let Some(origin) = header(headers, "origin")
        && !origin.eq_ignore_ascii_case(&format!("https://{}", config.address))
    {
        return Err(Misdirected { status: 400, reason: "a page of another origin may not call galata-mcp".to_string() });
    }

    let bearer = header(headers, "authorization").and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer "))).map(str::trim);
    if served {
        // Where it came from, as Serve states it: the tailnet address, and the login where there is one.
        let stated = stated_address(headers);
        let from = stated.as_deref().unwrap_or("an address Serve did not state");
        if bearer.is_some() {
            let who = match header(headers, "tailscale-user-login") {
                Some(login) => format!("{} at {from}", login.to_ascii_lowercase()),
                None => format!("the tailnet device at {from}"),
            };
            return Ok(Admission::Refused {
                who,
                reason: format!("a client's credential was presented through Tailscale Serve, from {from}; it is taken only from a program on the service's own machine"),
            });
        }
        let Some(login) = header(headers, "tailscale-user-login") else {
            return Ok(Admission::Refused {
                who: format!("the tailnet device at {from}"),
                reason: "no identity was stated for this request: a tagged device has no login".to_string(),
            });
        };
        let login = login.to_ascii_lowercase();
        return Ok(match config.logins.get(&login) {
            Some(grant) => Admission::Admitted(Caller { who: Who::Login(login), grant: *grant, from: stated }),
            None => Admission::Refused { who: format!("{login} at {from}"), reason: format!("the login `{login}` is not listed in galata-mcp's allow-list") },
        });
    }

    let Some(presented) = bearer else {
        return Ok(Admission::Refused {
            who: "a local program".to_string(),
            reason: "no identity was stated for this request: a local client presents its credential".to_string(),
        });
    };
    // Every credential is compared, so the time taken says nothing of which matched.
    let mut found = None;
    for (name, token) in &secrets.client_tokens {
        if bool::from(presented.as_bytes().ct_eq(token.as_bytes())) {
            found = Some(name.clone());
        }
    }
    Ok(match found.and_then(|name| config.clients.get(&name).map(|grant| (name, *grant))) {
        Some((name, grant)) => Admission::Admitted(Caller { who: Who::Client(name), grant, from: None }),
        None => Admission::Refused { who: "a local program".to_string(), reason: "the credential presented is no listed client's".to_string() },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stated(value: &str) -> Option<String> {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", value.parse().unwrap());
        stated_address(&headers)
    }

    #[test]
    fn the_address_serve_states_is_the_last_one_and_only_an_address() {
        assert_eq!(stated("100.64.0.7").as_deref(), Some("100.64.0.7"));
        assert_eq!(stated("fd7a:115c:a1e0::7").as_deref(), Some("fd7a:115c:a1e0::7"));
        // What a client wrote before Serve's own address is not Serve's.
        assert_eq!(stated("10.0.0.1, 100.64.0.7").as_deref(), Some("100.64.0.7"));
        // Text that is no address is never repeated.
        assert_eq!(stated("owner@example.com approved m1 by page"), None);
        assert_eq!(stated("100.64.0.7, someone else"), None);
        assert_eq!(stated(&"1".repeat(46)), None);
        assert_eq!(stated_address(&HeaderMap::new()), None);
    }
}
