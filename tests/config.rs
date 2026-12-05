//! The configuration: every reason not to start, each naming its fault.

use std::collections::BTreeMap;
use std::path::Path;

use galata_mcp::config::{Config, Grant};

const GOOD: &str = r#"
listen = "127.0.0.1:8760"
address = "mcp.example.ts.net:8444"
markets = "http://127.0.0.1:8750"
voice = "http://127.0.0.1:8790"

[[login]]
login = "owner@example.com"
grant = "trade"

[[client]]
name = "dictator"
grant = "book"
"#;

fn refusal(text: &str) -> String {
    Config::parse(text, Path::new("/etc/galata-mcp")).expect_err("this configuration must be refused")
}

fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let held: BTreeMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    move |name: &str| held.get(name).cloned()
}

const FULL: [(&str, &str); 3] =
    [("GALATA_MARKETS_TOKEN_MCP", "m-0123456789abcdef"), ("GALATA_VOICE_TOKEN", "v-0123456789abcdef"), ("GALATA_MCP_CLIENT_TOKEN_DICTATOR", "c-0123456789abcdef0123456789")];

#[test]
fn a_good_configuration_is_read() {
    let config = Config::parse(GOOD, Path::new("/etc/galata-mcp")).unwrap();
    assert_eq!(config.logins["owner@example.com"], Grant::Trade);
    assert_eq!(config.clients["dictator"], Grant::Book);
    assert_eq!(config.data, Path::new("/etc/galata-mcp/var"));
    assert_eq!((config.confirm.form_seconds, config.confirm.page_seconds, config.confirm.page_only), (120, 600, false));
    let secrets = config.secrets(&env(&FULL)).unwrap();
    assert_eq!(secrets.client_tokens["dictator"], "c-0123456789abcdef0123456789");
}

#[test]
fn a_listen_address_that_is_not_loopback_is_refused_naming_it() {
    let said = refusal(&GOOD.replace("127.0.0.1:8760", "100.64.0.5:8760"));
    assert!(said.contains("100.64.0.5:8760") && said.contains("not loopback"), "{said}");
    let said = refusal(&GOOD.replace("127.0.0.1:8760", "0.0.0.0:8760"));
    assert!(said.contains("0.0.0.0:8760") && said.contains("not loopback"), "{said}");
}

#[test]
fn an_empty_allow_list_is_refused_saying_no_caller_is_listed() {
    let bare = GOOD.split("[[login]]").next().unwrap();
    let said = refusal(bare);
    assert!(said.contains("no caller is listed"), "{said}");
}

#[test]
fn a_login_listed_twice_is_refused_naming_it() {
    let said = refusal(&format!("{GOOD}\n[[login]]\nlogin = \"Owner@Example.com\"\ngrant = \"book\"\n"));
    assert!(said.contains("Owner@Example.com") && said.contains("listed twice"), "{said}");
}

#[test]
fn a_client_listed_twice_is_refused_naming_it() {
    let said = refusal(&format!("{GOOD}\n[[client]]\nname = \"dictator\"\ngrant = \"trade\"\n"));
    assert!(said.contains("dictator") && said.contains("listed twice"), "{said}");
}

#[test]
fn an_unknown_grant_is_refused_naming_the_caller_and_the_grant() {
    let said = refusal(&GOOD.replace("grant = \"trade\"", "grant = \"admin\""));
    assert!(said.contains("owner@example.com") && said.contains("`admin`"), "{said}");
    let said = refusal(&GOOD.replace("grant = \"book\"", "grant = \"root\""));
    assert!(said.contains("dictator") && said.contains("`root`"), "{said}");
}

#[test]
fn a_secret_in_the_file_is_refused_naming_the_key_and_not_its_value() {
    let said = refusal(&format!("markets_token = \"planted-value-123\"\n{GOOD}"));
    assert!(said.contains("`markets_token`") && said.contains("never in the file"), "{said}");
    assert!(!said.contains("planted-value-123"), "the refusal quotes the secret: {said}");
    let said = refusal(&GOOD.replace("grant = \"book\"", "grant = \"book\"\ncredential = \"planted-value-456\""));
    assert!(said.contains("credential") && !said.contains("planted-value-456"), "{said}");
}

#[test]
fn an_unknown_key_is_refused() {
    let said = refusal(&format!("listne = \"x\"\n{GOOD}"));
    assert!(said.contains("listne"), "{said}");
}

#[test]
fn a_missing_markets_token_is_refused_naming_the_variable() {
    let config = Config::parse(GOOD, Path::new("/")).unwrap();
    let said = config.secrets(&env(&FULL[1..])).err().unwrap();
    assert!(said.contains("GALATA_MARKETS_TOKEN_MCP") && said.contains("not set"), "{said}");
}

#[test]
fn a_missing_voice_token_is_refused_only_where_the_voice_is_configured() {
    let config = Config::parse(GOOD, Path::new("/")).unwrap();
    let without = [FULL[0], FULL[2]];
    let said = config.secrets(&env(&without)).err().unwrap();
    assert!(said.contains("GALATA_VOICE_TOKEN"), "{said}");
    let silent = Config::parse(&GOOD.replace("voice = \"http://127.0.0.1:8790\"", ""), Path::new("/")).unwrap();
    assert!(silent.secrets(&env(&without)).unwrap().voice_token.is_none());
}

#[test]
fn a_missing_client_credential_is_refused_naming_the_client_and_the_variable() {
    let config = Config::parse(GOOD, Path::new("/")).unwrap();
    let said = config.secrets(&env(&FULL[..2])).err().unwrap();
    assert!(said.contains("GALATA_MCP_CLIENT_TOKEN_DICTATOR") && said.contains("`dictator`"), "{said}");
}

#[test]
fn a_short_client_credential_is_refused_without_quoting_it() {
    let config = Config::parse(GOOD, Path::new("/")).unwrap();
    let short = [FULL[0], FULL[1], ("GALATA_MCP_CLIENT_TOKEN_DICTATOR", "shortvalue")];
    let said = config.secrets(&env(&short)).err().unwrap();
    assert!(said.contains("shorter than 24") && !said.contains("shortvalue"), "{said}");
}
