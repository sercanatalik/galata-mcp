//! The documents and the code say the same thing.

mod common;

use std::path::Path;

use common::{As, Service, Setup};
use galata_mcp::config::{Config, Grant, KEYS};
use galata_mcp::{record, tools};
use serde_json::Value;

fn document(name: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn every_configuration_key_is_documented_and_every_documented_key_exists() {
    let doc = document("docs/configuration.md");
    for key in KEYS {
        assert!(doc.contains(&format!("| `{key}` |")), "docs/configuration.md has no row for `{key}`");
    }
    // The other way: a key the document's table names is one the code reads.
    let keys = doc.split("## Keys").nth(1).unwrap().split("\n## ").next().unwrap();
    for row in keys.lines().filter(|l| l.starts_with("| `")) {
        let key = row.split('`').nth(1).unwrap();
        assert!(KEYS.contains(&key), "docs/configuration.md documents `{key}`, which the code does not read");
    }
    for variable in ["GALATA_MARKETS_TOKEN_MCP", "GALATA_VOICE_TOKEN", "GALATA_MCP_CLIENT_TOKEN_<NAME>"] {
        assert!(doc.contains(variable), "{variable}");
    }
    for event in record::EVENTS {
        assert!(doc.contains(&format!("`{event}`")), "docs/configuration.md does not describe the record's `{event}`");
    }
}

#[test]
fn the_example_configuration_is_one_the_service_reads_and_it_sets_every_key() {
    let example = document("galata-mcp.example.toml");
    let config = Config::parse(&example, Path::new("/etc/galata-mcp")).expect("the example parses");
    assert_eq!(config.logins["owner@example.com"], Grant::Trade);
    assert_eq!(config.clients["dictator"], Grant::Book);
    for key in KEYS {
        let last = key.rsplit('.').next().unwrap();
        assert!(example.contains(last), "the example does not set `{key}`");
    }
}

#[test]
fn the_grants_table_is_the_catalogue() {
    let doc = document("docs/configuration.md");
    let table = doc.split("## Grants").nth(1).unwrap().split("\n## ").next().unwrap();
    for grant in Grant::ALL {
        let row = table.lines().find(|l| l.starts_with(&format!("| `{}` |", grant.name()))).unwrap_or_else(|| panic!("no row for {}", grant.name()));
        let named: Vec<&str> = row.split('`').skip(3).step_by(2).collect();
        let own: Vec<&str> = tools::catalogue().iter().filter(|t| t.grant == grant).map(|t| t.name).collect();
        assert_eq!(named, own, "the row of `{}`", grant.name());
    }
}

#[test]
fn every_tool_has_a_section_with_its_grant_its_inputs_and_whether_it_changes_anything() {
    let doc = document("docs/tools.md");
    let catalogue = tools::catalogue();
    for tool in &catalogue {
        let heading = format!("\n### `{}`\n", tool.name);
        let section = doc.split(&heading).nth(1).unwrap_or_else(|| panic!("docs/tools.md has no section for `{}`", tool.name)).split("\n##").next().unwrap();
        assert!(section.contains(&format!("Grant: `{}`.", tool.grant.name())), "`{}`: the grant", tool.name);
        assert_eq!(section.contains("Read-only."), tool.read_only, "`{}`: read-only", tool.name);
        assert_eq!(section.contains("Changes."), !tool.read_only, "`{}`: changes", tool.name);
        let schema = tool.schema();
        for input in schema["properties"].as_object().unwrap().keys() {
            assert!(section.contains(&format!("`{input}`")), "`{}`: the input `{input}` is not documented", tool.name);
        }
    }
    // No section for a tool that does not exist.
    for heading in doc.lines().filter_map(|l| l.strip_prefix("### `")) {
        let name = heading.trim_end_matches('`');
        assert!(catalogue.iter().any(|t| t.name == name), "docs/tools.md documents `{name}`, which is no tool");
    }
    // Only order tools, algo switches and a PnL start lack the read-only mark.
    let changes: Vec<&str> = catalogue.iter().filter(|t| !t.read_only).map(|t| t.name).collect();
    assert_eq!(
        changes,
        ["paper_place_order", "paper_amend_order", "paper_cancel_order", "algo_pause", "algo_resume", "algo_disable", "pnl_start", "pnl_start_clear", "place_order", "amend_order", "cancel_order", "cancel_all_orders"]
    );
    // The caps are the code's.
    assert!(doc.contains(&format!("At most {} candles", tools::CANDLES)));
    assert!(doc.contains(&format!("At most {} fills", tools::FILLS)));
    assert!(doc.contains(&format!("At most {} messages", tools::MESSAGES)));
    assert!(doc.contains("60,000 characters") && tools::CHARS == 60_000);
    assert!(doc.contains("the last 24 hours"));
}

#[tokio::test]
async fn the_documented_paper_order_runs() {
    let doc = document("docs/tools.md");
    let block = doc.split("<!-- example: paper_place_order -->").nth(1).unwrap().split("```json").nth(1).unwrap().split("```").next().unwrap();
    let example: Value = serde_json::from_str(block).expect("the example is JSON");
    let service = Service::start(Setup::default()).await;
    let placed = service.call(As::Login("paper@example.com"), "paper_place_order", example.clone()).await;
    assert!(placed.ok, "{placed:?}");
    // The documented answer's fields are the answer's.
    for field in ["order_id", "paper", "account", "state", "galata_markets"] {
        assert!(placed.json.get(field).is_some(), "the answer has no `{field}`");
    }
    assert_eq!((placed.json["account"].as_str(), placed.json["state"].as_str()), (Some("example-paper"), Some("sent")));
    assert_eq!(service.markets.all("POST", "/v1/paper/")[0].body["limit_price"], example["price"]);
}

#[test]
fn every_state_an_order_reads_as_is_documented() {
    let doc = document("docs/orders.md");
    let table = doc.split("## States").nth(1).unwrap().split("\n## ").next().unwrap();
    for state in record::STATES {
        assert!(table.contains(&format!("| `{state}` |")), "docs/orders.md has no row for the state `{state}`");
    }
    let rows = table.lines().filter(|l| l.starts_with("| `")).count();
    assert_eq!(rows, record::STATES.len(), "docs/orders.md documents a state the code does not have");
    // The code sets no state outside the list.
    let source = ["src/app.rs", "src/record.rs"].map(document).join("\n");
    for piece in source.split("state: \"").skip(1) {
        let state = piece.split('"').next().unwrap();
        assert!(record::STATES.contains(&state), "the code sets the state `{state}`, which is not in the list");
    }
    for word in ["confirm.form_seconds", "confirm.page_seconds", "confirm.page_above_usd", "confirm.page_only", "cancel_order", "cancel_all_orders", "open_orders"] {
        assert!(doc.contains(word), "{word}");
    }
}

#[test]
fn the_dictator_document_names_the_bridge_as_it_is_run() {
    let doc = document("docs/dictator.md");
    assert!(doc.contains(galata_mcp::bridge::TOKEN_VAR) && doc.contains("--token-file") && doc.contains("`bridge` `--client` `dictator`"));
    assert!(doc.contains("http://127.0.0.1:8760") && doc.contains("8760/mcp") || doc.contains("--url"));
    // Every tool the document says to leave at confirm is one that changes something, and all of them are named.
    for tool in tools::catalogue().iter().filter(|t| !t.read_only) {
        assert!(doc.contains(&format!("`{}`", tool.name)), "docs/dictator.md does not name `{}`", tool.name);
    }
}
