# Real orders and their approval

**No real order is sent without a person's approval.** `place_order` and
`amend_order` check the order, give it its id and hold it. What sends it is an
act the calling assistant cannot perform. A tool call never counts as one,
whatever it states: a field saying "already approved" is ignored, and the
order still waits.

## What happens to a proposed order

1. **Checked.** The terms must be whole ([tools.md](tools.md#paper_place_order));
   the account must be one galata-markets takes client orders for from
   galata-mcp. An algo's account, or any other, is refused here and no one is
   asked to approve.
2. **Priced.** A market order's worst price is fixed now from the newest mid
   (refused where none younger than a minute is held), and the order becomes
   one that fills at once or not at all at exactly that price. What is
   approved is what is sent, even if the market has moved since.
3. **Held**, in memory, under its id, with the account's position in the
   instrument before it and if it fills. The proposing tool's answer holds the
   id.
4. **Approved or not**, by form or on the page, within a stated time.
5. **Sent once** to galata-markets under its id, and what became of it is read
   with `order`.

## What the approver is shown

The order as it will be sent, on the form and on the page alike:

- that it is a **real order**;
- the account, the instrument, the side and the size;
- the price: a limit order's price and how long it may rest, or a market
  order's worst price, the mid it was fixed from and the distance;
- its value: the size times that price;
- reduce-only, and the strategy;
- the account's position in the instrument before the order, and if it fills;
- who proposed it, and whether that is a login or a local client;
- how long is left before the approval lapses.

An amendment shows the order it changes, the new price and size beside the
old, and the same position, proposer and time.

## The two places an approval is given

**The form.** Where the caller is a tailnet login holding `trade` and its
client can show a form, the proposing tool call is answered with a request for
input: the order's text and one box, "Send this real order". Claude Code shows
it as *MCP server "galata" requests your input*. Ticking the box and accepting
sends the order, and the tool's answer states what became of it. Anything else
(declining, cancelling, accepting with the box unticked) declines it. The
answer is tied to that tool, that caller and that exact call: presented with
another order's terms, by another caller, changed, or a second time, it sends
nothing.

**The page.** `https://<address>/confirm/<id>`, on any tailnet device. It
opens only for a tailnet login holding `trade`; it shows the order with two
buttons, **Approve and send** and **Decline**. On approve galata-mcp sends
the order itself, and the proposing caller reads what became of it with
`order`. The buttons work only from the page itself, for the login it was
opened by: a submission from another origin, or with another login's page, is
refused.

Which one is used:

| Proposed by | Approved |
|---|---|
| a local client (the bridge, Dictator) | on the page, always: a local client never approves, and is never offered a form |
| a login whose client shows no form | on the page |
| a login whose client shows a form | by form, unless a rule below sends it to the page |

The deployment can send more to the page: `confirm.page_above_usd` (an order
worth more than that) and `confirm.page_only` (every order). Where the page
is used, the proposing tool's answer gives the id, `approve_at` (the page's
address) and how long is left, and says that nothing has been sent.

## States

`order` reads an order as one of:

| State | |
|---|---|
| `awaiting_approval` | Held, unsent. The answer gives the time left, and the page's address where the page is to be used. |
| `sent` | Approved, and sent to galata-markets once. `galata_markets` holds what it says of the order now: `submitted`, `open`, `filled`, `cancelled`, `rejected` or `refused`, with the filled size, average price and reason it states. |
| `declined` | The approver declined, or the proposer withdrew it with `cancel_order`. Never sent, and not offered again. |
| `lapsed` | Not approved in time, or galata-mcp restarted while it was held. Never sent. |
| `rejected` | Approved and sent, and galata-markets refused it: `reason` is its reason, as given. |
| `not_placed` | Approved and sent, and galata-markets did not store it in time, so it was not placed. |

`approved_by` and `approved_how` (`form` or `page`) say who approved and
where; `proposed_by` who proposed.

## Once, and in time

- **An approval is for one order, once.** The held order is taken out before
  anything is sent, so approve pressed twice, or a form's answer presented
  again, sends nothing more; the second is told what became of the order.
- **One id places at most one order.** If galata-markets' answer is lost, the
  order reads as `sent` and its id tells what became of it; nothing is sent
  again.
- **An approval lapses**: after `confirm.form_seconds` for a form (120 where
  unset), `confirm.page_seconds` for the page (600). Approved a second late,
  nothing is sent and the order reads as `lapsed`.
- **A held order does not survive a restart.** It is never sent, its page
  says it is no longer held, and it reads as `lapsed`.

## What a refusal looks like

galata-mcp applies no size or position limit of its own. Where galata-markets
or galata-exec refuses an order (over the most an order may be worth, outside
the price band, too many orders a minute, an untrusted view of the account),
the approver's page and the order's `reason` carry the reason they gave, the
limit named included. Nothing is changed and tried again: a new order needs a
new approval.

## Cancels, and what a past session left

A cancel needs no approval. `cancel_order` cancels one open order by its id;
`cancel_all_orders` every open order galata-mcp placed on an account. Neither
touches an order placed by hand.

An order rests after the session that placed it has ended. In a new session:

1. `open_orders` for the account lists every open order placed through
   galata-mcp, each with its id and who proposed it.
2. `order` with an id reads what became of it.
3. `cancel_order` with the id, or `cancel_all_orders` for the account.

The record keeps every step ([configuration.md](configuration.md#the-record)).
