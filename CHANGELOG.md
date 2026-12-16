# Changelog

## Unreleased

### Added

- A strategy's PnL start (`add-strategy-pnl-start`): `pnl_start` and
  `pnl_start_clear` (grant `paper`) set or clear where galata-markets counts
  a strategy's PnL from, at once with no approval. A start takes `at` (left
  out, now) and the prices then by ticker (`marks`; left out, galata-markets'
  own). Nothing trades. Each is a line of the record under its caller. Needs
  a galata-markets that grants `mcp` a PnL start (galata-datawatch, same
  change).
- Algo switches (`add-mcp-algo-switches`): `algos` (grant `book`) reads every
  algo's record; `algo_pause`, `algo_resume` and `algo_disable` (grant
  `paper`) stop one at once, with no approval. Only an algo on a paper account
  is resumed; a real-account one is refused before anything is sent. No tool
  enables an algo. A disable's answer lists the positions it left open
  (`left_open`). Each switch is a line of the record under its caller, since
  galata-markets records it as made by `mcp`. Needs a galata-markets that lets
  `mcp` stop algos (galata-datawatch, same change).
- The log names the device: each call, approval, decline and refusal that
  came through Tailscale Serve states the tailnet address Serve says it came
  from. A caller refused through Serve is recorded as `<login> at <address>`.
- `galata-mcp secrets --config <file>`: the names of the secrets a
  configuration needs, and never a value. `scripts/run-mcp.sh` starts the
  service with those from galata-vault through the service's own read token,
  and `scripts/install-service.sh` installs it as a launchd job.
- `galata-mcp serve`: an MCP server (revision 2026-07-28, each request standing
  alone) over galata-markets and the voice feed, on loopback, reached through
  Tailscale Serve.
- Admission by allow-list: a tailnet login as Tailscale Serve states it, or a
  local client by its own credential on a request that did not come through
  Serve. Four grants, `markets` < `book` < `paper` < `trade`; the tool list is
  the caller's grant's, and fixed. A caller that is not admitted is told why
  in a form every client shows: one tool, `whoami`, that states the refusal.
- Read tools: `whoami`, `health`, `prices`, `candles`, `instruments`,
  `signals`, `accounts`, `account_state`, `fills`, `strategies`, `risk`,
  `watcher_messages`. Answers are galata-markets' figures unchanged, bounded
  in rows and size, and say when they were cut.
- Paper orders: `paper_place_order`, `paper_amend_order`,
  `paper_cancel_order`, sent at once.
- Real orders: `place_order` and `amend_order` hold the order until a tailnet
  login holding `trade` approves it by form or on the confirm page
  (`/confirm/<id>`); `cancel_order`, `cancel_all_orders`, `open_orders`,
  `order`. An approval sends one order once, and lapses.
- `galata-mcp bridge --client <name>`: a stdio bridge for a local client that
  speaks an older revision, under that client's own name and grant.
- The record (`record.jsonl`): every refusal, every paper order and every
  step of a real order, with who approved and how.
