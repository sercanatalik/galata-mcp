# galata-mcp

An MCP server over galata-markets. An assistant reads markets, the book, risk,
signals and the watcher's messages through it, and proposes orders.

**A real order is never sent by a tool call.** It is held until a person
holding the `trade` grant approves the exact order: in the calling session by
a form, or on a confirm page the service serves. Nothing a model writes, and
nothing a model reads, counts as an approval.

```
Claude Code (any tailnet device)          a local program (Dictator)
        | https, MCP 2026-07-28                  | stdio, the revision it speaks
tailscale serve                           galata-mcp bridge --client <name>
        | + the caller's tailnet login          | + the client's own credential
        +-------------------+--------------------+
                            v
                 galata-mcp serve  (loopback only)
                   |                         |
            galata-markets              the voice service
     (prices, book, risk, orders)    (the watcher's messages)
```

- **Who may call** is an allow-list: tailnet logins, named by Tailscale Serve,
  and local clients, each with its own credential. Each holds one grant:
  `markets`, `book`, `paper` or `trade`, each including those before it. A
  caller is listed only the tools its grant covers.
- **The service holds the galata secrets**; a caller holds none. No answer,
  refusal, log line or record line contains one.
- **galata-mcp adds no trading rule of its own.** What an order may be is
  galata-markets' and galata-exec's to decide; their refusals are passed on as
  given, and nothing is changed and tried again.

## Run

```sh
cargo build --release
GALATA_MARKETS_TOKEN_MCP=… GALATA_VOICE_TOKEN=… GALATA_MCP_CLIENT_TOKEN_DICTATOR=… \
  target/release/galata-mcp serve --config galata-mcp.toml
```

Start from `galata-mcp.example.toml`. The service refuses to start on a
configuration it does not trust, naming the fault: a listen address that is
not loopback, an empty allow-list, a secret in the file, a missing secret.

Then forward a Tailscale Serve port to it, and add the Serve address to Claude
Code (`docs/dictator.md` has both, and the bridge for Dictator).

To keep it running on a Mac with its secrets from galata-vault:
`scripts/install-service.sh` (`docs/configuration.md`, "Running it as a
service").

## Documents

| | |
|---|---|
| [docs/configuration.md](docs/configuration.md) | every key, the secrets, who may call, how to read the record |
| [docs/tools.md](docs/tools.md) | every tool: its inputs, its cap, its grant |
| [docs/orders.md](docs/orders.md) | real orders: what the approver sees, the form and the page, lapse, cancels |
| [docs/dictator.md](docs/dictator.md) | adding galata-mcp to Claude Code and to Dictator |

## Check

```sh
scripts/check-all.sh    # the name guard, build, clippy with no warning, tests
```

Tests start the real service on loopback against a stub of galata-markets and
of the voice feed, and call it as a tailnet login or a local client would.
Every name in this repository is a placeholder (`acct`, `example-paper`,
`owner@example.com`, `mcp.example.ts.net`); `scripts/check-names.sh` refuses a
real one. The real names are not in the repository either: the guard reads them
from the untracked `var/names.local` (a pattern, a tab, what it is, per line),
and without one checks a fixture name nobody uses.
