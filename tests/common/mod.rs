//! What every test shares: a stub of galata-markets, a stub of the voice
//! feed, and the service itself, started on loopback and called over HTTP as
//! a tailnet login or a local client would call it.
//!
//! Every name here is a placeholder. No figure is a real one.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use galata_mcp::app::{App, Clock};
use galata_mcp::config::Config;
use galata_mcp::server;
use serde_json::{Value, json};

/// The secrets the tests plant, so that any output can be searched for them.
pub const MARKETS_TOKEN: &str = "planted-markets-token-7f3a91c2d4e6b8a0";
pub const VOICE_TOKEN: &str = "planted-voice-token-5b2c8d1e9f0a3746";
pub fn client_token(name: &str) -> String {
    format!("planted-client-{name}-token-c4d5e6f7a8b9")
}
/// The address the service is reached at through Tailscale Serve, in tests.
pub const ADDRESS: &str = "mcp.example.ts.net:8444";
/// The tests' present moment, in milliseconds since 1970.
pub const NOW_MS: u64 = 1_800_000_000_000;

// --------------------------------------------------------- galata-markets

/// One request the stub received.
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub query: BTreeMap<String, String>,
    pub body: Value,
    pub bearer: Option<String>,
}

#[derive(Default)]
pub struct Markets {
    pub seen: Mutex<Vec<Seen>>,
    /// Faults: a method (or `*`), a path prefix, and what to answer.
    faults: Mutex<Vec<(String, String, u16, Value)>>,
    /// When the mid was last seen, in microseconds.
    pub mid_at_micros: AtomicU64,
    /// The mid of BTC.
    pub mid: Mutex<String>,
    pub fills: AtomicUsize,
    pub instruments: AtomicUsize,
    pub unmeasured: AtomicBool,
    pub paper: Mutex<BTreeMap<String, Value>>,
    pub real: Mutex<BTreeMap<String, Value>>,
    /// Orders the owner placed by hand: no cancel of galata-mcp's touches them.
    pub hand: Mutex<Vec<String>>,
    /// The algo records, by name, as galata-markets serves them.
    pub algos: Mutex<BTreeMap<String, Value>>,
}

impl Markets {
    /// Answer `status` with `body` to every request of `method` (`*` for any) under `prefix`.
    /// A status of 0 loses the next such request's answer, once: it is handled, and never answered.
    pub fn fail_on(&self, method: &str, prefix: &str, status: u16, body: Value) {
        self.faults.lock().unwrap().push((method.to_string(), prefix.to_string(), status, body));
    }

    pub fn heal(&self) {
        self.faults.lock().unwrap().clear();
    }

    /// The requests received for a method and a path prefix.
    pub fn count(&self, method: &str, prefix: &str) -> usize {
        self.all(method, prefix).len()
    }

    pub fn all(&self, method: &str, prefix: &str) -> Vec<Seen> {
        self.seen.lock().unwrap().iter().filter(|s| s.method == method && s.path.starts_with(prefix)).cloned().collect()
    }
}

fn text(status: u16, body: &str) -> Response {
    (StatusCode::from_u16(status).unwrap(), body.to_string()).into_response()
}

fn answer(status: u16, body: Value) -> Response {
    match body {
        Value::String(plain) => text(status, &plain),
        other => (StatusCode::from_u16(status).unwrap(), [("content-type", "application/json")], other.to_string()).into_response(),
    }
}

fn query_of(uri: &Uri) -> BTreeMap<String, String> {
    uri.query()
        .unwrap_or("")
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (key.to_string(), value.replace("%2C", ",").replace('+', " "))
        })
        .collect()
}

/// The stub's handler. A fault of status 0 is a lost answer: the request is
/// handled, and the connection is dropped before anything is answered.
async fn markets(State(stub): State<Arc<Markets>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let lose = {
        let mut faults = stub.faults.lock().unwrap();
        let at = faults.iter().position(|(m, prefix, status, _)| *status == 0 && (m == "*" || m == method.as_str()) && uri.path().starts_with(prefix.as_str()));
        at.map(|at| faults.remove(at)).is_some()
    };
    let response = handled(stub, method, uri, headers, body).await;
    if lose {
        // Dropping the task closes the connection with nothing sent.
        std::panic::resume_unwind(Box::new("the stub lost its answer"));
    }
    response
}

async fn handled(stub: Arc<Markets>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let path = uri.path().to_string();
    let query = query_of(&uri);
    let bearer = headers.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(str::to_string);
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    stub.seen.lock().unwrap().push(Seen { method: method.to_string(), path: path.clone(), query: query.clone(), body: body.clone(), bearer: bearer.clone() });

    let fault = stub.faults.lock().unwrap().iter().find(|(m, prefix, _, _)| (m == "*" || m == method.as_str()) && path.starts_with(prefix.as_str())).cloned();
    if let Some((_, _, status, said)) = fault {
        return answer(status, said);
    }
    if path != "/v1/health" && bearer.as_deref() != Some(MARKETS_TOKEN) {
        return text(401, "the token is not accepted");
    }
    let at = stub.mid_at_micros.load(Ordering::SeqCst);
    let get = |key: &str| query.get(key).cloned().unwrap_or_default();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (method.as_str(), parts.as_slice()) {
        ("GET", ["v1", "health"]) => answer(200, json!({"status": "degraded", "services": [
            {"name": "flows", "state": "up", "findings": []},
            {"name": "ledger", "state": "down", "findings": ["no heartbeat for 120 s"]},
        ]})),
        ("GET", ["v1", "prices"]) => {
            let (mut prices, mut absent) = (serde_json::Map::new(), vec![]);
            for ticker in get("tickers").split(',').filter(|t| !t.is_empty()) {
                let mid = match ticker {
                    "BTC" => stub.mid.lock().unwrap().clone(),
                    "ETH" => "4000.5".to_string(),
                    "STALE" => "1".to_string(),
                    _ => {
                        absent.push(ticker.to_string());
                        continue;
                    }
                };
                let mut row = json!({"price": {"value": mid, "at_micros": at}, "mid": {"value": mid, "at_micros": at}, "mark": {"value": "100001.25", "at_micros": at}});
                if ticker == "STALE" {
                    row["mid"]["at_micros"] = json!(at - 61_000_000);
                }
                if query.contains_key("since") {
                    row["high"] = json!({"value": "100900", "at_micros": at});
                    row["low"] = json!({"value": "99100", "at_micros": at});
                }
                prices.insert(ticker.to_string(), row);
            }
            answer(200, json!({"venue": get("venue"), "since": query.get("since"), "prices": prices, "absent": absent}))
        }
        ("GET", ["v1", "candles"]) => {
            let (from, to): (u64, u64) = (get("from").parse().unwrap_or(0), get("to").parse().unwrap_or(0));
            let width = match get("period").as_str() {
                "1m" => 60_000_000u64,
                "1h" => 3_600_000_000,
                _ => return text(400, "no such period"),
            };
            let bars: Vec<Value> = (0..(to.saturating_sub(from) / width))
                .map(|i| json!({"open_micros": from + i * width, "open": "100000", "high": "100010.5", "low": "99990", "close": "100005", "volume": "1.25"}))
                .collect();
            answer(200, json!({"venue": get("venue"), "ticker": get("ticker"), "period": get("period"), "from": from, "to": to, "bound": null, "unsourced": [], "bars": bars}))
        }
        ("GET", ["v1", "instruments"]) => {
            let n = stub.instruments.load(Ordering::SeqCst);
            let rows: Vec<Value> = (0..n).map(|i| json!({"venue": get("venue"), "ticker": format!("T{i}"), "base": "T", "contract_type": "perpetual", "tick_size": "0.5", "as_of_micros": at})).collect();
            answer(200, Value::Array(rows))
        }
        ("GET", ["v1", "instruments", venue, ticker]) => match *ticker {
            "BTC" => answer(200, json!({"venue": venue, "ticker": "BTC", "base": "BTC", "contract_type": "perpetual", "tick_size": "1", "size_step": "0.00001", "as_of_micros": at})),
            other => text(404, &format!("no instrument {other} on {venue}")),
        },
        ("GET", ["v1", "signals", "latest"]) => match (get("signal").as_str(), get("horizon").as_str()) {
            ("varcov", "1d") => answer(200, json!({"signal": "varcov", "horizon": "1d", "rows": [
                {"ticker_i": "SOL", "measure": "vol", "value": "0.6200", "computed_micros": at},
            ]})),
            (signal, horizon) => answer(404, json!({"error": format!("no {signal} {horizon} signal has been computed within the lookback")})),
        },
        ("GET", ["v1", "accounts"]) => answer(200, json!({"stream_reached": true, "accounts": [
            {"venue": "hyperliquid", "alias": "acct", "name": "Example", "kinds": ["positions", "balances", "orders", "fills"]},
            {"venue": "hyperliquid", "alias": "acct_s1", "name": "Example algo", "kinds": ["positions", "fills"]},
            {"venue": "paper", "alias": "example-paper", "name": "Example paper", "paper": true, "epoch": 1, "kinds": ["positions", "fills"]},
        ]})),
        ("GET", ["v1", "accounts", venue, alias, "now"]) => {
            if *alias == "nobody" {
                return text(404, &format!("no account {venue}/{alias}"));
            }
            answer(200, json!({"venue": venue, "alias": alias, "kinds": {
                // No unrealised PnL is stated for the position: the tools must not invent one.
                "positions": {"read_micros": at, "source": "stream", "rows": [{"ticker": "BTC", "size": "0.05000", "entry_price": "95000", "mark": "100001.25", "position_value": "5000.06"}]},
                "balances": {"read_micros": at - 5, "source": "stream", "rows": [{"asset": "USDC", "total": "1000.00"}]},
                "orders": {"read_micros": at - 9, "source": "stream", "rows": []},
            }}))
        }
        ("GET", ["v1", "accounts", venue, alias, "fills"]) => {
            let (from, to): (u64, u64) = (get("from").parse().unwrap_or(0), get("to").parse().unwrap_or(0));
            if to <= from {
                return text(400, "the window runs backwards or is empty");
            }
            // Oldest first, as galata-markets answers; one a second, ending just inside the window.
            let n = stub.fills.load(Ordering::SeqCst) as u64;
            let rows: Vec<Value> = (0..n)
                .map(|i| json!({"trade_id": format!("t{i}"), "at_micros": to - (n - i) * 1_000_000, "ticker": "BTC", "side": "buy", "size": "0.00100", "price": "100000.5"}))
                .filter(|row| row["at_micros"].as_u64().unwrap() >= from)
                .collect();
            answer(200, json!({"venue": venue, "alias": alias, "kind": "fills", "from": from, "to": to, "rows": rows}))
        }
        ("GET", ["v1", "strategies", _, _]) => answer(200, json!({"strategies": [{"strategy": "example", "position_value": "5000.06", "pnl": "12.50"}], "period": query.get("period")})),
        ("GET", ["v1", "strategies", _, _, strategy]) => answer(200, json!({"strategy": strategy, "instruments": [{"ticker": "BTC", "size": "0.05000", "pnl": "12.50"}]})),
        ("GET", ["v1", "risk"]) | ("GET", ["v1", "risk", "paper", _]) => {
            if stub.unmeasured.load(Ordering::SeqCst) {
                text(404, "the book has not been measured yet\n")
            } else {
                answer(200, json!({"position": 7, "measurement": {"at_micros": at, "figures": {"var_95": "123.40"}}}))
            }
        }

        // ---- paper orders
        ("POST", ["v1", "paper", "accounts", alias, "orders"]) => {
            if *alias != "example-paper" {
                return text(404, &format!("no paper account {alias}"));
            }
            let id = body["client_order_id"].as_str().unwrap_or("").to_string();
            let mut orders = stub.paper.lock().unwrap();
            let duplicate = orders.contains_key(&id);
            if !duplicate {
                let mut order = body.clone();
                order["status"] = json!("open");
                order["filled"] = json!("0");
                orders.insert(id.clone(), order);
            }
            answer(202, json!({"order_id": id, "status": "open", "duplicate": duplicate}))
        }
        ("GET", ["v1", "paper", "accounts", _, "orders", id]) => match stub.paper.lock().unwrap().get(*id) {
            Some(order) => answer(200, order.clone()),
            None => text(404, "no such order"),
        },
        ("PATCH", ["v1", "paper", "accounts", _, "orders", id]) => match stub.paper.lock().unwrap().get_mut(*id) {
            Some(order) => {
                if let Some(price) = body.get("price") {
                    order["limit_price"] = price.clone();
                }
                if let Some(size) = body.get("size") {
                    order["size"] = size.clone();
                }
                answer(200, order.clone())
            }
            None => text(404, "no such order"),
        },
        ("DELETE", ["v1", "paper", "accounts", _, "orders", id]) => match stub.paper.lock().unwrap().get_mut(*id) {
            Some(order) => {
                order["status"] = json!("cancelled");
                answer(200, order.clone())
            }
            None => text(404, "no such order"),
        },

        // ---- real orders: `acct` is shared, `acct_s1` is an algo's, anything else is not traded
        ("GET" | "POST" | "DELETE" | "PATCH", ["v1", "exec", venue, alias, "orders", ..]) if *alias != "acct" => {
            if *alias == "acct_s1" {
                answer(403, json!({"error": format!("{venue}/{alias} is an algo's account: it takes no client orders")}))
            } else {
                answer(404, json!({"error": format!("{venue}/{alias} is not traded here")}))
            }
        }
        ("GET", ["v1", "exec", _, _, "orders"]) => {
            let open: Vec<Value> = stub.real.lock().unwrap().values().filter(|o| o["status"] == "open").cloned().collect();
            answer(200, json!({"orders": open}))
        }
        ("POST", ["v1", "exec", _, _, "orders"]) => {
            let id = body["client_order_id"].as_str().unwrap_or("").to_string();
            let mut orders = stub.real.lock().unwrap();
            let repeat = orders.contains_key(&id);
            if !repeat {
                orders.insert(id.clone(), json!({
                    "client": "mcp", "client_order_id": id, "cloid": format!("0x{id}"), "status": "open", "coin": body["ticker"], "side": body["side"],
                    "size": body["size"], "price": body["price"], "remaining": body["size"], "reduce_only": body["reduce_only"], "filled": "0",
                    "average_price": null, "updated_ms": NOW_MS,
                }));
            }
            answer(202, json!({"cloid": format!("0x{id}"), "stored": true, "repeat": repeat}))
        }
        ("DELETE", ["v1", "exec", _, _, "orders"]) => {
            let mut cancelled = vec![];
            for (id, order) in stub.real.lock().unwrap().iter_mut().filter(|(_, o)| o["status"] == "open") {
                order["status"] = json!("cancelled");
                cancelled.push(id.clone());
            }
            answer(200, json!({"cancelled": cancelled}))
        }
        ("GET", ["v1", "exec", _, _, "orders", id]) => match stub.real.lock().unwrap().get(*id) {
            Some(order) => answer(200, order.clone()),
            None => answer(404, json!({"error": "no such order"})),
        },
        ("PATCH", ["v1", "exec", _, _, "orders", id]) => match stub.real.lock().unwrap().get_mut(*id) {
            Some(order) => {
                if let Some(price) = body.get("price") {
                    order["price"] = price.clone();
                }
                if let Some(size) = body.get("size") {
                    order["size"] = size.clone();
                }
                answer(200, json!({"stored": true}))
            }
            None => answer(404, json!({"error": "no such order"})),
        },
        ("DELETE", ["v1", "exec", _, _, "orders", id]) => match stub.real.lock().unwrap().get_mut(*id) {
            Some(order) => {
                order["status"] = json!("cancelled");
                answer(200, json!({"stored": true}))
            }
            None => answer(404, json!({"error": "no such order"})),
        },
        // ---- a strategy's PnL start: a strategy named `nobody` is one the account never held
        ("PUT", ["v1", "strategies", _, _, "nobody", "pnl-from"]) => answer(404, json!({"error": "no strategy nobody is held"})),
        ("PUT", ["v1", "strategies", _, _, strategy, "pnl-from"]) => {
            let at = body.get("at").cloned().unwrap_or(json!(NOW_MS * 1000));
            let given = body.get("marks").cloned().unwrap_or(json!({}));
            let marks = if given.as_object().is_some_and(|m| !m.is_empty()) { given.clone() } else { json!({"BTC": "60000"}) };
            let source = if given.as_object().is_some_and(|m| !m.is_empty()) { "given" } else { "live" };
            answer(200, json!({"strategy": strategy, "pnl_from": at, "marks": marks, "sources": {"BTC": source}, "before": null}))
        }
        ("DELETE", ["v1", "strategies", _, _, strategy, "pnl-from"]) => answer(200, json!({"strategy": strategy, "cleared": true, "before": NOW_MS * 1000})),
        // ---- algos: as galata-markets answers `mcp`, which never enables and resumes a paper algo alone
        ("GET", ["v1", "algos"]) => answer(200, json!({"algos": stub.algos.lock().unwrap().values().cloned().collect::<Vec<_>>()})),
        ("GET", ["v1", "algos", name]) => match stub.algos.lock().unwrap().get(*name) {
            Some(algo) => answer(200, algo.clone()),
            None => answer(404, json!({"error": format!("no algo {name} is recorded")})),
        },
        ("POST", ["v1", "algos", name, verb]) => {
            let mut algos = stub.algos.lock().unwrap();
            let Some(algo) = algos.get_mut(*name) else {
                return answer(404, json!({"error": format!("no algo {name} is recorded")}));
            };
            match *verb {
                "enable" => answer(403, json!({"error": "this client is not granted enabling an algo"})),
                "disable" => {
                    if algo["enabled"] == false {
                        return answer(200, json!({"name": name, "enabled": false, "changed": false, "note": format!("{name} is already disabled; nothing changed")}));
                    }
                    algo["enabled"] = json!(false);
                    algo["paused"] = json!(false);
                    algo["changed_by"] = json!("mcp");
                    answer(200, json!({"name": name, "enabled": false, "changed": true, "cancelled": 2, "unacknowledged": []}))
                }
                "pause" | "resume" => {
                    let pause = *verb == "pause";
                    if algo["enabled"] == false {
                        return answer(409, json!({"error": format!("{name} is disabled: only an enabled algo is paused or resumed")}));
                    }
                    if !pause && algo["venue"] != "paper" {
                        return answer(403, json!({"error": format!("{name} trades a real account: this client resumes only a paper algo")}));
                    }
                    if algo["paused"] == pause {
                        return answer(200, json!({"name": name, "paused": pause, "changed": false}));
                    }
                    algo["paused"] = json!(pause);
                    algo["changed_by"] = json!("mcp");
                    if pause {
                        answer(200, json!({"name": name, "paused": true, "changed": true, "cancelled": 1, "unacknowledged": []}))
                    } else {
                        answer(200, json!({"name": name, "paused": false, "changed": true}))
                    }
                }
                other => text(404, &format!("no algo switch {other}")),
            }
        }
        _ => text(404, "the stub has no such route"),
    }
}

/// Start the stub of galata-markets. Answers its base address.
pub async fn start_markets() -> (Arc<Markets>, String) {
    let stub = Arc::new(Markets::default());
    stub.mid_at_micros.store(NOW_MS * 1000 - 2_000_000, Ordering::SeqCst);
    *stub.mid.lock().unwrap() = "100000".to_string();
    stub.fills.store(3, Ordering::SeqCst);
    stub.instruments.store(3, Ordering::SeqCst);
    stub.hand.lock().unwrap().push("hand-1".to_string());
    {
        let mut algos = stub.algos.lock().unwrap();
        // One algo on the paper account, one on a real account.
        algos.insert("algo-paper".into(), json!({"name": "algo-paper", "strategy": "example", "venue": "paper", "alias": "example-paper",
            "account": "paper/example-paper", "enabled": true, "paused": false, "changed_by": "controlboard", "changed_at": NOW_MS * 1000 - 60_000_000}));
        algos.insert("algo-real".into(), json!({"name": "algo-real", "strategy": "s1", "venue": "hyperliquid", "alias": "acct_s1",
            "account": "hyperliquid/acct_s1", "enabled": true, "paused": false, "number": 1,
            "limits": {"order_usd": "100", "instrument_usd": "500", "gross_usd": "800"},
            "changed_by": "controlboard", "changed_at": NOW_MS * 1000 - 60_000_000}));
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().fallback(markets).with_state(stub.clone());
    tokio::spawn(async move { axum::serve(listener, router).await });
    (stub, base)
}

// ------------------------------------------------------------- the voice

#[derive(Default)]
pub struct Voice {
    /// The entries kept: number, topic, text.
    pub entries: Mutex<Vec<(u64, String, String)>>,
    pub seen: Mutex<Vec<Seen>>,
    pub down: AtomicBool,
}

impl Voice {
    /// Keep entries `first..=last`, alternating between the topics risk and markets.
    pub fn keep(&self, first: u64, last: u64) {
        *self.entries.lock().unwrap() =
            (first..=last).map(|n| (n, if n % 2 == 0 { "risk" } else { "markets" }.to_string(), format!("message {n}"))).collect();
    }
}

async fn voice(State(stub): State<Arc<Voice>>, uri: Uri, headers: HeaderMap) -> Response {
    let query = query_of(&uri);
    let bearer = headers.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(str::to_string);
    stub.seen.lock().unwrap().push(Seen { method: "GET".into(), path: uri.path().to_string(), query: query.clone(), body: Value::Null, bearer: bearer.clone() });
    if stub.down.load(Ordering::SeqCst) {
        return text(503, "the voice service is stopping");
    }
    if bearer.as_deref() != Some(VOICE_TOKEN) {
        return text(401, "the token is not accepted");
    }
    if uri.path() != "/feed" {
        return text(404, "no such route");
    }
    let after: u64 = match query.get("after").map(|a| a.parse()) {
        None => 0,
        Some(Ok(n)) => n,
        Some(Err(_)) => return text(400, "after needs an entry's number"),
    };
    let topics: Option<Vec<String>> = query.get("topics").map(|list| list.split(',').map(str::to_string).collect());
    if let Some(unknown) = topics.iter().flatten().find(|t| !["risk", "book", "markets", "ops", "algos"].contains(&t.as_str())) {
        return text(400, &format!("no topic `{unknown}`"));
    }
    let kept = stub.entries.lock().unwrap();
    let entries: Vec<Value> = kept
        .iter()
        .filter(|(n, topic, _)| *n > after && topics.as_ref().is_none_or(|named| named.contains(topic)))
        .take(500)
        .map(|(n, topic, said)| json!({"seq": n, "id": format!("e{n}"), "topic": topic, "kind": "alert", "time_ms": NOW_MS - 1000 + n, "taken_ms": NOW_MS, "text": said, "script": said, "speak": true}))
        .collect();
    let more = entries.len() == 500;
    answer(200, json!({"entries": entries, "last": kept.last().map(|e| e.0).unwrap_or(0), "more": more}))
}

pub async fn start_voice() -> (Arc<Voice>, String) {
    let stub = Arc::new(Voice::default());
    stub.keep(1, 130);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().fallback(voice).with_state(stub.clone());
    tokio::spawn(async move { axum::serve(listener, router).await });
    (stub, base)
}

// ------------------------------------------------------------ the service

/// Who a test calls as.
#[derive(Clone, Copy, Debug)]
pub enum As<'a> {
    /// A tailnet login, as Tailscale Serve states it.
    Login(&'a str),
    /// A local client, by name: its planted credential, straight to loopback.
    Client(&'a str),
    /// Straight to loopback with this bearer value.
    Bearer(&'a str),
    /// Straight to loopback, stating nothing.
    Nobody,
    /// Through Serve, with no login stated: a tagged device.
    Tagged,
    /// Through Serve as a login that also presents a client's credential.
    LoginWithBearer(&'a str, &'a str),
}

/// What a tool call came back as.
#[derive(Debug, Clone)]
pub struct Called {
    pub status: u16,
    /// The whole JSON-RPC answer.
    pub raw: Value,
    /// The tool's text.
    pub text: String,
    /// The tool's text as JSON, where it is JSON.
    pub json: Value,
    /// The tool answered, and not with an error.
    pub ok: bool,
    /// The protocol error's message, where the call was refused.
    pub refused: Option<String>,
}

/// A service's loopback port, and how a test calls it.
pub struct Wire {
    pub port: u16,
    http: reqwest::Client,
}

impl Wire {
    pub fn new(port: u16) -> Wire {
        Wire { port, http: reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap() }
    }

    pub fn local(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// A request to the service as `who`, before any body or method-specific header.
    pub fn request(&self, method: reqwest::Method, path: &str, who: As<'_>) -> reqwest::RequestBuilder {
        let request = self.http.request(method, format!("{}{path}", self.local()));
        let served = |request: reqwest::RequestBuilder| {
            request.header("Host", ADDRESS).header("X-Forwarded-For", "100.64.0.7").header("X-Forwarded-Host", ADDRESS).header("X-Forwarded-Proto", "https")
        };
        match who {
            As::Login(login) => served(request).header("Tailscale-User-Login", login).header("Tailscale-User-Name", "Example Person"),
            As::Tagged => served(request),
            As::LoginWithBearer(login, bearer) => served(request).header("Tailscale-User-Login", login).bearer_auth(bearer),
            As::Client(name) => request.bearer_auth(client_token(name)),
            As::Bearer(value) => request.bearer_auth(value),
            As::Nobody => request,
        }
    }

    /// One MCP request in the revision spoken. `capabilities` is what the client says it can do.
    pub async fn rpc(&self, who: As<'_>, method: &str, mut params: Value, capabilities: Value) -> (u16, Value) {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": capabilities,
            "io.modelcontextprotocol/clientInfo": {"name": "a test", "version": "0"},
        });
        let mut request = self
            .request(reqwest::Method::POST, "/mcp", who)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .header("Mcp-Method", method);
        if let Some(name) = params["name"].as_str() {
            request = request.header("Mcp-Name", name);
        }
        let response = request.json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).send().await.expect("the service answers");
        let status = response.status().as_u16();
        let text = response.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    /// The names of the tools `who` is listed, in order; or the refusal.
    pub async fn listed(&self, who: As<'_>) -> Result<Vec<String>, String> {
        let (_, answer) = self.rpc(who, "tools/list", json!({}), json!({})).await;
        match answer["result"]["tools"].as_array() {
            Some(tools) => Ok(tools.iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()),
            None => Err(answer["error"]["message"].as_str().unwrap_or(&answer.to_string()).to_string()),
        }
    }

    /// Call a tool from a client that shows no form.
    pub async fn call(&self, who: As<'_>, tool: &str, args: Value) -> Called {
        self.call_with(who, tool, json!({"name": tool, "arguments": args}), json!({})).await
    }

    /// Call a tool with the whole of `params` and the client's capabilities stated.
    pub async fn call_with(&self, who: As<'_>, _tool: &str, params: Value, capabilities: Value) -> Called {
        let (status, raw) = self.rpc(who, "tools/call", params, capabilities).await;
        let text = raw["result"]["content"][0]["text"].as_str().unwrap_or("").to_string();
        let json = serde_json::from_str(&text).unwrap_or(Value::Null);
        let ok = raw["result"]["content"].is_array() && raw["result"]["isError"].as_bool() != Some(true);
        // Refused before any tool ran: the protocol's error for a tool outside the grant, the tool's error for a caller not admitted.
        let refused = raw["error"]["message"].as_str().map(str::to_string).or_else(|| (!ok && text.starts_with("galata-mcp refused this call:")).then(|| text.clone()));
        Called { status, raw, text, json, ok, refused }
    }
}

pub struct Service {
    pub port: u16,
    pub wire: Wire,
    pub app: Arc<App>,
    pub clock: Arc<AtomicU64>,
    pub markets: Arc<Markets>,
    pub voice: Option<Arc<Voice>>,
    pub data: PathBuf,
    pub config_text: String,
    task: tokio::task::JoinHandle<()>,
    _dir: Option<tempfile::TempDir>,
}

/// What a test's deployment lists and sets.
pub struct Setup {
    pub logins: Vec<(&'static str, &'static str)>,
    pub clients: Vec<(&'static str, &'static str)>,
    /// Lines for the `[confirm]` table.
    pub confirm: &'static str,
    pub voice: bool,
    /// An existing data directory, to start again over a past record.
    pub data: Option<PathBuf>,
    /// galata-markets' address, where the test brings its own.
    pub markets: Option<(Arc<Markets>, String)>,
    /// Lines for the `[orders]` table.
    pub orders: &'static str,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup {
            logins: vec![("owner@example.com", "trade"), ("reader@example.com", "book"), ("guest@example.com", "markets"), ("paper@example.com", "paper")],
            clients: vec![("dictator", "trade"), ("notes", "markets")],
            confirm: "",
            voice: true,
            data: None,
            markets: None,
            orders: "",
        }
    }
}

pub fn env_of(setup_clients: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    env.insert("GALATA_MARKETS_TOKEN_MCP".into(), MARKETS_TOKEN.into());
    env.insert("GALATA_VOICE_TOKEN".into(), VOICE_TOKEN.into());
    for (name, _) in setup_clients {
        env.insert(Config::client_token_var(name), client_token(name));
    }
    move |name: &str| env.get(name).cloned()
}

impl Service {
    pub async fn start(setup: Setup) -> Service {
        let (markets, markets_base) = match setup.markets {
            Some(own) => own,
            None => start_markets().await,
        };
        let (voice, voice_base) = if setup.voice {
            let (stub, base) = start_voice().await;
            (Some(stub), Some(base))
        } else {
            (None, None)
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (dir, data) = match setup.data {
            Some(data) => (None, data),
            None => {
                let dir = tempfile::tempdir().unwrap();
                let data = dir.path().join("var");
                (Some(dir), data)
            }
        };
        let mut config_text = format!("listen = \"127.0.0.1:{port}\"\naddress = \"{ADDRESS}\"\nmarkets = \"{markets_base}\"\ndata = \"{}\"\n", data.display());
        if let Some(base) = &voice_base {
            config_text.push_str(&format!("voice = \"{base}\"\n"));
        }
        config_text.push_str(&format!("\n[orders]\n{}\n\n[confirm]\n{}\n", setup.orders, setup.confirm));
        for (login, grant) in &setup.logins {
            config_text.push_str(&format!("\n[[login]]\nlogin = \"{login}\"\ngrant = \"{grant}\"\n"));
        }
        for (name, grant) in &setup.clients {
            config_text.push_str(&format!("\n[[client]]\nname = \"{name}\"\ngrant = \"{grant}\"\n"));
        }
        let config = Config::parse(&config_text, std::path::Path::new("/")).expect("the test's configuration");
        let secrets = config.secrets(&env_of(&setup.clients)).expect("the test's secrets");
        let clock = Arc::new(AtomicU64::new(NOW_MS));
        let app = Arc::new(App::new(config, secrets, Clock::held(clock.clone())).expect("the app"));
        let serving = app.clone();
        let task = tokio::spawn(async move {
            let _ = server::serve_on(listener, serving).await;
        });
        Service { port, wire: Wire::new(port), app, clock, markets, voice, data, config_text, task, _dir: dir }
    }

    /// Stop serving, as a restart's first half. The data directory stays.
    pub fn stop(&self) {
        self.task.abort();
    }

    /// Move the service's clock on.
    pub fn pass(&self, seconds: u64) {
        self.clock.fetch_add(seconds * 1000, Ordering::SeqCst);
    }

    pub fn local(&self) -> String {
        self.wire.local()
    }

    pub fn request(&self, method: reqwest::Method, path: &str, who: As<'_>) -> reqwest::RequestBuilder {
        self.wire.request(method, path, who)
    }

    pub async fn rpc(&self, who: As<'_>, method: &str, params: Value, capabilities: Value) -> (u16, Value) {
        self.wire.rpc(who, method, params, capabilities).await
    }

    pub async fn listed(&self, who: As<'_>) -> Result<Vec<String>, String> {
        self.wire.listed(who).await
    }

    pub async fn call(&self, who: As<'_>, tool: &str, args: Value) -> Called {
        self.wire.call(who, tool, args).await
    }

    pub async fn call_with(&self, who: As<'_>, tool: &str, params: Value, capabilities: Value) -> Called {
        self.wire.call_with(who, tool, params, capabilities).await
    }

    /// An order's confirm page as `who` sees it: the status and the page.
    pub async fn page(&self, who: As<'_>, id: &str) -> (u16, String) {
        let response = self.request(reqwest::Method::GET, &format!("/confirm/{id}"), who).send().await.unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    }

    /// Press approve or decline on an order's page, as a browser showing that page would.
    pub async fn press(&self, who: As<'_>, id: &str, what: &str, token: &str) -> (u16, String) {
        self.press_from(who, id, what, token, Some(&format!("https://{ADDRESS}"))).await
    }

    pub async fn press_from(&self, who: As<'_>, id: &str, what: &str, token: &str, origin: Option<&str>) -> (u16, String) {
        let mut request = self
            .request(reqwest::Method::POST, &format!("/confirm/{id}/{what}"), who)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(format!("token={}", galata_mcp::upstream::seg(token)));
        if let Some(origin) = origin {
            request = request.header("Origin", origin);
        }
        let response = request.send().await.unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    }

    /// Every line of the record.
    pub fn record(&self) -> Vec<Value> {
        std::fs::read_to_string(self.data.join("record.jsonl")).unwrap_or_default().lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
    }

    pub fn record_text(&self) -> String {
        std::fs::read_to_string(self.data.join("record.jsonl")).unwrap_or_default()
    }
}

/// The token a confirm page carries for its two buttons.
pub fn page_token(page: &str) -> String {
    let at = page.find("name=\"token\" value=\"").expect("the page carries a token") + 20;
    page[at..].split('"').next().unwrap().to_string()
}

/// A client that says it can show a form.
pub fn can_form() -> Value {
    json!({"elicitation": {"form": {}}})
}
