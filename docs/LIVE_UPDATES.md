# Live Updates

Part of [GravNet Design](README.md).

Live updates push changes to open pages over a websocket, so they show up without a reload or waiting for a poll. They cover:

- **Private messages and chats:** a new message appears in the open chat, the chat list and the Messages badge (see [PRIVATE_MESSAGES.md](PRIVATE_MESSAGES.md#frontend)).
- **Notifications:** new ones update the bell, its dropdown and `/notifications` (see [NOTIFICATIONS.md](NOTIFICATIONS.md#frontend)).
- **Servers coming online:** the status on the homepage and the admin server pages switches to online (see [SERVERS.md](SERVERS.md#garrys-mod-server)).

Reads, marks and deletes made in one tab or device also reach the user's others, so the badges agree everywhere.

## How it works

```
 Route handler ──(commit)──► pg_notify('gravnet_live', {to, event}) ──► PostgreSQL
 Shell command ─────────────────────────────────────────────────────┘      │ LISTEN
                                                                            ▼
                                Browser tab ◄── /live websocket ◄── Backend process: listener ─► hub ─► sockets
                                     │
                                     └── refetches through /api routes as usual
```

1. A route (or a background task, or a one-shot shell command such as `backend usergroup add`) changes something and commits.
2. It publishes an event with Postgres `NOTIFY` on the `gravnet_live` channel: who it's for and what changed.
3. Each backend process runs one listener (`LISTEN gravnet_live`) that hands every event to its hub, which passes it to each of the process's open sockets. A socket forwards the events addressed to its user, or to everyone.
4. The browser refetches whatever the event concerns through the same `/api` routes it already uses, which apply the usual permission and visibility rules.

**Events say what changed, never the data.** A message event carries the chat and the message id, not the message. This keeps the websocket from becoming a second way to read data, with its own copy of every rule (temporary messages, deleted chats, permissions); a stale or duplicate event only costs a refetch; and payloads stay far below `NOTIFY`'s 8000-byte limit.

**Going through Postgres** rather than an in-process channel means an event reaches every socket wherever it was published: from the backend shell's one-shot commands (a separate process), or from another backend process behind the same database. `NOTIFY` is transactional, and events are only published after the change commits, so a client never refetches before the change is visible.

Publishing never fails the action that caused it: an event that can't be published is logged and dropped, like a notification (see [NOTIFICATIONS.md](NOTIFICATIONS.md#rules)). Clients refetch after every reconnect, so a lost event only delays an update until then.

## Connecting

GET `/live` on the backend, as a websocket. The browser connects to the backend directly (`NEXT_PUBLIC_API_URL`, with `ws://` or `wss://`), since the Next.js server can't hold websockets open. Logging in is optional:

- **Logged in:** the auth cookie (`gravnet_token`) authenticates the socket, as it does any direct browser request; a Bearer token works too. The login cookie must reach the backend's domain, which `COOKIE_DOMAIN` already ensures (see [AUTH.md](AUTH.md)). The socket gets the user's events and public ones.
- **Logged out**, or with a missing, invalid, expired or revoked token: the socket connects anyway and only gets public events (servers coming online). It doesn't fail, as public routes don't.

Opening a socket counts as a visit (it marks the user online, like any request); staying connected doesn't.

**Origin check.** Websockets aren't covered by CORS, and `SameSite=Lax` doesn't keep the cookie off a handshake from a sibling subdomain (it's the same site). So a handshake whose `Origin` isn't the frontend's or the backend's (`FRONTEND_URL`, `BACKEND_URL`) is refused with 403, or any page on a subdomain could open a socket logged in as its visitor (cross-site websocket hijacking). Handshakes without `Origin` don't come from a browser page and are allowed.

**Limit.** A backend process holds at most 10,000 sockets; past that, handshakes get 503 and the client retries later. Caddy's per-IP rate limit counts each handshake as a request (see the [main README](../README.md#reverse-proxy)).

## Messages

All frames are JSON text frames with a `type`. Clients send nothing but control frames (pings, pongs, close); anything over 1 KiB is refused.

The first frame is the hello:

```json
{ "type": "hello", "user_id": 12 }
```

`user_id` is `null` when the socket is logged out. Events follow:

| Event | Sent to | When | The page then |
|---|---|---|---|
| `{ "type": "notifications" }` | each recipient | A notification is created for them (or a repeat collapses into an unread one); they mark one or all read, or delete one or all read ones | refetches the unread count, the dropdown if open, and the first page of `/notifications` |
| `{ "type": "message.new", "user_id": 7, "message_id": 41 }` | the recipient and the author | A message is sent. `user_id` is the other user in the chat: the author for the recipient, the recipient for the author (whose other tabs fetch it too) | the open chat with `user_id` fetches its newest page (unless it already has `message_id`); `/messages` refetches its first page; the badge refetches its count |
| `{ "type": "chat.changed", "user_id": 7 }` | the user only | They read their chat with `user_id` (when it marks anything) or delete it | `/messages` refetches its first page; the badge refetches its count |
| `{ "type": "server.online", "server_id": 3 }` | everyone, logged in or not | A server's heartbeat is its first, or the first after 5 minutes without one | that server's status shows online |
| `{ "type": "resync" }` | every socket on the process | The listener lost its database connection, or this socket fell more than 1024 events behind: events may have been missed | refetches everything live updates keep current |

The other user is never told that a chat was read or deleted: reading isn't shown to them, and deleting a chat is private (see [PRIVATE_MESSAGES.md](PRIVATE_MESSAGES.md#deleting-a-chat)).

A server is online while its last heartbeat is at most 5 minutes old (`ONLINE_WINDOW` in `backend/src/models/server.rs`, matching `serverStatus` in `frontend/src/lib/servers.ts`). The heartbeat reads the previous one under a row lock, so of two concurrent heartbeats only one counts as coming online. Going offline isn't an event: nothing happens at that moment for the backend to notice (see [Not included](#not-included)).

Clients must ignore types they don't know, so new events can be added without breaking older pages. The backend passes on events it doesn't know itself, from a newer backend process sharing the database.

### Wire format between processes

What travels over `NOTIFY` is `{ "to": [user ids] | null, "event": { ... } }`; `null` is everyone. Recipients are split over several notifications, 256 per payload, so even a notification to every user stays within the payload limit.

## Keeping the connection healthy

- **Pings.** The backend pings every 30 seconds, which also keeps proxies from closing an idle socket. A socket it hasn't heard from in 75 seconds is closed (1001).
- **Logins end.** A logged-in socket checks every 5 minutes that its token hasn't been revoked (logging out signs out every device, as does `user logout` in the shell; see [AUTH.md](AUTH.md)), and closes when the token expires. Either way it closes with code `4001`, and the client reconnects at once, logged out unless the browser has a newer login.
- **Shutdown.** On SIGTERM, SIGINT or SIGQUIT the backend closes every socket (1012, service restart) before its graceful shutdown, which would otherwise wait on them until its 30-second timeout. Clients reconnect to the replacement. Signals are handled by the backend rather than Actix for this; every stop is now graceful.
- **Lagging sockets.** Each process's hub keeps the last 1024 events. A socket that falls further behind (a stalled client) gets a `resync` in place of what it missed.
- **The listener** holds one database connection for as long as it runs; the pool has 11 connections to make room for it. If the connection drops, the listener reconnects (backing off up to a minute between failures) and every socket gets a `resync`.

## Frontend

`frontend/src/lib/live.ts` keeps one socket per tab, shared by every component that listens (`useLiveEvents`). It opens with the first listener and closes 10 seconds after the last one goes, so navigating between pages doesn't reconnect.

- **Reconnecting.** A dropped socket reconnects after 1 second, doubling up to 30 seconds, with jitter so a restarting backend isn't hit by every client at once. Coming back online (the browser's `online` event) retries at once.
- **Resync.** Every connection starts with a `resync` to its listeners, since events may have been missed while it was down or between the page's render and the socket opening. A component that starts listening on a socket that's already open (a page reached by client-side navigation) gets a `resync` of its own, for the same reason.
- **Hidden tabs.** Events that arrive while the tab is hidden are held and passed on when it becomes visible (more than 50 become one `resync`). Hidden tabs make no requests, as when polling: every backend request marks the user online, and the open chat marks what it fetches as read, which nobody has seen yet.
- **Polling as a fallback.** The Messages badge, the notification bell and the open chat stop polling while a logged-in socket is up (`useLiveSignedIn`), and poll as before (every 60 and 15 seconds while visible) whenever it's down: while connecting, after a disconnect, or if the socket connected logged out even though the page is logged in (e.g. a `COOKIE_DOMAIN` that doesn't cover the backend).
- **Lists.** `/messages` and `/notifications` refetch their first page on an event and merge it with what's loaded (`replaceHead`): the first page replaces every loaded row from its last one up, so a chat that moved to the top or a notification deleted in another tab is shown correctly, and older pages already loaded are kept. Staff's read-only views of someone's messages aren't live.
- **Server status.** A server's status switches to online when it comes online. It doesn't switch back while the page is open; reload to see a server that went offline.

## Deployment

- **Caddy** (Docker) proxies websockets with no extra configuration. A manual setup's reverse proxy must forward the `Upgrade` and `Connection` headers for `/live` on the backend's domain (in nginx: `proxy_http_version 1.1;`, `proxy_set_header Upgrade $http_upgrade;`, `proxy_set_header Connection "upgrade";`, and a `proxy_read_timeout` above the 30-second ping interval).
- **Several backend processes** behind one database each run their own listener and hub; every event reaches every process through Postgres.
- **Nothing else to configure:** the socket uses the backend URL and login cookie the site already has.

## Not included

Left out on purpose; add them only when needed:

- **Servers going offline.** It's the absence of heartbeats, so the backend would need a sweeper to notice; the status shown is as of the page load until then.
- **Data in events.** Events stay signals; the page refetches.
- **Read receipts and typing indicators.** Nothing shows the other user that a message was read, and `chat.changed` is only sent to the reader.
- **Other features:** support tickets, forum threads and the admin dashboard still update on reload. Each would add event types to the table above and publish them where the change commits.
- **Delivery to closed tabs:** browser push notifications, email, Discord or in-game.
