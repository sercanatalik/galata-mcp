//! The algo switches (`add-mcp-algo-switches`): an algo is paused and
//! disabled at once, a paper algo alone is resumed, none is ever enabled, and
//! every switch is recorded under its caller.

mod common;

use common::{As, Service, Setup};
use serde_json::json;

const OWNER: As<'static> = As::Login("owner@example.com");
const READER: As<'static> = As::Login("reader@example.com");
const PAPER: As<'static> = As::Login("paper@example.com");

#[tokio::test]
async fn an_algo_is_paused_at_once_and_the_switch_recorded_under_its_caller() {
    let service = Service::start(Setup::default()).await;
    let paused = service.call(PAPER, "algo_pause", json!({"name": "algo-real"})).await;
    assert!(paused.ok, "{paused:?}");
    let answer = &paused.json["answer"];
    assert_eq!(answer["algo"], "algo-real");
    assert_eq!(answer["account"], "hyperliquid/acct_s1");
    assert_eq!((&answer["galata_markets"]["changed"], &answer["galata_markets"]["cancelled"]), (&json!(true), &json!(1)));
    assert_eq!(service.markets.count("POST", "/v1/algos/algo-real/pause"), 1);
    let line = service.record().into_iter().find(|l| l["event"] == "algo_pause").expect("the pause is recorded");
    assert_eq!((&line["caller"], &line["id"], &line["sent"]), (&json!("paper@example.com"), &json!("algo-real"), &json!(true)));
    assert_eq!(line["answer"]["cancelled"], 1);

    // Paused again: galata-markets says nothing changed, and that is passed on.
    let again = service.call(PAPER, "algo_pause", json!({"name": "algo-real"})).await;
    assert!(again.ok && again.json["answer"]["galata_markets"]["changed"] == false, "{again:?}");
}

#[tokio::test]
async fn the_switches_need_the_paper_grant() {
    let service = Service::start(Setup::default()).await;
    for tool in ["algo_pause", "algo_resume", "algo_disable"] {
        let said = service.call(READER, tool, json!({"name": "algo-paper"})).await.refused.unwrap();
        assert!(said.contains("needs the grant `paper`"), "{tool}: {said}");
    }
    assert_eq!(service.markets.count("POST", "/v1/algos"), 0, "nothing was sent");
    assert_eq!(service.record().iter().filter(|l| l["event"] == "refused").count(), 3);
}

#[tokio::test]
async fn a_paper_algo_is_resumed_and_a_real_account_algo_is_refused_before_anything_is_sent() {
    let service = Service::start(Setup::default()).await;
    for name in ["algo-paper", "algo-real"] {
        assert!(service.call(PAPER, "algo_pause", json!({"name": name})).await.ok);
    }
    let resumed = service.call(PAPER, "algo_resume", json!({"name": "algo-paper"})).await;
    assert!(resumed.ok && resumed.json["answer"]["galata_markets"]["changed"] == true, "{resumed:?}");

    let refused = service.call(OWNER, "algo_resume", json!({"name": "algo-real"})).await;
    assert!(!refused.ok && refused.text.contains("resumed from the desk") && refused.text.contains("Nothing was sent"), "{refused:?}");
    assert_eq!(service.markets.count("POST", "/v1/algos/algo-real/resume"), 0);
    assert_eq!(service.markets.algos.lock().unwrap()["algo-real"]["paused"], true, "it stays paused");
    let line = service.record().into_iter().find(|l| l["event"] == "algo_resume" && l["id"] == "algo-real").expect("the refusal is recorded");
    assert_eq!((&line["caller"], &line["sent"]), (&json!("owner@example.com"), &json!(false)));
    assert!(line["reason"].as_str().unwrap().contains("resumed from the desk"));
}

#[tokio::test]
async fn a_disable_lists_the_positions_it_left_open() {
    let service = Service::start(Setup::default()).await;
    let disabled = service.call(PAPER, "algo_disable", json!({"name": "algo-paper"})).await;
    assert!(disabled.ok, "{disabled:?}");
    let answer = &disabled.json["answer"];
    assert_eq!((&answer["galata_markets"]["changed"], &answer["galata_markets"]["cancelled"]), (&json!(true), &json!(2)));
    // The strategy's positions on its account, as galata-markets states them.
    assert_eq!(service.markets.count("GET", "/v1/strategies/paper/example-paper/example"), 1);
    assert_eq!(answer["left_open"]["instruments"][0]["size"], "0.05000");
    assert!(answer["note"].as_str().unwrap().contains("closes no position"), "{answer}");

    // Already disabled: nothing changed, and no positions are read.
    let again = service.call(PAPER, "algo_disable", json!({"name": "algo-paper"})).await;
    assert!(again.ok && again.json["answer"]["galata_markets"]["changed"] == false, "{again:?}");
    assert!(again.json["answer"].get("left_open").is_none());
    assert_eq!(service.markets.count("GET", "/v1/strategies"), 1);
}

#[tokio::test]
async fn a_disable_is_reported_when_its_positions_cannot_be_read() {
    let service = Service::start(Setup::default()).await;
    service.markets.fail_on("GET", "/v1/strategies", 500, json!("the disk is full"));
    let disabled = service.call(PAPER, "algo_disable", json!({"name": "algo-real"})).await;
    assert!(disabled.ok, "the disable itself happened: {disabled:?}");
    let answer = &disabled.json["answer"];
    assert_eq!(answer["galata_markets"]["changed"], true);
    assert!(answer["left_open_unread"].as_str().unwrap().contains("the disk is full"), "{answer}");
    assert!(answer["note"].as_str().unwrap().contains("could not be read"), "{answer}");
}

#[tokio::test]
async fn an_unknown_algo_or_a_refusal_by_galata_markets_is_passed_on_and_recorded() {
    let service = Service::start(Setup::default()).await;
    let unknown = service.call(PAPER, "algo_pause", json!({"name": "nobody"})).await;
    assert!(!unknown.ok && unknown.text.contains("no algo nobody is recorded") && unknown.text.contains("nothing was sent"), "{unknown:?}");
    assert_eq!(service.markets.count("POST", "/v1/algos"), 0);
    // A disabled algo is not paused: galata-markets' refusal is passed on as given.
    assert!(service.call(PAPER, "algo_disable", json!({"name": "algo-paper"})).await.ok);
    let refused = service.call(PAPER, "algo_pause", json!({"name": "algo-paper"})).await;
    assert!(!refused.ok && refused.text.contains("is disabled"), "{refused:?}");
    let lines: Vec<_> = service.record().into_iter().filter(|l| l["event"] == "algo_pause").collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1]["sent"], true);
    assert!(lines[1]["reason"].as_str().unwrap().contains("is disabled"));
}

#[tokio::test]
async fn no_tool_enables_an_algo_and_the_switches_are_declared_as_changes() {
    let service = Service::start(Setup::default()).await;
    let (_, listed) = service.rpc(OWNER, "tools/list", json!({}), json!({})).await;
    let tools = listed["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(!names.iter().any(|n| n.contains("enable")), "{names:?}");
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        let read_only = tool["annotations"]["readOnlyHint"] == true;
        match name {
            "algo_pause" | "algo_resume" | "algo_disable" => assert!(!read_only, "{name}"),
            "algos" => assert!(read_only, "{name}"),
            _ => {}
        }
    }
    for name in ["algos", "algo_pause", "algo_resume", "algo_disable"] {
        assert!(names.contains(&name), "{name} is listed to a trade caller");
    }
}
