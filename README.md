# BVC (Bnetot Video/Voice Call) — voice & video calls over your own SFU or Cloudflare's

A Meet-style call app: a **Rust (axum) backend** plus a **web client** (plain JS, no build step).
Media (audio, video, screen share) flows between each browser and an **SFU** directly. The
Rust server only holds the secret SFU tokens and tells everyone in a room who is there.

```
 Browser ──HTTP /api/sessions/*──▶ Rust server ──Bearer token──▶ own SFU (BSFU) API
    │                                    └── fallback ─────────▶ Cloudflare SFU API
    │      ◀──WebSocket /api/rooms/{room}/ws (presence, tracks, chat)
    └══════════ WebRTC media (UDP) ══════════▶ the SFU the room is on
```

### Which SFU is used

- **Own SFU first.** New sessions go to `SFU_BASE_URL` (BSFU). If it can't create one
  (down, unreachable, or wrong token), BVC uses Cloudflare (`CF_APP_ID` / `CF_APP_TOKEN`)
  and skips your SFU for 30 s before trying it again.
- **One SFU per room.** The first session in a room decides the SFU. Everyone who joins
  later goes to the same one, because tracks can't be pulled between two different SFUs.
  When the room empties, the choice is cleared.
- Either SFU can be left out. Own only means no fallback. Cloudflare only works like the
  original BVC.
- If your SFU dies in the middle of a call, people already in the room lose media and need
  to rejoin. Anyone who joins after that is moved to Cloudflare.

## Features (web v1)

- Accounts: register, log in, log out (username + password, stored in MySQL/MariaDB)
- Join with a room name (`/room/<name>` links are shareable)
- Camera/mic preview in the lobby, mute (`M`) and camera (`V`) toggles
- Switch microphone or camera during a call (arrow beside each button); the choice is remembered
- Screen sharing (with tab/system audio where the browser allows it), shown in a spotlight area
  - Modes: game/video (1080p 60 fps, up to 8 Mbps), lighter (720p 60 fps, 4 Mbps), text (1440p 30 fps, 5 Mbps).
    Sent as H.264 so the graphics card can encode it. The SFU sends that bitrate to **each** viewer.
- Speaking indicator, text chat with unread badge, join/leave notices

## Setup

1. Install Rust (stable) — https://rustup.rs
2. Own SFU: run [BSFU](../BSFU) and put its address and the same `SFU_APP_ID` /
   `SFU_APP_TOKEN` in `SFU_BASE_URL`, `SFU_APP_ID`, `SFU_APP_TOKEN`.
3. Optional Cloudflare fallback: in the Cloudflare dashboard go to
   **Realtime → Serverless SFU → Create application** and copy the **App ID** and
   **App Secret (token)** into `CF_APP_ID` / `CF_APP_TOKEN`.
4. Optional but recommended: **Realtime → TURN Server → Create**, copy the key ID and API
   token into `CF_TURN_KEY_ID` / `CF_TURN_KEY_TOKEN`. TURN relays media for people behind
   strict firewalls, whichever SFU the room uses.
5. Database: create an empty MySQL 8+ / MariaDB 10.5+ database and run
   [`server/migrations/001_auth.sql`](server/migrations/001_auth.sql) in it. Put the connection
   in `DB_HOST`, `DB_PORT`, `DB_USERNAME`, `DB_PASSWORD`, `DB_DATABASE`, and the path of the
   CA certificate in `CA_CERT` if your provider gives you one.
6. Create your `.env` (each section of `.env.example` says what it is for):

   ```shell
   cp .env.example .env
   ```

7. Run it from the project root:

   ```shell
   cargo run -p bvc-web
   ```

8. Open http://localhost:8080, create an account, join a room. To test with a second person,
   use another browser or a private window with a second account.

> Browsers only allow camera/mic on `https://` or `http://localhost`. To test from another
> device on your network, put the server behind HTTPS (e.g. `cloudflared tunnel --url http://localhost:8080`).

## Project layout

```
Cargo.toml            workspace (desktop app will be added as another member)
server/src/
  main.rs             router, static file serving, CORS
  config.rs           env config (database, own SFU, Cloudflare fallback, TURN)
  db.rs               database connection pool (TLS with CA_CERT)
  auth.rs             accounts, login sessions, login throttling
  sfu.rs              SFU HTTP client: own-first/Cloudflare-fallback, Cloudflare TURN
  api.rs              /api/config and /api/sessions/* proxy routes (per-session SFU routing)
  ws.rs               /api/rooms/{room}/ws presence, track announcements, chat
  state.rs            in-memory rooms (with their SFU) and sessions
web/
  index.html, css/style.css
  js/sfu.js           WebRTC + SFU client (push / pull / close tracks)
  js/app.js           lobby & call UI
server/migrations/    SQL to run in your database
```

## Accounts

- Passwords are stored as Argon2id hashes. A login lasts 30 days in an HttpOnly cookie, and the
  database only holds a SHA-256 of its token.
- After 10 failed logins for one username, or 30 from one address, within 15 minutes, more
  attempts get `429`. Behind a proxy or tunnel set `TRUST_PROXY=true`, otherwise all visitors
  count as one address.
- To block an account: `UPDATE users SET is_disabled = 1 WHERE username = '...';`
  (takes effect within 30 seconds; a call in progress isn't cut off).

## Backend API

Everything except `/api/auth/*` needs a login and answers `401` without one.

| Method | Route | Purpose |
|---|---|---|
| POST | `/api/auth/register` | Create an account (`username`, `password`, optional `displayName`) and log in |
| POST | `/api/auth/login` | Log in (`username`, `password`) |
| POST | `/api/auth/logout` | Log out this browser |
| GET  | `/api/auth/me` | The logged-in user |
| GET  | `/api/config` | ICE servers (Cloudflare STUN, plus TURN when configured) |
| POST | `/api/sessions/new?room=…` | Create an SFU session (on the room's SFU) |
| POST | `/api/sessions/{id}/tracks/new` | Push local tracks or pull remote ones |
| PUT  | `/api/sessions/{id}/renegotiate` | Send SDP answer after a pull |
| PUT  | `/api/sessions/{id}/tracks/close` | Stop tracks |
| GET  | `/api/sessions/{id}` | Session state |
| WS   | `/api/rooms/{room}/ws` | Room presence / signaling |

WebSocket messages (JSON, `type` field):
client → server `publish`, `unpublish`, `state`, `chat`, `ping`;
server → client `welcome`, `peer-joined`, `peer-updated`, `peer-left`, `chat`, `error`, `pong`.

An SFU session can only be changed by the account that created it. Rooms live in memory; restarting the server empties them.

## Desktop app (later)

A desktop client (e.g. Tauri, reusing `web/`) can set
`window.CALLAPP_API_BASE = "https://your-server"`, but the login cookie only works on the server's
own origin, so it will need a token-based login added first.

## TODO:

- Private rooms (any logged-in user who knows a room name can join)
- Changing or resetting a password
- Speaker selection, simulcast
- Reconnect after a dropped connection (currently returns you to the lobby)
