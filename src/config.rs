//! The configuration file and the secrets, and every reason not to start.
//!
//! **A secret is never in the file.** The file names who may call and where
//! things are; tokens and credentials come from the environment, where
//! `gv run` puts them.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use rust_decimal::Decimal;
use serde::Deserialize;

/// What a caller may do. Each grant includes the ones before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grant {
    /// Market data, signals and health.
    Markets,
    /// Also accounts, positions, fills, strategies, risk and the watcher's messages.
    Book,
    /// Also paper orders.
    Paper,
    /// Also real orders.
    Trade,
}

impl Grant {
    pub const ALL: [Grant; 4] = [Grant::Markets, Grant::Book, Grant::Paper, Grant::Trade];

    pub fn name(self) -> &'static str {
        match self {
            Grant::Markets => "markets",
            Grant::Book => "book",
            Grant::Paper => "paper",
            Grant::Trade => "trade",
        }
    }

    pub fn from_name(name: &str) -> Option<Grant> {
        Grant::ALL.into_iter().find(|g| g.name() == name)
    }
}

/// The environment variable holding the token presented to galata-markets.
pub const MARKETS_TOKEN: &str = "GALATA_MARKETS_TOKEN_MCP";
/// The environment variable holding the voice service's token.
pub const VOICE_TOKEN: &str = "GALATA_VOICE_TOKEN";
/// The prefix of a local client's credential: `<prefix><NAME>`, the name in capitals.
pub const CLIENT_TOKEN_PREFIX: &str = "GALATA_MCP_CLIENT_TOKEN_";

/// The keys of the file, for the document that lists them (`docs/configuration.md`).
pub const KEYS: [&str; 16] = [
    "listen",
    "address",
    "markets",
    "voice",
    "data",
    "signals",
    "orders.market_pct",
    "confirm.form_seconds",
    "confirm.page_seconds",
    "confirm.page_above_usd",
    "confirm.page_only",
    "login.login",
    "login.grant",
    "client.name",
    "client.grant",
    "orders",
];

#[derive(Debug, Clone)]
pub struct Config {
    /// Where the service listens: loopback, always.
    pub listen: SocketAddr,
    /// The only address answered through Tailscale Serve: `host[:port]`.
    pub address: String,
    /// galata-markets' base address.
    pub markets: String,
    /// The voice service's base address, where there is one.
    pub voice: Option<String>,
    /// Where the record is kept.
    pub data: PathBuf,
    /// The signals this deployment's galata-markets computes, named to a caller that asks for one it does not.
    pub signals: Vec<String>,
    /// How far from the mid a market order accepts, in percent, where it states none.
    pub market_pct: Decimal,
    pub confirm: Confirm,
    /// Each tailnet login and its grant.
    pub logins: BTreeMap<String, Grant>,
    /// Each local client and its grant.
    pub clients: BTreeMap<String, Grant>,
}

#[derive(Debug, Clone)]
pub struct Confirm {
    pub form_seconds: u64,
    pub page_seconds: u64,
    /// An order worth more than this is approved on the page only.
    pub page_above_usd: Option<Decimal>,
    /// Every order is approved on the page only.
    pub page_only: bool,
}

/// What the service received at start and never writes anywhere.
#[derive(Clone)]
pub struct Secrets {
    pub markets_token: String,
    pub voice_token: Option<String>,
    /// Each local client's credential, by the client's name.
    pub client_tokens: BTreeMap<String, String>,
}

impl Secrets {
    /// Every secret value held, for the checks that nothing leaks one.
    pub fn values(&self) -> Vec<&str> {
        let mut all = vec![self.markets_token.as_str()];
        all.extend(self.voice_token.as_deref());
        all.extend(self.client_tokens.values().map(String::as_str));
        all
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    listen: String,
    address: String,
    markets: String,
    voice: Option<String>,
    data: Option<String>,
    signals: Option<Vec<String>>,
    #[serde(default)]
    orders: RawOrders,
    #[serde(default)]
    confirm: RawConfirm,
    #[serde(default)]
    login: Vec<RawLogin>,
    #[serde(default)]
    client: Vec<RawClient>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawOrders {
    market_pct: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawConfirm {
    form_seconds: Option<u64>,
    page_seconds: Option<u64>,
    page_above_usd: Option<String>,
    page_only: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLogin {
    login: String,
    grant: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawClient {
    name: String,
    grant: String,
}

/// A key that would hold a secret's value: refused wherever it appears.
fn names_a_secret(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    ["token", "secret", "credential", "password", "passphrase", "api_key", "apikey", "bearer"].iter().any(|w| key.contains(w))
}

fn secret_key_in(value: &toml::Value, path: &str) -> Option<String> {
    match value {
        toml::Value::Table(table) => table.iter().find_map(|(key, inner)| {
            let here = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
            if names_a_secret(key) { Some(here) } else { secret_key_in(inner, &here) }
        }),
        toml::Value::Array(items) => items.iter().find_map(|inner| secret_key_in(inner, path)),
        _ => None,
    }
}

fn amount(text: &str, key: &str) -> Result<Decimal, String> {
    let n: Decimal = text.parse().map_err(|_| format!("`{key}` is not an amount: `{text}`"))?;
    if n.is_sign_negative() || n.is_zero() {
        return Err(format!("`{key}` must be more than zero: `{text}`"));
    }
    Ok(n)
}

impl Config {
    /// Read the file's text. Every refusal names its fault.
    pub fn parse(text: &str, beside: &Path) -> Result<Config, String> {
        let loose: toml::Value = toml::from_str(text).map_err(|e| format!("the configuration does not parse: {e}"))?;
        if let Some(key) = secret_key_in(&loose, "") {
            return Err(format!(
                "the configuration holds `{key}`: a secret is never in the file, it is taken from the environment"
            ));
        }
        let raw: RawConfig = toml::from_str(text).map_err(|e| format!("the configuration does not parse: {e}"))?;

        let listen: SocketAddr = raw.listen.parse().map_err(|_| format!("`listen` is not an address and port: `{}`", raw.listen))?;
        if !listen.ip().is_loopback() {
            return Err(format!(
                "`listen` is `{}`, which is not loopback: galata-mcp trusts the identity Tailscale Serve states, so it listens on loopback only",
                raw.listen
            ));
        }
        let address = raw.address.trim().to_ascii_lowercase();
        if address.is_empty() || address.contains('/') || address.contains(' ') {
            return Err(format!("`address` is a host and optional port, with no scheme or path: `{}`", raw.address));
        }

        let mut logins = BTreeMap::new();
        for entry in &raw.login {
            let grant = Grant::from_name(&entry.grant)
                .ok_or_else(|| format!("the login `{}` is listed with the grant `{}`, which is none of markets, book, paper, trade", entry.login, entry.grant))?;
            let login = entry.login.trim().to_ascii_lowercase();
            if login.is_empty() {
                return Err("a `[[login]]` names no login".to_string());
            }
            if logins.insert(login, grant).is_some() {
                return Err(format!("the login `{}` is listed twice", entry.login));
            }
        }
        let mut clients = BTreeMap::new();
        for entry in &raw.client {
            let grant = Grant::from_name(&entry.grant)
                .ok_or_else(|| format!("the client `{}` is listed with the grant `{}`, which is none of markets, book, paper, trade", entry.name, entry.grant))?;
            let name = entry.name.trim().to_string();
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                return Err(format!("a client's name is lower-case letters, digits and `-`: `{}`", entry.name));
            }
            if clients.insert(name, grant).is_some() {
                return Err(format!("the client `{}` is listed twice", entry.name));
            }
        }
        if logins.is_empty() && clients.is_empty() {
            return Err("no caller is listed: add a `[[login]]` or a `[[client]]`".to_string());
        }

        let data = match raw.data {
            Some(d) if Path::new(&d).is_absolute() => PathBuf::from(d),
            Some(d) => beside.join(d),
            None => beside.join("var"),
        };
        Ok(Config {
            listen,
            address,
            markets: raw.markets.trim_end_matches('/').to_string(),
            voice: raw.voice.map(|v| v.trim_end_matches('/').to_string()),
            data,
            signals: raw.signals.unwrap_or_else(|| ["varcov", "carry", "jump_risk", "macro"].map(String::from).to_vec()),
            market_pct: match raw.orders.market_pct {
                Some(text) => amount(&text, "orders.market_pct")?,
                None => Decimal::ONE,
            },
            confirm: Confirm {
                form_seconds: raw.confirm.form_seconds.unwrap_or(120),
                page_seconds: raw.confirm.page_seconds.unwrap_or(600),
                page_above_usd: match raw.confirm.page_above_usd {
                    Some(text) => Some(amount(&text, "confirm.page_above_usd")?),
                    None => None,
                },
                page_only: raw.confirm.page_only.unwrap_or(false),
            },
            logins,
            clients,
        })
    }

    /// The environment variable a client's credential is taken from.
    pub fn client_token_var(name: &str) -> String {
        format!("{CLIENT_TOKEN_PREFIX}{}", name.to_ascii_uppercase().replace('-', "_"))
    }

    /// The environment variables this configuration's secrets are taken from, in order:
    /// what a launcher asks the vault for, and nothing else.
    pub fn secret_names(&self) -> Vec<String> {
        let mut names = vec![MARKETS_TOKEN.to_string()];
        if self.voice.is_some() {
            names.push(VOICE_TOKEN.to_string());
        }
        names.extend(self.clients.keys().map(|name| Config::client_token_var(name)));
        names
    }

    /// Take the secrets this configuration needs from `env`. A missing one is named.
    pub fn secrets(&self, env: &dyn Fn(&str) -> Option<String>) -> Result<Secrets, String> {
        let need = |var: &str, what: &str| -> Result<String, String> {
            match env(var) {
                Some(v) if !v.trim().is_empty() => Ok(v.trim().to_string()),
                _ => Err(format!("`{var}` is not set: {what}")),
            }
        };
        let markets_token = need(MARKETS_TOKEN, "the token galata-mcp presents to galata-markets")?;
        let voice_token = match &self.voice {
            Some(_) => Some(need(VOICE_TOKEN, "the voice service's token, needed because `voice` is set")?),
            None => None,
        };
        let mut client_tokens = BTreeMap::new();
        for name in self.clients.keys() {
            let var = Config::client_token_var(name);
            let token = need(&var, &format!("the credential of the local client `{name}`"))?;
            if token.len() < 24 {
                return Err(format!("`{var}` is shorter than 24 characters: a client's credential is a long random value"));
            }
            client_tokens.insert(name.clone(), token);
        }
        Ok(Secrets { markets_token, voice_token, client_tokens })
    }
}
