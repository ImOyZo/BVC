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
- If your SFU dies in the middle of a call, everyone's client notices the lost media and
  rejoins by itself, which moves the room to Cloudflare.

## Features (web v1)

- Accounts: register with an email and password; an admin approves the account before it can log in
- Password reset by email, over any SMTP provider
- Rooms: admins create them and add people. Everyone sees only the rooms they were added to, as
  boxes to click, with who is in the call right now
- Admin panel: approve or reject accounts, make admins, disable or delete accounts, change emails,
  create, rename and delete rooms, add and remove people. Also opens during a call
- Rejoins by itself after a network problem, without showing the person twice
- Camera/mic preview before joining, mute (`M`) and camera (`V`) toggles
- Switch microphone, speaker or camera during a call (arrow beside each button); the choice is remembered
- Screen sharing (with tab/system audio where the browser allows it), shown in a spotlight area, with
  its own volume
  - Modes: game/video (1080p, up to 60 fps and 8 Mbps), lighter (720p, up to 60 fps and 4 Mbps), text (1440p 30 fps, 5 Mbps).
    The browser may capture fewer frames: about 35 fps for a 1080p game in Chrome and Edge on our test PC.
    Sent as H.264 so the graphics card can encode it. The SFU sends that bitrate to **each** viewer.
- Speaking indicator, text chat with unread badge, join/leave notices
- Light and dark theme, and a layout for phones, tablets and desktops
- Windows and Android apps that update themselves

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
5. Database: create an empty MySQL 8+ / MariaDB 10.5+ database and run the files in
   [`server/migrations/`](server/migrations) in it, in order, each one once. Put the connection
   in `DB_HOST`, `DB_PORT`, `DB_USERNAME`, `DB_PASSWORD`, `DB_DATABASE`, and the path of the
   CA certificate in `CA_CERT` if your provider gives you one.
6. Optional: put your email provider's SMTP settings in `SMTP_*`, and the address people open
   BVC at in `PUBLIC_URL`. Without this, password reset is off.
7. Create your `.env` (each section of `.env.example` says what it is for):

   ```shell
   cp .env.example .env
   ```

8. Run it from the project root:

   ```shell
   cargo run -p bvc-web
   ```

9. Open http://localhost:8080 and create your account, then make it the first admin (from the
   folder with your `.env`):

   ```shell
   cargo run -p bvc-web -- make-admin you@example.com   # or: ./bvc-web make-admin you@example.com
   ```

10. Log in, open **Admin panel**, add a room, and go back to join it. To test with a second person,
    use another browser or a private window with a second account: an account can be in a room once.

> Browsers only allow camera/mic on `https://` or `http://localhost`. To test from another
> device on your network, put the server behind HTTPS (e.g. `cloudflared tunnel --url http://localhost:8080`).

## Project layout

```
Cargo.toml            workspace of the server
server/src/
  main.rs             router, static file serving, CORS
  config.rs           env config (database, own SFU, Cloudflare fallback, TURN)
  db.rs               database connection pool (TLS with CA_CERT)
  auth.rs             accounts, login sessions, login throttling, password resets
  mail.rs             SMTP
  admin.rs            admin panel API
  rooms.rs            room list and who may join
  sfu.rs              SFU HTTP client: own-first/Cloudflare-fallback, Cloudflare TURN
  api.rs              /api/config and /api/sessions/* proxy routes (per-session SFU routing)
  ws.rs               /api/rooms/{id}/ws presence, lost connections, track announcements, chat
  state.rs            who is in which room right now (with its SFU), SFU sessions
web/
  index.html, css/style.css
  js/sfu.js           WebRTC + SFU client (push / pull / close tracks)
  js/app.js           login, lobby & call UI, reconnecting
  js/admin.js         admin panel
  js/api.js           backend requests and small UI helpers
server/migrations/    SQL to run in your database
desktop/              Windows app (Tauri 2), with its own Cargo workspace
mobile/               Android app (Capacitor 6)
.github/workflows/    builds and releases both apps
```

## Desktop and Android apps

Both apps open your BVC server in their own window, so they need a server on `https://`. The web client
isn't inside them: after you update the server, the apps show the new version too. The apps themselves
update from your GitHub releases.

### Release on GitHub

Set up once, in the repository's **Settings → Secrets and variables → Actions**:

1. Create the key that signs the Android app, and choose a password for it (`keytool` comes with Java):

   ```shell
   keytool -genkeypair -keystore bvc.jks -alias bvc -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=BVC"
   base64 -w0 bvc.jks
   ```

   Keep `bvc.jks` and its password safe and out of git. Android only installs an update that is signed
   with the same key.
2. Create the key that signs updates of the Windows app, and choose a password for it:

   ```shell
   npx @tauri-apps/cli@2 signer generate -w bvc-update.key
   ```

   Keep `bvc-update.key` and its password safe too. Without them, installed Windows apps can't update.
3. Add these as repository variables and secrets:

   | | Name | Value |
   |---|---|---|
   | Variable | `BVC_SERVER_URL` | The address people open BVC at, like `https://call.example.com` |
   | Variable | `UPDATE_PUBLIC_KEY` | The text in `bvc-update.key.pub` |
   | Secret | `UPDATE_PRIVATE_KEY` | The text in `bvc-update.key` |
   | Secret | `UPDATE_PRIVATE_KEY_PASSWORD` | Its password |
   | Secret | `ANDROID_KEYSTORE` | The output of the `base64` command |
   | Secret | `ANDROID_KEYSTORE_PASSWORD` | The password of `bvc.jks` |

Then push a tag for each release. The version comes from the tag:

```shell
git tag v0.2.0
git push origin v0.2.0
```

The workflow builds `BVC_0.2.0_x64-setup.exe` and `BVC_0.2.0.apk` and puts them on the **Releases** page.
To only try the build, use **Actions → Release → Run workflow** and download the files from the run.

### Updates

Installed apps update to the release that GitHub marks as **Latest**. The repository has to be public,
because the apps download from it without a login.

- **Windows:** looks for an update each time it starts, installs it and opens again. This takes a few
  seconds.
- **Android:** looks when you open the app, at most once an hour and never during a call, and asks before
  it updates. The first time, Android wants you to allow BVC to install apps.

Trial builds and apps you build yourself don't update.

### Build on your computer

```shell
# Windows app, needs Rust and Node. The installer ends up in target/release/bundle/nsis/
cd desktop
npx @tauri-apps/cli@2 build

# Android app, needs Node, JDK 17 and the Android SDK. Run it on an emulator or a phone
cd mobile
npm ci
BVC_SERVER_URL=https://call.example.com npm run android:add
cd android && ./gradlew installDebug
```

### Good to know

- Windows app built without `BVC_SERVER_URL`: it asks for the address once. To change it, restart the
  app and click the address while it says "Connecting…".
- The installer isn't code-signed, so Windows SmartScreen warns the first time.
- The Android app can watch a shared screen but not share its own.
- A call in the Android app goes on while the phone is locked or another app is open, but the camera
  pauses. If the phone still ends calls, set BVC's battery use to **Unrestricted** in Android's settings.
- In a phone's browser, locking the screen can still end the call. Use the app there.

## Accounts

- Passwords are stored as Argon2id hashes. A login lasts 30 days in an HttpOnly cookie, and the
  database only holds a SHA-256 of its token.
- After 10 failed logins for one email, or 30 from one address, within 15 minutes, more
  attempts get `429`. Behind a proxy or tunnel set `TRUST_PROXY=true`, otherwise all visitors
  count as one address.
- New accounts can't log in until an admin approves them. The first admin is made with
  `bvc-web make-admin EMAIL`. The email address itself isn't verified, so approve people you know.
- A reset link works once, for one hour, and an account can ask for 3 per hour. Using it logs out
  every device. The reset page answers the same for emails without an account.
- Disabling or deleting an account, or removing someone from a room, also ends their call.
- Admins can join every room. They can't disable, delete or demote themselves, so one is always left.

**Updating from the username version:** run `002_email_rooms_admin.sql`. Old accounts stay approved
but have no email yet, so they can't log in. Set yours in the database, then run `make-admin`:
`UPDATE users SET email = 'you@example.com' WHERE username = 'yourname';`
You can set the others in the admin panel.

## Lost connections

- The server pings every 5 s and treats 15 s of silence as a lost connection. The person is shown as
  "Reconnecting…" for another 15 s and then removed.
- The client reconnects by itself, also when only the audio/video connection died, and continues a
  running screen share. The new connection takes the old one's place, so nobody is shown twice.
- An account can be in a room once. Joining from another tab or device ends the older one.

## Backend API

Everything except `/api/auth/*` needs a login and answers `401` without one.

| Method | Route | Purpose |
|---|---|---|
| POST | `/api/auth/register` | Create an account (`email`, `password`, `displayName`), waiting for approval |
| POST | `/api/auth/login` | Log in (`email`, `password`) |
| POST | `/api/auth/forgot` | Email a password reset link (`email`) |
| POST | `/api/auth/reset` | Set a new password (`token`, `password`) |
| POST | `/api/auth/logout` | Log out this browser |
| GET  | `/api/auth/me` | The logged-in user |
| GET  | `/api/config` | ICE servers (Cloudflare STUN, plus TURN when configured) |
| GET  | `/api/rooms` | Rooms you can join, and who is in them |
| POST | `/api/sessions/new?room={id}` | Create an SFU session (you must be in the room) |
| POST | `/api/sessions/{id}/tracks/new` | Push local tracks or pull remote ones |
| PUT  | `/api/sessions/{id}/renegotiate` | Send SDP answer after a pull |
| PUT  | `/api/sessions/{id}/tracks/close` | Stop tracks |
| GET  | `/api/sessions/{id}` | Session state |
| WS   | `/api/rooms/{id}/ws?client=…&rejoin=…` | Room presence / signaling |
| GET  | `/api/admin/overview` | All accounts and rooms (admins only, like the rest below) |
| PATCH, DELETE | `/api/admin/users/{id}` | `approve`, `isAdmin`, `disabled`, `email`; or delete |
| POST | `/api/admin/rooms` | Create a room (`name`) |
| PATCH, DELETE | `/api/admin/rooms/{id}` | Rename (`name`) or delete |
| PUT, DELETE | `/api/admin/rooms/{id}/members/{user}` | Give or take away access |

WebSocket messages (JSON, `type` field):
client → server `publish`, `unpublish`, `state`, `chat`, `ping`;
server → client `welcome`, `peer-joined`, `peer-replaced`, `peer-updated`, `peer-left`, `chat`, `error`,
`pong`, `bye` (you are out, don't reconnect).

An SFU session can only be changed by the account that created it. Who is in a call lives in memory;
after a server restart everyone rejoins by themselves.

## TODO:

- Changing a password while logged in
- Automatically set first registered user as an admin
- Simulcast
- Volume for each person's voice
- Test higher bit-rate limit
- Desktop app for macOS and Linux
- Android: screen sharing, own app icon
- Store message and allow user to send message without joining the voice room
