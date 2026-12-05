# Configuration

`galata-mcp serve --config <file>` reads one TOML file and its environment,
and refuses to start on anything it does not trust, naming the fault.

**No secret is in the file.** A key whose name says it holds one (`token`,
`secret`, `credential`, `password`, `api_key`, `bearer`) stops the start,
naming the key. Secrets come from the environment, where `gv run` puts them.

## Keys

| Key | | |
|---|---|---|
| `listen` | required | The address and port the service listens on. Loopback only: anything else stops the start, naming the address. The service trusts the identity Tailscale Serve states, so it must be reachable only through Serve and from this machine. |
| `address` | required | The host, and port if not 443, of the Tailscale Serve address that forwards to `listen`, such as `mcp.example.ts.net:8444`. A request through Serve that names any other host is refused before anyone is looked up; a browser page of any other origin is refused. Confirm pages are served at `https://<address>/confirm/<id>`. |
| `markets` | required | galata-markets' base address. |
| `voice` | optional | The voice service's base address. Without it, `watcher_messages` says none is configured. |
| `data` | optional | The directory the record is kept in. Relative to the file; `var` where left out. |
| `signals` | optional | The signals this deployment's galata-markets computes. They are named to a caller that asks for a signal it does not hold, since galata-markets serves no list. |
| `orders` | optional | The table below. |
| `orders.market_pct` | optional | How far from the mid a market order accepts, in percent, where the order states none. Decimal text; `"1"` where left out. |
| `confirm.form_seconds` | optional | How long an approval asked by form is awaited. 120 where left out. |
| `confirm.page_seconds` | optional | How long an approval on the confirm page is awaited. 600 where left out. |
| `confirm.page_above_usd` | optional | An order worth more than this is approved on the page only, and no form is offered. Decimal text. |
| `confirm.page_only` | optional | `true`: every order is approved on the page, and no form is ever offered. |
| `login.login` | per `[[login]]` | A tailnet login, as Tailscale states it. Capitals do not matter. |
| `login.grant` | per `[[login]]` | Its grant: `markets`, `book`, `paper` or `trade`. |
| `client.name` | per `[[client]]` | A local client's name: lower-case letters, digits and `-`. |
| `client.grant` | per `[[client]]` | Its grant. |

With no caller listed, a caller listed twice, or a grant that is none of the
four, the service does not start.

## Secrets, from the environment

| Variable | |
|---|---|
| `GALATA_MARKETS_TOKEN_MCP` | The token galata-mcp presents to galata-markets. galata-markets knows this client as `mcp`: what it may read and trade is galata-markets' configuration, not galata-mcp's. |
| `GALATA_VOICE_TOKEN` | The voice service's token. Needed where `voice` is set. |
| `GALATA_MCP_CLIENT_TOKEN_<NAME>` | One per `[[client]]`: the client's name in capitals, `-` as `_`. A long random value, 24 characters or more. The same value is given to that client's bridge. |

A missing one stops the start, naming the variable.

## Who may call

Two kinds of caller, and no sign-in of galata-mcp's own.

- **A tailnet login.** A request that arrives through Tailscale Serve is
  whoever Serve says sent it (`Tailscale-User-Login`). It is admitted where
  that login is listed. A request Serve states no login for, such as one from
  a tagged device, is refused.
- **A local client.** A program on the service's own machine that presents the
  credential of a listed client, on a request that did not come through Serve.
  A credential presented through Serve is refused, and the record says where
  it came from.

The machine's own account is the trust boundary: a process running there as
the service's user can read the service's secrets, so nothing tries to tell
such a process from Serve.

A refused call is answered with its reason, never with 401 or 403: Claude Code
takes those as "start a sign-in", and there is none. A caller that is not
admitted is listed one tool, `whoami`, whose description and whose answer are
the refusal ("the login … is not listed"), because a client shows its user
nothing of why a tool list failed; any tool it calls answers the same refusal
as the tool's error, and no tool runs. A listed caller that asks for a tool
outside its grant is answered with the protocol's error, naming the grant
needed. Every refused request is one line of the record.

## Grants

Each caller holds one. Each includes those before it.

| Grant | Covers |
|---|---|
| `markets` | `whoami`, `health`, `prices`, `candles`, `instruments`, `signals` |
| `book` | also `accounts`, `account_state`, `fills`, `strategies`, `risk`, `watcher_messages` |
| `paper` | also `paper_place_order`, `paper_amend_order`, `paper_cancel_order`, `order` |
| `trade` | also `place_order`, `amend_order`, `cancel_order`, `cancel_all_orders`, `open_orders` |

A caller is listed exactly the tools its grant covers, the same every time. A
tool outside the grant is refused, naming the grant it needs. `trade` lets a
caller *propose* a real order; only a tailnet login holding `trade` approves
one ([orders.md](orders.md)).

## The record

`<data>/record.jsonl`: one JSON object a line, appended, never rewritten. It
holds every refused call, every paper order and every step of a real order.
Reads that were answered leave no line; the service's log (standard error)
has one line for every call, naming the caller and the tool and never an
argument or an answer.

Every line has `at_ms` (milliseconds since 1970), `caller` and `event`; an
order's lines have its `id`.

| Event | |
|---|---|
| `refused` | A call that was not admitted, or asked for a tool outside its grant, or presented an approval that was not its own: `what` and `reason`. |
| `paper_order` | A paper order as it was sent: `order`. |
| `paper_amend`, `paper_cancel` | A change to a paper order. |
| `proposed` | A real order held for approval: `order`, with its terms and who proposed it. |
| `approved` | The approval: `by` (the login) and `how` (`form` or `page`). |
| `sent` | galata-markets took the order: `answer`. With a `reason` instead, its answer was lost; the order was sent once and its id tells what became of it. |
| `rejected` | galata-markets refused the order: `reason`, as given. |
| `not_placed` | galata-markets did not store the order, so it was not placed: `reason`. |
| `declined` | The approver declined, or the proposer withdrew it: `reason`. |
| `lapsed` | It was not approved in time, or galata-mcp restarted first: `reason`. |
| `cancel`, `cancel_all` | A cancel sent for one order, or for every order galata-mcp placed on an account. |
| `amend_proposed`, `amend_approved`, `amend_declined`, `amend_lapsed`, `amend_sent`, `amend_refused` | The same steps for an amendment; `approval` is the amendment's own id. |

To follow one order: `grep '"id":"<id>"' record.jsonl`. To see who was turned
away: `grep '"event":"refused"' record.jsonl`.

At start the record is read back. That is how an order's proposer is still
known in a later session, and why an order that was awaiting approval when
the service stopped reads as `lapsed` afterwards.
