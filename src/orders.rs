//! An order's terms, and the order held until a person approves it.
//!
//! **Nothing here sends.** A real order is checked, given its id and held in
//! memory; `App::approve` is the only thing that sends one, and only on an
//! act the calling assistant cannot perform.

use rust_decimal::{Decimal, RoundingStrategy};
use serde_json::{Map, Value, json};

/// A field of a tool call as text, refused where it is not text.
pub fn text(args: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if !text.trim().is_empty() => Ok(Some(text.trim().to_string())),
        Some(Value::String(_)) => Err(format!("`{key}` is empty")),
        Some(_) => Err(format!("`{key}` must be text")),
    }
}

pub fn need(args: &Map<String, Value>, key: &str) -> Result<String, String> {
    text(args, key)?.ok_or_else(|| format!("`{key}` is missing"))
}

/// An amount, as the decimal text it was sent as. A JSON number is refused:
/// a number has already lost the digits its sender meant.
pub fn amount(args: &Map<String, Value>, key: &str) -> Result<Option<(String, Decimal)>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(_)) => Err(format!("`{key}` must be decimal text, such as \"0.05\", not a number")),
        Some(Value::String(text)) => {
            let text = text.trim();
            let plain = !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == '.') && text.matches('.').count() <= 1;
            let n: Decimal = text.parse().map_err(|_| format!("`{key}` is not an amount: `{text}`"))?;
            if !plain || n <= Decimal::ZERO {
                return Err(format!("`{key}` must be an amount above zero in plain decimal text: `{text}`"));
            }
            Ok(Some((text.to_string(), n)))
        }
        Some(_) => Err(format!("`{key}` must be decimal text")),
    }
}

/// A moment in microseconds since 1970, or a marker: a whole number, sent as one or as text.
pub fn micros(args: &Map<String, Value>, key: &str) -> Result<Option<u64>, String> {
    let whole = || format!("`{key}` is a whole number of microseconds since 1970");
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n.as_u64().map(Some).ok_or_else(whole),
        Some(Value::String(text)) => text.trim().parse::<u64>().map(Some).map_err(|_| whole()),
        Some(_) => Err(whole()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Side::Buy => "buy",
            Side::Sell => "sell",
        }
    }
}

/// An order as it was asked for, before any price is fixed for a market order.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub venue: String,
    pub account: String,
    pub ticker: String,
    pub dex: Option<String>,
    pub side: Side,
    pub size: (String, Decimal),
    pub market: bool,
    /// A limit order's price.
    pub price: Option<(String, Decimal)>,
    pub time_in_force: String,
    pub reduce_only: bool,
    pub strategy: Option<String>,
    /// A market order's own distance from the mid, in percent.
    pub market_pct: Option<Decimal>,
}

/// Read an order's terms. Every refusal names the field.
pub fn asked(args: &Map<String, Value>) -> Result<Asked, String> {
    for field in ["execution_mode", "managed", "permission", "trail", "trailing_stop", "oco", "bracket", "schedule", "guarantee"] {
        if args.contains_key(field) {
            return Err(format!("`{field}` is unsupported here"));
        }
    }
    for trigger in ["trigger_price", "take_profit", "stop_loss", "tp", "sl", "trigger"] {
        if args.contains_key(trigger) {
            return Err(format!("`{trigger}`: take-profit and stop-loss orders are unsupported here"));
        }
    }
    let side = match need(args, "side")?.as_str() {
        "buy" => Side::Buy,
        "sell" => Side::Sell,
        other => return Err(format!("`side` is `buy` or `sell`, not `{other}`")),
    };
    let market = match need(args, "type")?.as_str() {
        "limit" => false,
        "market" => true,
        other => return Err(format!("`type` is `limit` or `market`; `{other}` is unsupported")),
    };
    let size = amount(args, "size")?.ok_or("`size` is missing")?;
    let price = amount(args, "price")?;
    let time_in_force = text(args, "time_in_force")?;
    if market {
        if price.is_some() {
            return Err("`price`: a market order takes none; state `market_pct` for how far from the mid it accepts".to_string());
        }
        if time_in_force.as_deref().is_some_and(|t| t != "ioc") {
            return Err("`time_in_force`: a market order fills at once or not at all".to_string());
        }
    } else if price.is_none() {
        return Err("`price` is missing: a limit order states its price".to_string());
    }
    let time_in_force = match (market, time_in_force.as_deref()) {
        (true, _) => "ioc",
        (false, None | Some("gtc")) => "gtc",
        (false, Some("ioc")) => "ioc",
        (false, Some("alo")) => "alo",
        (false, Some(other)) => return Err(format!("`time_in_force` is `gtc`, `ioc` or `alo`, not `{other}`")),
    };
    let reduce_only = match args.get("reduce_only") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("`reduce_only` is true or false".to_string()),
    };
    let market_pct = match amount(args, "market_pct")? {
        Some(_) if !market => return Err("`market_pct` is a market order's alone".to_string()),
        Some((_, pct)) => Some(pct),
        None => None,
    };
    Ok(Asked {
        venue: need(args, "venue")?,
        account: need(args, "account")?,
        ticker: need(args, "ticker")?,
        dex: text(args, "dex")?,
        side,
        size,
        market,
        price,
        time_in_force: time_in_force.to_string(),
        reduce_only,
        strategy: text(args, "strategy")?,
        market_pct,
    })
}

/// Round to `figures` significant figures, toward the mid: down for a buy's
/// worst price, up for a sell's, so the price sent is never further from the
/// mid than was stated.
pub fn significant(n: Decimal, figures: u32, up: bool) -> Decimal {
    if n.is_zero() {
        return n;
    }
    // The position of the leading digit: 1 for 1..10, 6 for 100000..1000000, 0 for 0.1..1.
    let mut magnitude: i32 = 0;
    let mut probe = n.abs();
    let ten = Decimal::TEN;
    while probe >= ten {
        probe /= ten;
        magnitude += 1;
    }
    while probe < Decimal::ONE {
        probe *= ten;
        magnitude -= 1;
    }
    let decimals = figures as i32 - 1 - magnitude;
    let strategy = if up { RoundingStrategy::AwayFromZero } else { RoundingStrategy::ToZero };
    if decimals >= 0 {
        n.round_dp_with_strategy(decimals as u32, strategy).normalize()
    } else {
        let scale = Decimal::from(10i64.pow((-decimals) as u32));
        ((n / scale).round_dp_with_strategy(0, strategy) * scale).normalize()
    }
}

/// A market order's worst price: the mid moved `pct` percent against the
/// order, to five significant figures.
pub fn worst_price(mid: Decimal, pct: Decimal, side: Side) -> Decimal {
    let step = mid * pct / Decimal::ONE_HUNDRED;
    match side {
        Side::Buy => significant(mid + step, 5, false),
        Side::Sell => significant(mid - step, 5, true),
    }
}

/// An order with every term fixed: what the approver is shown, and what is sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Terms {
    pub venue: String,
    pub account: String,
    pub ticker: String,
    pub dex: Option<String>,
    pub side: Side,
    pub size: String,
    pub market: bool,
    /// The limit price, or a market order's worst price.
    pub price: String,
    pub time_in_force: String,
    pub reduce_only: bool,
    pub strategy: Option<String>,
}

impl Terms {
    /// The order as galata-markets takes a client order.
    pub fn exec_body(&self, id: &str) -> Value {
        let mut body = json!({
            "client_order_id": id, "ticker": self.ticker, "side": self.side.name(), "size": self.size,
            "price": self.price, "time_in_force": self.time_in_force, "reduce_only": self.reduce_only,
        });
        if let Some(dex) = &self.dex {
            body["dex"] = json!(dex);
        }
        if let Some(strategy) = &self.strategy {
            body["strategy"] = json!(strategy);
        }
        body
    }

    pub fn as_json(&self) -> Value {
        json!({
            "venue": self.venue, "account": self.account, "ticker": self.ticker, "dex": self.dex, "side": self.side.name(),
            "size": self.size, "type": if self.market { "market" } else { "limit" }, "price": self.price,
            "time_in_force": self.time_in_force, "reduce_only": self.reduce_only, "strategy": self.strategy,
        })
    }
}

/// What is held for approval.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Place(Terms),
    Amend { venue: String, account: String, price: Option<String>, size: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Via {
    Form,
    Page,
}

/// An order awaiting approval. It lives in memory only: a restart drops it unsent.
#[derive(Clone, Debug)]
pub struct Pending {
    /// What the approval is asked under: the order's id for a new order, an id of its own for an amendment.
    pub approval_id: String,
    /// The order's id at galata-markets.
    pub order_id: String,
    pub action: Action,
    pub proposed_by: String,
    pub lapses_ms: u64,
    pub via: Via,
    /// What the approver is shown, label and value, in order.
    pub shown: Vec<(String, String)>,
    /// The caller and the call this was proposed by, for a form's answer to be checked against.
    pub bound_to: String,
}

impl Pending {
    /// The order as one text, for a form's message.
    pub fn text(&self, seconds_left: u64) -> String {
        let mut lines = vec!["REAL ORDER: approve only if every line is what you mean.".to_string()];
        lines.extend(self.shown.iter().map(|(label, value)| format!("{label}: {value}")));
        lines.push(format!("Lapses in: {seconds_left} s"));
        lines.join("\n")
    }
}

/// The position after an order fills whole.
pub fn after(before: Decimal, size: Decimal, side: Side) -> Decimal {
    match side {
        Side::Buy => before + size,
        Side::Sell => before - size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    #[test]
    fn a_market_buy_at_one_percent_of_100000_is_101000() {
        assert_eq!(worst_price(d("100000"), d("1"), Side::Buy), d("101000"));
        assert_eq!(worst_price(d("100000"), d("1"), Side::Sell), d("99000"));
    }

    #[test]
    fn a_worst_price_is_five_figures_and_never_further_than_stated() {
        // 1.23456 + 1% = 1.2469056: a buy rounds down, a sell up.
        assert_eq!(worst_price(d("1.23456"), d("1"), Side::Buy), d("1.2469"));
        assert_eq!(worst_price(d("1.23456"), d("1"), Side::Sell), d("1.2223"));
        assert_eq!(worst_price(d("0.00012345"), d("2"), Side::Buy), d("0.00012591"));
        assert_eq!(worst_price(d("123456.7"), d("0.5"), Side::Buy), d("124070"));
    }

    #[test]
    fn a_size_sent_as_a_number_is_refused_naming_the_field() {
        let args = json!({"size": 0.05});
        let refusal = amount(args.as_object().unwrap(), "size").unwrap_err();
        assert!(refusal.contains("`size`") && refusal.contains("not a number"), "{refusal}");
    }

    #[test]
    fn a_limit_order_with_no_price_is_refused_naming_the_price() {
        let args = json!({"venue": "v", "account": "acct", "ticker": "BTC", "side": "buy", "size": "1", "type": "limit"});
        let refusal = asked(args.as_object().unwrap()).unwrap_err();
        assert!(refusal.contains("`price`"), "{refusal}");
    }

    #[test]
    fn guarantees_cannot_be_silently_ignored() {
        for key in ["managed", "trail", "permission", "oco", "execution_mode"] {
            let mut args = json!({"venue":"v","account":"acct","ticker":"BTC","side":"buy","size":"1","price":"10","type":"limit"});
            args[key] = json!(true);
            assert!(asked(args.as_object().unwrap()).unwrap_err().contains("unsupported"));
        }
    }

    #[test]
    fn a_trigger_order_is_refused_as_unsupported() {
        let args = json!({"venue": "v", "account": "acct", "ticker": "BTC", "side": "sell", "size": "1", "type": "limit", "price": "9", "stop_loss": "8"});
        assert!(asked(args.as_object().unwrap()).unwrap_err().contains("unsupported"));
        let args = json!({"venue": "v", "account": "acct", "ticker": "BTC", "side": "sell", "size": "1", "type": "stop"});
        assert!(asked(args.as_object().unwrap()).unwrap_err().contains("unsupported"));
    }

    #[test]
    fn a_negative_or_exponent_amount_is_refused() {
        for bad in ["-1", "1e3", "0", "", "1.2.3"] {
            let args = json!({"size": bad});
            assert!(amount(args.as_object().unwrap(), "size").is_err(), "{bad}");
        }
    }
}
