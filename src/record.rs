//! The record of what callers did: one JSON line each, appended, never rewritten.
//!
//! It holds every refused call, every paper order and every step of a real
//! order. It is also how an order's proposer is known after a restart: the
//! lines are read back at start and folded into the orders they describe.
//! Reads that were answered leave no line.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What galata-mcp itself knows of an order, before and beside what
/// galata-markets says of it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Order {
    pub id: String,
    /// `paper` or `real`.
    pub kind: String,
    pub venue: String,
    pub account: String,
    pub proposed_by: String,
    pub proposed_ms: u64,
    /// The order as it was proposed.
    pub terms: Value,
    /// `awaiting_approval`, `declined`, `lapsed`, `not_placed`, `rejected` or `sent`.
    pub state: String,
    pub approved_by: Option<String>,
    /// `form` or `page`.
    pub approved_how: Option<String>,
    /// Why it is in its state, where there is a reason.
    pub reason: Option<String>,
}

/// Every state an order reads as (`docs/orders.md` describes each).
pub const STATES: [&str; 6] = ["awaiting_approval", "declined", "lapsed", "not_placed", "rejected", "sent"];

/// Every event a line of the record states (`docs/configuration.md` describes each).
pub const EVENTS: [&str; 24] = [
    "refused",
    "paper_order",
    "paper_amend",
    "paper_cancel",
    "proposed",
    "approved",
    "declined",
    "lapsed",
    "sent",
    "not_placed",
    "rejected",
    "cancel",
    "cancel_all",
    "amend_proposed",
    "amend_approved",
    "amend_declined",
    "amend_lapsed",
    "amend_sent",
    "amend_refused",
    "algo_pause",
    "algo_resume",
    "algo_disable",
    "pnl_start",
    "pnl_start_clear",
];

pub struct Record {
    path: PathBuf,
    file: Mutex<File>,
    orders: Mutex<BTreeMap<String, Order>>,
}

fn fold(orders: &mut BTreeMap<String, Order>, line: &Value) {
    let Some(id) = line["id"].as_str() else { return };
    match line["event"].as_str().unwrap_or("") {
        "proposed" | "paper_order" => {
            if let Ok(order) = serde_json::from_value::<Order>(line["order"].clone()) {
                orders.insert(id.to_string(), order);
            }
        }
        event @ ("approved" | "declined" | "lapsed" | "sent" | "not_placed" | "rejected") => {
            if let Some(order) = orders.get_mut(id) {
                if event == "approved" {
                    order.approved_by = line["by"].as_str().map(str::to_string);
                    order.approved_how = line["how"].as_str().map(str::to_string);
                } else {
                    order.state = event.to_string();
                    order.reason = line["reason"].as_str().map(str::to_string);
                }
            }
        }
        _ => {}
    }
}

impl Record {
    /// Open the record under `data`, reading back what it already holds.
    /// An order still awaiting approval was held in memory by a process that
    /// is gone: it lapses here, and is never sent.
    pub fn open(data: &Path, now_ms: u64) -> Result<Record, String> {
        std::fs::create_dir_all(data).map_err(|e| format!("the data directory `{}` cannot be made: {e}", data.display()))?;
        let path = data.join("record.jsonl");
        let mut orders = BTreeMap::new();
        if let Ok(file) = File::open(&path) {
            for line in BufReader::new(file).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    fold(&mut orders, &value);
                }
            }
        }
        let file = OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("the record `{}` cannot be opened: {e}", path.display()))?;
        let record = Record { path, file: Mutex::new(file), orders: Mutex::new(orders) };
        let waiting: Vec<String> =
            record.orders.lock().expect("lock").values().filter(|o| o.state == "awaiting_approval").map(|o| o.id.clone()).collect();
        for id in waiting {
            record.step(now_ms, "galata-mcp", "lapsed", &id, json!({"reason": "galata-mcp restarted before it was approved; it is no longer held"}));
        }
        Ok(record)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn append(&self, line: &Value) {
        let mut file = self.file.lock().expect("lock");
        // One write per line, so two writers never interleave within one.
        let _ = file.write_all(format!("{line}\n").as_bytes());
        let _ = file.flush();
    }

    /// A refused call: who, and why.
    pub fn refused(&self, at_ms: u64, caller: &str, what: &str, reason: &str) {
        self.append(&json!({"at_ms": at_ms, "caller": caller, "event": "refused", "what": what, "reason": reason}));
    }

    /// An order as it is first known: a paper order sent, or a real order proposed.
    pub fn begin(&self, at_ms: u64, order: Order) {
        let event = if order.kind == "paper" { "paper_order" } else { "proposed" };
        let line = json!({"at_ms": at_ms, "caller": order.proposed_by, "event": event, "id": order.id, "order": order});
        fold(&mut self.orders.lock().expect("lock"), &line);
        self.append(&line);
    }

    /// A later step of an order. `more` adds fields: `by`, `how`, `reason`, `answer`.
    pub fn step(&self, at_ms: u64, caller: &str, event: &str, id: &str, more: Value) {
        debug_assert!(EVENTS.contains(&event), "`{event}` is not a documented event");
        let mut line = json!({"at_ms": at_ms, "caller": caller, "event": event, "id": id});
        if let (Some(line), Some(more)) = (line.as_object_mut(), more.as_object()) {
            for (key, value) in more {
                line.insert(key.clone(), value.clone());
            }
        }
        fold(&mut self.orders.lock().expect("lock"), &line);
        self.append(&line);
    }

    pub fn order(&self, id: &str) -> Option<Order> {
        self.orders.lock().expect("lock").get(id).cloned()
    }

    /// Who proposed each order of an account, by id.
    pub fn proposers(&self, venue: &str, account: &str) -> BTreeMap<String, String> {
        self.orders
            .lock()
            .expect("lock")
            .values()
            .filter(|o| o.venue == venue && o.account == account)
            .map(|o| (o.id.clone(), o.proposed_by.clone()))
            .collect()
    }
}
