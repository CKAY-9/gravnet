# Admin Pages

Part of [GravNet Design](README.md).

## /admin: Dashboard

Admins should be able to see some basic statistics:
- registered users
- active users (users with a status of ONLINE)
- forum activity (posts over the past week)
- store activity (purchases and income over the past week)

Each statistic shows its live figure. All but forum posts also have a line chart of activity over time:

| Chart | Window | Points | Collected |
|---|---|---|---|
| Registered users | 1 day: total at the day's end (and new that day) | 7 | at midnight |
| Active users | 1 hour: users seen on the site in it | 24 | every hour |
| Purchases | 6 hours: receipts | 28 | at 00:00, 06:00, 12:00, 18:00 |
| Income | 6 hours: revenue kept (refunds off, disputes out), in the dashboard currency | 28 | at 00:00, 06:00, 12:00, 18:00 |

### How the charts are collected

The charts are never computed when the dashboard loads. A background task in the backend (`src/dashboard/`) wakes at every hour and stores a point in `dashboard_points` for each window that has just closed. The dashboard reads those points as they are (`GET /admin/stats/charts`). Windows are aligned in UTC, so every time on the charts is UTC, and the current, unfinished window isn't shown.

- **Purchases, income and registered users** are recomputed for every charted window each time they're collected, so a refund, dispute or deleted user shows on the next collection. Starting the backend recomputes them, which fills in what was missed while it was down. `backend dashboard collect` collects them on demand.
- **Active users** can't be recomputed: only each user's latest access is kept. An hour is recorded within 5 minutes of its end or not at all. Hours missed while the backend was down show as gaps.
- Points are kept for 90 days.

### Income in one currency

Stores can each use a different currency. The income chart converts each one's income into the dashboard currency, `DASHBOARD_CURRENCY` in the backend's environment (one of the store currencies, `usd` by default). The rate used is the European Central Bank reference rate of the day of each purchase, fetched from [Frankfurter](https://frankfurter.dev) (free, no key). Weekends and holidays take the latest earlier rate. Rates are stored in `exchange_rates`, fetched once per day and currency. A rate fetched before its day was over is fetched again, since the ECB may not have published it yet. Only the dates and currency codes are sent to Frankfurter.

If a rate can't be fetched, the windows that need it keep their previous value and collection is retried every 10 minutes. The headline figure stays exact, per currency (e.g. `€10.00 + $27.49`).

### Snapshot download

"Download snapshot" downloads the charts as they're stored, as a zip of CSV files (`GET /admin/stats/snapshot`, proxied by the frontend at `/api/admin/dashboard/snapshot`):

- `purchases.csv`, `income.csv`, `active_users.csv`, `registered_users.csv`: one row per window, with start and end times. A window that wasn't collected has an empty value.
- `income_by_currency.csv`: the income of each window in the stores' own currencies, before conversion.
- `exchange_rates.csv`: the rates used.
- `README.txt`: what each file holds.

The charts and the snapshot require Admin Access, like the rest of the dashboard.

There should be a navigation bar within the dashboard where they can navigate to:
- `/admin/usergroups`
- `/admin/servers`
- `/admin/loading-screen`
- `/admin/community`
- `/admin/legal`
- `/admin/forum`
- `/admin/store`
- `/admin/messages`

Every admin page requires Admin Access, plus the permission listed under each page below. The navigation only shows the pages the user can open.

## /admin/loading-screen

Admins can change the style of the loading screen.
Requires: Server Management

Style select:
- Aero
- Sleek

There should be a preview of the loading screen, constructed from the same components of the actual one. Use fake user/game data.

## /admin/servers

Admins can register, edit and delete Garry's Mod servers (see [SERVERS.md](SERVERS.md)).
Requires: Server Management

- The list shows each server's icon, accent color, gamemode, map, address and status.
- Registering takes a name and description, then shows the access key once, with a copy button.
- `/admin/servers/{id}` edits the details (name, description, icon, accent color, connection address, splash image), regenerates the access key (after confirming), shows the server's `sv_loadingurl` line and deletes the server (after typing its name).
- While paid purchases from the server's store haven't been delivered, its danger zone says how many and the delete button is disabled. Users who also have Store Finance get a button to refund them all (after confirming) and a link to the store's receipts; the result lists any that couldn't be refunded.

## /admin/usergroups

Admins can create, edit, remove usergroups (see [PERMISSIONS.md](PERMISSIONS.md)).
Requires: Admin Access and Usergroup Management

- Lists every usergroup with its members count and permissions; creating one takes a name, color, effect, icon and permissions, then opens its page.
- `/admin/usergroups/{id}` edits the group (with a live chip preview) and deletes it (after typing its name).
- Only permissions the editor holds can be toggled, and only a group whose permissions the editor all holds can be edited at all; others are shown read-only. The default `user` and `admin` groups can't be renamed or deleted.
- The Members section lists the group's members (avatar, name, date added) with a filter by name or id. "Add user" searches users by name or id (10 results) and adds the one clicked; the "×" beside a member removes them.
- Members can only be changed by an editor holding every permission the group grants; others see the list read-only.

## /admin/community

Admins can edit the community details: name, description, logo, splash background, external links and key figures (add, remove, reorder). Changes apply when saved.
Requires: Community Management

**Game servers:** "Keep banned users off game servers" (off by default, `ban_from_servers` on `PUT /community`) makes linked servers refuse players banned on GravNet and kick ones already playing. See [ADDON.md](ADDON.md#ban-enforcement).

## /admin/legal

Admins can edit the terms of service, privacy policy and refund policy (see [LEGAL.md](LEGAL.md)). There's a tab per document, each with a title and a Markdown body with a Write/Preview toggle. Each document saves on its own; unsaved edits are kept while switching tabs and marked with a dot.
Requires: Community Management

- While a document is still GravNet's default template, a notice asks the admin to fill in the placeholders and review it.
- "Load default template" puts the shipped template in the editor. Nothing changes until it's saved.

## /admin/messages

Staff can read any user's private messages (see [PRIVATE_MESSAGES.md](PRIVATE_MESSAGES.md)).
Requires: User Management (and Admin Access, like every admin page)

- `/admin/messages`: search for a user by name or id.
- `/admin/messages/{user_id}`: that user's chats, 25 at a time with "Load more", including chats they deleted and chats whose messages have expired. Staff with User Management also get a "View messages" link on every other user's profile that opens this page.
- `/admin/messages/{user_id}/{other_id}`: opening a chat shows its messages and attachments read-only, newest at the bottom, 25 at a time with older ones loading on scroll. Messages that either user deleted, or that expired as temporary messages, are still shown, labelled "Deleted by {name}" (or "Deleted by both users") or "Expired". Temporary messages not yet expired are labelled "Temporary", and ones the recipient hasn't opened "Unread".
- Staff can't send, edit or delete messages here, and viewing never marks messages as read.
- Every view of a user's chats or of a chat is logged, and each page carries a "Views are logged" notice.

## Banning and Suspending

Not an admin page: staff with Admin Access and User Management ban, suspend and lift those from the user's profile. See [USERS.md](USERS.md#banning-and-suspending).

## /admin/forum

Admins can create and delete forum sections and categories (see [FORUM.md](FORUM.md)). Deleting asks for a second click, since it removes every thread inside.
Requires: Section Management or Category Management. Each form only shows with its own permission.

- Lists every section with its categories, positions and activity.
- New section: name, accent color, description, icon URL, position.
- New category: section, name, description, position, locked.

## /admin/store

Admins can manage item stores (see [STORE.md](STORE.md)).
Requires: Store Management or Store Finance (and Admin Access, like every admin page). Management forms only show with Store Management; the receipts link only with Store Finance.

- Lists every store (enabled or not) with its server, currency, grantable usergroups and item count; creating one picks a server without a store.
- `/admin/store/{id}`: the store's settings (name, currency, message, enabled), its grantable usergroups (editable with Elevated Control), its items and its store-wide discounts.
- `/admin/store/{id}/items/new` and `/admin/store/{id}/items/{id}`: the item editor (details, pricing, stock, limits, rewards) and archiving.
- `/admin/store/receipts`: every receipt with buyer, item, price, status and delivery, 100 per page (newest first, with links to older pages and back), filterable by status, store and buyer, with full refunds. Disputed receipts show how their dispute stands (open, won, lost, or inquiry closed), and ones whose dispute was won can be reinstated (after a second click), delivering their rewards again. Requires Store Finance.
