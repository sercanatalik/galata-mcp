//! Paper orders: sent at once, named by galata-mcp, and never pointed at a real account.

mod common;

use std::sync::atomic::Ordering;

use common::{As, Service, Setup};
use serde_json::{Value, json};

const TRADER: As<'static> = As::Login("paper@example.com");

fn buy() -> Value {
    json!({"venue": "hyperliquid", "account": "example-paper", "ticker": "BTC", "side": "buy", "size": "0.01", "type": "limit", "price": "90000"})
}

fn with(mut order: Value, key: &str, value: Value) -> Value {
    order[key] = value;
    order
}

fn without(mut order: Value, key: &str) -> Value {
    order.as_object_mut().unwrap().remove(key);
    order
}

#[tokio::test]
async fn a_paper_order_is_sent_at_once_under_an_id_galata_mcp_gives_it() {
    let service = Service::start(Setup::default()).await;
    let placed = service.call(TRADER, "paper_place_order", with(buy(), "strategy", json!("example"))).await;
    assert!(placed.ok, "{placed:?}");
    let id = placed.json["order_id"].as_str().unwrap().to_string();
    assert!(id.starts_with('p') && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric()), "{id}");
    assert_eq!((placed.json["paper"].as_bool(), placed.json["state"].as_str()), (Some(true), Some("sent")));
    assert!(placed.json["note"].as_str().unwrap().contains("a paper order"));
    // What galata-markets received: the terms as stated, under that id, and no approval was asked.
    let sent = service.markets.all("POST", "/v1/paper/accounts/example-paper/orders");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].body, json!({"client_order_id": id, "venue": "hyperliquid", "ticker": "BTC", "side": "buy", "size": "0.01", "type": "limit", "limit_price": "90000", "time_in_force": "gtc", "reduce_only": false, "strategy": "example"}));
    // The record holds it, with who placed it.
    let record = service.record();
    assert_eq!(record.len(), 1);
    assert_eq!((record[0]["event"].as_str(), record[0]["caller"].as_str(), record[0]["id"].as_str()), (Some("paper_order"), Some("paper@example.com"), Some(id.as_str())));
    // What became of it is read by its id.
    let read = service.call(TRADER, "order", json!({"order_id": id})).await;
    assert_eq!((read.json["kind"].as_str(), read.json["state"].as_str(), read.json["proposed_by"].as_str()), (Some("paper"), Some("sent"), Some("paper@example.com")));
    assert_eq!(read.json["galata_markets"]["status"], "open");
}

#[tokio::test]
async fn a_paper_order_is_amended_and_cancelled_by_its_id() {
    let service = Service::start(Setup::default()).await;
    let id = service.call(TRADER, "paper_place_order", buy()).await.json["order_id"].as_str().unwrap().to_string();
    let amended = service.call(TRADER, "paper_amend_order", json!({"order_id": id, "price": "89000"})).await;
    assert!(amended.ok && amended.json["amend_sent"] == true, "{amended:?}");
    let patch = &service.markets.all("PATCH", "/v1/paper/accounts/example-paper/orders/")[0];
    assert_eq!((patch.path.as_str(), &patch.body), (format!("/v1/paper/accounts/example-paper/orders/{id}").as_str(), &json!({"price": "89000"})));
    let nothing = service.call(TRADER, "paper_amend_order", json!({"order_id": id})).await;
    assert!(!nothing.ok && nothing.text.contains("`price`"), "{nothing:?}");
    let cancelled = service.call(TRADER, "paper_cancel_order", json!({"order_id": id})).await;
    assert!(cancelled.ok && cancelled.json["cancel_sent"] == true);
    assert_eq!(service.call(TRADER, "order", json!({"order_id": id})).await.json["galata_markets"]["status"], "cancelled");
    // An id galata-mcp did not give is no paper order of its own.
    let unknown = service.call(TRADER, "paper_cancel_order", json!({"order_id": "p-not-issued"})).await;
    assert!(!unknown.ok && unknown.text.contains("no paper order"), "{unknown:?}");
    assert_eq!(service.markets.count("DELETE", "/v1/paper/"), 1);
}

#[tokio::test]
async fn a_paper_tool_naming_a_real_account_sends_nothing() {
    let service = Service::start(Setup::default()).await;
    for real in ["acct", "acct_s1"] {
        let refused = service.call(TRADER, "paper_place_order", with(buy(), "account", json!(real))).await;
        assert!(!refused.ok && refused.text.contains("is not a paper account") && refused.text.contains("nothing was sent"), "{refused:?}");
    }
    assert_eq!(service.markets.count("POST", "/v1/"), 0);
    assert!(service.record().is_empty());
}

#[tokio::test]
async fn an_order_missing_a_term_or_stating_an_amount_as_a_number_is_refused_naming_the_field() {
    let service = Service::start(Setup::default()).await;
    let cases: Vec<(Value, &str)> = vec![
        (without(buy(), "price"), "`price` is missing"),
        (with(buy(), "size", json!(0.01)), "`size` must be decimal text"),
        (with(buy(), "price", json!(90000)), "`price` must be decimal text"),
        (without(buy(), "side"), "`side` is missing"),
        (without(buy(), "size"), "`size` is missing"),
        (without(buy(), "ticker"), "`ticker` is missing"),
        (with(buy(), "side", json!("long")), "`side` is `buy` or `sell`"),
        (with(buy(), "size", json!("-0.01")), "`size` must be an amount above zero"),
        (with(buy(), "time_in_force", json!("fok")), "`time_in_force` is"),
        // A trigger order, asked for either way.
        (with(buy(), "stop_loss", json!("80000")), "unsupported"),
        (with(buy(), "type", json!("stop")), "unsupported"),
        (with(buy(), "type", json!("take_profit")), "unsupported"),
    ];
    for (order, names) in cases {
        let refused = service.call(TRADER, "paper_place_order", order.clone()).await;
        assert!(!refused.ok && refused.text.contains(names), "{order}: {refused:?}");
    }
    assert_eq!(service.markets.count("POST", "/v1/"), 0, "nothing was sent");
}

fn market(side: &str) -> Value {
    with(without(with(buy(), "type", json!("market")), "price"), "side", json!(side))
}

#[tokio::test]
async fn a_market_buy_with_the_mid_at_100000_and_one_percent_is_sent_at_101000_to_fill_at_once_or_not_at_all() {
    let service = Service::start(Setup::default()).await;
    let placed = service.call(TRADER, "paper_place_order", market("buy")).await;
    assert!(placed.ok, "{placed:?}");
    assert_eq!(placed.json["market"], json!({"worst_price": "101000", "mid": "100000", "market_pct": "1"}));
    let sent = &service.markets.all("POST", "/v1/paper/")[0].body;
    assert_eq!((sent["type"].as_str(), sent["limit_price"].as_str(), sent["time_in_force"].as_str()), (Some("limit"), Some("101000"), Some("ioc")));
    // The mid was read for the order's venue and instrument.
    let asked = &service.markets.all("GET", "/v1/prices")[0].query;
    assert_eq!((asked["venue"].as_str(), asked["tickers"].as_str()), ("hyperliquid", "BTC"));
    // A sell accepts the same distance the other way.
    service.call(TRADER, "paper_place_order", market("sell")).await;
    assert_eq!(service.markets.all("POST", "/v1/paper/")[1].body["limit_price"], "99000");
    // The order's own distance, where it states one.
    service.call(TRADER, "paper_place_order", with(market("buy"), "market_pct", json!("0.5"))).await;
    assert_eq!(service.markets.all("POST", "/v1/paper/")[2].body["limit_price"], "100500");
    // A market order takes no price of the caller's, and a limit order no distance.
    let priced = service.call(TRADER, "paper_place_order", with(market("buy"), "price", json!("1"))).await;
    assert!(!priced.ok && priced.text.contains("`price`: a market order takes none"), "{priced:?}");
    let distant = service.call(TRADER, "paper_place_order", with(buy(), "market_pct", json!("1"))).await;
    assert!(!distant.ok && distant.text.contains("`market_pct` is a market order's alone"), "{distant:?}");
}

#[tokio::test]
async fn the_deployments_default_distance_is_the_configurations() {
    let service = Service::start(Setup { orders: "market_pct = \"2.5\"", ..Setup::default() }).await;
    service.call(TRADER, "paper_place_order", market("buy")).await;
    assert_eq!(service.markets.all("POST", "/v1/paper/")[0].body["limit_price"], "102500");
}

#[tokio::test]
async fn a_market_order_with_no_mid_younger_than_a_minute_is_refused() {
    let service = Service::start(Setup::default()).await;
    // The newest mid of this instrument is 63 seconds old.
    let stale = service.call(TRADER, "paper_place_order", with(market("buy"), "ticker", json!("STALE"))).await;
    assert!(!stale.ok && stale.text.contains("no fresh price is held") && stale.text.contains("63 s old"), "{stale:?}");
    // No mid at all.
    let none = service.call(TRADER, "paper_place_order", with(market("buy"), "ticker", json!("NOPE"))).await;
    assert!(!none.ok && none.text.contains("no fresh price is held"), "{none:?}");
    // The mid ages: the same instrument a minute later.
    service.pass(59);
    let aged = service.call(TRADER, "paper_place_order", market("buy")).await;
    assert!(!aged.ok && aged.text.contains("61 s old"), "{aged:?}");
    assert_eq!(service.markets.count("POST", "/v1/"), 0, "nothing was sent");
    // A limit order needs no mid.
    assert!(service.call(TRADER, "paper_place_order", buy()).await.ok);
}

#[tokio::test]
async fn a_refusal_by_galata_markets_is_told_as_given_and_nothing_is_retried() {
    let service = Service::start(Setup::default()).await;
    service.markets.fail_on("POST", "/v1/paper/", 422, json!({"error": "the order would cross the account's own resting order"}));
    let refused = service.call(TRADER, "paper_place_order", buy()).await;
    assert!(!refused.ok && refused.text.contains("the order would cross the account's own resting order"), "{refused:?}");
    assert_eq!(service.markets.count("POST", "/v1/paper/"), 1, "one attempt, no retry");
    let id = service.record()[0]["id"].as_str().unwrap().to_string();
    assert_eq!(service.call(TRADER, "order", json!({"order_id": id})).await.json["state"], "rejected");
    // Not stored reads as not placed.
    service.markets.heal();
    service.markets.fail_on("POST", "/v1/paper/", 503, json!("not stored in time: not placed"));
    assert!(!service.call(TRADER, "paper_place_order", buy()).await.ok);
    let id = service.record().iter().rev().find(|l| l["event"] == "paper_order").unwrap()["id"].as_str().unwrap().to_string();
    let read = service.call(TRADER, "order", json!({"order_id": id})).await;
    assert_eq!(read.json["state"], "not_placed");
    assert!(read.json["reason"].as_str().unwrap().contains("not stored in time"));
    let _ = service.markets.unmeasured.load(Ordering::SeqCst);
}

#[tokio::test]
async fn an_id_never_issued_is_unknown() {
    let service = Service::start(Setup::default()).await;
    let unknown = service.call(TRADER, "order", json!({"order_id": "m-not-issued"})).await;
    assert!(!unknown.ok && unknown.text.contains("`m-not-issued` is unknown"), "{unknown:?}");
    assert_eq!(service.markets.seen.lock().unwrap().len(), 0);
}
