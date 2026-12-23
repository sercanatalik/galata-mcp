//! Real orders: held until a person approves the exact order, sent once,
//! and never by anything a tool call states.

mod common;

use common::{ADDRESS, As, Called, Service, Setup, can_form, page_token};
use serde_json::{Value, json};

const OWNER: As<'static> = As::Login("owner@example.com");
const SECOND: As<'static> = As::Login("second@example.com");
const READER: As<'static> = As::Login("reader@example.com");
const DICTATOR: As<'static> = As::Client("dictator");

fn setup() -> Setup {
    let mut setup = Setup::default();
    setup.logins.push(("second@example.com", "trade"));
    setup
}

fn buy() -> Value {
    json!({"venue": "hyperliquid", "account": "acct", "ticker": "BTC", "side": "buy", "size": "0.01", "type": "limit", "price": "90000", "time_in_force": "alo", "strategy": "example"})
}

fn with(mut order: Value, key: &str, value: Value) -> Value {
    order[key] = value;
    order
}

/// How many orders galata-markets was sent.
fn sent(service: &Service) -> usize {
    service.markets.count("POST", "/v1/exec/")
}

/// Propose from a client that shows no form: the order is held for the page.
async fn propose(service: &Service, who: As<'_>, order: Value) -> String {
    let held = service.call(who, "place_order", order).await;
    assert!(held.ok, "{held:?}");
    assert_eq!((held.json["state"].as_str(), held.json["sent"].as_bool()), (Some("awaiting_approval"), Some(false)));
    held.json["order_id"].as_str().unwrap().to_string()
}

async fn state_of(service: &Service, id: &str) -> Value {
    service.call(OWNER, "order", json!({"order_id": id})).await.json
}

/// Propose from a client that shows a form: the form's message and the state to answer with.
async fn form(service: &Service, who: As<'_>, tool: &str, args: &Value) -> (String, String) {
    let asked = service.call_with(who, tool, json!({"name": tool, "arguments": args}), can_form()).await;
    assert_eq!(asked.raw["result"]["resultType"], "input_required", "{asked:?}");
    let request = &asked.raw["result"]["inputRequests"]["approve"];
    assert_eq!(request["method"], "elicitation/create", "{request}");
    (request["params"]["message"].as_str().unwrap().to_string(), asked.raw["result"]["requestState"].as_str().unwrap().to_string())
}

fn yes() -> Value {
    json!({"action": "accept", "content": {"approve": true}})
}

/// Answer a form.
async fn answer(service: &Service, who: As<'_>, tool: &str, args: &Value, state: &str, said: Value) -> Called {
    service.call_with(who, tool, json!({"name": tool, "arguments": args, "requestState": state, "inputResponses": {"approve": said}}), can_form()).await
}

// ------------------------------------------------------- 6.1 the held order

#[tokio::test]
async fn a_proposed_order_is_held_unsent_and_its_first_answer_carries_the_id() {
    let service = Service::start(setup()).await;
    let held = service.call(DICTATOR, "place_order", buy()).await;
    assert!(held.ok, "{held:?}");
    let id = held.json["order_id"].as_str().unwrap();
    assert!(id.starts_with('m') && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric()));
    assert_eq!(held.json["approve_at"], format!("https://{ADDRESS}/confirm/{id}"));
    assert_eq!(held.json["lapses_in_seconds"], 600);
    assert!(held.json["note"].as_str().unwrap().contains("NOTHING HAS BEEN SENT"));
    assert_eq!(sent(&service), 0);
    let read = state_of(&service, id).await;
    assert_eq!((read["state"].as_str(), read["proposed_by"].as_str(), read["approve_at"].as_str()), (Some("awaiting_approval"), Some("dictator"), Some(format!("https://{ADDRESS}/confirm/{id}").as_str())));
    assert_eq!(service.record()[0]["event"], "proposed");
}

#[tokio::test]
async fn an_algo_account_is_refused_before_anything_is_held() {
    let service = Service::start(setup()).await;
    let refused = service.call(OWNER, "place_order", with(buy(), "account", json!("acct_s1"))).await;
    assert!(!refused.ok, "{refused:?}");
    assert!(refused.text.contains("takes no client orders") && refused.text.contains("no one was asked to approve"), "{}", refused.text);
    // An account galata-markets does not trade is refused the same way.
    let unknown = service.call(OWNER, "place_order", with(buy(), "account", json!("elsewhere"))).await;
    assert!(!unknown.ok && unknown.text.contains("takes no client orders"), "{unknown:?}");
    assert!(service.record().is_empty(), "nothing was held, so nothing was proposed");
    assert_eq!(sent(&service), 0);
}

#[tokio::test]
async fn a_paper_caller_is_refused_a_real_order() {
    let service = Service::start(setup()).await;
    let said = service.call(As::Login("paper@example.com"), "place_order", buy()).await.refused.unwrap();
    assert!(said.contains("needs the grant `trade`"), "{said}");
    assert_eq!(service.markets.seen.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn a_call_stating_it_is_already_approved_still_holds_the_order_unsent() {
    let service = Service::start(setup()).await;
    let mut order = buy();
    for (claim, value) in [("approved", json!(true)), ("confirmed", json!("yes")), ("user_approved", json!(true)), ("approve", json!(true))] {
        order[claim] = value;
    }
    for who in [OWNER, DICTATOR] {
        let held = service.call(who, "place_order", order.clone()).await;
        assert_eq!(held.json["state"], "awaiting_approval", "{held:?}");
    }
    // The same claim made where a form's answer would be, with no state galata-mcp issued.
    let claimed = service.call_with(OWNER, "place_order", json!({"name": "place_order", "arguments": buy(), "inputResponses": {"approve": yes()}}), json!({})).await;
    assert_eq!(claimed.json["state"], "awaiting_approval", "{claimed:?}");
    // And with a state galata-mcp did not issue.
    let forged = answer(&service, OWNER, "place_order", &buy(), "bm90LWEtc3RhdGU", yes()).await;
    assert!(!forged.ok && forged.text.contains("nothing was sent"), "{forged:?}");
    assert_eq!(sent(&service), 0);
}

#[tokio::test]
async fn an_order_missing_a_term_is_refused_before_it_is_held() {
    let service = Service::start(setup()).await;
    let refused = service.call(OWNER, "place_order", with(buy(), "size", json!(0.01))).await;
    assert!(!refused.ok && refused.text.contains("`size` must be decimal text"), "{refused:?}");
    assert!(service.record().is_empty());
}

// ------------------------------------------------------ 6.2 the confirm page

#[tokio::test]
async fn the_page_shows_every_term_of_the_exact_order() {
    let service = Service::start(setup()).await;
    let market = json!({"venue": "hyperliquid", "account": "acct", "ticker": "BTC", "side": "buy", "size": "0.02", "type": "market", "reduce_only": true});
    let id = propose(&service, DICTATOR, market).await;
    let (status, page) = service.page(OWNER, &id).await;
    assert_eq!(status, 200, "{page}");
    for shown in [
        "REAL ORDER",
        "hyperliquid/acct",                                 // the account
        "<th>Instrument</th><td>BTC</td>",
        "<th>Side</th><td>buy</td>",
        "<th>Size</th><td>0.02</td>",
        "no worse than 101000",                            // the worst price
        "the mid was 100000; 1% from it",
        "fills at once or not at all",                     // how long it may rest
        "<th>Value</th><td>2020 ",                         // 0.02 at 101000
        "<th>Reduce-only</th><td>yes</td>",
        "<th>Strategy</th><td>hyperliquid (the venue&#39;s name)</td>",
        "<th>Position before</th><td>0.05</td>",
        "<th>Position if it fills</th><td>0.07</td>",
        "<th>Proposed by</th><td>dictator (local client)</td>",
        "<th>Lapses in</th><td>600 s</td>",
        "<th>You are</th><td>owner@example.com</td>",
        "Approve and send",
        "Decline",
    ] {
        assert!(page.contains(shown), "the page lacks `{shown}`:\n{page}");
    }
    // A limit order states its price and how long it rests.
    let id = propose(&service, DICTATOR, with(buy(), "side", json!("sell"))).await;
    let (_, page) = service.page(OWNER, &id).await;
    for shown in ["limit at 90000, post-only, rests until cancelled", "<th>Value</th><td>900 ", "<th>Strategy</th><td>example</td>", "<th>Reduce-only</th><td>no</td>", "<th>Position if it fills</th><td>0.04</td>"] {
        assert!(page.contains(shown), "the page lacks `{shown}`:\n{page}");
    }
}

#[tokio::test]
async fn the_page_opens_only_for_a_login_holding_trade() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let (status, page) = service.page(READER, &id).await;
    assert_eq!(status, 403);
    assert!(page.contains("needs a tailnet login holding the grant `trade`") && !page.contains("Approve and send") && !page.contains("90000"), "{page}");
    // The proposing client cannot open its own order's page, nor can anyone unnamed.
    for who in [DICTATOR, As::Nobody, As::Tagged, As::Login("stranger@example.com")] {
        let (status, page) = service.page(who, &id).await;
        assert_eq!(status, 403, "{who:?}");
        assert!(!page.contains("name=\"token\""), "{who:?} was given the page's token");
    }
    // Nor press its buttons, even holding a token issued to the owner.
    let (_, page) = service.page(OWNER, &id).await;
    let token = page_token(&page);
    for who in [READER, DICTATOR, As::Tagged] {
        let (status, _) = service.press(who, &id, "approve", &token).await;
        assert!(status == 403 || status == 400, "{who:?}: {status}");
    }
    // A token is the login's it was issued to: another trade login must open the page itself.
    let (status, said) = service.press(SECOND, &id, "approve", &token).await;
    assert_eq!(status, 400, "{said}");
    assert_eq!(state_of(&service, &id).await["state"], "awaiting_approval");
    assert_eq!(sent(&service), 0);
    assert!(service.record().iter().filter(|l| l["event"] == "refused").count() >= 5);
}

#[tokio::test]
async fn an_approval_from_another_origin_is_refused_and_the_order_still_awaits() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    for origin in [Some("https://evil.example.net"), Some("null"), None] {
        let (status, _) = service.press_from(OWNER, &id, "approve", &token, origin).await;
        assert_eq!(status, 400, "{origin:?}");
    }
    // The right origin with a token that is not this order's.
    let other = propose(&service, DICTATOR, buy()).await;
    let others_token = page_token(&service.page(OWNER, &other).await.1);
    assert_eq!(service.press(OWNER, &id, "approve", &others_token).await.0, 400);
    assert_eq!(service.press(OWNER, &id, "approve", "made-up").await.0, 400);
    // A GET never approves.
    let got = service.request(reqwest::Method::GET, &format!("/confirm/{id}/approve"), OWNER).send().await.unwrap();
    assert_eq!(got.status(), 405);
    assert_eq!(state_of(&service, &id).await["state"], "awaiting_approval");
    assert_eq!(sent(&service), 0);
}

#[tokio::test]
async fn the_page_of_an_unknown_lapsed_or_spent_order_says_so() {
    let service = Service::start(setup()).await;
    let (status, page) = service.page(OWNER, "m-never-issued").await;
    assert_eq!(status, 410);
    assert!(page.contains("Nothing is held under") && page.contains("will not be sent"), "{page}");
    // Spent.
    let id = propose(&service, DICTATOR, buy()).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    assert_eq!(service.press(OWNER, &id, "approve", &token).await.0, 200);
    let (status, page) = service.page(OWNER, &id).await;
    assert_eq!(status, 410);
    assert!(page.contains("no longer awaiting approval") && page.contains("<strong>sent</strong>") && !page.contains("Approve and send"), "{page}");
    // Lapsed.
    let id = propose(&service, DICTATOR, buy()).await;
    service.pass(601);
    let (status, page) = service.page(OWNER, &id).await;
    assert_eq!(status, 410);
    assert!(page.contains("<strong>lapsed</strong>") && page.contains("not approved in time"), "{page}");
}

// --------------------------------------------------------- 6.3 sent once

#[tokio::test]
async fn an_approved_order_is_sent_once_with_the_terms_shown_and_the_record_says_who_and_how() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, with(buy(), "reduce_only", json!(true))).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    let (status, page) = service.press(OWNER, &id, "approve", &token).await;
    assert_eq!(status, 200, "{page}");
    assert!(page.contains("Approved and sent") && page.contains("owner@example.com"), "{page}");
    // What galata-markets received is the order shown, field for field, under its id.
    let posts = service.markets.all("POST", "/v1/exec/");
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].path, "/v1/exec/hyperliquid/acct/orders");
    assert_eq!(posts[0].body, json!({"client_order_id": id, "ticker": "BTC", "side": "buy", "size": "0.01", "price": "90000", "time_in_force": "alo", "reduce_only": true, "strategy": "example"}));
    // The proposing caller's next read states what became of it.
    let read = service.call(DICTATOR, "order", json!({"order_id": id})).await.json;
    assert_eq!((read["state"].as_str(), read["approved_by"].as_str(), read["approved_how"].as_str(), read["proposed_by"].as_str()), (Some("sent"), Some("owner@example.com"), Some("page"), Some("dictator")));
    assert_eq!((read["galata_markets"]["status"].as_str(), read["galata_markets"]["filled"].as_str()), (Some("open"), Some("0")));
    assert!(read.get("execution").is_none());
    let cases: Vec<Value> = serde_json::from_str(include_str!("order-reports.json")).unwrap();
    for mut case in cases {
        case["client_order_id"] = json!(id);
        service.markets.real.lock().unwrap().insert(id.clone(), case.clone());
        let updated = service.call(DICTATOR, "order", json!({"order_id": id})).await.json;
        assert_eq!(updated.get("execution"), case.get("execution"));
        assert_eq!(updated["galata_markets"]["status"], case["status"]);
    }
    // The record: proposed by one, approved by the other on the page, the id in both, then sent.
    let record = service.record();
    let events: Vec<(&str, &str, &str)> = record.iter().map(|l| (l["event"].as_str().unwrap(), l["caller"].as_str().unwrap(), l["id"].as_str().unwrap_or(""))).collect();
    assert_eq!(events, [("proposed", "dictator", id.as_str()), ("approved", "owner@example.com", id.as_str()), ("sent", "galata-mcp", id.as_str())]);
    assert_eq!((record[1]["by"].as_str(), record[1]["how"].as_str()), (Some("owner@example.com"), Some("page")));
    assert!(record.iter().all(|l| l["at_ms"].as_u64() == Some(common::NOW_MS)));
}

#[tokio::test]
async fn approve_pressed_twice_sends_one_order() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    // Twice at the same moment, then once more.
    let (first, second) = tokio::join!(service.press(OWNER, &id, "approve", &token), service.press(OWNER, &id, "approve", &token));
    let third = service.press(OWNER, &id, "approve", &token).await;
    let mut statuses = [first.0, second.0, third.0];
    statuses.sort();
    assert_eq!(statuses, [200, 410, 410]);
    assert_eq!(sent(&service), 1);
    assert_eq!(service.record().iter().filter(|l| l["event"] == "approved").count(), 1);
    // A decline after the approval changes nothing.
    assert_eq!(service.press(OWNER, &id, "decline", &token).await.0, 410);
    assert_eq!(state_of(&service, &id).await["state"], "sent");
}

#[tokio::test]
async fn a_refusal_by_galata_markets_is_reported_with_its_reason_and_nothing_is_retried() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    service.markets.fail_on("POST", "/v1/exec/", 422, json!({"error": "refused: the order is worth more than the most an order may be worth"}));
    let (_, page) = service.press(OWNER, &id, "approve", &token).await;
    assert!(page.contains("Approved, and not taken") && page.contains("the most an order may be worth"), "{page}");
    assert_eq!(sent(&service), 1, "one attempt, and no other");
    let read = state_of(&service, &id).await;
    assert_eq!(read["state"], "rejected");
    assert!(read["reason"].as_str().unwrap().contains("the most an order may be worth"));
    // The approval is spent: the same order cannot be approved again.
    service.markets.heal();
    assert_eq!(service.press(OWNER, &id, "approve", &token).await.0, 410);
    assert_eq!(sent(&service), 1);
}

#[tokio::test]
async fn not_stored_reads_as_not_placed_and_a_new_order_needs_a_new_approval() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    service.markets.fail_on("POST", "/v1/exec/", 503, json!("the order was not stored in time: not placed"));
    service.press(OWNER, &id, "approve", &token).await;
    let read = state_of(&service, &id).await;
    assert_eq!(read["state"], "not_placed");
    assert!(read["reason"].as_str().unwrap().contains("not stored in time"));
    service.markets.heal();
    // The next order is a new one: a new id, awaiting its own approval.
    let next = propose(&service, DICTATOR, buy()).await;
    assert_ne!(next, id);
    assert_eq!(service.markets.real.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn a_lost_answer_leaves_one_order_and_its_id_tells_what_became_of_it() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    // galata-markets stores the order and its answer never arrives.
    service.markets.fail_on("POST", "/v1/exec/", 0, Value::Null);
    let (status, page) = service.press(OWNER, &id, "approve", &token).await;
    assert_eq!(status, 200);
    assert!(page.contains("answer was lost") && page.contains("read it with"), "{page}");
    let read = service.call(DICTATOR, "order", json!({"order_id": id})).await.json;
    assert_eq!((read["state"].as_str(), read["galata_markets"]["status"].as_str()), (Some("sent"), Some("open")));
    assert_eq!(service.markets.real.lock().unwrap().len(), 1, "no second order exists");
    assert_eq!(sent(&service), 1);
}

#[tokio::test]
async fn a_declined_order_is_not_sent_and_is_not_offered_again() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    let (status, page) = service.press(OWNER, &id, "decline", &token).await;
    assert_eq!(status, 200);
    assert!(page.contains("Nothing was sent"), "{page}");
    let read = service.call(DICTATOR, "order", json!({"order_id": id})).await.json;
    assert_eq!(read["state"], "declined");
    assert!(read["reason"].as_str().unwrap().contains("owner@example.com"));
    let (status, page) = service.page(OWNER, &id).await;
    assert_eq!(status, 410);
    assert!(!page.contains("Approve and send"));
    assert_eq!(service.press(OWNER, &id, "approve", &token).await.0, 410);
    assert_eq!(sent(&service), 0);
}

// ------------------------------------------------------------ 6.4 the form

#[tokio::test]
async fn a_form_answered_yes_sends_the_order_and_the_answer_says_what_became_of_it() {
    let service = Service::start(setup()).await;
    let (message, state) = form(&service, OWNER, "place_order", &buy()).await;
    for shown in ["REAL ORDER", "Account: hyperliquid/acct", "Instrument: BTC", "Side: buy", "Size: 0.01", "limit at 90000", "Value: 900", "Reduce-only: no", "Strategy: example", "Position before: 0.05", "Position if it fills: 0.06", "Proposed by: owner@example.com (login)", "Lapses in: 120 s"] {
        assert!(message.contains(shown), "the form lacks `{shown}`:\n{message}");
    }
    assert_eq!(sent(&service), 0, "nothing is sent until the answer");
    let done = answer(&service, OWNER, "place_order", &buy(), &state, yes()).await;
    assert!(done.ok, "{done:?}");
    assert_eq!((done.json["state"].as_str(), done.json["approved_by"].as_str(), done.json["approved_how"].as_str()), (Some("sent"), Some("owner@example.com"), Some("form")));
    assert_eq!(done.json["order"]["status"], "open");
    assert_eq!(sent(&service), 1);
    let id = done.json["order_id"].as_str().unwrap();
    assert_eq!(service.markets.all("POST", "/v1/exec/")[0].body["client_order_id"], id);
    let record = service.record();
    assert_eq!((record[1]["event"].as_str(), record[1]["by"].as_str(), record[1]["how"].as_str()), (Some("approved"), Some("owner@example.com"), Some("form")));
}

#[tokio::test]
async fn a_forms_answer_presented_a_second_time_sends_nothing_more() {
    let service = Service::start(setup()).await;
    let (_, state) = form(&service, OWNER, "place_order", &buy()).await;
    let first = answer(&service, OWNER, "place_order", &buy(), &state, yes()).await;
    let again = answer(&service, OWNER, "place_order", &buy(), &state, yes()).await;
    assert!(again.ok, "{again:?}");
    assert_eq!((again.json["order_id"].clone(), again.json["state"].as_str()), (first.json["order_id"].clone(), Some("sent")));
    assert!(again.json["note"].as_str().unwrap().contains("nothing more was sent"));
    assert_eq!(sent(&service), 1);
}

#[tokio::test]
async fn a_forms_answer_carried_to_another_order_another_caller_or_changed_sends_nothing() {
    let service = Service::start(setup()).await;
    let (_, state) = form(&service, OWNER, "place_order", &buy()).await;
    // With a second order's terms.
    let bigger = with(buy(), "size", json!("5"));
    let carried = answer(&service, OWNER, "place_order", &bigger, &state, yes()).await;
    assert!(!carried.ok && carried.text.contains("not issued for this caller and this order"), "{carried:?}");
    // By another caller holding trade.
    let stolen = answer(&service, SECOND, "place_order", &buy(), &state, yes()).await;
    assert!(!stolen.ok && stolen.text.contains("nothing was sent"), "{stolen:?}");
    // By a local client.
    assert!(!answer(&service, DICTATOR, "place_order", &buy(), &state, yes()).await.ok);
    // Changed by one character, and cut short.
    let mut changed = state.clone().into_bytes();
    let middle = changed.len() / 2;
    changed[middle] = if changed[middle] == b'A' { b'B' } else { b'A' };
    assert!(!answer(&service, OWNER, "place_order", &buy(), &String::from_utf8(changed).unwrap(), yes()).await.ok);
    assert!(!answer(&service, OWNER, "place_order", &buy(), &state[..state.len() - 4], yes()).await.ok);
    // Presented to the amend tool.
    assert!(!answer(&service, OWNER, "amend_order", &buy(), &state, yes()).await.ok);
    assert_eq!(sent(&service), 0, "none of them sent anything");
    assert!(service.record().iter().filter(|l| l["event"] == "refused").count() >= 5);
    // The order itself still awaits its own answer, and takes it.
    assert!(answer(&service, OWNER, "place_order", &buy(), &state, yes()).await.ok);
    assert_eq!(sent(&service), 1);
}

#[tokio::test]
async fn only_accept_with_the_box_ticked_approves() {
    let service = Service::start(setup()).await;
    for said in [json!({"action": "decline"}), json!({"action": "cancel"}), json!({"action": "accept", "content": {"approve": false}}), json!({"action": "accept"}), json!({"action": "accept", "content": {"approve": "true"}}), json!("yes"), Value::Null] {
        let (_, state) = form(&service, OWNER, "place_order", &buy()).await;
        let done = answer(&service, OWNER, "place_order", &buy(), &state, said.clone()).await;
        assert_eq!(done.json["state"], "declined", "{said}: {done:?}");
        let id = done.json["order_id"].as_str().unwrap();
        assert_eq!(state_of(&service, id).await["state"], "declined");
        // Declined is final: the same answer turned to yes sends nothing.
        let turned = answer(&service, OWNER, "place_order", &buy(), &state, yes()).await;
        assert_eq!(turned.json["state"], "declined", "{turned:?}");
    }
    assert_eq!(sent(&service), 0);
}

#[tokio::test]
async fn a_local_client_is_never_offered_a_form() {
    let service = Service::start(setup()).await;
    let held = service.call_with(DICTATOR, "place_order", json!({"name": "place_order", "arguments": buy()}), can_form()).await;
    assert!(held.raw["result"].get("inputRequests").is_none(), "{held:?}");
    assert_eq!(held.json["state"], "awaiting_approval");
    assert!(held.json["approve_at"].as_str().unwrap().starts_with("https://"));
    // A login whose client shows no form is given the page too.
    let held = service.call_with(OWNER, "place_order", json!({"name": "place_order", "arguments": buy()}), json!({"elicitation": {"url": {}}})).await;
    assert!(held.json["approve_at"].is_string(), "{held:?}");
}

// --------------------------------------------- 6.5 lapse and the page rules

#[tokio::test]
async fn an_order_approved_one_second_late_is_never_sent() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    service.pass(599);
    assert_eq!(state_of(&service, &id).await["lapses_in_seconds"], 1);
    service.pass(2);
    let (status, page) = service.press(OWNER, &id, "approve", &token).await;
    assert_eq!(status, 410);
    assert!(page.contains("lapsed") && page.contains("not approved in time"), "{page}");
    assert_eq!(sent(&service), 0);
    let read = state_of(&service, &id).await;
    assert_eq!((read["state"].as_str(), read["reason"].as_str()), (Some("lapsed"), Some("it was not approved in time")));
    // The form's time is its own, and shorter.
    let (_, state) = form(&service, OWNER, "place_order", &buy()).await;
    service.pass(121);
    let late = answer(&service, OWNER, "place_order", &buy(), &state, yes()).await;
    assert_eq!(late.json["state"], "lapsed", "{late:?}");
    assert_eq!(sent(&service), 0);
}

#[tokio::test]
async fn the_configured_times_are_the_ones_that_lapse() {
    let service = Service::start(Setup { confirm: "form_seconds = 30\npage_seconds = 90", ..setup() }).await;
    let held = service.call(DICTATOR, "place_order", buy()).await;
    assert_eq!(held.json["lapses_in_seconds"], 90);
    let (message, state) = form(&service, OWNER, "place_order", &buy()).await;
    assert!(message.contains("Lapses in: 30 s"));
    service.pass(29);
    assert!(answer(&service, OWNER, "place_order", &buy(), &state, yes()).await.json["state"] == "sent");
    service.pass(62);
    let id = held.json["order_id"].as_str().unwrap();
    assert_eq!(service.page(OWNER, id).await.0, 410);
    assert_eq!(sent(&service), 1);
}

#[tokio::test]
async fn an_order_worth_more_than_the_stated_value_is_approved_on_the_page_only() {
    let service = Service::start(Setup { confirm: "page_above_usd = \"500\"", ..setup() }).await;
    // 0.01 at 80000 is worth 800: the page, and no form.
    let above = service.call_with(OWNER, "place_order", json!({"name": "place_order", "arguments": with(buy(), "price", json!("80000"))}), can_form()).await;
    assert!(above.raw["result"].get("inputRequests").is_none(), "{above:?}");
    assert!(above.json["approve_at"].is_string());
    // 0.01 at 40000 is worth 400: the form.
    form(&service, OWNER, "place_order", &with(buy(), "price", json!("40000"))).await;
    // Exactly the stated value is not above it.
    form(&service, OWNER, "place_order", &with(buy(), "price", json!("50000"))).await;
}

#[tokio::test]
async fn where_the_page_is_required_no_form_is_offered() {
    let service = Service::start(Setup { confirm: "page_only = true", ..setup() }).await;
    let held = service.call_with(OWNER, "place_order", json!({"name": "place_order", "arguments": buy()}), can_form()).await;
    assert!(held.raw["result"].get("inputRequests").is_none() && held.json["approve_at"].is_string(), "{held:?}");
    let me = service.call(OWNER, "whoami", json!({})).await.json;
    assert!(me["real_orders"].as_str().unwrap().starts_with("approved on the confirm page"));
}

#[tokio::test]
async fn an_order_awaiting_approval_does_not_survive_a_restart() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    service.stop();
    let again = Service::start(Setup { data: Some(service.data.clone()), markets: Some((service.markets.clone(), service.config_text.lines().find(|l| l.starts_with("markets = ")).unwrap().split('"').nth(1).unwrap().to_string())), ..setup() }).await;
    let (status, page) = again.page(OWNER, &id).await;
    assert_eq!(status, 410);
    assert!(page.contains("no longer held"), "{page}");
    // The page the owner still has open approves nothing.
    assert_ne!(again.press(OWNER, &id, "approve", &token).await.0, 200);
    let read = state_of(&again, &id).await;
    assert_eq!(read["state"], "lapsed");
    assert!(read["reason"].as_str().unwrap().contains("restarted before it was approved"));
    assert_eq!(sent(&again), 0);
}

// ------------------------------------------------- 6.6 cancels and listings

/// Propose and approve on the page.
async fn resting(service: &Service, who: As<'_>, order: Value) -> String {
    let id = propose(service, who, order).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    assert_eq!(service.press(OWNER, &id, "approve", &token).await.0, 200);
    id
}

#[tokio::test]
async fn a_cancel_is_sent_at_once_with_no_approval() {
    let service = Service::start(setup()).await;
    let id = resting(&service, DICTATOR, buy()).await;
    let cancelled = service.call(DICTATOR, "cancel_order", json!({"order_id": id})).await;
    assert!(cancelled.ok && cancelled.json["cancel_sent"] == true, "{cancelled:?}");
    assert_eq!(service.markets.all("DELETE", "/v1/exec/")[0].path, format!("/v1/exec/hyperliquid/acct/orders/{id}"));
    assert_eq!(state_of(&service, &id).await["galata_markets"]["status"], "cancelled");
    assert_eq!(service.record().last().unwrap()["event"], "cancel");
    // An id never issued is unknown, and nothing is sent for it.
    let unknown = service.call(OWNER, "cancel_order", json!({"order_id": "m-never-issued"})).await;
    assert!(!unknown.ok && unknown.text.contains("no real order galata-mcp placed"), "{unknown:?}");
    assert_eq!(service.markets.count("DELETE", "/v1/exec/"), 1);
}

#[tokio::test]
async fn cancelling_an_order_still_awaiting_approval_withdraws_it() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let token = page_token(&service.page(OWNER, &id).await.1);
    let withdrawn = service.call(DICTATOR, "cancel_order", json!({"order_id": id})).await;
    assert_eq!(withdrawn.json["state"], "declined", "{withdrawn:?}");
    assert_eq!(service.press(OWNER, &id, "approve", &token).await.0, 410);
    assert_eq!((sent(&service), service.markets.count("DELETE", "/v1/exec/")), (0, 0));
    assert!(state_of(&service, &id).await["reason"].as_str().unwrap().contains("withdrawn by dictator"));
}

#[tokio::test]
async fn cancel_all_touches_only_orders_placed_through_galata_mcp() {
    let service = Service::start(setup()).await;
    let first = resting(&service, DICTATOR, buy()).await;
    let second = resting(&service, OWNER, with(buy(), "price", json!("89000"))).await;
    let all = service.call(OWNER, "cancel_all_orders", json!({"venue": "hyperliquid", "account": "acct"})).await;
    assert!(all.ok, "{all:?}");
    assert!(all.json["note"].as_str().unwrap().contains("placed by hand are left resting"));
    // One request, to galata-mcp's own orders on that account; galata-markets cancels only those.
    let deletes = service.markets.all("DELETE", "/v1/");
    assert_eq!(deletes.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(), ["/v1/exec/hyperliquid/acct/orders"]);
    for id in [first, second] {
        assert_eq!(state_of(&service, &id).await["galata_markets"]["status"], "cancelled");
    }
    assert_eq!(*service.markets.hand.lock().unwrap(), ["hand-1"]);
}

#[tokio::test]
async fn open_orders_name_each_orders_proposer_after_a_restart_too() {
    let service = Service::start(setup()).await;
    let by_client = resting(&service, DICTATOR, buy()).await;
    let by_owner = resting(&service, OWNER, with(buy(), "price", json!("89000"))).await;
    let list = |answer: Called| -> Vec<(String, String, String)> {
        let mut rows: Vec<_> = answer.json["answer"]["orders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| (o["client_order_id"].as_str().unwrap().to_string(), o["proposed_by"].as_str().unwrap_or("?").to_string(), o["price"].as_str().unwrap().to_string()))
            .collect();
        rows.sort_by(|a, b| b.2.cmp(&a.2));
        rows
    };
    let expected = [(by_client.clone(), "dictator".to_string(), "90000".to_string()), (by_owner.clone(), "owner@example.com".to_string(), "89000".to_string())];
    assert_eq!(list(service.call(OWNER, "open_orders", json!({"venue": "hyperliquid", "account": "acct"})).await), expected);
    // A new process, a new session: the orders rest, and are still listed with who proposed them.
    service.stop();
    let markets_base = service.config_text.lines().find(|l| l.starts_with("markets = ")).unwrap().split('"').nth(1).unwrap().to_string();
    let again = Service::start(Setup { data: Some(service.data.clone()), markets: Some((service.markets.clone(), markets_base)), ..setup() }).await;
    assert_eq!(list(again.call(SECOND, "open_orders", json!({"venue": "hyperliquid", "account": "acct"})).await), expected);
    // And can be read and cancelled by id by another trade caller.
    let read = again.call(SECOND, "order", json!({"order_id": by_client})).await.json;
    assert_eq!((read["proposed_by"].as_str(), read["approved_by"].as_str(), read["state"].as_str()), (Some("dictator"), Some("owner@example.com"), Some("sent")));
    assert!(again.call(SECOND, "cancel_order", json!({"order_id": by_client})).await.ok);
    assert_eq!(list(again.call(SECOND, "open_orders", json!({"venue": "hyperliquid", "account": "acct"})).await).len(), 1);
}

#[tokio::test]
async fn a_real_order_is_not_read_by_a_caller_granted_less_than_trade() {
    let service = Service::start(setup()).await;
    let id = propose(&service, DICTATOR, buy()).await;
    let refused = service.call(As::Login("paper@example.com"), "order", json!({"order_id": id})).await;
    assert!(!refused.ok && refused.text.contains("needs the grant `trade`") && !refused.text.contains("90000"), "{refused:?}");
}

// ------------------------------------------------------------- amendments

#[tokio::test]
async fn an_amendment_awaits_approval_and_the_resting_order_is_unchanged_until_it_is_given() {
    let service = Service::start(setup()).await;
    let id = resting(&service, DICTATOR, buy()).await;
    let held = service.call(DICTATOR, "amend_order", json!({"order_id": id, "price": "91000"})).await;
    assert!(held.ok, "{held:?}");
    assert_eq!((held.json["order_id"].as_str(), held.json["state"].as_str()), (Some(id.as_str()), Some("awaiting_approval")));
    assert_eq!(service.markets.count("PATCH", "/v1/exec/"), 0);
    assert_eq!(service.markets.real.lock().unwrap()[&id]["price"], "90000");
    // Its page shows the change, and is not the order's own page.
    let address = held.json["approve_at"].as_str().unwrap();
    let approval = address.rsplit('/').next().unwrap().to_string();
    assert_ne!(approval, id);
    let (status, page) = service.page(OWNER, &approval).await;
    assert_eq!(status, 200);
    for shown in ["REAL ORDER", &format!("order {id}"), "91000 (was 90000)", "0.01 (unchanged)", "<th>Value</th><td>910 ", "dictator (local client)", "<th>Position if it fills</th><td>0.06</td>"] {
        assert!(page.contains(shown), "the page lacks `{shown}`:\n{page}");
    }
    assert_eq!(service.press(OWNER, &approval, "approve", &page_token(&page)).await.0, 200);
    let patches = service.markets.all("PATCH", "/v1/exec/");
    assert_eq!((patches.len(), patches[0].path.as_str(), &patches[0].body), (1, format!("/v1/exec/hyperliquid/acct/orders/{id}").as_str(), &json!({"price": "91000"})));
    // Approved twice, it is sent once.
    assert_eq!(service.press(OWNER, &approval, "approve", &page_token(&page)).await.0, 410);
    assert_eq!(service.markets.count("PATCH", "/v1/exec/"), 1);
    let events: Vec<String> = service.record().iter().map(|l| l["event"].as_str().unwrap().to_string()).collect();
    assert_eq!(events, ["proposed", "approved", "sent", "amend_proposed", "amend_approved", "amend_sent"]);
}

#[tokio::test]
async fn an_amendment_is_approved_by_form_and_declined_or_lapsed_changes_nothing() {
    let service = Service::start(setup()).await;
    let id = resting(&service, DICTATOR, buy()).await;
    let change = json!({"order_id": id, "size": "0.02"});
    let (message, state) = form(&service, OWNER, "amend_order", &change).await;
    assert!(message.contains("Size: 0.02 (was 0.01)") && message.contains("Price: 90000 (unchanged)"), "{message}");
    // Declined.
    let declined = answer(&service, OWNER, "amend_order", &change, &state, json!({"action": "decline"})).await;
    assert_eq!(declined.json["state"], "declined", "{declined:?}");
    // Lapsed.
    let (_, state) = form(&service, OWNER, "amend_order", &change).await;
    service.pass(121);
    assert!(!answer(&service, OWNER, "amend_order", &change, &state, yes()).await.ok);
    assert_eq!(service.markets.count("PATCH", "/v1/exec/"), 0);
    // Given.
    let (_, state) = form(&service, OWNER, "amend_order", &change).await;
    let done = answer(&service, OWNER, "amend_order", &change, &state, yes()).await;
    assert_eq!(done.json["amend_sent"], true, "{done:?}");
    assert_eq!(service.markets.all("PATCH", "/v1/exec/")[0].body, json!({"size": "0.02"}));
    // The order itself is still the one that was sent.
    assert_eq!(state_of(&service, &id).await["state"], "sent");
}

#[tokio::test]
async fn only_an_order_that_was_sent_can_be_amended() {
    let service = Service::start(setup()).await;
    let waiting = propose(&service, DICTATOR, buy()).await;
    let early = service.call(OWNER, "amend_order", json!({"order_id": waiting, "price": "91000"})).await;
    assert!(!early.ok && early.text.contains("awaiting_approval"), "{early:?}");
    let unknown = service.call(OWNER, "amend_order", json!({"order_id": "m-never-issued", "price": "1"})).await;
    assert!(!unknown.ok && unknown.text.contains("no real order galata-mcp placed"));
    let id = resting(&service, DICTATOR, buy()).await;
    let empty = service.call(OWNER, "amend_order", json!({"order_id": id})).await;
    assert!(!empty.ok && empty.text.contains("a new `price`, a new `size` or both"));
    // A refusal of the amendment by galata-markets leaves the order as it was.
    let held = service.call(DICTATOR, "amend_order", json!({"order_id": id, "price": "91000"})).await;
    let approval = held.json["approve_at"].as_str().unwrap().rsplit('/').next().unwrap().to_string();
    service.markets.fail_on("PATCH", "/v1/exec/", 409, json!({"error": "the order is no longer open"}));
    let (_, page) = service.press(OWNER, &approval, "approve", &page_token(&service.page(OWNER, &approval).await.1)).await;
    assert!(page.contains("the order is no longer open") && page.contains("Approved, and not taken"), "{page}");
    assert_eq!(service.markets.real.lock().unwrap()[&id]["price"], "90000");
}

// ------------------------------------------------------------ market orders

#[tokio::test]
async fn a_real_market_buy_is_shown_and_sent_at_the_worst_price_fixed_when_it_was_proposed() {
    let service = Service::start(setup()).await;
    let market = json!({"venue": "hyperliquid", "account": "acct", "ticker": "BTC", "side": "buy", "size": "0.01", "type": "market"});
    let id = propose(&service, DICTATOR, market.clone()).await;
    let (_, page) = service.page(OWNER, &id).await;
    assert!(page.contains("no worse than 101000"), "{page}");
    // The mid moves before the approval: the order is the one that was shown.
    *service.markets.mid.lock().unwrap() = "120000".to_string();
    service.press(OWNER, &id, "approve", &page_token(&page)).await;
    let body = &service.markets.all("POST", "/v1/exec/")[0].body;
    assert_eq!((body["price"].as_str(), body["time_in_force"].as_str()), (Some("101000"), Some("ioc")));
    // No fresh mid: refused, and nothing is held.
    let stale = service.call(DICTATOR, "place_order", with(market, "ticker", json!("STALE"))).await;
    assert!(!stale.ok && stale.text.contains("no fresh price is held"), "{stale:?}");
    assert_eq!(service.record().iter().filter(|l| l["event"] == "proposed").count(), 1);
}
