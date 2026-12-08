# Store

Part of [GravNet Design](README.md).

**GravNet prohibits any usage of the store that involves gambling, loot boxes, or other
similar luck-based mechanics.** Item names and descriptions must not imply random or
chance-based rewards. Store managers are responsible for enforcing this on their items.

The store page allows players to buy in-game items and rewards for specific servers.
The store uses Stripe on the backend to handle payments and other associated services:
GravNet opens a hosted [Checkout Session](https://docs.stripe.com/payments/checkout) for each
purchase and learns the outcome from Stripe's webhook.

## Configuration

Environment variables (set both or neither; without them the store can be browsed and managed,
but checkout answers 503 and item pages say purchases aren't set up):

- `STRIPE_SECRET_KEY`: the account's secret key (`sk_live_...`, `sk_test_...` or a restricted key).
- `STRIPE_WEBHOOK_SECRET`: the signing secret of a webhook endpoint pointed at
  `BACKEND_URL/stripe/webhook`. Signatures are always verified; unsigned requests are rejected.
  Subscribe it to `checkout.session.completed`, `checkout.session.async_payment_succeeded`,
  `checkout.session.async_payment_failed`, `checkout.session.expired`, `charge.refunded`,
  `charge.refund.updated`, `charge.dispute.created` and `charge.dispute.closed` (`refund.created`,
  `refund.updated` and `refund.failed` are handled like `charge.refund.updated`, if you'd rather
  subscribe to those). Locally, `stripe listen --forward-to localhost:8080/stripe/webhook`.
- `STRIPE_TAX` (optional, default `false`): whether Checkout asks Stripe Tax to add tax. Whether
  Stripe Tax is enabled is a deployment decision.
- `STRIPE_TAX_BEHAVIOR` (optional, `exclusive` or `inclusive`, default `exclusive`): with
  `STRIPE_TAX`, whether item prices have tax added on top or already include it. Receipts record
  the item price either way.

If Stripe refuses the secret key (401/403), buyers only see "payments are unavailable"; the
details are logged.

In demo mode (`DEMO_MODE=true`, [DEMO.md](DEMO.md)) only test keys are accepted, live-mode
webhook events are ignored, and visitors' purchases are cleared daily.

No publishable key is needed: Checkout is hosted by Stripe, so no Stripe JavaScript runs on the
frontend. Refund policy and terms of sale should be linked from each item store page (the store
message supports plain text; put the links in the community's external links or an FAQ).

## Store Page

`/store` lists the servers that have an enabled item store. Logged-in users also get a
"My purchases" tab (`/store/purchases`). Users with Store Management see links to the admin pages.

## Eligibility

- Logged-out users can browse stores and items, but cannot buy.
- Buyers must be logged in with a linked Steam ID. The Steam ID is captured at purchase time.
- Users without `Site Access` (banned) cannot buy.
- Items that are unavailable or sold out, that the buyer has bought `max_per_user` times
  (paid or pending, not counting refunded purchases), that are free after discounts, or that grant
  a usergroup their store no longer allows can't be bought. The item page says why.

## Item Stores

Each registered Garry's Mod server can have at most one Item Store. These items can
be bought by players to give in-game rewards.

```
id: number
server_id: number // unique, one store per server
enabled: boolean // if false, hidden from /store and nothing can be bought
currency: string // ISO 4217, lowercase (e.g. "usd"), from the allowed list below; applies to every item in the store; fixed once it has items
override_name?: string // by default item stores use the server name
store_message?: string // shown at the top of the item store page
grantable_usergroups: string[] // allowlist of Garry's Mod usergroups items may grant; default empty
money_on_revoke: "KEEP" | "DEDUCT" // what happens to delivered DarkRP money when a purchase is refunded or disputed: left with the player (default), or taken back down to a balance of 0; see Refunds and Disputes
created_at: utc timestamp
last_updated?: utc timestamp
```

Stores may use USD, EUR, GBP, CAD, AUD, NZD, CHF, SEK, NOK, DKK, PLN, CZK, JPY, BRL or MXN
(`CURRENCIES` in `models/store.rs`, mirrored in the frontend's `lib/storeEnums.ts`). Prices are in
the currency's minor unit, which for JPY is the yen itself. A store set up before the list existed
keeps its currency but can't switch to another one off the list.

`grantable_usergroups` can only be edited by users with `Elevated Control`. This stops a store manager
from creating an item that grants a privileged rank such as `superadmin`. Removing a usergroup from
the list makes every item that grants it unavailable, and checkout re-checks each item's rewards
against the list, so an item saved before the change can't grant it. Public store responses return
`grantable_usergroups` empty; only the admin routes show it.

Deleting a server deletes its store, items, pending purchases and fulfillments. Receipts are kept
(see below). A server can't be deleted while paid purchases from its store haven't been delivered
(fulfillments `PENDING` or `FAILED`, held ones included, whose receipt is `PAID`): deleting would
drop them with nobody told. They have to be delivered by the addon or refunded first (400 until
then, with nothing changed); users with `Store Finance` can refund them all at once (see
[Refunds and Disputes](#refunds-and-disputes)). Revocations the addon hasn't applied yet don't
block deletion: their receipts are already settled, and a server being deleted is usually gone.
The check is repeated under a lock on the server's row as it's deleted, so a payment recorded at
that moment is either counted or fails for want of its server (and is logged for staff to refund).

Next the store is disabled and every pending checkout is closed (its Stripe session expired), so
nobody can pay for a purchase that's about to be deleted. If one can't be closed, because it has
been paid or has a delayed payment clearing, or Stripe can't be reached, nothing is deleted (400,
or 502), the store is put back as it was, and the server can be deleted once the purchase has
settled. Stores themselves are never deleted on their own; disable one instead.

## Store Discounts

Item Stores are able to have discounts across the entire store. These discounts are additive
to pre-existing individual item discounts.

```
id: number
store_id: number
discount: number // 0-100 (e.g. 25 = 25% off)
message: string
created_at: utc timestamp
last_updated?: utc timestamp
starts_at?: utc timestamp
ends_at?: utc timestamp // if left empty, it's indefinite
active: boolean // whether now is within starts_at/ends_at; computed when read, not stored
```

**Discount calculation**

1. Sum the item's `discount` and the `discount` of all active store discounts.
2. Cap the total at 100.
3. `final_price = round(price * (100 - total) / 100)`, rounded to the nearest minor unit.

Items are returned with `total_discount` and `final_price` already computed. A total of 100% makes an
item free, which Stripe can't process: checkout answers 400 until the discount is adjusted.

## Store Item

Store Items are individual items that can be bought by players.

```
id: number
store_id: number
name: string
short_description: string // plain
full_description: string // markdown; may be empty
image_url?: string
sort_order: number // default = 0, ascending
created_at: utc timestamp
last_updated?: utc timestamp
available: boolean // if false, listed but no one can buy it
archived: boolean // soft delete; hidden everywhere but kept for receipts and fulfillment
price: number // integer, minor units of the store currency (e.g. cents)
discount: number // 0-100, default 0
starting_stock?: number // limited release items; null = unlimited
remaining_stock?: number // excludes reserved stock
max_per_user?: number // e.g. 1 for one-time items; counts paid and pending purchases, not refunded ones
all_time_purchases: number // default = 0; incremented when a purchase is paid, decremented when it's refunded
rewards: Reward[]
```

Prices are owned by GravNet. The final price is calculated at checkout and passed to Stripe
with inline `price_data`, so no Stripe Price needs to be created or kept in sync.

Removing an item archives it. Items with receipts are never hard deleted. Changing
`starting_stock` moves `remaining_stock` by the same amount (never below zero), so units already
sold stay sold.

### Rewards

```
{ type: "usergroup", usergroup: string, duration_seconds?: number } // must be in the store's grantable_usergroups; permanent if no duration
{ type: "darkrp_money", amount: number }
{ type: "weapon", class: string } // permanent weapon
```

An item must have at least one reward (at most 20). Rewards are validated when the item is saved:
a `usergroup` must be grantable by the store, and `darkrp_money` is only valid when the server's
reported gamemode contains "DarkRP" (a server that hasn't sent a heartbeat yet is trusted).

## Purchases and Stock

A Purchase is one checkout attempt.

```
id: number
store_id: number
item_id: number
buyer_id: number
steam_id: string // the buyer's SteamID64 at purchase time
status: "PENDING" | "PAID" | "CANCELLED"
stripe_checkout_session_id?: string // unique
stripe_payment_intent_id?: string
quantity: number // always 1
list_price: number, discount_percentage: number, price: number, currency: string
rewards: Reward[] // snapshot of the item's rewards
stock_reserved: boolean // a unit of limited stock was taken for this purchase
created_at: utc timestamp
completed_at?: utc timestamp
```

1. The buyer starts checkout. GravNet creates a `PENDING` purchase and a Stripe Checkout Session
   (35 minutes to pay; Stripe's minimum is 30) and sends the buyer to it. The price after every
   discount, and the currency, are read while the item is locked and recorded on the purchase;
   that's what Stripe charges.
2. If the item has limited stock, one unit is reserved while the item row is locked, so the last
   unit can't be sold twice and `max_per_user` can't be exceeded by parallel checkouts. If none is
   left, checkout fails. If Stripe refuses to open the session, or the session can't be recorded,
   the purchase is cancelled at once (and any session opened is expired).
3. `checkout.session.completed` (with `payment_status` paid) or `checkout.session.async_payment_succeeded`:
   the purchase becomes `PAID`, a Receipt is written, `all_time_purchases` is incremented, and a
   Fulfillment is created. The purchase is found by its session id or, if that was never recorded
   and the session is this deployment's (see below), by the `purchase_id` in the session's
   metadata. A paid GravNet session whose purchase no longer exists is logged as an error for
   staff to refund. (Deleting a server closes its checkouts first, so this shouldn't happen.) If
   Stripe already reported a refund or dispute of the payment, the receipt is settled as it's
   written (see [Refunds and Disputes](#refunds-and-disputes)).
4. `checkout.session.expired`, `checkout.session.async_payment_failed`, or the buyer backing out of
   Checkout (which lands on the frontend's `/store/checkout/cancel`): the purchase becomes
   `CANCELLED` and the reserved stock is released. Backing out also expires the Stripe session; if
   the session turns out to have been completed, the purchase is left for the webhook instead.
5. Every 10 minutes a sweeper asks Stripe about each purchase still pending after 90 minutes, in
   case its webhook never arrived. A paid session is recorded as paid (as the webhook would have);
   a completed session whose delayed payment (e.g. a bank debit) is still clearing is left pending,
   holding its stock, for up to 14 days; anything else is cancelled, expiring the session if it's
   somehow still open. If Stripe can't be reached the sweep stops until next time. A purchase that
   turns out to have been paid after being cancelled is reinstated when its webhook comes.

A buyer has at most one open checkout per item and 3 overall, so no one can hold an item's
limited stock by opening checkouts they never pay. Starting a checkout of an item closes the
buyer's previous open checkout of it first (unless that one was completed; then they're told to
check My purchases). Starting checkouts is also rate limited to 10 per buyer per 10 minutes.

The cancel link carries a token (an HMAC of the purchase id under `JWT_SECRET`), so another site
can't cancel a buyer's checkout by sending them to it.

If the pre-tax amount Stripe reports for a paid session differs from what the purchase recorded,
an error is logged for staff; the purchase is still recorded as paid.

Webhook handling is idempotent. Events are deduplicated using the unique Stripe ids on the Receipt
and the purchase's status, so Stripe may redeliver any event.

Several deployments may share one Stripe account (staging and production, say). Each gets every
webhook, and their purchase ids overlap, so a deployment names itself on what it sends Stripe: by
its backend's host (and port), taken from `BACKEND_URL`. Checkout Sessions and their
PaymentIntents carry it as `gravnet_deployment` in their metadata, and idempotency keys are
prefixed with it (`api.example.com:purchase-42`, `api.example.com:refund-receipt-7`). Checkout
events for another deployment's sessions are ignored; sessions naming no deployment (another
integration, or opened before sessions were named) are only matched by their session id, never
by the `purchase_id` in their metadata. Changing `BACKEND_URL`'s host renames the deployment:
webhooks for checkouts opened before then are ignored, and the stale-purchase sweeper records
them instead (it looks sessions up by their recorded id).

## Item Fulfillment

A player might not be in-game or in the correct server, so we need to track fulfillment.

```
id: number
receipt_id: number
buyer_id: number
steam_id: string
item_id?: number // null once the item was deleted with its server
server_id: number
rewards: Reward[] // snapshot at time of purchase; later item edits do not change it
status: "PENDING" | "FULFILLED" | "FAILED" | "REVOKED"
attempts: number // default = 0
last_error?: string
created_at: utc timestamp
fulfilled_at?: utc timestamp
revoked_at?: utc timestamp
revocation_applied_at?: utc timestamp // when the addon confirmed it took the rewards back
money_reclaimed?: number // DarkRP money the addon took back when revoking it (DEDUCT stores only), at most what it delivered
```

**Delivery**

- The server addon fetches its outstanding fulfillments using its rolling JWT, both when a player joins
  (`?steam_id=`) and periodically while they are connected.
- The addon applies the rewards, then acknowledges the fulfillment. Acknowledging `fulfilled` or
  `revoked` twice has no effect.
- If applying fails, the addon reports the error. `attempts` and `last_error` are updated and the
  fulfillment is offered again, up to 20 attempts. Each `failed` report counts as an attempt;
  reports after the 20th are ignored.
- Once a fulfillment has used up its attempts, a user with `Store Finance` can reset it from
  `/admin/store/receipts` ("Retry delivery") after fixing whatever made it fail.
- If Stripe reports charging a different pre-tax amount or currency than the purchase recorded
  (the webhook's `amount_subtotal`), the payment is still recorded, but the fulfillment is created
  held: failed, with no attempts left and a `last_error` explaining why. Nothing is delivered until a
  user with `Store Finance` has checked the payment in Stripe and retries it (or refunds it).
- A revoked fulfillment is offered to the addon until it acknowledges the revocation, even if no
  delivery was recorded: the addon may have applied the rewards and lost its `fulfilled` report before
  the refund. It takes back what it delivered (reporting the lost delivery too), or just acknowledges
  if it delivered nothing.
- The addon's side (usergroup adapters, stacking timed usergroups, protecting staff groups, exactly-once
  delivery) is described in [ADDON.md](ADDON.md#delivery-in-the-addon).

## Receipt

Receipts are financial records: they outlive their item, store and server (the names are kept).

```
id: number
stripe_checkout_session_id: string // unique
stripe_payment_intent_id: string // unique
buyer_id: number
item_id?: number // null once the item was deleted with its server
item_name: string
store_id?: number
server_id?: number
store_name: string // the store's name at purchase time
quantity: number // default = 1
status: "PAID" | "REFUNDED" | "DISPUTED"
purchased_at: utc timestamp
list_price: number // minor units, before discounts
discount_percentage: number // total percentage applied
price: number // minor units, amount charged (before any tax Stripe added)
currency: string
status_changed_at?: utc timestamp
dispute_outcome?: string // how its dispute ended: Stripe's "won", "lost" or "warning_closed" (an inquiry closed without a chargeback)
```

Staff views of a receipt (`GET /admin/store/receipts`) also carry `refunds`: what Stripe has refunded
of the payment, as it last reported (`store_payment_refunds`, keyed by PaymentIntent), or `null` until
it has reported a refund. Buyers don't see it.

```
amount_charged: number // minor units, what Stripe captured (tax included)
amount_refunded: number // minor units, refunds that succeeded or are under way; failed and cancelled ones don't count
latest_status?: string // Stripe's status of the latest refund: pending, requires_action, succeeded, failed or canceled
latest_failure_reason?: string // why it failed, e.g. "expired_or_canceled_card"
failed_refunds: number // refunds that failed or were cancelled
```

## Refunds and Disputes

- On every refund event (`charge.refunded` for a refund made from GravNet or the Stripe dashboard,
  in full or in part; `charge.refund.updated` when one changes, e.g. fails), the backend asks Stripe
  for the payment's charges and refunds and records what it has charged and refunded (`refunds`
  above), replacing what it last recorded. It asks while holding the payment's lock, so the order
  events arrive in doesn't matter. Once the payment is refunded in full (pending refunds count), the
  Receipt is set to `REFUNDED`. A partial refund leaves it `PAID`, keeping its rewards, but takes its
  share off income. `charge.dispute.created` sets the receipt to `DISPUTED`.
  Receipts only move forward (`PAID` to `DISPUTED` or `REFUNDED`, `DISPUTED` to `REFUNDED`), so
  redelivered or out-of-order events can't undo a refund (only staff can, by reinstating it; see
  below).
- Stripe doesn't guarantee the order of its events, and a payment's own event may be failing and
  waiting to be retried, so a refund or dispute can arrive before the payment is recorded. It's
  then kept (in `store_early_settlements`, a refund outranking a dispute) and applied when the
  payment is recorded: the receipt is written already refunded or disputed, with its fulfillment
  revoked, and a refunded buyer is told it was refunded. Recording a payment and settling it take
  the same lock per PaymentIntent, so neither can miss the other. Ones whose payment never turns
  up (payments that aren't GravNet's) are forgotten after 30 days, as are recorded refunds of
  such payments.
- Either one sets the Fulfillment to `REVOKED`. If it was already fulfilled, the addon removes the
  granted usergroups and weapons on its next sync. What happens to delivered DarkRP money is the
  store's `money_on_revoke`, set by Store Management on the store's settings page:
  - `KEEP` (the default): the player keeps it. Money is usually spent by then, and taking it back
    can leave a player who did nothing wrong (e.g. a refund for a delivery problem) out of pocket.
  - `DEDUCT`: the addon takes back what was delivered, or the player's whole balance if that's less
    (never below 0), and reports how much (`money_reclaimed`). It needs the player online with
    their money loaded, so for an offline player it removes the usergroups and weapons at once and
    leaves the revocation unacknowledged ("removal pending") until they next join. The setting in
    force when the addon handles the revocation applies. Each deduction is recorded on the server
    before it's made, so it's never made twice.
- `charge.dispute.closed` records how the dispute ended on the receipt (`dispute_outcome`). The
  receipt stays `DISPUTED` and its rewards revoked whatever the outcome; whether to deliver them
  again is left to staff. Users with `Store Finance` can reinstate a disputed receipt whose dispute
  was won (`won`, or `warning_closed` for an inquiry that never became a chargeback) from
  `/admin/store/receipts`: it's `PAID` again (counting towards income again) and the buyer is told.
  Its fulfillment is offered to the addon again with fresh attempts. Rewards that had been
  delivered come back with only the DarkRP money that was taken back (`money_reclaimed`; none for
  `KEEP` stores); if that leaves nothing, the fulfillment is simply marked delivered again. If the
  addon was still taking the rewards back (it had been offered the revocation but hadn't confirmed
  it), the money it reports taking back afterwards, up to what the fulfillment delivered
  (`money_to_restore`), is delivered again once, whether or not the rest was redelivered
  meanwhile. A new refund or dispute forgets the outcome of an earlier dispute, so a receipt can't
  be reinstated on it while the new one is open. Delivering usergroups and
  weapons again is safe whether or not the addon already took them back, as it records them per
  fulfillment.
- Refunds are issued by users with `Store Finance` from `/admin/store/receipts`, which refunds the
  payment through Stripe and, once Stripe accepts the refund, marks the receipt `REFUNDED` and revokes
  the fulfillment immediately. A refund Stripe fails at once is reported (422) and leaves the receipt as it was.
  Most refunds succeed at once; some stay `pending` (shown as "refund pending") and a few fail later,
  e.g. on a closed card. Stripe then returns the money to the account's balance, and its
  `charge.refund.updated` leaves the receipt `REFUNDED` but flags it "Refund failed" (and logs an
  error): the buyer has neither the money nor the rewards. Staff can **Refund again**, which refunds
  whatever Stripe hasn't, or **Reinstate** it, which moves it back to `PAID` (counting towards
  `all_time_purchases` and income again) and delivers its rewards again, as for a won dispute; the
  buyer is told. Refunds use the idempotency key `refund-receipt-{id}`, with `-retry-{n}` added
  once `n` refunds of the payment have failed, so a double click refunds once but a retry after a
  failure is a new refund.
- Users with `Store Finance` can also refund every undelivered purchase of a server at once, from
  the server's admin page, to settle them before deleting it. Each is refunded as above, oldest
  first, and a purchase delivered while the run is underway is left alone. A purchase Stripe
  refuses is reported and skipped; a Stripe outage stops the run. A run starts no new refund after
  about 20 seconds (and handles at most 100), so a large store can take several; each reports how
  many are left.
- Refunded stock is not automatically returned to `remaining_stock`. A refund does take the purchase
  off `all_time_purchases`, and it no longer counts towards the buyer's `max_per_user`.
- A payment already refunded from the Stripe dashboard is treated as refunded.

## Routes

Everything is JSON; errors are `{ "error": "..." }`. "Manage" means Admin Access and Store Management;
"Finance" means Admin Access and Store Finance.

**Public**

- GET `/store`: every enabled store with its `server`, `item_count` and `store_discount`
- GET `/store/{store_id}`: an enabled store with its `server`, active `discounts` and unarchived `items` (priced); 404 if disabled
- GET `/store/{store_id}/items/{item_id}`: `{ store, server, item, buyer }`; `buyer` (`{ purchased, can_buy, reason }`) is present when logged in

**Buyers** (login required)

- POST `/store/{store_id}/items/{item_id}/checkout`: starts a purchase, returns `{ purchase_id, url }` (201). Needs Site Access. 400 sold out / limit reached / free item / too many open checkouts, 409 a checkout of the item was started at the same moment, 423 unavailable, 429 rate limited, 422 Stripe refused, 503 Stripe not configured
- POST `/store/purchases/{purchase_id}/cancel`: `{ token }` (from the cancel link); cancels the buyer's own pending purchase, returns it. 404 for other people's purchases or a wrong token
- GET `/store/purchases`: the buyer's receipts, newest first, each with `buyer` and `fulfillment` (without `last_error`), and without Stripe's `stripe_checkout_session_id` and `stripe_payment_intent_id`, which only staff see

**Stripe**

- POST `/stripe/webhook`: `Stripe-Signature` required; 400 if invalid or older than 5 minutes

**Manage**

- GET `/admin/store`: every store (Manage or Finance)
- POST `/admin/store`: `{ server_id, enabled?, currency?, override_name?, store_message?, money_on_revoke? }`; 409 if the server has a store; 400 for a currency off the allowed list
- GET `/admin/store/{id}`: the store with its `server`, every `discounts` and unarchived `items`
- PUT `/admin/store/{id}`: `{ enabled, currency, override_name, store_message, money_on_revoke? }` (omitting `money_on_revoke` keeps it); 400 if the currency changes while the store has items (archive them first) or to one off the allowed list
- PUT `/admin/store/{id}/grantable-usergroups`: `{ grantable_usergroups }`; also needs Elevated Control
- POST `/admin/store/{id}/items`, PUT `/admin/store/{id}/items/{item_id}`: `name`, `short_description`, `full_description`, `image_url`, `sort_order`, `available`, `price`, `discount`, `starting_stock`, `max_per_user`, `rewards`
- DELETE `/admin/store/{id}/items/{item_id}`: archives the item (204)
- POST `/admin/store/{id}/discounts`, PUT `/admin/store/{id}/discounts/{discount_id}`: `{ discount, message, starts_at, ends_at }`
- DELETE `/admin/store/{id}/discounts/{discount_id}`

**Finance**

- GET `/admin/store/receipts?status=&store=&buyer=&limit=&cursor=`: receipts, newest first, a page at a time: `{ items, next_cursor }` (`limit` 1 to 500, default 100; `cursor` is the previous page's `next_cursor`, which is `null` on the last page). Blank filters are ignored
- POST `/admin/store/receipts/{id}/reinstate`: moves a disputed receipt whose dispute was won, or a refunded one whose refund failed, back to `PAID` and offers its rewards to the addon again (see [Refunds and Disputes](#refunds-and-disputes)); returns the receipt. 400 for any other receipt
- POST `/admin/store/receipts/{id}/refund`: full refund through Stripe (of whatever Stripe hasn't refunded yet); returns the receipt. 400 unless the receipt is paid, or refunded with a refund that failed; 422 if Stripe refuses the refund or fails it at once
- POST `/admin/store/fulfillments/{id}/retry`: resets a failed fulfillment's attempts so the addon tries again; returns the receipt. 400 unless it's failed and its receipt is paid
- GET `/admin/store/servers/{server_id}/undelivered`: `{ count, store_id }`, how many paid purchases from the server's store haven't been delivered (which blocks deleting the server). Server Management or Finance; 404 for an unknown server
- POST `/admin/store/servers/{server_id}/undelivered/refund`: refunds them in full, oldest first; returns `{ refunded, failed: [{ receipt_id, error }], remaining }`, `remaining` being how many are still undelivered (the failed ones, and any left for another run). 503 Stripe not configured

**Addon** (server JWT; see [ADDON.md](ADDON.md))

- GET `/gnet/server/{id}/fulfillments?steam_id=`: fulfillments to deliver, retry or revoke, oldest first
- POST `/gnet/server/{id}/fulfillments/{fulfillment_id}/ack`: `{ result: "fulfilled" | "failed" | "revoked", error?, money_reclaimed? }`
- GET `/gnet/server/{id}/store?steam_id=`: the store's name and link (`null` if it has none or it's disabled) and the player's 10 most recent purchases on the server (none without `steam_id`), for the in-game `!gstore` menu and store chat messages

The admin dashboard's store statistics (`GET /admin/stats`) are `store.purchases_week` and
`store.income_week`: per currency, what was kept of each receipt's price (before tax). Disputed
receipts count for nothing. Once Stripe has reported refunds of a payment, its price counts in
proportion to what wasn't refunded, so partial refunds take their share off and a refund that failed
puts it back; otherwise paid receipts count in full and refunded ones not at all.

## Frontend

- `/store`, `/store/{id}`, `/store/{id}/items/{id}`: browsing; the item page's buy button opens Stripe
  Checkout, or explains why buying isn't possible. Stripe sends buyers back to `/store/purchases?paid=1`
  or `/store/checkout/cancel?purchase={id}&token={token}`.
- `/store/purchases`: receipts with delivery status.
- `/admin/store`: stores, create a store (Manage); link to receipts (Finance).
- `/admin/store/{id}`: settings, grantable usergroups (editable with Elevated Control), items, discounts.
- `/admin/store/{id}/items/new`, `/admin/store/{id}/items/{id}`: the item editor, including rewards, and archiving.
- `/admin/store/receipts`: receipts with filters and refunds (Finance). Shows partial refunds, refunds
  still pending, and refunds that failed (with Refund again and Reinstate).
