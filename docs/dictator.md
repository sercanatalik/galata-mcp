# Adding galata-mcp to a client

## Claude Code, on any tailnet device

The service listens on loopback. Forward a Tailscale Serve port to it on the
service's machine, once:

```sh
tailscale serve --bg --https=8444 http://127.0.0.1:8760
```

`address` in the configuration is then `<machine>.<tailnet>.ts.net:8444`,
written here as `mcp.example.ts.net:8444`. On each device, signed in to the
tailnet as a listed login:

```sh
claude mcp add --transport http galata https://mcp.example.ts.net:8444/mcp
```

There is no sign-in and no token: Tailscale Serve states who is calling, and
the allow-list says what they may do. `whoami` answers with the login and its
grant. A login that is not listed sees one tool, `whoami`, which says so.

A real order proposed from Claude Code is approved by its form
([orders.md](orders.md#the-two-places-an-approval-is-given)) or on the page.

## Dictator, and any local program that speaks MCP over stdio

Dictator runs its MCP servers on the Mac, as commands it starts and speaks to
over standard input and output, in an older revision of the protocol, and it
cannot show a form. `galata-mcp bridge` is that command. It answers the
handshake in the revision the client opens with and relays the tool list and
each tool call to the service on loopback, under the client's own name and
grant.

1. **List the client** in the service's configuration, with the grant it is to
   hold, and give the service its credential:

   ```toml
   [[client]]
   name  = "dictator"
   grant = "book"
   ```

   `GALATA_MCP_CLIENT_TOKEN_DICTATOR` in the service's environment: a long
   random value (`openssl rand -hex 32`).

2. **Store the same value in Dictator's secrets** under the name
   `GALATA_MCP_CLIENT_TOKEN`. The value is typed on the Mac (`/secrets add
   GALATA_MCP_CLIENT_TOKEN` in the assistant chat asks for it there); it never
   enters the chat or the agent's virtual machine.

3. **Add a Mac MCP server** in Dictator, and approve it on the Mac:

   | | |
   |---|---|
   | Command | the path of the `galata-mcp` binary |
   | Arguments | `bridge` `--client` `dictator` |
   | Secrets | `GALATA_MCP_CLIENT_TOKEN` |

   Dictator puts the named secret in the bridge's environment. The bridge
   takes its credential from there, or from a file named with `--token-file`;
   it refuses one given on its command line, where other programs could read
   it. Where the service listens on another port than 8760, add `--url
   http://127.0.0.1:<port>/mcp`.

4. **Set the rules.** Dictator asks on the Mac before each call of a tool whose
   rule is *confirm*, which is every tool until changed. The read tools are
   declared read-only and can be set to *allow*. Leave the order tools
   (`paper_place_order`, `paper_amend_order`, `paper_cancel_order`,
   `place_order`, `amend_order`, `cancel_order`, `cancel_all_orders`) at
   *confirm*, and do not tick *Always* for them.

Dictator's own card is its rule, not galata-mcp's. Whatever it is set to, a
real order proposed by Dictator is only held: the answer gives the order's id
and the confirm page's address, and a tailnet login holding `trade` approves
it there, on the Mac or a phone.

**Which grant.** `book` lets Dictator answer questions about prices, the book,
risk and the watcher's messages. `trade` also lets it propose real orders,
each still approved on the page. Text other people wrote reaches Dictator's
model (Telegram chats, the watcher's messages), so start at `book`.

To see what Dictator did: the service's log names the caller of every call,
and the record every refusal and every order
([configuration.md](configuration.md#the-record)).
