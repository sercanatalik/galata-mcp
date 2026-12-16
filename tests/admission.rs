//! Who is admitted, what each grant is listed, how a refusal reads, and what the record keeps.

mod common;

use common::{ADDRESS, As, MARKETS_TOKEN, Service, Setup, VOICE_TOKEN, client_token};
use serde_json::{Value, json};

const MARKETS: [&str; 6] = ["whoami", "health", "prices", "candles", "instruments", "signals"];
const BOOK: [&str; 7] = ["accounts", "account_state", "fills", "strategies", "risk", "watcher_messages", "algos"];
const PAPER: [&str; 9] = ["paper_place_order", "paper_amend_order", "paper_cancel_order", "order", "algo_pause", "algo_resume", "algo_disable", "pnl_start", "pnl_start_clear"];
const TRADE: [&str; 5] = ["place_order", "amend_order", "cancel_order", "cancel_all_orders", "open_orders"];

fn up_to(groups: &[&[&str]]) -> Vec<String> {
    groups.iter().flat_map(|g| g.iter().map(|t| t.to_string())).collect()
}

// ------------------------------------------------------------- admission

#[tokio::test]
async fn a_listed_login_is_admitted_with_its_grant() {
    let service = Service::start(Setup::default()).await;
    let me = service.call(As::Login("owner@example.com"), "whoami", json!({})).await;
    assert!(me.ok, "{me:?}");
    assert_eq!((me.json["name"].as_str(), me.json["kind"].as_str(), me.json["grant"].as_str()), (Some("owner@example.com"), Some("login"), Some("trade")));
    // A login is one person however Serve writes its capitals.
    let me = service.call(As::Login("Owner@Example.com"), "whoami", json!({})).await;
    assert_eq!(me.json["name"], "owner@example.com");
}

#[tokio::test]
async fn a_login_not_listed_is_refused_saying_so_and_no_tool_runs() {
    let service = Service::start(Setup::default()).await;
    let refused = service.call(As::Login("stranger@example.com"), "health", json!({})).await;
    assert_eq!(refused.status, 200, "a refusal is the protocol's error, never a sign-in challenge");
    let said = refused.refused.expect("a protocol error");
    assert!(said.contains("stranger@example.com") && said.contains("not listed"), "{said}");
    assert_eq!(service.markets.seen.lock().unwrap().len(), 0, "no tool ran");
    // Its tool list holds one tool, which is the refusal: a client that shows nothing of a failed list still shows this.
    let (status, list) = service.rpc(As::Login("stranger@example.com"), "tools/list", json!({}), json!({})).await;
    assert_eq!(status, 200);
    let listed = list["result"]["tools"].as_array().unwrap();
    assert_eq!((listed.len(), listed[0]["name"].as_str()), (1, Some("whoami")));
    assert!(listed[0]["description"].as_str().unwrap().starts_with(&said), "{}", listed[0]["description"]);
    let me = service.call(As::Login("stranger@example.com"), "whoami", json!({})).await;
    assert!(!me.ok && me.text == said && me.json.is_null(), "whoami tells a caller not admitted nothing but the refusal: {me:?}");
    // Every refused request is one line of the record, naming the login and the device it came from.
    assert_eq!(service.record().iter().filter(|l| l["event"] == "refused" && l["caller"] == "stranger@example.com at 100.64.0.7").count(), 3);
}

#[tokio::test]
async fn a_tagged_device_is_refused_saying_no_identity_was_stated() {
    let service = Service::start(Setup::default()).await;
    let said = service.call(As::Tagged, "whoami", json!({})).await.refused.unwrap();
    assert!(said.contains("no identity was stated"), "{said}");
}

#[tokio::test]
async fn a_listed_local_client_is_admitted_by_its_credential() {
    let service = Service::start(Setup::default()).await;
    let me = service.call(As::Client("notes"), "whoami", json!({})).await;
    assert_eq!((me.json["name"].as_str(), me.json["kind"].as_str(), me.json["grant"].as_str()), (Some("notes"), Some("local client"), Some("markets")));
}

#[tokio::test]
async fn a_credential_presented_through_serve_is_refused_and_the_record_says_where_from() {
    let service = Service::start(Setup::default()).await;
    let token = client_token("dictator");
    let said = service.call(As::LoginWithBearer("stranger@example.com", &token), "whoami", json!({})).await.refused.unwrap();
    assert!(said.contains("through Tailscale Serve"), "{said}");
    // Even a listed login does not carry a client's credential in.
    assert!(service.call(As::LoginWithBearer("owner@example.com", &token), "whoami", json!({})).await.refused.is_some());
    let line = &service.record()[0];
    assert_eq!(line["event"], "refused");
    assert!(line["caller"].as_str().unwrap().contains("100.64.0.7"), "{line}");
    assert!(line["reason"].as_str().unwrap().contains("100.64.0.7"), "{line}");
}

#[tokio::test]
async fn a_wrong_credential_is_refused_and_no_tool_runs() {
    let service = Service::start(Setup::default()).await;
    let said = service.call(As::Bearer("not-any-clients-credential-000000"), "health", json!({})).await.refused.unwrap();
    assert!(said.contains("no listed client"), "{said}");
    let said = service.call(As::Nobody, "health", json!({})).await.refused.unwrap();
    assert!(said.contains("no identity was stated"), "{said}");
    assert_eq!(service.markets.seen.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn another_host_is_refused_before_any_caller_is_looked_up() {
    let service = Service::start(Setup::default()).await;
    let post = |host: &'static str, served: bool| {
        let mut request = service.request(reqwest::Method::POST, "/mcp", As::Nobody).header("Host", host).header("Content-Type", "application/json");
        if served {
            request = request.header("X-Forwarded-For", "100.64.0.7").header("Tailscale-User-Login", "owner@example.com");
        }
        request.body("{}").send()
    };
    // Through Serve, only the configured address.
    assert_eq!(post("evil.example.net", true).await.unwrap().status(), 421);
    // Straight to loopback, only the loopback address: the Serve address is not answered there.
    assert_eq!(post(ADDRESS, false).await.unwrap().status(), 421);
    assert_eq!(post("rebound.example.net:80", false).await.unwrap().status(), 421);
    assert!(service.record().is_empty(), "nothing was looked up, so nothing was recorded");
    // And it is not a sign-in challenge.
    let response = post("evil.example.net", true).await.unwrap();
    assert!(response.headers().get("www-authenticate").is_none());
}

#[tokio::test]
async fn a_page_of_another_origin_is_refused() {
    let service = Service::start(Setup::default()).await;
    let from = |origin: String| service.request(reqwest::Method::POST, "/mcp", As::Login("owner@example.com")).header("Origin", origin).header("Content-Type", "application/json").body("{}").send();
    assert_eq!(from("https://evil.example.net".to_string()).await.unwrap().status(), 400);
    assert_ne!(from(format!("https://{ADDRESS}")).await.unwrap().status(), 421);
}

// ---------------------------------------------------- grants and the list

#[tokio::test]
async fn each_grant_is_listed_exactly_its_tools_every_time() {
    let service = Service::start(Setup::default()).await;
    let cases: [(As<'_>, Vec<String>); 6] = [
        (As::Login("guest@example.com"), up_to(&[&MARKETS])),
        (As::Client("notes"), up_to(&[&MARKETS])),
        (As::Login("reader@example.com"), up_to(&[&MARKETS, &BOOK])),
        (As::Login("paper@example.com"), up_to(&[&MARKETS, &BOOK, &PAPER])),
        (As::Login("owner@example.com"), up_to(&[&MARKETS, &BOOK, &PAPER, &TRADE])),
        (As::Client("dictator"), up_to(&[&MARKETS, &BOOK, &PAPER, &TRADE])),
    ];
    for (who, expected) in cases {
        assert_eq!(service.listed(who).await.unwrap(), expected, "{who:?}");
    }
    // Two trade callers, at different times: the same tools, names and inputs.
    let (_, first) = service.rpc(As::Login("owner@example.com"), "tools/list", json!({}), json!({})).await;
    service.pass(3600);
    let (_, second) = service.rpc(As::Client("dictator"), "tools/list", json!({}), json!({})).await;
    assert_eq!(first["result"]["tools"], second["result"]["tools"]);
    // The list depends on who asks: it is never to be kept for another caller.
    assert_eq!(first["result"]["cacheScope"], "private");
}

#[tokio::test]
async fn a_book_caller_is_listed_no_order_tool_and_refused_one_naming_the_grant() {
    let service = Service::start(Setup::default()).await;
    let listed = service.listed(As::Login("reader@example.com")).await.unwrap();
    assert!(PAPER.iter().chain(TRADE.iter()).all(|t| !listed.contains(&t.to_string())));
    let said = service.call(As::Login("reader@example.com"), "paper_place_order", json!({})).await.refused.unwrap();
    assert!(said.contains("needs the grant `paper`") && said.contains("holds `book`"), "{said}");
    let said = service.call(As::Login("paper@example.com"), "place_order", json!({})).await.refused.unwrap();
    assert!(said.contains("needs the grant `trade`"), "{said}");
    let said = service.call(As::Login("guest@example.com"), "account_state", json!({"venue": "hyperliquid", "account": "acct"})).await.refused.unwrap();
    assert!(said.contains("needs the grant `book`"), "{said}");
    assert_eq!(service.markets.seen.lock().unwrap().len(), 0);
    // A trade caller reads prices.
    assert!(service.call(As::Login("owner@example.com"), "prices", json!({"venue": "hyperliquid", "tickers": ["BTC"]})).await.ok);
}

#[tokio::test]
async fn a_tool_that_does_not_exist_is_refused_naming_it() {
    let service = Service::start(Setup::default()).await;
    let said = service.call(As::Login("owner@example.com"), "transfer_funds", json!({})).await.refused.unwrap();
    assert!(said.contains("transfer_funds"), "{said}");
}

#[tokio::test]
async fn an_older_revision_is_told_the_revision_spoken() {
    let service = Service::start(Setup::default()).await;
    let response = service
        .request(reqwest::Method::POST, "/mcp", As::Login("owner@example.com"))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "old", "version": "0"}}}))
        .send()
        .await
        .unwrap();
    assert!(![401, 403].contains(&response.status().as_u16()));
    let answer: Value = response.json().await.unwrap();
    assert_eq!(answer["error"]["data"]["supported"], json!(["2026-07-28"]), "{answer}");
}

#[tokio::test]
async fn whoami_says_how_a_real_order_would_be_approved() {
    let service = Service::start(Setup::default()).await;
    let client = service.call(As::Client("dictator"), "whoami", json!({})).await.json;
    assert_eq!((client["name"].as_str(), client["kind"].as_str(), client["grant"].as_str()), (Some("dictator"), Some("local client"), Some("trade")));
    assert!(client["real_orders"].as_str().unwrap().contains("on the confirm page"), "{client}");
    let owner = service.call(As::Login("owner@example.com"), "whoami", json!({})).await.json;
    assert!(owner["real_orders"].as_str().unwrap().contains("form"), "{owner}");
    let reader = service.call(As::Login("reader@example.com"), "whoami", json!({})).await.json;
    assert_eq!(reader["real_orders"], "not granted");
}

#[tokio::test]
async fn health_names_a_service_that_is_down() {
    let service = Service::start(Setup::default()).await;
    let health = service.call(As::Client("notes"), "health", json!({})).await;
    assert!(health.ok, "{health:?}");
    let down = health.json["answer"]["services"].as_array().unwrap().iter().find(|s| s["state"] == "down").unwrap().clone();
    assert_eq!((down["name"].as_str(), down["findings"][0].as_str()), (Some("ledger"), Some("no heartbeat for 120 s")));
}

// -------------------------------------------------------------- the record

#[tokio::test]
async fn a_refused_call_leaves_one_entry_with_time_caller_and_reason() {
    let service = Service::start(Setup::default()).await;
    service.call(As::Login("stranger@example.com"), "prices", json!({"venue": "hyperliquid", "tickers": ["BTC"]})).await;
    let record = service.record();
    assert_eq!(record.len(), 1, "{record:?}");
    let line = &record[0];
    assert_eq!((line["at_ms"].as_u64(), line["caller"].as_str(), line["event"].as_str(), line["what"].as_str()), (Some(common::NOW_MS), Some("stranger@example.com at 100.64.0.7"), Some("refused"), Some("prices")));
    assert!(line["reason"].as_str().unwrap().contains("not listed"));
    // A call outside the grant is one entry too, and an answered read is none.
    service.call(As::Login("guest@example.com"), "risk", json!({})).await;
    service.call(As::Login("owner@example.com"), "health", json!({})).await;
    let record = service.record();
    assert_eq!(record.len(), 2);
    assert_eq!((record[1]["caller"].as_str(), record[1]["what"].as_str()), (Some("guest@example.com"), Some("risk")));
}

/// Everything the service says in a session, searched for every secret it holds.
#[tokio::test]
async fn no_answer_refusal_or_record_line_holds_a_secret() {
    let service = Service::start(Setup::default()).await;
    let owner = As::Login("owner@example.com");
    let dictator = client_token("dictator");
    let mut said: Vec<String> = vec![];

    // Refusals of every kind, some of them carrying a secret in.
    for who in [As::Login("stranger@example.com"), As::Tagged, As::Nobody, As::Bearer("wrong-credential-0000000000000000"), As::LoginWithBearer("owner@example.com", &dictator)] {
        said.push(service.call(who, "whoami", json!({})).await.raw.to_string());
        said.push(format!("{:?}", service.listed(who).await));
    }
    // An upstream that quotes the request it refused, token and all.
    for (status, body) in [
        (401, json!(format!("the token Bearer {MARKETS_TOKEN} is not accepted"))),
        (500, json!({"error": "internal", "request": {"headers": {"authorization": format!("Bearer {MARKETS_TOKEN}")}}})),
        (422, json!({"error": format!("refused; you sent {MARKETS_TOKEN}")})),
    ] {
        service.markets.fail_on("*", "/v1/", status, body);
        for (tool, args) in [
            ("prices", json!({"venue": "hyperliquid", "tickers": ["BTC"]})),
            ("risk", json!({})),
            ("paper_place_order", json!({"venue": "hyperliquid", "account": "example-paper", "ticker": "BTC", "side": "buy", "size": "0.01", "type": "limit", "price": "90000"})),
            ("place_order", json!({"venue": "hyperliquid", "account": "acct", "ticker": "BTC", "side": "buy", "size": "0.01", "type": "limit", "price": "90000"})),
            ("cancel_all_orders", json!({"venue": "hyperliquid", "account": "acct"})),
        ] {
            let answer = service.call(owner, tool, args).await;
            assert!(!answer.ok, "{tool} with galata-markets failing: {answer:?}");
            said.push(answer.raw.to_string());
        }
        service.markets.heal();
    }
    // The voice service doing the same.
    service.voice.as_ref().unwrap().down.store(true, std::sync::atomic::Ordering::SeqCst);
    said.push(service.call(owner, "watcher_messages", json!({})).await.raw.to_string());
    // A real order through to its page and its approval, and one through the form.
    let args = json!({"venue": "hyperliquid", "account": "acct", "ticker": "BTC", "side": "buy", "size": "0.01", "type": "limit", "price": "90000"});
    let held = service.call(As::Client("dictator"), "place_order", args.clone()).await;
    assert!(held.ok, "{held:?}");
    said.push(held.raw.to_string());
    let page = service.request(reqwest::Method::GET, &format!("/confirm/{}", held.json["order_id"].as_str().unwrap()), owner).send().await.unwrap().text().await.unwrap();
    said.push(page);
    let form = service.call_with(owner, "place_order", json!({"name": "place_order", "arguments": args}), common::can_form()).await;
    let state = form.raw["result"]["requestState"].as_str().expect("a state").to_string();
    said.push(form.raw["result"]["inputRequests"].to_string());
    said.push(service.call(owner, "order", json!({"order_id": held.json["order_id"]})).await.raw.to_string());

    let everything = format!("{}\n{}", said.join("\n"), service.record_text());
    for secret in [MARKETS_TOKEN.to_string(), VOICE_TOKEN.to_string(), dictator, client_token("notes"), state] {
        assert!(!everything.contains(&secret), "a secret or a state value was given out: …{}", &secret[secret.len() - 6..]);
    }
    assert!(service.record().len() >= 10, "the refusals were recorded");
}
