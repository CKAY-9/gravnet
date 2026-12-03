# Garry's Mod Servers and Loading Screen

Part of [GravNet Design](README.md). Player records (UserPlayer) are defined in [USERS.md](USERS.md).

## Garry's Mod Server

Servers are first registered on the website, then connected by pasting the generated `access_key` into the GravNet addon menu. This lets the server communicate with GravNet. After the first connection, the access key is revoked and replaced with a rolling token. If the server and GravNet fall out of sync, regenerate the `access_key`.

```
id: number
name: string
description: string
gamemode: string // "" until the first heartbeat
splash_url?: string // shown on the website, not on the loading screen
icon_url?: string
color: string // hex
connection_address: string
map: string // "" until the first heartbeat
access_key?: string // SHA-256 hash of the key; the key itself is shown once, when generated. Cleared once used to link
token_version: number // server JWTs are only accepted while they carry this; bumped on link, unlink, new access key and token rotation
previous_token_valid_until: Date | null // the token rotation replaced is accepted until then; cleared on link, unlink and new access key
last_heartbeat: utc timestamp // when the server last checked in
linked: boolean // true once the server has connected with its access key
created_at: utc timestamp
```

Keys look like `gnet_` followed by 64 hex characters. Regenerating a key unlinks the server (revoking its token) until it links again with the new key. The addon's routes and the token are described in [ADDON.md](ADDON.md).

Status, as shown in the admin dashboard: not linked, waiting for heartbeat (linked, no heartbeat yet), online (heartbeat within the last 5 minutes) or offline. A heartbeat that brings a server online (its first, or the first after 5 minutes without one) is announced to every open page, which shows it online without a reload; going offline isn't (see [LIVE_UPDATES.md](LIVE_UPDATES.md)).

### Routes

- GET `/servers`: every server, oldest first (public; never includes `access_key`)
- GET `/servers/{id}`: one server (public)
- POST `/servers`: register a server, returns `{ server, access_key }`
- PUT `/servers/{id}`: replace the editable details
- DELETE `/servers/{id}`: delete the server and its player records, and its store (see [STORE.md](STORE.md)). 400 and nothing deleted while paid purchases from its store haven't been delivered (they must be delivered or refunded first). Its store's open checkouts are then closed; 400 and nothing deleted if one has been paid or has a payment clearing
- POST `/servers/{id}/access-key`: generate a new access key and unlink the server, returns `{ server, access_key }`

Everything but the GETs requires Admin Access and Server Management. POST/PUT take `name` (required), `description`, `splash_url`, `icon_url`, `color` (hex, default `#3b82f6`) and `connection_address`. Blank optional URLs become null. `gamemode`, `map`, `last_heartbeat` and `linked` come from the server itself.

## Loading Screen

The loading screen is meant for Garry's Mod servers using its standard implementation. It has two styles:
1. Aero
2. Sleek

Both styles fetch the user's tracked data for the particular server and display the relevant information. See [USER_STORIES.md](USER_STORIES.md) for details.

Backgrounds, animations, and structure are shared across servers. Icons, accent color, server and user/player details change per server.

Displayed information:
- Username/In-game name
- Avatar
- Server Name
- Last Logon / First Join
- Minimal Garry's Mod Progress Bar (with status text)

`/loading-screen` is the loading screen itself: full screen, with no site navigation. The progress bar follows the JavaScript callbacks Garry's Mod calls (`GameDetails`, `SetFilesTotal`, `SetFilesNeeded`, `DownloadingFile`, `SetStatusChanged`). Opened without query parameters, it previews the configured style with a fake player and server.

Point each server at its loading screen in `server.cfg`; Garry's Mod fills in `%s` (SteamID64) and `%m` (map):

```
sv_loadingurl "https://<site>/loading-screen?server=<SERVER_ID>&steamid=%s&mapname=%m"
```

### Routes

- GET `/loading-screen`: return the loading screen config
- PUT `/loading-screen`: set `{ style }`, requires Admin Access and Server Management
- GET `/servers/{id}/loading-screen?steam_id=`: everything the loading screen shows: `style`, `server` (never its `access_key`) and `player`. `player` combines the GravNet user (name, avatar), their UserPlayer record for this server (`null` on a first visit) and, for players without an account, their Steam name and avatar. Public, since the game client isn't logged in.
  - Because it's public and takes any SteamID64, Steam profiles are cached (an hour; 5 minutes after a failed lookup) and at most 60 fresh lookups a minute are made for everyone together, so it can't be used to burn through the `STEAM_API_KEY` quota that login also needs. Past that limit, players without an account get no Steam name or avatar until the next minute.
  - Anyone can read any player's record for a server this way (playtime, rank, gamemode stats, first join and last visit). That's inherent: `sv_loadingurl` is the same for every player and Garry's Mod sends no credentials, so there's nothing to tell the player apart from someone else asking about them.

## Loading Screen Config

One config for the whole community (always a single row).

```
id: number
style: "aero" | "sleek" // default "aero"
```

## Aero

Recreates the Frutiger Aero look while keeping the feel of a classic Garry's Mod loading screen.

## Sleek

A minimalist, clean, dim loading screen.
