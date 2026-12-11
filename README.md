# BVC (Bnetot Video/Voice Call) — voice & video calls using Cloudflare Realtime SFU

A Meet-style call app: a **Rust (axum) backend** plus a **web client** (plain JS, no build step).
Media (audio, video, screen share) flows between each browser and **Cloudflare's SFU** directly;
the Rust server only holds the secret Cloudflare token and tells everyone in a room who is there.

```
 Browser ──HTTP /api/sessions/*──▶ Rust server ──Bearer token──▶ Cloudflare SFU API
    │      ◀──WebSocket /api/rooms/{room}/ws (presence, tracks, chat)
    └══════════ WebRTC media (UDP) ══════════▶ Cloudflare SFU
```

## Features (web v1)

- Join with just a username and a room name (`/room/<name>` links are shareable)
- Camera/mic preview in the lobby, mute (`M`) and camera (`V`) toggles
- Screen sharing (with tab/system audio where the browser allows it), shown in a spotlight area
- Speaking indicator, text chat with unread badge, join/leave notices

## Setup

1. Install Rust (stable) — https://rustup.rs
2. In the Cloudflare dashboard go to **Realtime → Serverless SFU → Create application**.
   Copy the **App ID** and **App Secret (token)**.
3. Optional but recommended: **Realtime → TURN Server → Create**, copy the key ID and API token.
   TURN lets people behind strict firewalls connect.
4. Create your `.env`:

   ```powershell
   Copy-Item .env.example .env
   ```

   and fill in `CF_APP_ID`, `CF_APP_TOKEN` (and the `CF_TURN_*` values if you made a TURN key).
5. Run it from the project root:

   ```powershell
   cargo run -p callapp-server
   ```

6. Open http://localhost:8080, pick a name, join a room. Open a second browser window
   (or another device) to the same room to test.

> Browsers only allow camera/mic on `https://` or `http://localhost`. To test from another
> device on your network, put the server behind HTTPS (e.g. `cloudflared tunnel --url http://localhost:8080`).

## Project layout

```
Cargo.toml            workspace (desktop app will be added as another member)
server/src/
  main.rs             router, static file serving, CORS
  config.rs           env config
  cloudflare.rs       Cloudflare SFU + TURN HTTP client
  api.rs              /api/config and /api/sessions/* proxy routes
  ws.rs               /api/rooms/{room}/ws presence, track announcements, chat
  state.rs            in-memory rooms and sessions
web/
  index.html, css/style.css
  js/sfu.js           WebRTC + Cloudflare SFU client (push / pull / close tracks)
  js/app.js           lobby & call UI
```

## Backend API

| Method | Route | Purpose |
|---|---|---|
| GET  | `/api/config` | ICE servers (Cloudflare STUN, plus TURN when configured) |
| POST | `/api/sessions/new` | Create a Cloudflare SFU session |
| POST | `/api/sessions/{id}/tracks/new` | Push local tracks or pull remote ones |
| PUT  | `/api/sessions/{id}/renegotiate` | Send SDP answer after a pull |
| PUT  | `/api/sessions/{id}/tracks/close` | Stop tracks |
| GET  | `/api/sessions/{id}` | Session state |
| WS   | `/api/rooms/{room}/ws?username=…` | Room presence / signaling |

WebSocket messages (JSON, `type` field):
client → server `publish`, `unpublish`, `state`, `chat`, `ping`;
server → client `welcome`, `peer-joined`, `peer-updated`, `peer-left`, `chat`, `error`, `pong`.

The server only proxies sessions it created itself, so the API can't be used to poke
arbitrary Cloudflare sessions. Rooms live in memory; restarting the server empties them.

## Desktop app (later)

The API and WebSocket are client-agnostic and CORS is open, so a desktop client
(e.g. Tauri, reusing `web/`) can set `window.CALLAPP_API_BASE = "https://your-server"` and work as is.

## TODO:

- Real accounts/auth (anyone who knows a room name can join)
- Device picker (mic/camera/speaker selection), simulcast/bandwidth adaptation
- Reconnect after a dropped connection (currently returns you to the lobby)
