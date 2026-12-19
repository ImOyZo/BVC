# Changelog

Changes to BVC, newest first. Entries are grouped by date, with the commit each change came in and
the release tag if there is one.

## Unreleased

Speaker choice, screen volume, admin panel during a call, smoother game sharing

### Added

- Choose the speaker for the call, in the menu beside the microphone button. The choice is remembered,
  and the default speaker takes over while yours is unplugged. Phones choose the speaker themselves.
- Volume slider and mute button on a shared screen that has sound. Remembered for each person.
- Admins can open the admin panel during a call. It takes the place of the videos, and the call goes on.

### Changed

- On a slow connection, a shared game gets blurrier instead of smaller or choppier.

### Fixed

- A shared game no longer looks like a slideshow. It ran at about 10 fps and in a small size for the
  first half minute, also on a fast connection.

## 2026-12-17, v0.1.0

New design, Windows and Android apps (`16784cf`, `88d944a`)

### Added

- Windows app (`desktop/`) and Android app (`mobile/`). Both open your BVC server in their own window.
- GitHub workflow that builds both apps and publishes them when you push a version tag.
- Both apps update themselves from the GitHub releases: Windows when it starts, Android after asking.
- Only one window of the Windows app. Starting it again brings the open one to the front.
- Light and dark theme. It follows the system until you pick one in the lobby or admin panel.
- Time in the call, shown at the top of the call.
- The Android app shows a notification during a call. Tap it to go back to the call.
- Button to show the password while typing it.

### Changed

- New design for every page, with layouts for phones, tablets and desktops.
- Room boxes show the people in the call as small avatars, and the admin panel shows avatars and counts.
- The screen share button is hidden where the browser can't share the screen, like on phones.
- The browser asks for the microphone and camera one after the other instead of both at once. The
  Android app needs this.
- Animations are off for people who turned them off in their system.
- Locking a phone shows your camera as off to the others, because phones stop the camera then.

### Fixed

- Locking the phone or opening another app no longer ends a call in the Android app.
- After you unlock a phone, a lost connection is noticed within 4 seconds.

## 2026-12-16

Email accounts, admin panel and rooms (`e09b6dd`)

### Upgrading

- Run `server/migrations/002_email_rooms_admin.sql` once, after `001_auth.sql`.
- Update the server program and the `web` folder together. Old and new versions don't work with
  each other.
- Accounts from the username version stay approved but need an email before they can log in.
  See "Updating from the username version" in the [README](README.md#accounts).
- Make the first admin with `bvc-web make-admin EMAIL`.
- New optional settings: `SMTP_*` and `PUBLIC_URL`. Password reset is off without them.

### Added

- Admin panel: approve or reject accounts, make admins, disable or delete accounts, change emails,
  create, rename and delete rooms, and add or remove people.
- Password reset by email, over any SMTP provider. A link works once, for one hour, and using it
  logs out every device.
- The lobby shows your rooms as boxes to click, with who is in the call right now.
- Automatic rejoin after a network problem or a server restart. A running screen share continues.

### Changed

- Accounts register and log in with an email instead of a username.
- New accounts can't log in until an admin approves them.
- Only admins create rooms, and people see only the rooms they were added to. Before, anyone logged
  in could join any room by typing its name. Admins can join every room.
- An account can be in a room once. Joining from another tab or device ends the older connection.
- Disabling or deleting an account, or removing someone from a room, also ends their call.
- The server refuses to start, with a clear message, when the database migrations are missing.

### Fixed

- People no longer show up twice when they rejoin after losing their connection.
- When the SFU dies during a call, everyone rejoins by themselves instead of having to do it by hand.

## 2026-12-14

Device choice and better screen sharing (`92b18c1`)

### Added

- Switch microphone or camera during a call, with the arrow beside each button. The choice is
  remembered.
- Screen share modes: game or video (1080p, 60 fps, up to 8 Mbps), slower internet (720p, 60 fps, up
  to 4 Mbps), and text or apps (up to 1440p, 30 fps, up to 5 Mbps).

### Changed

- Screen shares are sent as H.264 where the browser supports it, so the graphics card can encode them.

### Fixed

- Screen shares in the two 60 fps modes no longer stay small after the first seconds when the
  connection is fast enough for full size.

## 2026-12-12

Accounts (`de9ad9b`)

### Upgrading

- A MySQL 8+ or MariaDB 10.5+ database is now required. Run `server/migrations/001_auth.sql` and set
  `DB_*` in `.env` (and `CA_CERT` if your provider gives you a certificate).
- Set `TRUST_PROXY=true` when BVC is behind your own proxy or tunnel.

### Added

- Register, log in and log out with a username and password. Joining a call now needs an account.
- Passwords are stored as Argon2id hashes, and a login lasts 30 days.
- Limits on failed logins, per username and per address.

Join and leave sounds (`38a1e9f`)

### Added

- Sounds when someone joins, leaves, or you lose the connection.

## 2026-12-11

Own SFU with Cloudflare as fallback (`637c319`)

### Added

- BVC can use your own self-hosted SFU (BSFU), set with `SFU_BASE_URL`, `SFU_APP_ID` and `SFU_APP_TOKEN`.

### Changed

- Self-hosted SFU is tried first, and Cloudflare is used when it is down. Either one can be left out.
- Everyone in a room uses the same SFU.
- The server package is now called `bvc-web` (it was `callapp-server`).

First version (`59bf35e`)

### Added

- Voice and video calls in the browser over Cloudflare's SFU, with a Rust backend.
- Join with a name and a room name, with shareable `/room/<name>` links.
- Camera and microphone preview, mute (`M`) and camera (`V`) buttons.
- Screen sharing, with tab or system audio where the browser allows it.
- Speaking indicator, text chat, and join and leave notices.
- Optional Cloudflare TURN relay for people behind strict firewalls.
