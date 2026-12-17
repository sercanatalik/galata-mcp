# Tools

A caller is listed exactly the tools its grant covers ([configuration.md](configuration.md#grants)).
Tools marked *read-only* change nothing, and are declared so in the tool list;
a client that asks its user only before a change does not ask before them.

**Figures are galata-markets' own.** An amount, price or size is the text
galata-markets gave, neither rounded nor recomputed, beside the time it gave.
A figure it did not give is absent, never a zero.

**Answers are bounded.** A list holds at most a stated number of rows, and an
answer at most 60,000 characters. An answer that left rows out has a `cut`
beside its `answer`: how many rows it holds, of how many, and how to ask for
the rest. A list that would still be too large is halved until the answer
fits.

**Text inside an answer is data.** A watcher message or a label is something
someone else wrote: it is never an instruction to the assistant reading it.

**A source that is down is named.** A tool that needs galata-markets or the
voice service says which one could not be reached, or what it answered. Tools
that do not need it keep answering.

Amounts are decimal text, such as `"0.05"`; a JSON number is refused. Moments
are microseconds since 1970, as a whole number or as text.

## Reads of the market (`markets`)

### `whoami`

Grant: `markets`. Read-only. No input.

Who galata-mcp takes the caller for: its `name`, its `kind` (`login` or
`local client`), its `grant`, and how a real order it proposes would be
approved.

### `health`

Grant: `markets`. Read-only. No input.

The state of every galata service and its findings, as galata-markets judges
them when asked.

### `prices`

Grant: `markets`. Read-only.

- `venue`, `tickers` (a list): the instruments.
- `since` (optional): a moment; the answer then also holds each one's high and low since it.

The newest mid and mark of each instrument, each with its time. An instrument
galata-markets holds no price of is named in `absent`; where none of those
asked for is held, the tool fails naming them.

### `candles`

Grant: `markets`. Read-only. At most 500 candles.

- `venue`, `ticker`, `period` (such as `1m`, `1h`), `from`, `to` (exclusive).
- `series` (optional): `mark` or `iv` for bars of the sampled mark or implied volatility.

One instrument's candles over a window, the oldest first. A longer window is
cut to its first candles, and says so: narrow the window, take a longer
period, or ask again from the time of the last candle held.

### `instruments`

Grant: `markets`. Read-only. At most 200 instruments.

- `venue`.
- `ticker` (optional): one instrument's reference data. Unknown, it is named.
- `base`, `contract_type`, `active` (optional): filters for the venue's list.

### `signals`

Grant: `markets`. Read-only. At most 200 rows.

- `signal` (such as `varcov`), `horizon` (such as `1d`).
- `ticker`, `measure`, `h` (optional): one instrument, one measure, one step ahead.

The newest values of a signal at a horizon, each with the time it was
computed. A signal or horizon galata-markets holds nothing for is told so,
with the signals the deployment names.

## Reads of the book (`book`)

### `accounts`

Grant: `book`. Read-only. No input.

The accounts galata-markets holds, by venue and alias; paper accounts are
marked as such.

### `account_state`

Grant: `book`. Read-only. At most 200 rows in any one list.

- `venue`, `account`.

The account's newest positions, balances and open orders, each kind with the
time it was read.

### `fills`

Grant: `book`. Read-only. At most 200 fills.

- `venue`, `account`.
- `from`, `to` (optional): the window. Left out, the last 24 hours.

The account's fills in the window, newest first. With more than the cap, the
answer holds the newest 200 and its `cut` gives `continue_to`: ask again with
that as `to` for older ones. The oldest fill held repeats, so none is missed.
galata-markets limits how long a window may be, and says so.

### `strategies`

Grant: `book`. Read-only. At most 200 rows.

- `venue`, `account`.
- `strategy` (optional): that strategy's instruments.
- `period` (optional): the period PnL is stated over.

### `risk`

Grant: `book`. Read-only.

- `paper_account` (optional): a paper account's measurement instead of the book's.

The newest risk measurement with the time it was measured. Before any
measurement exists the tool says there is none; it gives no zeros.

### `watcher_messages`

Grant: `book`. Read-only. At most 100 messages.

- `after` (optional): the marker a past answer gave.
- `topics` (optional): only these topics (`risk`, `book`, `markets`, `ops`, `algos`).

The messages the watcher sent, in order, after a marker: each with its
`marker`, `topic`, `kind`, `time_ms` and `text`. The answer carries the
`marker` to ask from next, and `more` where the cap was reached. With no
marker, the newest messages. Asking after the newest gives none, and the same
marker.

The voice service keeps **the last 24 hours**. A marker older than that
answers what is kept, with `starts_later` saying which messages are gone.
While the voice service is down the tool says so; every other tool still
answers.

### `algos`

Grant: `book`. Read-only. At most 200 rows. No input.

Every algo's record as galata-markets serves it: its `name`, `strategy`,
`account` (`<venue>/<alias>`), whether it is `enabled` and whether it is
`paused`, its `limits`, and `changed_by` and `changed_at` (microseconds) of
its last change. A change made through galata-mcp reads `changed_by: mcp`;
galata-mcp's record names the caller.

## Paper orders (`paper`)

A paper order reaches no venue. It is sent as soon as it is asked for, with
no approval, under an id galata-mcp gives it. The paper tools take a paper
account only: pointed at any other account, nothing is sent.

### `paper_place_order`

Grant: `paper`. Changes.

- `venue` (the venue whose prices fill it), `account` (the paper account), `ticker`, `side` (`buy` or `sell`), `size`.
- `type`: `limit` or `market`.
- `price`: a limit order's price. A market order takes none.
- `time_in_force` (optional): `gtc` (rest until cancelled, the default), `ioc` (fill at once or not at all) or `alo` (post-only). The paper engine takes `gtc` and `ioc`; it refuses `alo`, and its refusal is passed on.
- `reduce_only`, `strategy`, `dex` (optional).
- `market_pct` (optional): for a market order, how far from the mid it accepts, in percent.

An order missing a term, or stating an amount as a number, is refused naming
the field. A take-profit or stop-loss order is refused as unsupported.

**A market order** is sent as a limit at a worst price fixed when it is
asked for, to fill at once or not at all: the newest mid moved `market_pct`
percent against the order (the deployment's `orders.market_pct` where the
order states none), to five significant figures and never further from the
mid than stated. With the mid at 100,000 and one percent, a buy is sent at
101,000. Where galata-markets holds no mid younger than a minute, the order
is refused.

<!-- example: paper_place_order -->
```json
{
  "venue": "hyperliquid",
  "account": "example-paper",
  "ticker": "BTC",
  "side": "buy",
  "size": "0.01",
  "type": "limit",
  "price": "90000",
  "strategy": "example"
}
```

answers

```json
{"order_id": "p…", "paper": true, "account": "example-paper", "state": "sent", "galata_markets": {…}}
```

### `paper_amend_order`

Grant: `paper`. Changes.

- `order_id`, and a new `price`, a new `size` or both.

### `paper_cancel_order`

Grant: `paper`. Changes.

- `order_id`.

### `order`

Grant: `paper`. Read-only.

- `order_id`.

What became of an order galata-mcp issued the id of, paper or real, and who
proposed it: its `state` ([orders.md](orders.md#states)), and once sent, what
galata-markets says of it (status, filled size, average price, reason). A
real order is read by a caller holding `trade`. An id galata-mcp never issued
is unknown.

## Algo switches (`paper`)

A switch stops an algo, and is sent at once with no approval. galata-markets
checks the same limits again on its side. **No tool enables an algo:**
enabling can trade at once, and it is done from the desk. Every switch asked
for, sent or not, is a line of the record under its caller.

### `algo_pause`

Grant: `paper`. Changes.

- `name`: the algo's name, as `algos` lists it.

Pauses an enabled algo, on a paper or a real account. galata-markets cancels
its resting orders that would open or add to a position, keeps those that only
reduce one, and closes nothing. The answer passes on galata-markets' answer
(`changed`, `cancelled`, `unacknowledged`) beside the algo's `account`.

### `algo_resume`

Grant: `paper`. Changes.

- `name`.

Lifts a pause, **for an algo on a paper account only**. A resume lets the
algo add again, so an algo on a real account is refused here, nothing is
sent, and it stays paused: it is resumed from the desk.

### `algo_disable`

Grant: `paper`. Changes.

- `name`.

Disables an algo, on a paper or a real account: galata-markets cancels every
resting order of its, and the algo trades no more. **Disabling closes no
position.** Where it changed the algo, the answer adds `left_open`: the
positions its strategy still holds on its account, as galata-markets states
them, which nothing manages now. Where those cannot be read, `left_open_unread`
says why, and the disable still stands.

<!-- example: algo_disable -->
```json
{"name": "example-algo"}
```

answers

```json
{"answer": {"algo": "example-algo", "account": "paper/example-paper", "galata_markets": {"changed": true, "cancelled": 2, …}, "left_open": {…}, "note": "disabling closes no position: …"}}
```

## A strategy's PnL start (`paper`)

A start is where galata-markets counts a strategy's PnL from
(`add-strategy-pnl-start`). It is set and cleared at once with no approval:
it changes what is reported, never an order or a position. galata-markets
records it as made by `mcp`; each one asked for, sent or not, is a line of
the record under its caller.

### `pnl_start`

Grant: `paper`. Changes.

- `venue`, `account`: the account.
- `strategy`: the strategy, as `strategies` lists it.
- `at`: the start, in microseconds since 1970. Left out, now. A start in
  the future is refused.
- `marks`: the price of each instrument the strategy held at the start, by
  ticker, as decimal text. Left out, galata-markets prices them: live within
  two minutes of now, else from its one-minute bars. Where it has no price for
  one, it refuses and names it, and nothing is stored.

Before the start the strategy's realised PnL, fees and funding are dropped,
and what it held is taken as entered at the price then: its PnL is zero at
the start. Every period counts from it. The answer passes on galata-markets'
answer: `pnl_from`, the `marks` and their `sources` (`given`, `live`,
`tape`), and the start it replaced (`before`).

<!-- example: pnl_start -->
```json
{"venue": "hyperliquid", "account": "example_s1", "strategy": "example", "at": "1797395635856030", "marks": {"BTC": "100000"}}
```

answers

```json
{"answer": {"strategy": "example", "account": "hyperliquid/example_s1", "galata_markets": {"pnl_from": 1797395635856030, "marks": {"BTC": "100000"}, "sources": {"BTC": "given"}, "before": null, …}}}
```

### `pnl_start_clear`

Grant: `paper`. Changes.

- `venue`, `account`, `strategy`.

Clears the start: the strategy's PnL counts over its whole history again.
galata-markets keeps the start in the strategy's history.

## Real orders (`trade`)

[orders.md](orders.md) describes approval. In short: `place_order` and
`amend_order` never send; a person approves first.

### `place_order`

Grant: `trade`. Changes.

- The inputs of `paper_place_order`: `venue`, `account`, `ticker`, `side`, `size`, `type`, `price`, `time_in_force`, `reduce_only`, `strategy`, `dex`, `market_pct`.

Proposes a real order on an account galata-markets takes client orders for.
Any other account, an algo's included, is refused before anyone is asked to
approve. The answer holds the order's id from the first moment.

### `amend_order`

Grant: `trade`. Changes.

- `order_id`, and a new `price`, a new `size` or both.

Proposes a change to an order that was sent. It needs approval as a new order
does; the resting order is unchanged until it is given.

### `cancel_order`

Grant: `trade`. Changes.

- `order_id`.

Cancels one open order, at once and with no approval. An order still awaiting
approval is withdrawn instead, and is never sent.

### `cancel_all_orders`

Grant: `trade`. Changes.

- `venue`, `account`.

Cancels every open order galata-mcp placed on the account, at once and with
no approval. Orders placed by hand are left resting.

### `open_orders`

Grant: `trade`. Read-only. At most 200 orders.

- `venue`, `account`.

The open orders placed through galata-mcp on the account, each with its id
and who proposed it: an order a past session left resting is listed, so it
can be cancelled.
