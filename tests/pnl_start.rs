//! A strategy's PnL start (`add-strategy-pnl-start`): set and cleared at once
//! under the paper grant, checked before anything is sent, and recorded under
//! its caller. Every account, strategy and figure here is invented.

mod common;

use common::{As, NOW_MS, Service, Setup};
use serde_json::json;

const READER: As<'static> = As::Login("reader@example.com");
const PAPER: As<'static> = As::Login("paper@example.com");

#[tokio::test]
async fn a_start_is_set_with_its_prices_and_cleared_and_each_is_recorded_under_its_caller() {
    let service = Service::start(Setup::default()).await;
    let at = NOW_MS * 1000 - 3_600_000_000;
    let set = service
        .call(PAPER, "pnl_start", json!({"venue": "hyperliquid", "account": "acct_s1", "strategy": "s1", "at": at.to_string(), "marks": {"BTC": "61000"}}))
        .await;
    assert!(set.ok, "{set:?}");
    let answer = &set.json["answer"];
    assert_eq!((&answer["strategy"], &answer["account"]), (&json!("s1"), &json!("hyperliquid/acct_s1")));
    assert_eq!((&answer["galata_markets"]["pnl_from"], &answer["galata_markets"]["sources"]["BTC"]), (&json!(at), &json!("given")));
    let sent = service.markets.all("PUT", "/v1/strategies/hyperliquid/acct_s1/s1/pnl-from");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].body, json!({"at": at, "marks": {"BTC": "61000"}}));

    // Now, priced by galata-markets: no `at`, no `marks` sent.
    let now = service.call(PAPER, "pnl_start", json!({"venue": "hyperliquid", "account": "acct_s1", "strategy": "s1"})).await;
    assert!(now.ok && now.json["answer"]["galata_markets"]["sources"]["BTC"] == "live", "{now:?}");
    assert_eq!(service.markets.all("PUT", "/v1/strategies/hyperliquid/acct_s1/s1/pnl-from")[1].body, json!({}));

    let cleared = service.call(PAPER, "pnl_start_clear", json!({"venue": "hyperliquid", "account": "acct_s1", "strategy": "s1"})).await;
    assert!(cleared.ok && cleared.json["answer"]["galata_markets"]["cleared"] == true, "{cleared:?}");
    assert_eq!(service.markets.count("DELETE", "/v1/strategies/hyperliquid/acct_s1/s1/pnl-from"), 1);

    let record = service.record();
    let lines: Vec<_> = record.iter().filter(|l| l["event"] == "pnl_start" || l["event"] == "pnl_start_clear").collect();
    assert_eq!(lines.len(), 3, "{record:?}");
    for line in &lines {
        assert_eq!((&line["caller"], &line["id"], &line["sent"]), (&json!("paper@example.com"), &json!("hyperliquid/acct_s1/s1"), &json!(true)));
    }
    assert_eq!(lines[0]["asked"]["marks"]["BTC"], "61000");
}

#[tokio::test]
async fn a_start_needs_the_paper_grant_and_a_bad_price_or_moment_sends_nothing() {
    let service = Service::start(Setup::default()).await;
    for tool in ["pnl_start", "pnl_start_clear"] {
        let said = service.call(READER, tool, json!({"venue": "hyperliquid", "account": "acct_s1", "strategy": "s1"})).await.refused.unwrap();
        assert!(said.contains("needs the grant `paper`"), "{tool}: {said}");
    }
    for bad in [
        json!({"marks": {"BTC": 61000}}),
        json!({"marks": {"BTC": "-1"}}),
        json!({"marks": "BTC 61000"}),
        json!({"at": "yesterday"}),
    ] {
        let mut args = json!({"venue": "hyperliquid", "account": "acct_s1", "strategy": "s1"});
        args.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        let said = service.call(PAPER, "pnl_start", args.clone()).await;
        assert!(!said.ok, "{args}: {said:?}");
    }
    assert_eq!(service.markets.count("PUT", "/v1/strategies"), 0, "nothing was sent");
    assert_eq!(service.markets.count("DELETE", "/v1/strategies"), 0, "nothing was sent");
}

#[tokio::test]
async fn galata_markets_refusal_is_passed_on_and_recorded() {
    let service = Service::start(Setup::default()).await;
    let said = service.call(PAPER, "pnl_start", json!({"venue": "hyperliquid", "account": "acct_s1", "strategy": "nobody"})).await;
    assert!(!said.ok && said.text.contains("nothing was changed"), "{said:?}");
    let line = service.record().into_iter().find(|l| l["event"] == "pnl_start").expect("recorded");
    assert!(line["reason"].as_str().unwrap().contains("nobody"), "{line}");
}
