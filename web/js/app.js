import { SfuClient, setDegradation } from "./sfu.js";

// The desktop app can set this before loading to point at a hosted backend.
const API_BASE = window.CALLAPP_API_BASE ?? "";
const $ = (id) => document.getElementById(id);

// ---------------------------------------------------------------- icons
const svg = (body) =>
  `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;
const MIC = '<path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3z"/><path d="M19 10v2a7 7 0 0 1-14 0v-2"/><line x1="12" y1="19" x2="12" y2="22"/>';
const CAM = '<rect x="2" y="6" width="14" height="12" rx="2"/><path d="M22 8l-6 4 6 4V8z"/>';
const SLASH = '<line x1="3" y1="3" x2="21" y2="21"/>';
const ICON = {
  mic: svg(MIC),
  micOff: svg(MIC + SLASH),
  cam: svg(CAM),
  camOff: svg(CAM + SLASH),
  screen: svg('<rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/>'),
  arrow: svg('<path d="M6 15l6-6 6 6"/>'),
  chat: svg('<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>'),
  leave: svg('<path d="M10.7 13.3a16 16 0 0 0 3.4 2.6l1.3-1.3a2 2 0 0 1 2.1-.4 12.8 12.8 0 0 0 2.8.7 2 2 0 0 1 1.7 2v3a2 2 0 0 1-2.2 2 19.8 19.8 0 0 1-8.6-3.1 19.4 19.4 0 0 1-6-6A19.8 19.8 0 0 1 2.1 4.2 2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7 12.8 12.8 0 0 0 .7 2.8 2 2 0 0 1-.5 2.1L8.1 9.9"/><line x1="22" y1="2" x2="2" y2="22"/>'),
};

// ---------------------------------------------------------------- helpers
function toast(text, isError = false) {
  const el = document.createElement("div");
  el.className = "toast" + (isError ? " err" : "");
  el.textContent = text;
  $("toasts").append(el);
  setTimeout(() => el.remove(), 3600);
}

function colorFor(name) {
  let h = 0;
  for (const c of name) h = (h * 31 + c.charCodeAt(0)) % 360;
  return `hsl(${h} 55% 45%)`;
}

const AUDIO_CONSTRAINTS = { echoCancellation: true, noiseSuppression: true, autoGainControl: true };
const VIDEO_CONSTRAINTS = { width: { ideal: 1280 }, height: { ideal: 720 }, frameRate: { ideal: 30 } };

// Chosen devices are remembered in localStorage (micId / camId).
const DEVICES = {
  audio: { saved: "micId", list: "audioinput", menu: "mic-menu", name: "Microphone" },
  video: { saved: "camId", list: "videoinput", menu: "cam-menu", name: "Camera" },
};

/** Open the mic or camera. Without `exactId`, the saved device if present, else the default. */
async function acquire(kind, exactId) {
  const saved = localStorage[DEVICES[kind].saved];
  const deviceId = exactId ? { exact: exactId } : saved ? { ideal: saved } : undefined;
  try {
    const s = await navigator.mediaDevices.getUserMedia({
      [kind]: { ...(kind === "audio" ? AUDIO_CONSTRAINTS : VIDEO_CONSTRAINTS), ...(deviceId && { deviceId }) },
    });
    return s.getTracks()[0];
  } catch (e) {
    console.warn(`getUserMedia(${kind}) failed`, e);
    return null;
  }
}

// ---------------------------------------------------------------- local media
const prefs = { micOn: localStorage.micOn !== "false", camOn: localStorage.camOn !== "false" };
const local = { audio: null, video: null };
let audioTx = null; // RTCRtpTransceiver for mic, set once in the call
let videoTx = null; // RTCRtpTransceiver for camera
let selfTile = null;

function renderToggle(btn, on, onIcon, offIcon) {
  btn.innerHTML = on ? onIcon : offIcon;
  btn.classList.toggle("off", !on);
}

function renderMediaButtons() {
  for (const id of ["preview-mic", "btn-mic"]) renderToggle($(id), prefs.micOn, ICON.mic, ICON.micOff);
  for (const id of ["preview-cam", "btn-cam"]) renderToggle($(id), prefs.camOn, ICON.cam, ICON.camOff);
  $("preview-off").classList.toggle("hidden", prefs.camOn && !!local.video);
  const pv = $("preview-video");
  pv.srcObject = local.video ? new MediaStream([local.video]) : null;
  if (selfTile) {
    selfTile.setMic(prefs.micOn);
    selfTile.setCam(prefs.camOn && !!local.video);
    selfTile.video.srcObject = local.video ? new MediaStream([local.video]) : null;
  }
  localStorage.micOn = prefs.micOn;
  localStorage.camOn = prefs.camOn;
}

async function toggleMic() {
  prefs.micOn = !prefs.micOn;
  if (prefs.micOn && !local.audio) {
    local.audio = await acquire("audio");
    if (!local.audio) {
      prefs.micOn = false;
      toast("Microphone not available or permission denied", true);
    } else if (audioTx) {
      await audioTx.sender.replaceTrack(local.audio);
      if (selfTile) speaking.watch("self", local.audio, selfTile.el);
    }
  }
  if (local.audio) local.audio.enabled = prefs.micOn;
  renderMediaButtons();
  sendState();
}

async function toggleCam() {
  if (prefs.camOn) {
    prefs.camOn = false;
    local.video?.stop();
    local.video = null;
    if (videoTx) await videoTx.sender.replaceTrack(null);
  } else {
    const t = await acquire("video");
    if (!t) {
      toast("Camera not available or permission denied", true);
      return;
    }
    local.video = t;
    prefs.camOn = true;
    if (videoTx) await videoTx.sender.replaceTrack(t);
  }
  renderMediaButtons();
  sendState();
}

// ---------------------------------------------------------------- device menus
let switching = false;

async function renderDevices(kind) {
  const { saved, list, menu, name } = DEVICES[kind];
  const all = await navigator.mediaDevices.enumerateDevices().catch(() => []);
  // Ids are blank until the browser has permission. "communications" is a Windows duplicate.
  const devices = all.filter((d) => d.kind === list && d.deviceId && d.deviceId !== "communications");
  const current = local[kind]?.getSettings().deviceId ?? localStorage[saved];
  const items = devices.map((d, i) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "device";
    b.setAttribute("role", "menuitemradio");
    b.setAttribute("aria-checked", d.deviceId === current);
    b.textContent = d.label || `${name} ${i + 1}`;
    b.disabled = switching;
    b.onclick = () => chooseDevice(kind, d.deviceId);
    return b;
  });
  if (!items.length) {
    const p = document.createElement("p");
    p.textContent = `No ${name.toLowerCase()} found, or permission was denied`;
    items.push(p);
  }
  $(menu).replaceChildren(...items);
}

/** Use another mic or camera. If it's off, the choice applies when it is turned on. */
async function chooseDevice(kind, id) {
  if (switching) return;
  const { saved, menu, name } = DEVICES[kind];
  toggleMenu(menu, false);
  const old = local[kind];
  if (!old) {
    localStorage[saved] = id;
    return;
  }
  if (old.getSettings().deviceId === id) return;

  switching = true;
  try {
    try { await sfuReady; } catch { /* no media connection; still switch locally */ }
    // Close the old device first: phones and some browsers can't open two at once.
    old.stop();
    let track = await acquire(kind, id);
    if (track) {
      localStorage[saved] = id;
    } else {
      toast(`Could not use that ${name.toLowerCase()}`, true);
      track = await acquire(kind); // back to the previous one
    }
    if (kind === "video" && !prefs.camOn) { // turned off while switching
      track?.stop();
      track = null;
    }
    local[kind] = track;
    if (!track) prefs[kind === "audio" ? "micOn" : "camOn"] = false;
    if (kind === "audio") {
      if (track) track.enabled = prefs.micOn;
      if (track && selfTile) speaking.watch("self", track, selfTile.el);
    }
    await (kind === "audio" ? audioTx : videoTx)?.sender.replaceTrack(track);
  } finally {
    switching = false;
    renderMediaButtons();
    sendState();
  }
}

// ---------------------------------------------------------------- speaking indicator
const speaking = {
  ctx: null,
  items: new Map(), // key -> { analyser, el, buf }
  start() {
    this.ctx = new AudioContext();
    setInterval(() => {
      for (const it of this.items.values()) {
        it.analyser.getByteTimeDomainData(it.buf);
        let sum = 0;
        for (const v of it.buf) sum += (v - 128) ** 2;
        const rms = Math.sqrt(sum / it.buf.length);
        it.el.classList.toggle("speaking", rms > 6 && it.enabled());
      }
    }, 150);
  },
  watch(key, track, el, enabled = () => track.enabled) {
    if (!this.ctx) return;
    this.unwatch(key);
    const src = this.ctx.createMediaStreamSource(new MediaStream([track]));
    const analyser = this.ctx.createAnalyser();
    analyser.fftSize = 512;
    src.connect(analyser);
    this.items.set(key, { analyser, src, el, enabled, buf: new Uint8Array(analyser.fftSize) });
  },
  unwatch(key) {
    const it = this.items.get(key);
    if (!it) return;
    it.src.disconnect();
    it.el.classList.remove("speaking");
    this.items.delete(key);
  },
};

// ---------------------------------------------------------------- notification sounds
// Short chimes synthesized with Web Audio, so no sound files are needed.
const sounds = {
  ctx: null,
  // Create/resume the context from a click (join / leave) so browsers allow playback.
  unlock() {
    this.ctx ??= new AudioContext();
    if (this.ctx.state === "suspended") this.ctx.resume();
  },
  /** Play notes in sequence: [frequencyHz, durationSec][] */
  play(notes, { type = "sine", volume = 0.18 } = {}) {
    if (!this.ctx) return;
    let t = this.ctx.currentTime + 0.01;
    for (const [freq, dur] of notes) {
      const osc = this.ctx.createOscillator();
      const gain = this.ctx.createGain();
      osc.type = type;
      osc.frequency.value = freq;
      gain.gain.setValueAtTime(0, t);
      gain.gain.linearRampToValueAtTime(volume, t + 0.015);
      gain.gain.exponentialRampToValueAtTime(0.0001, t + dur);
      osc.connect(gain).connect(this.ctx.destination);
      osc.start(t);
      osc.stop(t + dur + 0.02);
      t += dur * 0.75;
    }
  },
  join() { this.play([[660, 0.14], [880, 0.22]]); },          // rising: someone (or you) joined
  leave() { this.play([[880, 0.14], [587, 0.24]]); },         // falling: someone (or you) left
  disconnect() { this.play([[392, 0.18], [330, 0.18], [262, 0.35]], { type: "triangle", volume: 0.22 }); },
};

// ---------------------------------------------------------------- tiles & layout
function createTile(name, { self = false, screen = false } = {}) {
  const el = document.createElement("div");
  el.className = "tile" + (self ? " self" : "") + (screen ? " screen" : "");
  el.innerHTML = `<video autoplay playsinline muted></video>
    <div class="avatar"><span></span></div>
    <div class="name"><span class="mic"></span><span class="label"></span></div>`;
  const video = el.querySelector("video");
  const avatar = el.querySelector(".avatar span");
  avatar.textContent = (name.trim()[0] || "?").toUpperCase();
  avatar.style.background = colorFor(name);
  el.querySelector(".label").textContent = screen ? `${name}'s screen` : self ? `${name} (you)` : name;
  const micEl = el.querySelector(".mic");
  (screen ? $("spotlight") : $("grid")).append(el);
  updateLayout();
  return {
    el,
    video,
    setMic(on) { micEl.innerHTML = on || screen ? "" : ICON.micOff; },
    setCam(on) { el.classList.toggle("cam-off", !on); },
    remove() { el.remove(); updateLayout(); },
  };
}

function updateLayout() {
  const n = $("grid").children.length;
  const cols = n <= 1 ? 1 : n <= 4 ? 2 : n <= 9 ? 3 : 4;
  $("grid").style.setProperty("--cols", cols);
  $("stage").classList.toggle("has-spotlight", $("spotlight").children.length > 0);
  $("people-count").textContent = `${peers.size + 1} in call`;
}

// ---------------------------------------------------------------- call state
let ws = null;
let sfu = null;
let selfId = null;
let roomName = null;
let myName = null;
let sfuReady = null;
let screenShare = null; // { stream, mids, trackNames, tile }
let screenCounter = 0;
let leaving = false;

/** peerId -> { info, tile, audioEl, screenTile, screenAudioEl, pulled: Map<trackName,{mid,kind}>, chain, retries } */
const peers = new Map();
/** mid -> { peerId, kind } for tracks we receive */
const midMap = new Map();

function send(msg) {
  if (ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify(msg));
}
function sendState() {
  send({ type: "state", micOn: prefs.micOn && !!local.audio, camOn: prefs.camOn && !!local.video });
}

async function joinCall(room) {
  myName = me.displayName;
  roomName = room;
  history.replaceState(null, "", `/room/${encodeURIComponent(room)}`);

  const cfg = await api("GET", "/config");

  const wsUrl = new URL(`${API_BASE || location.origin}/api/rooms/${encodeURIComponent(room)}/ws`);
  wsUrl.protocol = wsUrl.protocol === "https:" ? "wss:" : "ws:";
  ws = new WebSocket(wsUrl);

  await new Promise((resolve, reject) => {
    ws.onopen = resolve;
    ws.onerror = () => reject(new Error("Could not connect to the server"));
  });
  ws.onerror = null;
  ws.onclose = () => {
    if (leaving) return;
    leaving = true;
    sounds.disconnect();
    toast("Disconnected from the server", true);
    setTimeout(() => location.assign(`/room/${encodeURIComponent(roomName)}`), 1500);
  };
  ws.onmessage = (e) => handleServerMsg(JSON.parse(e.data), cfg);
  setInterval(() => send({ type: "ping" }), 25000);

  // Switch UI.
  $("lobby").classList.add("hidden");
  $("call").classList.remove("hidden");
  $("room-name").textContent = room;
  speaking.start();
  sounds.join();
  selfTile = createTile(myName, { self: true });
  renderMediaButtons();
  if (local.audio) speaking.watch("self", local.audio, selfTile.el);
}

async function setupSfu(cfg) {
  sfu = new SfuClient({ apiBase: API_BASE, iceServers: cfg.iceServers, onTrack, room: roomName });
  sfu.pc.addEventListener("iceconnectionstatechange", () => {
    if (sfu.pc.iceConnectionState === "failed") toast("Media connection failed", true);
  });
  await sfu.connect();
  if (local.audio) local.audio.enabled = prefs.micOn;
  const pushed = await sfu.pushTracks([
    { track: local.audio, kind: "audio", trackName: `${selfId}-audio` },
    { track: local.video, kind: "video", trackName: `${selfId}-video` },
  ]);
  audioTx = pushed[0].transceiver;
  videoTx = pushed[1].transceiver;
  await sfu.waitForConnected();
  send({
    type: "publish",
    sessionId: sfu.sessionId,
    tracks: [
      { trackName: `${selfId}-audio`, kind: "audio" },
      { trackName: `${selfId}-video`, kind: "video" },
    ],
  });
  sendState();
}

function handleServerMsg(msg, cfg) {
  switch (msg.type) {
    case "welcome":
      selfId = msg.selfId;
      sfuReady = setupSfu(cfg).catch((e) => {
        console.error(e);
        toast(`Could not start media: ${e.message}`, true);
        throw e;
      });
      for (const info of msg.peers) queueSync(addPeer(info));
      break;
    case "peer-joined":
      addPeer(msg.peer);
      sounds.join();
      toast(`${msg.peer.username} joined`);
      break;
    case "peer-updated": {
      const peer = peers.get(msg.peer.id) ?? addPeer(msg.peer);
      peer.info = msg.peer;
      applyInfo(peer);
      queueSync(peer);
      break;
    }
    case "peer-left":
      removePeer(msg.peerId);
      break;
    case "chat":
      appendChat(msg.from, msg.text, msg.ts);
      break;
    case "error":
      toast(msg.message, true);
      break;
  }
}

function addPeer(info) {
  const tile = createTile(info.username);
  const audioEl = new Audio();
  audioEl.autoplay = true;
  const peer = {
    info, tile, audioEl,
    screenTile: null, screenAudioEl: null,
    pulled: new Map(), chain: Promise.resolve(), retries: 0,
  };
  peers.set(info.id, peer);
  applyInfo(peer);
  updateLayout();
  return peer;
}

function applyInfo(peer) {
  peer.tile.setMic(peer.info.micOn);
  peer.tile.setCam(peer.info.camOn);
}

function removePeer(id) {
  const peer = peers.get(id);
  if (!peer) return;
  peers.delete(id);
  const mids = [...peer.pulled.values()].map((p) => p.mid);
  for (const [, p] of peer.pulled) detach(peer, p.kind);
  peer.pulled.clear();
  mids.forEach((m) => midMap.delete(m));
  sfu?.closeTracks(mids).catch((e) => console.warn("close tracks", e));
  speaking.unwatch(id);
  peer.audioEl.srcObject = null;
  peer.tile.remove();
  updateLayout();
  sounds.leave();
  toast(`${peer.info.username} left`);
}

// Pull/close a peer's tracks so what we receive matches what they publish.
function queueSync(peer) {
  peer.chain = peer.chain.then(() => syncPeer(peer)).catch((e) => console.warn("sync", e));
}

async function syncPeer(peer) {
  try { await sfuReady; } catch { return; }
  if (peers.get(peer.info.id) !== peer) return;
  const { sessionId, tracks } = peer.info;
  const wanted = sessionId ? tracks : [];
  const wantedNames = new Set(wanted.map((t) => t.trackName));

  const toClose = [];
  for (const [name, p] of peer.pulled) {
    if (!wantedNames.has(name)) {
      toClose.push(p.mid);
      peer.pulled.delete(name);
      midMap.delete(p.mid);
      detach(peer, p.kind);
    }
  }
  if (toClose.length) await sfu.closeTracks(toClose);

  const toPull = wanted.filter((t) => !peer.pulled.has(t.trackName));
  if (!toPull.length) return;

  const results = await sfu.pullTracks(
    toPull.map((t) => ({ sessionId, trackName: t.trackName })),
    (mid, r) => {
      const t = toPull.find((x) => x.trackName === r.trackName);
      midMap.set(mid, { peerId: peer.info.id, kind: t.kind });
      peer.pulled.set(t.trackName, { mid, kind: t.kind });
    }
  );

  // Peer left while we were pulling: drop what we just added.
  if (peers.get(peer.info.id) !== peer) {
    const mids = [...peer.pulled.values()].map((p) => p.mid);
    peer.pulled.clear();
    await sfu.closeTracks(mids);
    return;
  }

  const failed = results.filter((r) => r.error);
  if (failed.length && peer.retries < 5) {
    peer.retries++;
    console.warn("pull failed, retrying", failed);
    setTimeout(() => queueSync(peer), 1000 * peer.retries);
  } else {
    peer.retries = 0;
  }
}

function onTrack(track, mid) {
  const m = midMap.get(mid);
  const peer = m && peers.get(m.peerId);
  if (!peer) return;
  switch (m.kind) {
    case "audio":
      peer.audioEl.srcObject = new MediaStream([track]);
      peer.audioEl.play().catch(() => {});
      speaking.watch(peer.info.id, track, peer.tile.el, () => peer.info.micOn);
      break;
    case "video":
      peer.tile.video.srcObject = new MediaStream([track]);
      break;
    case "screen":
      peer.screenTile ??= createTile(peer.info.username, { screen: true });
      peer.screenTile.video.srcObject = new MediaStream([track]);
      break;
    case "screen-audio":
      peer.screenAudioEl ??= Object.assign(new Audio(), { autoplay: true });
      peer.screenAudioEl.srcObject = new MediaStream([track]);
      peer.screenAudioEl.play().catch(() => {});
      break;
  }
}

function detach(peer, kind) {
  if (kind === "screen") {
    peer.screenTile?.remove();
    peer.screenTile = null;
  } else if (kind === "screen-audio" && peer.screenAudioEl) {
    peer.screenAudioEl.srcObject = null;
    peer.screenAudioEl = null;
  } else if (kind === "audio") {
    speaking.unwatch(peer.info.id);
    peer.audioEl.srcObject = null;
  } else if (kind === "video") {
    peer.tile.video.srcObject = null;
  }
}

// ---------------------------------------------------------------- screen share
// `hint` tells the encoder what it is looking at. `keep` is its degradationPreference for
// slow connections: "balanced" stays near 60 fps by shrinking the picture (games), and
// "maintain-resolution" gives up frame rate instead (text).
const SCREEN_MODES = {
  game: { width: 1920, height: 1080, fps: 60, maxBitrate: 8_000_000, hint: "motion", keep: "balanced" },
  light: { width: 1280, height: 720, fps: 60, maxBitrate: 4_000_000, hint: "motion", keep: "balanced" },
  text: { width: 2560, height: 1440, fps: 30, maxBitrate: 5_000_000, hint: "detail", keep: "maintain-resolution" },
};

/**
 * Chrome shrinks a "balanced" picture in the first seconds, before it knows how fast the
 * connection is, and then often leaves it small. When there is bandwidth for the full
 * bitrate, switching the preference away and back makes it try full size again. Each try
 * waits twice as long as the last (up to a minute), so a picture that really doesn't fit won't keep jumping.
 */
function keepFullSize({ mid, transceiver: { sender } }, track, mode) {
  let wait = 8000;
  let next = Date.now() + wait;
  const timer = setInterval(async () => {
    if (track.readyState === "ended") return clearInterval(timer);
    if (Date.now() < next) return;
    let out, pair;
    for (const s of (await sfu.pc.getStats()).values()) {
      if (s.type === "outbound-rtp" && s.mid === mid) out = s;
      if (s.type === "candidate-pair" && s.nominated) pair = s;
    }
    const shrunk = out?.qualityLimitationReason === "bandwidth" && out.frameHeight < track.getSettings().height * 0.95;
    if (!shrunk || !(pair?.availableOutgoingBitrate >= mode.maxBitrate) || track.readyState === "ended") return;
    wait = Math.min(wait * 2, 60000);
    next = Date.now() + wait;
    await setDegradation(sender, "maintain-resolution");
    await setDegradation(sender, mode.keep);
  }, 2000);
}

const MENUS = { "mic-menu": "btn-mic-menu", "cam-menu": "btn-cam-menu", "screen-menu": "btn-screen" };

/** Open or close a menu above the call controls. Only one is open at a time. */
function toggleMenu(id, show = $(id).classList.contains("hidden")) {
  for (const [menu, button] of Object.entries(MENUS)) {
    const open = show && menu === id;
    $(menu).classList.toggle("hidden", !open);
    $(button).setAttribute("aria-expanded", open);
  }
}
const closeMenus = () => toggleMenu("screen-menu", false);

function onScreenButton() {
  if (screenShare) return stopScreen();
  if (!navigator.mediaDevices.getDisplayMedia) {
    toast("Screen sharing is not supported in this browser", true);
    return;
  }
  toggleMenu("screen-menu");
}

async function startScreen(mode) {
  if (screenShare) return;
  try { await sfuReady; } catch { return; }
  let stream;
  try {
    stream = await navigator.mediaDevices.getDisplayMedia({
      video: {
        width: { max: mode.width },
        height: { max: mode.height },
        frameRate: { ideal: mode.fps, max: mode.fps },
      },
      audio: true,
    });
  } catch {
    return; // user cancelled
  }
  const n = ++screenCounter;
  const v = stream.getVideoTracks()[0];
  const a = stream.getAudioTracks()[0];
  v.contentHint = mode.hint;
  const items = [{
    track: v, kind: "video", trackName: `${selfId}-screen-${n}`, k: "screen",
    encoding: { maxBitrate: mode.maxBitrate, maxFramerate: mode.fps },
    codec: "video/H264", // most graphics cards encode it, which leaves the CPU to the game
    degradationPreference: mode.keep,
  }];
  if (a) items.push({ track: a, kind: "audio", trackName: `${selfId}-screenaudio-${n}`, k: "screen-audio" });

  const tile = createTile(myName, { self: true, screen: true });
  tile.video.srcObject = new MediaStream([v]);
  screenShare = { stream, mids: [], trackNames: items.map((i) => i.trackName), tile };
  $("btn-screen").classList.add("active");
  v.addEventListener("ended", stopScreen);

  try {
    const pushed = await sfu.pushTracks(items);
    screenShare.mids = pushed.map((p) => p.mid);
    if (mode.keep === "balanced") keepFullSize(pushed[0], v, mode);
    send({
      type: "publish",
      sessionId: sfu.sessionId,
      tracks: items.map((i) => ({ trackName: i.trackName, kind: i.k })),
    });
  } catch (e) {
    toast(`Screen share failed: ${e.message}`, true);
    stopScreen();
  }
}

async function stopScreen() {
  const s = screenShare;
  if (!s) return;
  screenShare = null;
  $("btn-screen").classList.remove("active");
  s.stream.getTracks().forEach((t) => t.stop());
  s.tile.remove();
  send({ type: "unpublish", trackNames: s.trackNames });
  if (s.mids.length) await sfu.closeTracks(s.mids).catch((e) => console.warn(e));
}

// ---------------------------------------------------------------- chat
let unread = 0;
function appendChat(from, text, ts) {
  const el = document.createElement("div");
  el.className = "chat-msg";
  const who = document.createElement("div");
  who.className = "who";
  who.textContent = from.id === selfId ? "You" : from.username;
  who.style.color = colorFor(from.username);
  const time = document.createElement("time");
  time.textContent = new Date(ts).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  who.append(time);
  const body = document.createElement("div");
  body.className = "text";
  body.textContent = text;
  el.append(who, body);
  const log = $("chat-log");
  log.append(el);
  log.scrollTop = log.scrollHeight;
  if ($("chat").classList.contains("hidden") && from.id !== selfId) {
    unread++;
    $("chat-badge").textContent = unread;
    $("chat-badge").classList.remove("hidden");
  }
}

function toggleChat(show = $("chat").classList.contains("hidden")) {
  $("chat").classList.toggle("hidden", !show);
  $("btn-chat").classList.toggle("active", show);
  if (show) {
    unread = 0;
    $("chat-badge").classList.add("hidden");
    $("chat-input").focus();
  }
}

// ---------------------------------------------------------------- leave
function leave() {
  if (leaving) return;
  leaving = true;
  sounds.unlock();
  sounds.leave();
  ws?.close();
  sfu?.close();
  screenShare?.stream.getTracks().forEach((t) => t.stop());
  local.audio?.stop();
  local.video?.stop();
  // Give the leave chime time to play before the page navigates away.
  setTimeout(() => location.assign("/"), 450);
}

// ---------------------------------------------------------------- account
let me = null; // { username, displayName }
let registering = false;

async function api(method, path, body) {
  const res = await fetch(`${API_BASE}/api${path}`, {
    method,
    headers: body ? { "Content-Type": "application/json" } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    const err = new Error(data.errorDescription || `Server error ${res.status}`);
    err.status = res.status;
    throw err;
  }
  return data;
}

function showAuth(message = "") {
  me = null;
  // Turn the camera and mic off while nobody is logged in.
  local.audio?.stop();
  local.video?.stop();
  local.audio = local.video = null;
  $("lobby").classList.add("hidden");
  $("auth").classList.remove("hidden");
  setRegistering(false);
  $("auth-error").textContent = message;
  $("auth-username").focus();
}

function showLobby(user) {
  me = user;
  $("me-name").textContent = user.displayName;
  $("auth").classList.add("hidden");
  $("lobby").classList.remove("hidden");
  $("join-btn").focus();
  initMedia();
}

function setRegistering(on) {
  registering = on;
  $("auth-intro").textContent = on ? "Create an account to join calls." : "Log in to join calls.";
  $("auth-display-row").classList.toggle("hidden", !on);
  $("auth-submit").textContent = on ? "Create account" : "Log in";
  $("auth-switch-text").textContent = on ? "Already have an account?" : "New here?";
  $("auth-switch").textContent = on ? "Log in" : "Create an account";
  $("auth-password").autocomplete = on ? "new-password" : "current-password";
  $("auth-password").placeholder = on ? "At least 8 characters" : "";
  $("auth-password").minLength = on ? 8 : 0;
  $("auth-error").textContent = "";
}

function initAuth() {
  $("auth-switch").onclick = () => setRegistering(!registering);
  $("auth-form").onsubmit = async (e) => {
    e.preventDefault();
    const body = { username: $("auth-username").value.trim(), password: $("auth-password").value };
    if (registering) body.displayName = $("auth-display").value.trim();
    $("auth-submit").disabled = true;
    $("auth-error").textContent = "";
    try {
      const { user } = await api("POST", registering ? "/auth/register" : "/auth/login", body);
      $("auth-password").value = "";
      showLobby(user);
    } catch (err) {
      $("auth-error").textContent = err.message;
    } finally {
      $("auth-submit").disabled = false;
    }
  };
  $("logout").onclick = async () => {
    try {
      await api("POST", "/auth/logout");
      showAuth();
    } catch (err) {
      $("lobby-error").textContent = err.message;
    }
  };
}

async function start() {
  initLobby();
  initAuth();
  try {
    showLobby((await api("GET", "/auth/me")).user);
  } catch (err) {
    showAuth(err.status === 401 ? "" : err.message);
  }
}

// ---------------------------------------------------------------- wiring
function initLobby() {
  $("btn-screen").innerHTML = ICON.screen;
  $("btn-chat").insertAdjacentHTML("afterbegin", ICON.chat);
  $("btn-leave").innerHTML = ICON.leave;

  const m = location.pathname.match(/^\/room\/([^/]+)/);
  $("room").value = m
    ? decodeURIComponent(m[1])
    : new URLSearchParams(location.search).get("room") ||
      `room-${Math.random().toString(36).slice(2, 8)}`;

  $("preview-mic").onclick = $("btn-mic").onclick = toggleMic;
  $("preview-cam").onclick = $("btn-cam").onclick = toggleCam;
  $("btn-screen").onclick = onScreenButton;
  for (const b of $("screen-menu").querySelectorAll("button")) {
    b.onclick = () => {
      closeMenus();
      startScreen(SCREEN_MODES[b.dataset.mode]);
    };
  }
  document.addEventListener("click", (e) => {
    if (!e.target.closest(".ctl-group")) closeMenus();
  });
  for (const [kind, { menu }] of Object.entries(DEVICES)) {
    const arrow = $(MENUS[menu]);
    arrow.innerHTML = ICON.arrow;
    arrow.onclick = async () => {
      if ($(menu).classList.contains("hidden")) await renderDevices(kind);
      toggleMenu(menu);
    };
    // Keep an open list up to date when something is plugged in or out.
    navigator.mediaDevices?.addEventListener("devicechange", () => {
      if (!$(menu).classList.contains("hidden")) renderDevices(kind);
    });
  }
  $("btn-chat").onclick = () => toggleChat();
  $("chat-close").onclick = () => toggleChat(false);
  $("btn-leave").onclick = leave;
  $("copy-link").onclick = async () => {
    await navigator.clipboard.writeText(`${location.origin}/room/${encodeURIComponent(roomName)}`);
    toast("Invite link copied");
  };

  $("chat-form").onsubmit = (e) => {
    e.preventDefault();
    const text = $("chat-input").value.trim();
    if (!text) return;
    send({ type: "chat", text });
    $("chat-input").value = "";
  };

  $("join-form").onsubmit = async (e) => {
    e.preventDefault();
    const room = $("room").value.trim();
    if (!room) return;
    $("join-btn").disabled = true;
    $("lobby-error").textContent = "";
    sounds.unlock(); // inside the click, so the browser allows audio

    try {
      await joinCall(room);
    } catch (err) {
      console.error(err);
      $("join-btn").disabled = false;
      if (err.status === 401) showAuth("Your login has expired. Please log in again.");
      else $("lobby-error").textContent = err.message;
    }
  };

  document.addEventListener("keydown", (e) => {
    if ($("call").classList.contains("hidden")) return;
    if (e.key === "Escape") closeMenus();
    if (e.target instanceof HTMLInputElement || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "m" || e.key === "M") toggleMic();
    if (e.key === "v" || e.key === "V") toggleCam();
  });
  window.addEventListener("beforeunload", () => { leaving = true; });

  renderMediaButtons();
}

async function initMedia() {
  // Ask for both devices up front; whatever is granted is reused in the call.
  [local.audio, local.video] = await Promise.all([
    acquire("audio"),
    prefs.camOn ? acquire("video") : Promise.resolve(null),
  ]);
  if (!local.audio) prefs.micOn = false;
  if (!local.video) prefs.camOn = false;
  if (local.audio) local.audio.enabled = prefs.micOn;
  renderMediaButtons();
}

start();
