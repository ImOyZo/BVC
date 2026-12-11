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

- Join with just a username and a room name (`/room/<name>` links are shareable)
- Camera/mic preview in the lobby, mute (`M`) and camera (`V`) toggles
- Screen sharing (with tab/system audio where the browser allows it), shown in a spotlight area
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
5. Create your `.env` (each section of `.env.example` says what it is for):

   ```shell
   cp .env.example .env
   ```

6. Run it from the project root:

   ```shell
   cargo run -p bvc-web
   ```

7. Open http://localhost:8080, pick a name, join a room. Open a second browser window
   (or another device) to the same room to test.

> Browsers only allow camera/mic on `https://` or `http://localhost`. To test from another
> device on your network, put the server behind HTTPS (e.g. `cloudflared tunnel --url http://localhost:8080`).

## Project layout

```
Cargo.toml            workspace (desktop app will be added as another member)
server/src/
  main.rs             router, static file serving, CORS
  config.rs           env config (own SFU, Cloudflare fallback, TURN)
  sfu.rs              SFU HTTP client: own-first/Cloudflare-fallback, Cloudflare TURN
  api.rs              /api/config and /api/sessions/* proxy routes (per-session SFU routing)
  ws.rs               /api/rooms/{room}/ws presence, track announcements, chat
  state.rs            in-memory rooms (with their SFU) and sessions
web/
  index.html, css/style.css
  js/sfu.js           WebRTC + SFU client (push / pull / close tracks)
  js/app.js           lobby & call UI
```

## Backend API

| Method | Route | Purpose |
|---|---|---|
| GET  | `/api/config` | ICE servers (Cloudflare STUN, plus TURN when configured) |
| POST | `/api/sessions/new?room=…` | Create an SFU session (on the room's SFU) |
| POST | `/api/sessions/{id}/tracks/new` | Push local tracks or pull remote ones |
| PUT  | `/api/sessions/{id}/renegotiate` | Send SDP answer after a pull |
| PUT  | `/api/sessions/{id}/tracks/close` | Stop tracks |
| GET  | `/api/sessions/{id}` | Session state |
| WS   | `/api/rooms/{room}/ws?username=…` | Room presence / signaling |

WebSocket messages (JSON, `type` field):
client → server `publish`, `unpublish`, `state`, `chat`, `ping`;
server → client `welcome`, `peer-joined`, `peer-updated`, `peer-left`, `chat`, `error`, `pong`.

The server only proxies sessions it created itself, so the API can't be used to poke
arbitrary SFU sessions. Rooms live in memory; restarting the server empties them.

## Desktop app (later)

The API and WebSocket are client-agnostic and CORS is open, so a desktop client
(e.g. Tauri, reusing `web/`) can set `window.CALLAPP_API_BASE = "https://your-server"` and work as is.

## TODO:

- Real accounts/auth (anyone who knows a room name can join)
- Device picker (mic/camera/speaker selection), simulcast/bandwidth adaptation
- Reconnect after a dropped connection (currently returns you to the lobby)
