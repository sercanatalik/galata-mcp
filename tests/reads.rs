//! The read tools: what each answers, how answers are bounded, and what a
//! caller is told when a source is down.

mod common;

use std::sync::atomic::Ordering;

use common::{As, Called, MARKETS_TOKEN, NOW_MS, Service, Setup, VOICE_TOKEN};
use galata_mcp::tools;
use serde_json::{Value, json};

const OWNER: As<'static> = As::Login("owner@example.com");
const READER: As<'static> = As::Login("reader@example.com");
const GUEST: As<'static> = As::Login("guest@example.com");

/// Call a read tool, and hold every answer in this suite to the size limit.
async fn read(service: &Service, who: As<'_>, tool: &str, args: Value) -> Called {
    let called = service.call(who, tool, args).await;
    assert!(called.text.chars().count() <= tools::CHARS, "`{tool}` answered {} characters", called.text.chars().count());
    called
}

// ---------------------------------------------------------- the client

#[tokio::test]
async fn galata_markets_is_asked_with_the_token_as_a_bearer() {
    let service = Service::start(Setup::default()).await;
    assert!(read(&service, GUEST, "prices", json!({"venue": "hyperliquid", "tickers": ["BTC", "ETH"]})).await.ok);
    let seen = service.markets.all("GET", "/v1/prices");
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].bearer.as_deref(), Some(MARKETS_TOKEN));
    assert_eq!((seen[0].query["venue"].as_str(), seen[0].query["tickers"].as_str()), ("hyperliquid", "BTC,ETH"));
}

#[tokio::test]
async fn a_test_can_make_any_route_answer_an_error() {
    let service = Service::start(Setup::default()).await;
    for (tool, args, prefix) in [
        ("health", json!({}), "/v1/health"),
        ("prices", json!({"venue": "hyperliquid", "tickers": ["BTC"]}), "/v1/prices"),
        ("candles", json!({"venue": "hyperliquid", "ticker": "BTC", "period": "1h", "from": "0", "to": "3600000000"}), "/v1/candles"),
        ("instruments", json!({"venue": "hyperliquid"}), "/v1/instruments"),
        ("signals", json!({"signal": "varcov", "horizon": "1d"}), "/v1/signals"),
        ("accounts", json!({}), "/v1/accounts"),
        ("account_state", json!({"venue": "hyperliquid", "account": "acct"}), "/v1/accounts/"),
        ("fills", json!({"venue": "hyperliquid", "account": "acct"}), "/v1/accounts/"),
        ("strategies", json!({"venue": "hyperliquid", "account": "acct"}), "/v1/strategies"),
        ("risk", json!({}), "/v1/risk"),
    ] {
        assert!(read(&service, OWNER, tool, args.clone()).await.ok, "{tool} answers while the stub is well");
        service.markets.fail_on("GET", prefix, 500, json!("the disk is full"));
        let failed = read(&service, OWNER, tool, args).await;
        assert!(!failed.ok && failed.text.contains("galata-markets") && failed.text.contains("the disk is full"), "{tool}: {failed:?}");
        service.markets.heal();
    }
}

// ---------------------------------------------------------- market data

#[tokio::test]
async fn prices_are_the_newest_mid_and_mark_with_their_times() {
    let service = Service::start(Setup::default()).await;
    let prices = read(&service, GUEST, "prices", json!({"venue": "hyperliquid", "tickers": ["BTC", "ETH"]})).await;
    let at = NOW_MS * 1000 - 2_000_000;
    let btc = &prices.json["answer"]["prices"]["BTC"];
    assert_eq!(btc["mid"], json!({"value": "100000", "at_micros": at}));
    assert_eq!(btc["mark"], json!({"value": "100001.25", "at_micros": at}));
    assert_eq!(prices.json["answer"]["prices"]["ETH"]["mid"]["value"], "4000.5");
    assert!(prices.json.get("cut").is_none());
    // The range since a moment.
    let ranged = read(&service, GUEST, "prices", json!({"venue": "hyperliquid", "tickers": ["BTC"], "since": at - 60_000_000})).await;
    assert_eq!(ranged.json["answer"]["prices"]["BTC"]["high"]["value"], "100900");
    assert_eq!(service.markets.all("GET", "/v1/prices")[1].query["since"], (at - 60_000_000).to_string());
}

#[tokio::test]
async fn an_instrument_galata_markets_does_not_serve_is_named() {
    let service = Service::start(Setup::default()).await;
    let none = read(&service, GUEST, "prices", json!({"venue": "hyperliquid", "tickers": ["NOPE"]})).await;
    assert!(!none.ok && none.text.contains("NOPE"), "{none:?}");
    // Asked beside one that exists, it is named as absent and the other is answered.
    let mixed = read(&service, GUEST, "prices", json!({"venue": "hyperliquid", "tickers": ["BTC", "NOPE"]})).await;
    assert!(mixed.ok);
    assert_eq!(mixed.json["answer"]["absent"], json!(["NOPE"]));
    // Reference data of an instrument that does not exist.
    let unknown = read(&service, GUEST, "instruments", json!({"venue": "hyperliquid", "ticker": "NOPE"})).await;
    assert!(!unknown.ok && unknown.text.contains("`NOPE` is unknown on `hyperliquid`"), "{unknown:?}");
}

#[tokio::test]
async fn candles_and_reference_data_are_galata_markets_own() {
    let service = Service::start(Setup::default()).await;
    let candles = read(&service, GUEST, "candles", json!({"venue": "hyperliquid", "ticker": "BTC", "period": "1h", "from": 0, "to": "10800000000"})).await;
    let bars = candles.json["answer"]["bars"].as_array().unwrap();
    assert_eq!(bars.len(), 3);
    assert_eq!(bars[1], json!({"open_micros": 3_600_000_000u64, "open": "100000", "high": "100010.5", "low": "99990", "close": "100005", "volume": "1.25"}));
    assert_eq!(service.markets.all("GET", "/v1/candles")[0].query["format"], "json");
    let one = read(&service, GUEST, "instruments", json!({"venue": "hyperliquid", "ticker": "BTC"})).await;
    assert_eq!((one.json["answer"]["size_step"].as_str(), one.json["answer"]["as_of_micros"].as_u64()), (Some("0.00001"), Some(NOW_MS * 1000 - 2_000_000)));
    let many = read(&service, GUEST, "instruments", json!({"venue": "hyperliquid", "base": "T", "active": true})).await;
    assert_eq!(many.json["answer"].as_array().unwrap().len(), 3);
    let asked = &service.markets.all("GET", "/v1/instruments")[1].query;
    assert_eq!((asked["base"].as_str(), asked["active"].as_str()), ("T", "true"));
}

#[tokio::test]
async fn a_signal_is_its_newest_value_and_when_it_was_computed() {
    let service = Service::start(Setup::default()).await;
    let signal = read(&service, GUEST, "signals", json!({"signal": "varcov", "horizon": "1d", "ticker": "SOL"})).await;
    let row = &signal.json["answer"]["rows"][0];
    assert_eq!((row["value"].as_str(), row["computed_micros"].as_u64()), (Some("0.6200"), Some(NOW_MS * 1000 - 2_000_000)));
    assert_eq!(service.markets.all("GET", "/v1/signals/latest")[0].query["ticker"], "SOL");
}

#[tokio::test]
async fn an_unknown_signal_is_told_so_with_the_signals_that_exist() {
    let service = Service::start(Setup::default()).await;
    let unknown = read(&service, GUEST, "signals", json!({"signal": "horoscope", "horizon": "1d"})).await;
    assert!(!unknown.ok);
    assert!(unknown.text.contains("no horoscope 1d signal"), "{unknown:?}");
    for exists in ["varcov", "carry", "macro"] {
        assert!(unknown.text.contains(exists), "{}", unknown.text);
    }
}

// ------------------------------------------------------------- the book

#[tokio::test]
async fn an_accounts_state_is_its_positions_balances_and_orders_each_with_its_time() {
    let service = Service::start(Setup::default()).await;
    let accounts = read(&service, READER, "accounts", json!({})).await;
    let listed = accounts.json["answer"]["accounts"].as_array().unwrap();
    assert_eq!(listed.len(), 3);
    assert_eq!(listed[2]["paper"], true);
    let state = read(&service, READER, "account_state", json!({"venue": "hyperliquid", "account": "acct"})).await;
    let kinds = &state.json["answer"]["kinds"];
    let at = NOW_MS * 1000 - 2_000_000;
    assert_eq!((kinds["positions"]["read_micros"].as_u64(), kinds["balances"]["read_micros"].as_u64(), kinds["orders"]["read_micros"].as_u64()), (Some(at), Some(at - 5), Some(at - 9)));
    // A figure is the text galata-markets gave, trailing zeros and all.
    let position = &kinds["positions"]["rows"][0];
    assert_eq!(position["size"], "0.05000");
    // A figure galata-markets did not give is absent, never a zero.
    assert!(position.get("unrealised_pnl").is_none(), "{position}");
    assert!(!state.text.contains("unrealised"));
}

#[tokio::test]
async fn a_markets_caller_is_refused_the_book() {
    let service = Service::start(Setup::default()).await;
    for (tool, args) in [("accounts", json!({})), ("account_state", json!({"venue": "hyperliquid", "account": "acct"})), ("fills", json!({"venue": "hyperliquid", "account": "acct"})), ("strategies", json!({"venue": "hyperliquid", "account": "acct"})), ("risk", json!({})), ("watcher_messages", json!({}))] {
        let said = service.call(GUEST, tool, args).await.refused.unwrap();
        assert!(said.contains("needs the grant `book`"), "{tool}: {said}");
    }
}

#[tokio::test]
async fn strategies_and_one_strategy_are_read() {
    let service = Service::start(Setup::default()).await;
    let all = read(&service, READER, "strategies", json!({"venue": "hyperliquid", "account": "acct", "period": "1d"})).await;
    assert_eq!(all.json["answer"]["strategies"][0], json!({"strategy": "example", "position_value": "5000.06", "pnl": "12.50"}));
    assert_eq!(service.markets.all("GET", "/v1/strategies")[0].query["period"], "1d");
    let one = read(&service, READER, "strategies", json!({"venue": "hyperliquid", "account": "acct", "strategy": "example"})).await;
    assert_eq!(one.json["answer"]["instruments"][0]["size"], "0.05000");
    assert_eq!(service.markets.all("GET", "/v1/strategies")[1].path, "/v1/strategies/hyperliquid/acct/example");
}

#[tokio::test]
async fn risk_is_the_newest_measurement_and_its_time() {
    let service = Service::start(Setup::default()).await;
    let risk = read(&service, READER, "risk", json!({})).await;
    assert_eq!(risk.json["answer"]["measurement"], json!({"at_micros": NOW_MS * 1000 - 2_000_000, "figures": {"var_95": "123.40"}}));
    let paper = read(&service, READER, "risk", json!({"paper_account": "example-paper"})).await;
    assert!(paper.ok);
    assert_eq!(service.markets.all("GET", "/v1/risk")[1].path, "/v1/risk/paper/example-paper");
}

#[tokio::test]
async fn risk_before_any_measurement_says_there_is_none_and_gives_no_zero() {
    let service = Service::start(Setup::default()).await;
    service.markets.unmeasured.store(true, Ordering::SeqCst);
    let risk = read(&service, READER, "risk", json!({})).await;
    assert!(!risk.ok);
    assert!(risk.text.contains("no risk measurement yet") && risk.text.contains("has not been measured yet"), "{}", risk.text);
    // No figure at all, beside the status galata-markets answered with.
    assert!(!risk.text.replace("answered 404", "").chars().any(|c| c.is_ascii_digit()), "a figure was given where there is none: {}", risk.text);
    assert!(risk.json.is_null());
}

// -------------------------------------------------------------- bounds

#[tokio::test]
async fn more_fills_than_the_cap_answers_the_newest_and_the_time_to_continue_from() {
    let service = Service::start(Setup::default()).await;
    service.markets.fills.store(450, Ordering::SeqCst);
    let to = NOW_MS * 1000;
    let fills = read(&service, READER, "fills", json!({"venue": "hyperliquid", "account": "acct"})).await;
    // With no window stated, the last 24 hours.
    let asked = &service.markets.all("GET", "/v1/accounts/hyperliquid/acct/fills")[0].query;
    assert_eq!((asked["from"].clone(), asked["to"].clone()), ((to - 86_400_000_000).to_string(), to.to_string()));
    let rows = fills.json["answer"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 200);
    // Newest first: the stub's last row, then back in time.
    assert_eq!((rows[0]["trade_id"].as_str(), rows[199]["trade_id"].as_str()), (Some("t449"), Some("t250")));
    assert_eq!(rows[0]["price"], "100000.5");
    let cut = &fills.json["cut"];
    let oldest_held = rows[199]["at_micros"].as_u64().unwrap();
    assert_eq!((cut["held"].as_u64(), cut["of"].as_u64(), cut["continue_to"].as_u64()), (Some(200), Some(450), Some(oldest_held + 1)));
    assert!(cut["how"].as_str().unwrap().contains(&format!("`to` = {}", oldest_held + 1)), "{cut}");
    // Fewer than the cap: all of them, newest first, and no word of a cut.
    service.markets.fills.store(3, Ordering::SeqCst);
    let few = read(&service, READER, "fills", json!({"venue": "hyperliquid", "account": "acct", "from": to - 10_000_000, "to": to.to_string()})).await;
    let ids: Vec<&str> = few.json["answer"]["rows"].as_array().unwrap().iter().map(|r| r["trade_id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["t2", "t1", "t0"]);
    assert!(few.json.get("cut").is_none());
}

#[tokio::test]
async fn a_month_of_one_minute_candles_is_cut_naming_the_cap_and_how_to_narrow() {
    let service = Service::start(Setup::default()).await;
    let month = 30u64 * 86_400_000_000;
    let candles = read(&service, GUEST, "candles", json!({"venue": "hyperliquid", "ticker": "BTC", "period": "1m", "from": "0", "to": month.to_string()})).await;
    let bars = candles.json["answer"]["bars"].as_array().unwrap();
    assert!(!bars.is_empty() && bars.len() <= tools::CANDLES, "{}", bars.len());
    assert_eq!(bars[0]["open_micros"], 0, "the window's first candles are the ones held");
    let cut = &candles.json["cut"];
    assert_eq!((cut["held"].as_u64(), cut["of"].as_u64()), (Some(bars.len() as u64), Some(43_200)));
    let how = cut["how"].as_str().unwrap();
    assert!(how.contains("At most 500 candles") && how.contains("narrow the window"), "{how}");
}

#[tokio::test]
async fn a_long_list_of_instruments_is_cut_and_says_how_to_ask_for_less() {
    let service = Service::start(Setup::default()).await;
    service.markets.instruments.store(1_000, Ordering::SeqCst);
    let many = read(&service, GUEST, "instruments", json!({"venue": "hyperliquid"})).await;
    assert_eq!(many.json["answer"].as_array().unwrap().len(), 200);
    assert_eq!((many.json["cut"]["held"].as_u64(), many.json["cut"]["of"].as_u64()), (Some(200), Some(1_000)));
    assert!(many.json["cut"]["how"].as_str().unwrap().contains("`base`"));
}

#[test]
fn an_answer_too_large_for_one_row_is_refused_not_sent() {
    let huge = json!({"rows": [{"text": "x".repeat(tools::CHARS + 1)}]});
    assert!(tools::bound(&huge, 10).unwrap_err().contains("narrow the request"));
    // A list is halved until the answer fits, and says what it holds.
    let wide = json!({"rows": (0..400).map(|i| json!({"n": i, "pad": "y".repeat(400)})).collect::<Vec<_>>()});
    let (held, cut) = tools::bound(&wide, 400).unwrap();
    assert!(held.to_string().len() <= tools::CHARS);
    let cut = cut.unwrap();
    assert_eq!((cut.held, cut.of), (held["rows"].as_array().unwrap().len(), 400));
}

// ----------------------------------------------------- a source is down

#[tokio::test]
async fn galata_markets_refusing_the_token_is_told_with_no_token_in_it() {
    let service = Service::start(Setup::default()).await;
    service.markets.fail_on("*", "/v1/", 401, json!(format!("the token {MARKETS_TOKEN} is not accepted")));
    let refused = read(&service, OWNER, "prices", json!({"venue": "hyperliquid", "tickers": ["BTC"]})).await;
    assert!(!refused.ok);
    assert!(refused.text.contains("galata-markets refused galata-mcp") && refused.text.contains("is not accepted"), "{}", refused.text);
    assert!(!refused.text.contains(MARKETS_TOKEN));
}

#[tokio::test]
async fn galata_markets_unreachable_is_named() {
    // An address nothing listens on.
    let spare = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = format!("http://{}", spare.local_addr().unwrap());
    drop(spare);
    let (stub, _) = common::start_markets().await;
    let service = Service::start(Setup { markets: Some((stub, dead.clone())), ..Setup::default() }).await;
    let down = read(&service, OWNER, "prices", json!({"venue": "hyperliquid", "tickers": ["BTC"]})).await;
    assert!(!down.ok && down.text.contains("galata-markets cannot be reached"), "{down:?}");
    assert!(!down.text.contains(&dead) && !down.text.contains(MARKETS_TOKEN));
    // A tool that needs no source still answers.
    assert!(read(&service, OWNER, "whoami", json!({})).await.ok);
}

// ------------------------------------------------- the watcher's messages

fn markers(answer: &Called) -> Vec<u64> {
    answer.json["messages"].as_array().unwrap().iter().map(|m| m["marker"].as_u64().unwrap()).collect()
}

#[tokio::test]
async fn messages_after_a_marker_are_the_next_ones_in_order() {
    let service = Service::start(Setup::default()).await;
    let next = read(&service, READER, "watcher_messages", json!({"after": 120})).await;
    assert_eq!(markers(&next), (121..=130).collect::<Vec<_>>());
    let first = &next.json["messages"][0];
    assert_eq!(first, &json!({"marker": 121, "topic": "markets", "kind": "alert", "time_ms": NOW_MS - 1000 + 121, "text": "message 121"}));
    assert_eq!((next.json["marker"].as_u64(), next.json["more"].as_bool()), (Some(130), Some(false)));
    assert!(next.json.get("starts_later").is_none());
    assert_eq!(service.voice.as_ref().unwrap().seen.lock().unwrap()[0].bearer.as_deref(), Some(VOICE_TOKEN));
}

#[tokio::test]
async fn asking_after_the_newest_message_gives_none_and_the_same_marker() {
    let service = Service::start(Setup::default()).await;
    let none = read(&service, READER, "watcher_messages", json!({"after": 130})).await;
    assert!(none.ok);
    assert_eq!((markers(&none).len(), none.json["marker"].as_u64(), none.json["more"].as_bool()), (0, Some(130), Some(false)));
}

#[tokio::test]
async fn with_no_marker_the_newest_messages_are_answered_up_to_the_cap() {
    let service = Service::start(Setup::default()).await;
    let newest = read(&service, READER, "watcher_messages", json!({})).await;
    assert_eq!(markers(&newest), (31..=130).collect::<Vec<_>>());
    assert_eq!(newest.json["marker"], 130);
    // More than the cap past a marker: the cap, and the marker to go on from.
    let page = read(&service, READER, "watcher_messages", json!({"after": 10})).await;
    assert_eq!(markers(&page), (11..=110).collect::<Vec<_>>());
    assert_eq!((page.json["marker"].as_u64(), page.json["more"].as_bool()), (Some(110), Some(true)));
    let rest = read(&service, READER, "watcher_messages", json!({"after": 110})).await;
    assert_eq!(markers(&rest), (111..=130).collect::<Vec<_>>());
}

#[tokio::test]
async fn one_topic_gives_no_message_of_another() {
    let service = Service::start(Setup::default()).await;
    let risk = read(&service, READER, "watcher_messages", json!({"after": 100, "topics": ["risk"]})).await;
    assert_eq!(markers(&risk), (101..=130).filter(|n| n % 2 == 0).collect::<Vec<_>>());
    assert!(risk.json["messages"].as_array().unwrap().iter().all(|m| m["topic"] == "risk"));
    // The marker moves past the other topics' messages too.
    assert_eq!(risk.json["marker"], 130);
    let unknown = read(&service, READER, "watcher_messages", json!({"topics": ["gossip"]})).await;
    assert!(!unknown.ok && unknown.text.contains("no topic `gossip`"), "{unknown:?}");
}

#[tokio::test]
async fn a_marker_older_than_what_is_kept_answers_what_is_kept_and_says_it_starts_later() {
    let service = Service::start(Setup::default()).await;
    service.voice.as_ref().unwrap().keep(100, 130);
    let late = read(&service, READER, "watcher_messages", json!({"after": 40})).await;
    assert_eq!(markers(&late), (100..=130).collect::<Vec<_>>());
    let said = late.json["starts_later"].as_str().unwrap();
    assert!(said.contains("41..99") && said.contains("starts later than asked"), "{said}");
    // The same with a topic named.
    let late = read(&service, READER, "watcher_messages", json!({"after": 40, "topics": ["risk"]})).await;
    assert_eq!(markers(&late)[0], 100);
    assert!(late.json["starts_later"].as_str().unwrap().contains("41..99"));
}

#[tokio::test]
async fn the_voice_service_down_is_named_and_prices_still_answer() {
    let service = Service::start(Setup::default()).await;
    service.voice.as_ref().unwrap().down.store(true, Ordering::SeqCst);
    let down = read(&service, READER, "watcher_messages", json!({"after": 120})).await;
    assert!(!down.ok && down.text.contains("the voice service"), "{down:?}");
    assert!(!down.text.contains(VOICE_TOKEN));
    assert!(read(&service, READER, "prices", json!({"venue": "hyperliquid", "tickers": ["BTC"]})).await.ok);

    // Not running at all.
    let spare = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = format!("http://{}", spare.local_addr().unwrap());
    drop(spare);
    let config = service.config_text.clone();
    let voice_line = config.lines().find(|l| l.starts_with("voice = ")).unwrap().to_string();
    let config = config.replace(&voice_line, &format!("voice = \"{dead}\""));
    let parsed = galata_mcp::config::Config::parse(&config, std::path::Path::new("/")).unwrap();
    let app = galata_mcp::app::App::new(parsed.clone(), parsed.secrets(&common::env_of(&[("dictator", "trade"), ("notes", "markets")])).unwrap(), galata_mcp::app::Clock::system()).unwrap();
    let caller = galata_mcp::admit::Caller { who: galata_mcp::admit::Who::Login("reader@example.com".into()), grant: galata_mcp::config::Grant::Book, from: None };
    let reply = app.call(&caller, "watcher_messages", &serde_json::Map::new(), Default::default()).await.unwrap();
    let galata_mcp::app::Reply::Fail(said) = reply else { panic!("{reply:?}") };
    assert!(said.contains("the voice service cannot be reached"), "{said}");
}

#[tokio::test]
async fn with_no_voice_service_configured_the_tool_says_so() {
    let service = Service::start(Setup { voice: false, ..Setup::default() }).await;
    let none = read(&service, READER, "watcher_messages", json!({})).await;
    assert!(!none.ok && none.text.contains("no voice service is configured"), "{none:?}");
}

// ------------------------------------------------------- read-only marks

#[tokio::test]
async fn every_read_tool_is_marked_read_only_and_no_order_tool_is() {
    let service = Service::start(Setup::default()).await;
    let (_, list) = service.rpc(OWNER, "tools/list", json!({}), json!({})).await;
    let changes = [
        "paper_place_order",
        "paper_amend_order",
        "paper_cancel_order",
        "algo_pause",
        "algo_resume",
        "algo_disable",
        "pnl_start",
        "pnl_start_clear",
        "place_order",
        "amend_order",
        "cancel_order",
        "cancel_all_orders",
    ];
    let listed = list["result"]["tools"].as_array().unwrap();
    assert_eq!(listed.len(), 27);
    for tool in listed {
        let name = tool["name"].as_str().unwrap();
        assert_eq!(tool["annotations"]["readOnlyHint"].as_bool(), Some(!changes.contains(&name)), "{name}");
    }
}

// ---------------------------------------------------------- algos

#[tokio::test]
async fn the_algos_are_read_with_the_book_grant_as_galata_markets_serves_them() {
    let service = Service::start(Setup::default()).await;
    let read_them = read(&service, READER, "algos", json!({})).await;
    assert!(read_them.ok, "{read_them:?}");
    let algos = read_them.json["answer"]["algos"].as_array().unwrap();
    let paper = algos.iter().find(|a| a["name"] == "algo-paper").unwrap();
    assert_eq!((&paper["account"], &paper["enabled"], &paper["paused"]), (&json!("paper/example-paper"), &json!(true), &json!(false)));
    assert_eq!(paper["changed_by"], "controlboard");
    let real = algos.iter().find(|a| a["name"] == "algo-real").unwrap();
    assert_eq!(real["limits"]["gross_usd"], "800", "limits are passed on as text");
    assert_eq!(service.markets.all("GET", "/v1/algos")[0].bearer.as_deref(), Some(MARKETS_TOKEN));
    // markets alone is not enough.
    let said = read(&service, GUEST, "algos", json!({})).await.refused.unwrap();
    assert!(said.contains("needs the grant `book`"), "{said}");
    // The source down is named.
    service.markets.fail_on("GET", "/v1/algos", 500, json!("the disk is full"));
    let failed = read(&service, READER, "algos", json!({})).await;
    assert!(!failed.ok && failed.text.contains("galata-markets") && failed.text.contains("the disk is full"), "{failed:?}");
}
