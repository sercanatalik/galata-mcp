//! The bridge and the service as the programs they ship as: started as
//! processes, spoken to over pipes and loopback.

mod common;

use std::process::Stdio;
use std::time::Duration;

use common::{ADDRESS, As, MARKETS_TOKEN, Service, Setup, VOICE_TOKEN, client_token};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const BINARY: &str = env!("CARGO_BIN_EXE_galata-mcp");

struct Bridge {
    child: Child,
    stdin: ChildStdin,
    lines: tokio::io::Lines<BufReader<ChildStdout>>,
}

impl Bridge {
    fn start(url: &str, client: &str) -> Bridge {
        let mut child = Command::new(BINARY)
            .args(["bridge", "--client", client, "--url", url])
            .env_clear()
            .env("GALATA_MCP_CLIENT_TOKEN", client_token(client))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Bridge { child, stdin, lines }
    }

    async fn send(&mut self, message: Value) {
        self.stdin.write_all(format!("{message}\n").as_bytes()).await.unwrap();
        self.stdin.flush().await.unwrap();
    }

    /// Send a request and read its answer: one JSON object on one line.
    async fn ask(&mut self, message: Value) -> Value {
        self.send(message).await;
        let line = tokio::time::timeout(Duration::from_secs(20), self.lines.next_line()).await.expect("the bridge answers").unwrap().expect("a line");
        serde_json::from_str(&line).expect("one JSON object a line")
    }

    async fn call(&mut self, id: u64, tool: &str, args: Value) -> Value {
        self.ask(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": args}})).await
    }

    /// Close the bridge's input and collect what it wrote to standard error.
    async fn finish(mut self) -> String {
        drop(self.stdin);
        let mut said = String::new();
        self.child.stderr.take().unwrap().read_to_string(&mut said).await.unwrap();
        assert!(self.child.wait().await.unwrap().success(), "the bridge ends cleanly when its input closes");
        said
    }
}

fn text_of(answer: &Value) -> Value {
    serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap_or("null")).unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_lists_and_calls_through_the_bridge_under_its_own_name() {
    let service = Service::start(Setup { clients: vec![("dictator", "book")], ..Setup::default() }).await;
    let mut bridge = Bridge::start(&format!("{}/mcp", service.local()), "dictator");

    // The handshake, in the revision the client opens with.
    let hello = bridge.ask(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "a client", "version": "1"}}})).await;
    assert_eq!((hello["id"].as_u64(), hello["result"]["protocolVersion"].as_str(), hello["result"]["serverInfo"]["name"].as_str()), (Some(0), Some("2024-11-05"), Some("galata-mcp")));
    assert!(hello["result"]["capabilities"]["tools"].is_object());
    // A notification takes no answer: the next line read is the ping's.
    bridge.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await;
    assert_eq!(bridge.ask(json!({"jsonrpc": "2.0", "id": "p1", "method": "ping"})).await, json!({"jsonrpc": "2.0", "id": "p1", "result": {}}));

    // The tool list of the client's grant, with nothing of the newer revision in it.
    let list = bridge.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await;
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["whoami", "health", "prices", "candles", "instruments", "signals", "accounts", "account_state", "fills", "strategies", "risk", "watcher_messages", "algos"]);
    assert_eq!(list["result"].as_object().unwrap().keys().collect::<Vec<_>>(), ["tools"]);
    assert_eq!(list["result"]["tools"][2]["annotations"]["readOnlyHint"], true);
    assert_eq!(list["result"]["tools"][2]["inputSchema"]["required"], json!(["venue", "tickers"]));

    // A read.
    let prices = bridge.call(2, "prices", json!({"venue": "hyperliquid", "tickers": ["BTC"]})).await;
    assert_eq!((prices["id"].as_u64(), prices["result"]["isError"].as_bool()), (Some(2), Some(false)));
    assert_eq!(text_of(&prices)["answer"]["prices"]["BTC"]["mid"]["value"], "100000");
    assert!(prices["result"].get("resultType").is_none());
    // Who the service takes it for.
    let me = text_of(&bridge.call(3, "whoami", json!({})).await);
    assert_eq!((me["name"].as_str(), me["kind"].as_str(), me["grant"].as_str()), (Some("dictator"), Some("local client"), Some("book")));
    // A tool outside its grant: the service's refusal, as the protocol's error, and the record names the client.
    let refused = bridge.call(4, "paper_place_order", json!({})).await;
    assert!(refused["error"]["message"].as_str().unwrap().contains("needs the grant `paper`"), "{refused}");
    let record = service.record();
    assert_eq!((record.len(), record[0]["caller"].as_str(), record[0]["what"].as_str()), (1, Some("dictator"), Some("paper_place_order")));
    // A tool that fails is the tool's error, passed on.
    let failed = bridge.call(5, "prices", json!({"venue": "hyperliquid", "tickers": ["NOPE"]})).await;
    assert_eq!(failed["result"]["isError"], true);
    // What the bridge does not relay, and what is not JSON.
    let other = bridge.ask(json!({"jsonrpc": "2.0", "id": 6, "method": "resources/list"})).await;
    assert_eq!(other["error"]["code"], -32601);
    bridge.stdin.write_all(b"not json\n").await.unwrap();
    let broken = bridge.ask(json!({"jsonrpc": "2.0", "id": 7, "method": "ping"})).await;
    assert_eq!(broken["error"]["code"], -32700);
    assert_eq!(bridge.lines.next_line().await.unwrap().map(|l| serde_json::from_str::<Value>(&l).unwrap()["id"].clone()), Some(json!(7)));

    // Standard output was the protocol's alone; the credential is in neither stream.
    let said = bridge.finish().await;
    assert!(said.contains("relaying for `dictator`"), "{said}");
    assert!(!said.contains(&client_token("dictator")));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bridge_answers_in_each_revision_a_client_may_open_with() {
    let service = Service::start(Setup::default()).await;
    let mut bridge = Bridge::start(&format!("{}/mcp", service.local()), "notes");
    for (asked, spoken) in [("2024-11-05", "2024-11-05"), ("2025-03-26", "2025-03-26"), ("2025-06-18", "2025-06-18"), ("2025-11-25", "2025-11-25"), ("1999-01-01", "2025-06-18")] {
        let hello = bridge.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": asked, "capabilities": {}}})).await;
        assert_eq!(hello["result"]["protocolVersion"], spoken);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_order_through_the_bridge_is_answered_with_its_id_and_the_page_and_no_form() {
    let service = Service::start(Setup::default()).await;
    let mut bridge = Bridge::start(&format!("{}/mcp", service.local()), "dictator");
    let order = json!({"venue": "hyperliquid", "account": "acct", "ticker": "BTC", "side": "buy", "size": "0.01", "type": "limit", "price": "90000"});
    let held = bridge.call(1, "place_order", order).await;
    assert_eq!(held["result"]["isError"], false, "{held}");
    assert!(held["result"].get("inputRequests").is_none());
    let said = text_of(&held);
    let id = said["order_id"].as_str().unwrap();
    assert_eq!((said["state"].as_str(), said["approve_at"].as_str()), (Some("awaiting_approval"), Some(format!("https://{ADDRESS}/confirm/{id}").as_str())));
    assert_eq!(service.markets.count("POST", "/v1/exec/"), 0);
    // The owner approves on the page; the client's next read says what became of it.
    let token = common::page_token(&service.page(As::Login("owner@example.com"), id).await.1);
    assert_eq!(service.press(As::Login("owner@example.com"), id, "approve", &token).await.0, 200);
    let read = text_of(&bridge.call(2, "order", json!({"order_id": id})).await);
    assert_eq!((read["state"].as_str(), read["proposed_by"].as_str(), read["approved_by"].as_str()), (Some("sent"), Some("dictator"), Some("owner@example.com")));
    let record = service.record();
    assert_eq!((record[0]["event"].as_str(), record[0]["caller"].as_str(), record[1]["event"].as_str(), record[1]["by"].as_str(), record[1]["how"].as_str()), (Some("proposed"), Some("dictator"), Some("approved"), Some("owner@example.com"), Some("page")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_while_the_service_is_down_is_an_error_and_the_bridge_keeps_running() {
    let spare = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = spare.local_addr().unwrap().port();
    drop(spare);
    let mut bridge = Bridge::start(&format!("http://127.0.0.1:{port}/mcp"), "dictator");
    // The handshake needs no service.
    let hello = bridge.ask(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}}})).await;
    assert_eq!(hello["result"]["protocolVersion"], "2024-11-05");
    for id in 1..=2 {
        let down = bridge.call(id, "prices", json!({"venue": "hyperliquid", "tickers": ["BTC"]})).await;
        assert_eq!(down["id"], id);
        assert!(down["error"]["message"].as_str().unwrap().contains("galata-mcp cannot be reached"), "{down}");
    }
    assert!(bridge.ask(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"})).await["error"]["message"].as_str().unwrap().contains("cannot be reached"));
    assert_eq!(bridge.ask(json!({"jsonrpc": "2.0", "id": 4, "method": "ping"})).await["result"], json!({}));
    assert!(bridge.child.try_wait().unwrap().is_none(), "the bridge is still running");
}

async fn run(args: &[&str], env: &[(&str, &str)]) -> (bool, String, String) {
    let output = Command::new(BINARY).args(args).env_clear().envs(env.iter().copied()).stdin(Stdio::null()).output().await.unwrap();
    (output.status.success(), String::from_utf8_lossy(&output.stdout).to_string(), String::from_utf8_lossy(&output.stderr).to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bridge_refuses_a_credential_on_its_command_line() {
    let secret = "planted-credential-on-the-command-line";
    for args in [vec!["bridge", "--client", "dictator", "--token", secret], vec!["bridge", "--client", "dictator", &format!("--token={secret}")], vec!["bridge", "--credential", secret, "--client", "dictator"]] {
        let (started, out, err) = run(&args, &[]).await;
        assert!(!started);
        assert!(err.contains("never given on the command line") && err.contains("GALATA_MCP_CLIENT_TOKEN") && err.contains("--token-file"), "{err}");
        assert!(!err.contains(secret) && out.is_empty(), "{err}");
    }
    // With no credential anywhere, it says where one is taken from.
    let (started, _, err) = run(&["bridge", "--client", "dictator"], &[]).await;
    assert!(!started && err.contains("GALATA_MCP_CLIENT_TOKEN") && err.contains("--token-file"), "{err}");
    // It relays to this machine only.
    let (started, _, err) = run(&["bridge", "--client", "dictator", "--url", "https://mcp.example.net/mcp"], &[("GALATA_MCP_CLIENT_TOKEN", secret)]).await;
    assert!(!started && err.contains("not a loopback address"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bridge_takes_its_credential_from_a_file() {
    let service = Service::start(Setup::default()).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("token");
    std::fs::write(&file, format!("{}\n", client_token("notes"))).unwrap();
    let mut child = Command::new(BINARY)
        .args(["bridge", "--client", "notes", "--url", &format!("{}/mcp", service.local()), "--token-file", file.to_str().unwrap()])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(format!("{}\n", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "whoami", "arguments": {}}})).as_bytes()).await.unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let me = text_of(&serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap());
    assert_eq!(me["name"], "notes");
}

/// The service as its own process: what it writes to its log, and that no line of it holds a secret.
#[tokio::test(flavor = "multi_thread")]
async fn the_service_as_a_process_logs_who_called_and_never_a_secret() {
    let (markets, markets_base) = common::start_markets().await;
    let (_voice, voice_base) = common::start_voice().await;
    let spare = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = spare.local_addr().unwrap().port();
    drop(spare);
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("galata-mcp.toml");
    std::fs::write(
        &config,
        format!("listen = \"127.0.0.1:{port}\"\naddress = \"{ADDRESS}\"\nmarkets = \"{markets_base}\"\nvoice = \"{voice_base}\"\n\n[[login]]\nlogin = \"owner@example.com\"\ngrant = \"trade\"\n\n[[client]]\nname = \"dictator\"\ngrant = \"book\"\n"),
    )
    .unwrap();
    let env = [("GALATA_MARKETS_TOKEN_MCP", MARKETS_TOKEN.to_string()), ("GALATA_VOICE_TOKEN", VOICE_TOKEN.to_string()), ("GALATA_MCP_CLIENT_TOKEN_DICTATOR", client_token("dictator"))];
    let mut child = Command::new(BINARY)
        .args(["serve", "--config", config.to_str().unwrap()])
        .env_clear()
        .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    // Until it listens.
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let wire = common::Wire::new(port);
    // A read by a login, a read by the client through the bridge, refusals, an upstream that quotes the token, and an order to its approval.
    assert!(wire.call(As::Login("owner@example.com"), "prices", json!({"venue": "hyperliquid", "tickers": ["BTC"]})).await.ok);
    let mut bridge = Bridge::start(&format!("http://127.0.0.1:{port}/mcp"), "dictator");
    assert_eq!(bridge.call(1, "health", json!({})).await["result"]["isError"], false);
    assert_eq!(bridge.call(2, "watcher_messages", json!({"after": 125})).await["result"]["isError"], false);
    wire.call(As::Login("stranger@example.com"), "whoami", json!({})).await;
    wire.call(As::Bearer("a-credential-that-is-no-clients-0000"), "whoami", json!({})).await;
    wire.call(As::LoginWithBearer("owner@example.com", &client_token("dictator")), "whoami", json!({})).await;
    markets.fail_on("GET", "/v1/risk", 500, json!(format!("failed handling Authorization: Bearer {MARKETS_TOKEN}")));
    assert!(!wire.call(As::Login("owner@example.com"), "risk", json!({})).await.ok);
    let order = json!({"venue": "hyperliquid", "account": "acct", "ticker": "BTC", "side": "buy", "size": "0.01", "type": "limit", "price": "90000"});
    let held = wire.call(As::Login("owner@example.com"), "place_order", order).await;
    let id = held.json["order_id"].as_str().unwrap().to_string();
    let page = wire.request(reqwest::Method::GET, &format!("/confirm/{id}"), As::Login("owner@example.com")).send().await.unwrap().text().await.unwrap();
    let token = common::page_token(&page);
    let pressed = wire
        .request(reqwest::Method::POST, &format!("/confirm/{id}/approve"), As::Login("owner@example.com"))
        .header("Origin", format!("https://{ADDRESS}"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!("token={}", galata_mcp::upstream::seg(&token)))
        .send()
        .await
        .unwrap();
    assert_eq!(pressed.status(), 200);

    child.start_kill().unwrap();
    let output = child.wait_with_output().await.unwrap();
    let (out, log) = (String::from_utf8_lossy(&output.stdout).to_string(), String::from_utf8_lossy(&output.stderr).to_string());
    assert!(out.is_empty(), "the service writes nothing to standard output: {out}");
    // Who called what, by name, and from which tailnet address where Serve stated one; reads included.
    for line in [
        "serving on 127.0.0.1:",
        "owner@example.com (login, from 100.64.0.7) called prices: answered",
        "dictator (local client) called health: answered",
        "dictator (local client) called watcher_messages: answered",
        "refused stranger@example.com at 100.64.0.7: whoami:",
        "refused a local program: whoami:",
        "owner@example.com (login, from 100.64.0.7) called risk: failed",
        "owner@example.com (login, from 100.64.0.7) called place_order: answered",
        &format!("owner@example.com (login, from 100.64.0.7) approved {id} by page (proposed by owner@example.com)"),
    ] {
        assert!(log.contains(line), "the log lacks `{line}`:\n{log}");
    }
    // No argument and no answer is logged, and no secret anywhere the process wrote.
    assert!(!log.contains("90000") && !log.contains("100000"), "{log}");
    let record = std::fs::read_to_string(dir.path().join("var/record.jsonl")).unwrap();
    for secret in [MARKETS_TOKEN.to_string(), VOICE_TOKEN.to_string(), client_token("dictator"), token] {
        assert!(!log.contains(&secret) && !record.contains(&secret) && !page.replace(&secret, "").contains(&secret), "a secret was written: …{}", &secret[secret.len() - 6..]);
    }
    assert!(record.lines().count() >= 6, "{record}");
}

/// A configuration the service refuses is refused by the program, naming the fault, with a failing exit.
#[tokio::test(flavor = "multi_thread")]
async fn the_program_does_not_start_on_a_refused_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("galata-mcp.toml");
    std::fs::write(&config, "listen = \"0.0.0.0:8760\"\naddress = \"mcp.example.ts.net\"\nmarkets = \"http://127.0.0.1:1\"\n\n[[login]]\nlogin = \"owner@example.com\"\ngrant = \"trade\"\n").unwrap();
    let (started, _, err) = run(&["serve", "--config", config.to_str().unwrap()], &[("GALATA_MARKETS_TOKEN_MCP", MARKETS_TOKEN)]).await;
    assert!(!started && err.contains("0.0.0.0:8760") && err.contains("not loopback"), "{err}");
    std::fs::write(&config, "listen = \"127.0.0.1:8760\"\naddress = \"mcp.example.ts.net\"\nmarkets = \"http://127.0.0.1:1\"\n\n[[login]]\nlogin = \"owner@example.com\"\ngrant = \"trade\"\n").unwrap();
    let (started, _, err) = run(&["serve", "--config", config.to_str().unwrap()], &[]).await;
    assert!(!started && err.contains("GALATA_MARKETS_TOKEN_MCP"), "{err}");
    let (started, _, err) = run(&[], &[]).await;
    assert!(!started && err.contains("usage:"), "{err}");
}

/// What a launcher asks the vault for: the names a configuration needs, and no value.
#[tokio::test(flavor = "multi_thread")]
async fn the_program_names_the_secrets_a_configuration_needs() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("galata-mcp.toml");
    let base = "listen = \"127.0.0.1:8760\"\naddress = \"mcp.example.ts.net\"\nmarkets = \"http://127.0.0.1:1\"\n";
    let callers = "\n[[login]]\nlogin = \"owner@example.com\"\ngrant = \"trade\"\n";
    std::fs::write(&config, format!("{base}{callers}")).unwrap();
    let (ok, out, _) = run(&["secrets", "--config", config.to_str().unwrap()], &[]).await;
    assert!(ok);
    assert_eq!(out, "GALATA_MARKETS_TOKEN_MCP\n");
    std::fs::write(&config, format!("{base}voice = \"http://127.0.0.1:2\"\n{callers}\n[[client]]\nname = \"side-car\"\ngrant = \"book\"\n")).unwrap();
    let (ok, out, _) = run(&["secrets", "--config", config.to_str().unwrap()], &[]).await;
    assert!(ok);
    assert_eq!(out, "GALATA_MARKETS_TOKEN_MCP\nGALATA_VOICE_TOKEN\nGALATA_MCP_CLIENT_TOKEN_SIDE_CAR\n");
    // A configuration the service refuses names its fault here too, and names no secret.
    std::fs::write(&config, base).unwrap();
    let (ok, out, err) = run(&["secrets", "--config", config.to_str().unwrap()], &[]).await;
    assert!(!ok && out.is_empty() && err.contains("no caller is listed"), "{err}");
}

