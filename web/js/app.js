import { openAdmin } from "./admin.js";
import { $, API_BASE, api, avatar, colorFor, h, initial, toast } from "./api.js";
import { SfuClient, setDegradation } from "./sfu.js";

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
  volume: svg('<path d="M11 5L6 9H2v6h4l5 4V5z"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"/>'),
  volumeOff: svg('<path d="M11 5L6 9H2v6h4l5 4V5z"/><path d="M22 9l-6 6M16 9l6 6"/>'),
  admin: svg('<path d="M12 2l8 3v6c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5z"/><path d="M9 12l2 2 4-4"/>'),
  chat: svg('<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>'),
  link: svg('<path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7"/><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7"/>'),
  close: svg('<path d="M6 6l12 12M18 6L6 18"/>'),
  sun: svg('<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>'),
  moon: svg('<path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z"/>'),
  leave: svg('<path d="M10.7 13.3a16 16 0 0 0 3.4 2.6l1.3-1.3a2 2 0 0 1 2.1-.4 12.8 12.8 0 0 0 2.8.7 2 2 0 0 1 1.7 2v3a2 2 0 0 1-2.2 2 19.8 19.8 0 0 1-8.6-3.1 19.4 19.4 0 0 1-6-6A19.8 19.8 0 0 1 2.1 4.2 2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7 12.8 12.8 0 0 0 .7 2.8 2 2 0 0 1-.5 2.1L8.1 9.9"/><line x1="22" y1="2" x2="2" y2="22"/>'),
};

// ---------------------------------------------------------------- theme
function setTheme(theme) {
  const root = document.documentElement;
  root.dataset.theme = theme;
  // The browser's own bars on phones.
  document.querySelector('meta[name="theme-color"]').content = getComputedStyle(root).getPropertyValue("--bg");
  for (const b of document.querySelectorAll(".theme-toggle")) {
    b.innerHTML = theme === "light" ? ICON.moon : ICON.sun; // what a click switches to
  }
}

/** Follow the system until someone picks a theme. index.html has set the first one already. */
function initTheme() {
  const light = matchMedia("(prefers-color-scheme: light)");
  const current = () => document.documentElement.dataset.theme;
  setTheme(current());
  light.onchange = () => { if (!localStorage.theme) setTheme(light.matches ? "light" : "dark"); };
  for (const b of document.querySelectorAll(".theme-toggle")) {
    b.onclick = () => {
      localStorage.theme = current() === "light" ? "dark" : "light";
      setTheme(localStorage.theme);
    };
  }
}

// ---------------------------------------------------------------- devices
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
  btn.setAttribute("aria-pressed", String(!on)); // pressed means muted or off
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
    if (local.audio && selfTile) keepAlive(); // again, now that the microphone is allowed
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

async function listDevices(list) {
  const all = await navigator.mediaDevices.enumerateDevices().catch(() => []);
  // Ids are blank until the browser has permission. "communications" is a Windows duplicate.
  return all.filter((d) => d.kind === list && d.deviceId && d.deviceId !== "communications");
}

const deviceItem = (text, checked, onclick) =>
  h("button", { type: "button", className: "device", role: "menuitemradio", ariaChecked: checked, disabled: switching, onclick }, text);

async function renderDevices(kind) {
  const { saved, list, menu, name } = DEVICES[kind];
  const devices = await listDevices(list);
  const current = local[kind]?.getSettings().deviceId ?? localStorage[saved];
  const items = devices.map((d, i) =>
    deviceItem(d.label || `${name} ${i + 1}`, d.deviceId === current, () => chooseDevice(kind, d.deviceId)));
  if (!items.length) items.push(h("p", {}, `No ${name.toLowerCase()} found, or permission was denied`));
  if (kind === "audio" && canChooseSpeaker) {
    items.unshift(h("h3", {}, name));
    items.push(h("h3", {}, "Speaker"), ...await speakerItems());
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

// ---------------------------------------------------------------- speaker
// The chosen speaker is remembered in localStorage (speakerId). Phones choose it themselves.
const canChooseSpeaker = "setSinkId" in HTMLMediaElement.prototype;
let speakerId = ""; // in use now; "" is the system's default

const useSpeaker = (output) => (output.sinkId === speakerId ? null : output.setSinkId?.(speakerId));

/** An audio element for someone's sound. */
function createAudio() {
  const el = Object.assign(new Audio(), { autoplay: true });
  useSpeaker(el)?.catch((e) => console.warn("speaker", e));
  return el;
}

/** Play everything on the saved speaker, or on the default one while that is unplugged. */
async function updateSpeaker() {
  if (!canChooseSpeaker) return;
  const saved = localStorage.speakerId;
  speakerId = (await listDevices("audiooutput")).some((d) => d.deviceId === saved) ? saved : "";
  const outputs = [...peers.values()].flatMap((p) => [p.audioEl, p.screenAudioEl]);
  await Promise.all([...outputs, sounds.ctx].filter(Boolean).map(useSpeaker));
}

async function chooseSpeaker(id) {
  toggleMenu("mic-menu", false);
  localStorage.speakerId = id;
  try {
    await updateSpeaker();
  } catch (e) {
    console.warn("speaker", e);
    toast("Could not use that speaker", true);
    delete localStorage.speakerId;
    updateSpeaker().catch(() => {});
  }
}

async function speakerItems() {
  const devices = await listDevices("audiooutput");
  const byDefault = devices.find((d) => d.deviceId === "default");
  const items = [
    deviceItem(byDefault?.label || "System default", !speakerId, () => chooseSpeaker("")),
    ...devices.filter((d) => d !== byDefault).map((d, i) =>
      deviceItem(d.label || `Speaker ${i + 1}`, d.deviceId === speakerId, () => chooseSpeaker(d.deviceId))),
  ];
  // Firefox may leave some out of the list. Its own dialog has them all.
  if (navigator.mediaDevices.selectAudioOutput) {
    items.push(deviceItem("Other speaker…", false, async () => {
      const picked = await navigator.mediaDevices.selectAudioOutput().catch(() => null); // null: cancelled
      if (picked) chooseSpeaker(picked.deviceId);
    }));
  }
  return items;
}

// ---------------------------------------------------------------- volume of shared screens
// Remembered per person in localStorage (screenVolumes), from 0 to 1.
const screenVolumes = JSON.parse(localStorage.screenVolumes ?? "{}");
// iPhones leave the volume to their buttons, so there we only offer mute.
const canSetVolume = Object.assign(new Audio(), { volume: 0.5 }).volume === 0.5;

/** Mute button and slider for the sound of someone's shared screen. */
function createVolume(name, audioEl) {
  let before = 1; // what unmuting goes back to
  const button = h("button", { type: "button" });
  const slider = h("input", { type: "range", min: 0, max: 100, ariaLabel: `Volume of ${name}'s screen` });
  const set = (volume) => {
    if (volume) before = volume;
    audioEl.volume = volume;
    audioEl.muted = !volume;
    slider.value = volume * 100;
    slider.style.setProperty("--value", `${volume * 100}%`);
    button.innerHTML = volume ? ICON.volume : ICON.volumeOff;
    button.title = button.ariaLabel = volume ? "Mute this screen" : "Unmute this screen";
    screenVolumes[name] = volume;
    localStorage.screenVolumes = JSON.stringify(screenVolumes);
  };
  button.onclick = () => set(audioEl.muted ? before : 0);
  slider.oninput = () => set(slider.value / 100);
  set(screenVolumes[name] ?? 1);
  return h("div", { className: "volume" }, button, canSetVolume && slider);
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
  const letter = el.querySelector(".avatar span");
  letter.textContent = initial(name);
  letter.style.background = colorFor(name);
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
  $("grid").style.setProperty("--cols-sm", n <= 1 ? 1 : 2); // phones: 2 columns at most, the grid scrolls
  $("stage").classList.toggle("has-spotlight", $("spotlight").children.length > 0);
  $("people-count").textContent = `${peers.size + 1} in call`;
}

// ---------------------------------------------------------------- call state
let ws = null;
let sfu = null;
let selfId = null;
let roomId = null;
let myName = null;
let sfuReady = null; // resolves to the SfuClient once it is publishing
let screenShare = null; // { stream, mode, mids, trackNames, tile }
let screenCounter = 0;
let leaving = false;
let reconnecting = false;
let mediaFailures = 0; // in a row, without a working media connection in between
let cfg = null; // from /api/config
let cfgAt = 0;
let lastHeard = 0; // when the server last sent something
let lastCheck = 0;

/** Identifies this tab, so the server can tell "reconnecting" from "joined elsewhere". */
const clientId = Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** peerId -> { info, tile, audioEl, screenTile, screenAudioEl, screenVolume, pulled: Map<trackName,{mid,kind}>, chain, retries } */
const peers = new Map();
/** mid -> { peerId, kind } for tracks we receive */
const midMap = new Map();

function send(msg) {
  if (ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify(msg));
}
function sendState() {
  // Phones stop the camera while the screen is locked or another app is open.
  const camPaused = document.hidden && matchMedia("(pointer: coarse)").matches;
  send({ type: "state", micOn: prefs.micOn && !!local.audio, camOn: prefs.camOn && !!local.video && !camPaused });
}

/** Android app only: keep the call going while the phone is locked. Does nothing in a browser. */
function keepAlive() {
  window.Capacitor?.Plugins?.Call?.start().catch((e) => console.warn("keep alive", e));
}

async function joinCall(room) {
  myName = me.displayName;
  roomId = room.id;
  await connect(false);
  history.replaceState(null, "", `/room/${roomId}`);
  lastCheck = Date.now();
  setInterval(checkConnection, 5000);
  window.addEventListener("online", checkSoon);
  document.addEventListener("visibilitychange", () => {
    sendState();
    if (!document.hidden) checkSoon(); // a phone may have been asleep
  });
}

/** Open the room's socket and enter once the server welcomes us. Also used to get back in. */
async function connect(rejoin) {
  // Reuse it when reconnecting: right after a network problem, a request may go out on a
  // connection that died and hang, while a WebSocket always opens a new one. The TURN
  // credentials in it last 24 hours.
  if (!cfg || Date.now() - cfgAt > 12 * 3600_000) {
    cfg = await api("GET", "/config");
    cfgAt = Date.now();
  }
  const url = new URL(`${API_BASE || location.origin}/api/rooms/${roomId}/ws?client=${clientId}&rejoin=${rejoin}`);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  const sock = new WebSocket(url);
  await new Promise((resolve, reject) => {
    const fail = (message, kind) => {
      clearTimeout(timer);
      sock.onmessage = sock.onclose = null;
      sock.close();
      reject(Object.assign(new Error(message), { kind }));
    };
    const timer = setTimeout(() => fail("Could not connect to the server", "timeout"), rejoin ? 6000 : 10000);
    sock.onclose = () => fail("Could not connect to the server", "closed");
    sock.onmessage = (e) => {
      const msg = JSON.parse(e.data);
      if (msg.type === "bye") return fail(msg.message, "bye");
      if (msg.type !== "welcome") return;
      clearTimeout(timer);
      ws = sock;
      lastHeard = Date.now();
      sock.onclose = reconnect;
      sock.onmessage = (ev) => {
        lastHeard = Date.now();
        handleServerMsg(JSON.parse(ev.data));
      };
      enterRoom(msg);
      resolve();
    };
  });
}

/** Keep trying to get back into the room after the connection was lost. */
async function reconnect() {
  if (leaving || reconnecting) return;
  reconnecting = true;
  $("reconnecting").classList.remove("hidden");
  sounds.disconnect();
  ws.onclose = ws.onmessage = null;
  ws.close(4000); // tells the server we are coming back, if it still hears us
  for (let wait = 1000; !leaving; wait = Math.min(wait * 2, 10000)) {
    try {
      await connect(true);
      break;
    } catch (e) {
      if (e.kind === "bye") return exit(e.message);
      console.warn("reconnect failed, trying again", e);
      if (e.kind === "timeout") continue; // that was long enough
    }
    // A refused WebSocket doesn't say why, so ask whether we are still logged in.
    const loggedOut = await api("GET", "/auth/me", undefined, 3000).then(() => false, (e) => e.status === 401);
    if (loggedOut) return exit("Your login has expired. Please log in again.");
    // Try at once when the network comes back.
    await Promise.race([sleep(wait), new Promise((r) => window.addEventListener("online", r, { once: true }))]);
  }
  reconnecting = false;
  $("reconnecting").classList.add("hidden");
  sounds.join();
}

/** Every 5 s: a dead connection often reports nothing, so notice when the server is silent. */
function checkConnection() {
  const now = Date.now();
  // Browsers slow down timers of hidden tabs. Silence means nothing if we didn't ping.
  const onTime = now - lastCheck < 10000;
  lastCheck = now;
  if (reconnecting) return;
  if (onTime && now - lastHeard > 12000) reconnect();
  else send({ type: "ping" });
}

/** After the network changed or a phone was unlocked: check soon whether the connection survived. */
function checkSoon() {
  if (reconnecting) return;
  const asked = Date.now();
  send({ type: "ping" });
  setTimeout(() => { if (lastHeard < asked) reconnect(); }, 4000);
}

/** Show how long you have been in the call. Keeps counting through a reconnect. */
function startTimer() {
  const started = Date.now();
  const tick = () => {
    const s = Math.floor((Date.now() - started) / 1000);
    const parts = [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60].map((n) => String(n).padStart(2, "0"));
    $("call-timer").textContent = (parts[0] === "00" ? parts.slice(1) : parts).join(":");
  };
  tick();
  setInterval(tick, 1000);
}

function showCall(name) {
  $("lobby").classList.add("hidden");
  $("call").classList.remove("hidden");
  $("room-name").textContent = name;
  // The admin panel takes the place of the people, so the call controls stay within reach.
  $("stage").before($("admin"));
  $("close-admin").textContent = "Back to call";
  $("call-admin").classList.toggle("hidden", !me.isAdmin);
  startTimer();
  keepAlive();
  speaking.start();
  updateSpeaker().catch((e) => console.warn("speaker", e));
  sounds.join();
  selfTile = createTile(myName, { self: true });
  renderMediaButtons();
  if (local.audio) speaking.watch("self", local.audio, selfTile.el);
}

/** Start from the server's list of who is here. After a reconnect, everything is rebuilt. */
function enterRoom(welcome) {
  if (!selfTile) showCall(welcome.roomName);
  sfu?.close();
  sfu = audioTx = videoTx = null;
  for (const id of [...peers.keys()]) removePeer(id, { quiet: true });
  if (screenShare) Object.assign(screenShare, { mids: [], trackNames: [] }); // those were in the old session
  selfId = welcome.selfId;
  welcome.peers.forEach(addPeer);
  sfuReady = setupSfu();
  sfuReady.catch((e) => console.warn("media setup stopped", e));
  peers.forEach(queueSync);
}

/**
 * After a network problem the browser may still hold HTTP connections that died without
 * notice (up to 6 per server), and requests on them hang. Use each once with a short
 * timeout, so the dead ones are closed before the requests that matter.
 */
async function dropDeadConnections() {
  const probe = () => api("GET", "/auth/me", undefined, 2500).catch(() => {});
  await Promise.all(Array.from({ length: 6 }, probe));
}

/** Connect to the SFU and publish our tracks. Retries until it works or we left this connection. */
async function setupSfu() {
  const id = selfId;
  const checkCurrent = () => {
    if (leaving || selfId !== id) throw new Error("connection was replaced");
  };
  for (let wait = 2000; ; wait = Math.min(wait * 2, 15000)) {
    const client = new SfuClient({
      apiBase: API_BASE, iceServers: cfg.iceServers, room: roomId,
      onTrack: (track, mid) => { if (client === sfu) onTrack(track, mid); },
    });
    sfu = client;
    watchMedia(client);
    try {
      if (reconnecting || wait > 2000) await dropDeadConnections();
      await client.connect();
      if (local.audio) local.audio.enabled = prefs.micOn;
      const pushed = await client.pushTracks([
        { track: local.audio, kind: "audio", trackName: `${id}-audio` },
        { track: local.video, kind: "video", trackName: `${id}-video` },
      ]);
      checkCurrent();
      audioTx = pushed[0].transceiver;
      videoTx = pushed[1].transceiver;
      // The mic or camera may have been switched while we were connecting.
      for (const [tx, track] of [[audioTx, local.audio], [videoTx, local.video]]) {
        if (tx.sender.track !== track) await tx.sender.replaceTrack(track);
      }
      await client.waitForConnected();
      checkCurrent();
      send({
        type: "publish",
        sessionId: client.sessionId,
        tracks: [
          { trackName: `${id}-audio`, kind: "audio" },
          { trackName: `${id}-video`, kind: "video" },
        ],
      });
      sendState();
      if (screenShare) publishScreen(client); // still sharing from before a reconnect
      return client;
    } catch (e) {
      client.close();
      checkCurrent();
      console.error(e);
      if (wait === 2000) toast(`Could not start media, trying again: ${e.message}`, true);
      await sleep(wait);
      checkCurrent();
    }
  }
}

/** Reconnect when the media connection dies, even if the server connection still works. */
function watchMedia(client) {
  let timer;
  const lost = () => {
    clearTimeout(timer);
    if (client !== sfu || leaving || reconnecting) return;
    // Something blocks media completely: stop, so we don't keep leaving and entering.
    if (++mediaFailures > 3) return toast("No audio/video connection. Your network may be blocking it", true);
    reconnect();
  };
  client.pc.addEventListener("iceconnectionstatechange", () => {
    const state = client.pc.iceConnectionState;
    clearTimeout(timer);
    if (state === "connected" || state === "completed") mediaFailures = 0;
    else if (state === "disconnected") timer = setTimeout(lost, 8000); // often recovers by itself
    else if (state === "failed") lost();
  });
}

function handleServerMsg(msg) {
  switch (msg.type) {
    case "peer-joined":
      addPeer(msg.peer);
      sounds.join();
      toast(`${msg.peer.username} joined`);
      break;
    case "peer-replaced": // the same person on a new connection
      removePeer(msg.peerId, { quiet: true });
      addPeer(msg.peer);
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
    case "bye": // removed from the room, or joined from another device
      exit(msg.message);
      break;
  }
}

function addPeer(info) {
  const tile = createTile(info.username);
  const peer = {
    info, tile, audioEl: createAudio(),
    screenTile: null, screenAudioEl: null, screenVolume: null,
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
  peer.tile.el.classList.toggle("reconnecting", peer.info.reconnecting);
}

function removePeer(id, { quiet = false } = {}) {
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
  if (quiet) return;
  sounds.leave();
  toast(`${peer.info.username} left`);
}

// Pull/close a peer's tracks so what we receive matches what they publish.
function queueSync(peer) {
  peer.chain = peer.chain.then(() => syncPeer(peer)).catch((e) => {
    console.warn("sync", e);
    retrySync(peer);
  });
}

function retrySync(peer) {
  if (peer.retries >= 5 || peers.get(peer.info.id) !== peer) return;
  peer.retries++;
  setTimeout(() => queueSync(peer), 1000 * peer.retries);
}

async function syncPeer(peer) {
  let client;
  try { client = await sfuReady; } catch { return; }
  if (client !== sfu || peers.get(peer.info.id) !== peer) return;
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
  if (toClose.length) await client.closeTracks(toClose);

  const toPull = wanted.filter((t) => !peer.pulled.has(t.trackName));
  if (!toPull.length) return;

  const results = await client.pullTracks(
    toPull.map((t) => ({ sessionId, trackName: t.trackName })),
    (mid, r) => {
      if (client !== sfu) return;
      const t = toPull.find((x) => x.trackName === r.trackName);
      midMap.set(mid, { peerId: peer.info.id, kind: t.kind });
      peer.pulled.set(t.trackName, { mid, kind: t.kind });
    }
  );

  // Peer left while we were pulling: drop what we just added.
  if (peers.get(peer.info.id) !== peer) {
    const mids = [...peer.pulled.values()].map((p) => p.mid);
    peer.pulled.clear();
    if (client === sfu) await client.closeTracks(mids);
    return;
  }

  const failed = results.filter((r) => r.error);
  if (failed.length) {
    console.warn("pull failed, retrying", failed);
    retrySync(peer);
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
      if (!peer.screenAudioEl) {
        peer.screenAudioEl = createAudio();
        peer.screenVolume = createVolume(peer.info.username, peer.screenAudioEl);
      }
      peer.screenAudioEl.srcObject = new MediaStream([track]);
      peer.screenAudioEl.play().catch(() => {});
      break;
  }
  // The picture and its sound arrive in any order.
  if (peer.screenTile && peer.screenVolume) peer.screenTile.el.append(peer.screenVolume);
}

function detach(peer, kind) {
  if (kind === "screen") {
    peer.screenTile?.remove();
    peer.screenTile = null;
  } else if (kind === "screen-audio" && peer.screenAudioEl) {
    peer.screenAudioEl.srcObject = null;
    peer.screenVolume.remove();
    peer.screenAudioEl = peer.screenVolume = null;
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
  const client = sfu;
  const timer = setInterval(async () => {
    if (track.readyState === "ended" || client !== sfu) return clearInterval(timer);
    if (Date.now() < next) return;
    let out, pair;
    for (const s of (await client.pc.getStats()).values()) {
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
  toggleMenu("screen-menu");
}

async function startScreen(mode) {
  if (screenShare) return;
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
  if (screenShare || leaving) return stream.getTracks().forEach((t) => t.stop());
  const v = stream.getVideoTracks()[0];
  v.contentHint = mode.hint;
  const tile = createTile(myName, { self: true, screen: true });
  tile.video.srcObject = new MediaStream([v]);
  const share = screenShare = { stream, mode, mids: [], trackNames: [], tile };
  $("btn-screen").classList.add("active");
  v.addEventListener("ended", () => { if (screenShare === share) stopScreen(); });
  // If we are (re)connecting right now, setupSfu publishes it when it is done.
  const client = sfu;
  if (!audioTx || await sfuReady.catch(() => null) !== client) return;
  if (screenShare === share && !share.trackNames.length) publishScreen(client);
}

/** Send the current screen share to the SFU and announce it. */
async function publishScreen(client) {
  const share = screenShare;
  const { mode, stream } = share;
  const n = ++screenCounter;
  const a = stream.getAudioTracks()[0];
  const items = [{
    track: stream.getVideoTracks()[0], kind: "video", trackName: `${selfId}-screen-${n}`, k: "screen",
    encoding: { maxBitrate: mode.maxBitrate, maxFramerate: mode.fps },
    codec: "video/H264", // most graphics cards encode it, which leaves the CPU to the game
    degradationPreference: mode.keep,
  }];
  if (a) items.push({ track: a, kind: "audio", trackName: `${selfId}-screenaudio-${n}`, k: "screen-audio" });
  share.mids = [];
  share.trackNames = items.map((i) => i.trackName);

  try {
    const pushed = await client.pushTracks(items);
    if (client !== sfu) return; // reconnected meanwhile, which publishes it again
    const mids = pushed.map((p) => p.mid);
    if (screenShare !== share) return await client.closeTracks(mids); // stopped meanwhile
    share.mids = mids;
    if (mode.keep === "balanced") keepFullSize(pushed[0], items[0].track, mode);
    send({
      type: "publish",
      sessionId: client.sessionId,
      tracks: items.map((i) => ({ trackName: i.trackName, kind: i.k })),
    });
  } catch (e) {
    if (client !== sfu || screenShare !== share) return;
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
/** End the call and go back to the lobby, which shows `notice` if there is one. */
function exit(notice) {
  if (leaving) return;
  leaving = true;
  if (notice) {
    sessionStorage.notice = notice;
    sounds.disconnect();
  } else {
    sounds.leave();
  }
  ws?.close();
  sfu?.close();
  screenShare?.stream.getTracks().forEach((t) => t.stop());
  local.audio?.stop();
  local.video?.stop();
  // Give the chime time to play before the page navigates away.
  setTimeout(() => location.assign("/"), notice ? 700 : 450);
}

// ---------------------------------------------------------------- account
let me = null; // { id, email, displayName, isAdmin }
let authMode = "login";
let resetToken = null; // from an emailed link

const AUTH_MODES = {
  login: { title: "Welcome back", intro: "Log in to join your rooms.", submit: "Log in", other: "register", switch: "Create an account" },
  register: { title: "Create an account", intro: "An admin approves it before you can log in.", submit: "Create account", other: "login", switch: "Back to log in" },
  forgot: { title: "Forgot your password?", intro: "Enter your email to get a link for a new password.", submit: "Send link", other: "login", switch: "Back to log in" },
  reset: { title: "Choose a new password", intro: "You will be logged out on every device.", submit: "Save password", other: "login", switch: "Back to log in" },
};

function setMode(next) {
  authMode = next;
  const m = AUTH_MODES[authMode];
  $("auth-title").textContent = m.title;
  $("auth-intro").textContent = m.intro;
  $("auth-submit").textContent = m.submit;
  $("auth-switch").textContent = m.switch;
  const fields = {
    "auth-email": authMode !== "reset",
    "auth-display": authMode === "register",
    "auth-password": authMode !== "forgot",
  };
  for (const [id, show] of Object.entries(fields)) {
    $(`${id}-row`).classList.toggle("hidden", !show);
    $(id).disabled = !show; // hidden fields must not block the form
    $(id).required = show;
  }
  $("auth-forgot").classList.toggle("hidden", authMode !== "login" && authMode !== "reset");
  const choosing = authMode === "register" || authMode === "reset";
  $("auth-password-label").textContent = authMode === "reset" ? "New password" : "Password";
  $("auth-password").autocomplete = choosing ? "new-password" : "current-password";
  $("auth-password").placeholder = choosing ? "At least 8 characters" : "";
  $("auth-password").minLength = choosing ? 8 : 0;
  $("auth-password").value = "";
  showPassword(false);
  $("auth-error").textContent = $("auth-notice").textContent = "";
  (authMode === "reset" ? $("auth-password") : $("auth-email")).focus();
}

function showPassword(show) {
  $("auth-password").type = show ? "text" : "password";
  $("show-password").textContent = show ? "Hide" : "Show";
  $("show-password").ariaLabel = show ? "Hide password" : "Show password";
}

/** Each returns the mode to show next and a message for it, or nothing when logged in. */
const AUTH_ACTIONS = {
  async login(email, password) {
    showLobby((await api("POST", "/auth/login", { email, password })).user);
  },
  async register(email, password) {
    await api("POST", "/auth/register", { email, password, displayName: $("auth-display").value.trim() });
    return ["login", "Account created. You can log in once an admin approves it."];
  },
  async forgot(email) {
    await api("POST", "/auth/forgot", { email });
    return ["login", "If that email has an account, a link is on its way. It works for one hour."];
  },
  async reset(_, password) {
    await api("POST", "/auth/reset", { token: resetToken, password });
    return ["login", "Password changed. Log in with the new one."];
  },
};

function showAuth(message = "", next = "login") {
  me = null;
  // Turn the camera and mic off while nobody is logged in.
  local.audio?.stop();
  local.video?.stop();
  local.audio = local.video = null;
  for (const id of ["lobby", "admin"]) $(id).classList.add("hidden");
  $("auth").classList.remove("hidden");
  setMode(next);
  $("auth-error").textContent = message;
}

function initAuth() {
  $("show-password").onclick = () => showPassword($("auth-password").type === "password");
  $("auth-switch").onclick = () => setMode(AUTH_MODES[authMode].other);
  $("auth-forgot").onclick = () => setMode("forgot");
  $("auth-form").onsubmit = async (e) => {
    e.preventDefault();
    $("auth-submit").disabled = true;
    $("auth-error").textContent = $("auth-notice").textContent = "";
    try {
      const next = await AUTH_ACTIONS[authMode]($("auth-email").value.trim(), $("auth-password").value);
      $("auth-password").value = "";
      if (next) {
        setMode(next[0]);
        $("auth-notice").textContent = next[1];
      }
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

// ---------------------------------------------------------------- lobby
let shownRooms = null; // what is on screen, as JSON
let linkedRoom = Number(location.pathname.match(/^\/room\/(\d+)/)?.[1]) || null; // from a room link
let joining = false;

function greeting(name) {
  const hour = new Date().getHours();
  const time = hour < 12 ? "morning" : hour < 18 ? "afternoon" : "evening";
  return `Good ${time}, ${name.trim().split(/\s+/)[0]}`;
}

function showLobby(user) {
  me = user;
  $("me").replaceChildren(avatar(user.displayName), h("strong", {}, user.displayName));
  $("greeting").textContent = greeting(user.displayName);
  $("rooms").replaceChildren(...[1, 2, 3].map(() => h("div", { className: "skeleton" }))); // until they load
  $("open-admin").classList.toggle("hidden", !user.isAdmin);
  $("auth").classList.add("hidden");
  $("lobby").classList.remove("hidden");
  $("lobby-error").textContent = sessionStorage.notice ?? "";
  delete sessionStorage.notice;
  shownRooms = null;
  loadRooms();
  initMedia();
}

/** Fetch and show the rooms. Runs every few seconds while the lobby is open. */
async function loadRooms() {
  let rooms;
  try {
    ({ rooms } = await api("GET", "/rooms"));
  } catch (err) {
    if (err.status === 401 && me) showAuth("Your login has expired. Please log in again.");
    else if (shownRooms === null) $("lobby-error").textContent = err.message;
    return;
  }
  if (linkedRoom && !rooms.some((r) => r.id === linkedRoom)) {
    $("lobby-error").textContent ||= "That room doesn't exist, or you haven't been added to it.";
    linkedRoom = null;
  }
  const json = JSON.stringify(rooms);
  if (json === shownRooms || joining) return; // redrawing would interrupt a click
  shownRooms = json;
  $("rooms").replaceChildren(...(rooms.length ? rooms.map(roomBox) : [
    h("div", { className: "empty-state" },
      h("strong", {}, "No rooms yet"),
      h("span", {}, me.isAdmin ? "Add one in the admin panel." : "You haven't been added to a room yet. Ask an admin.")),
  ]));
}

function roomBox(room) {
  const { people } = room;
  const n = people.length;
  return h("button", {
    type: "button",
    className: "room-box" + (n ? " live" : "") + (room.id === linkedRoom ? " linked" : ""),
    onclick: () => enterFromLobby(room),
  },
    h("div", { className: "room-top" },
      h("strong", {}, room.name),
      h("span", { className: "status" }, n ? `${n} in call` : "Empty")),
    h("div", { className: "room-people" },
      n > 0 && h("div", { className: "stack" },
        ...people.slice(0, 4).map(avatar),
        n > 4 && h("span", { className: "mini-avatar more" }, `+${n - 4}`)),
      h("span", {}, n ? people.join(", ") : "Nobody here yet")),
    h("span", { className: "room-cta" }, "Join"));
}

async function enterFromLobby(room) {
  if (joining) return;
  joining = true;
  const boxes = $("rooms").querySelectorAll("button");
  boxes.forEach((b) => { b.disabled = true; });
  $("lobby-error").textContent = "";
  sounds.unlock(); // inside the click, so the browser allows audio
  try {
    await joinCall(room);
  } catch (err) {
    console.error(err);
    boxes.forEach((b) => { b.disabled = false; });
    joining = false;
    if (err.status === 401) showAuth("Your login has expired. Please log in again.");
    else $("lobby-error").textContent = err.message;
  }
}

/** Open or close the admin panel, from the rooms or during a call. */
async function showAdmin(show) {
  const inCall = !!selfTile;
  if (show) {
    try {
      await openAdmin(me);
    } catch (err) {
      if (inCall) toast(err.message, true);
      else $("lobby-error").textContent = err.message;
      return;
    }
  }
  $("admin").classList.toggle("hidden", !show);
  $(inCall ? "stage" : "lobby").classList.toggle("hidden", show);
  $("call-admin").classList.toggle("active", show);
  if (!show && !inCall) loadRooms();
}

async function start() {
  initLobby();
  initAuth();
  if (location.pathname === "/reset" && location.hash) {
    resetToken = location.hash.slice(1);
    history.replaceState(null, "", "/"); // keep the token out of the history
    return showAuth("", "reset");
  }
  try {
    showLobby((await api("GET", "/auth/me")).user);
  } catch (err) {
    const notice = sessionStorage.notice ?? "";
    delete sessionStorage.notice;
    showAuth(err.status === 401 ? notice : err.message);
  }
}

// ---------------------------------------------------------------- wiring
function initLobby() {
  initTheme();
  $("btn-screen").innerHTML = ICON.screen;
  // Phones can't share their screen from a web page.
  if (!navigator.mediaDevices?.getDisplayMedia) $("btn-screen").parentElement.classList.add("hidden");
  $("btn-chat").insertAdjacentHTML("afterbegin", ICON.chat);
  $("btn-leave").innerHTML = ICON.leave;
  $("copy-link").insertAdjacentHTML("afterbegin", ICON.link);
  $("call-admin").insertAdjacentHTML("afterbegin", ICON.admin);
  $("chat-close").innerHTML = ICON.close;

  setInterval(() => {
    if (!document.hidden && !$("lobby").classList.contains("hidden")) loadRooms();
  }, 5000);
  $("open-admin").onclick = () => showAdmin(true);
  $("close-admin").onclick = () => showAdmin(false);
  $("call-admin").onclick = () => showAdmin($("admin").classList.contains("hidden"));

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
  navigator.mediaDevices?.addEventListener("devicechange", () => {
    if (selfTile) updateSpeaker().catch((e) => console.warn("speaker", e));
  });
  $("btn-chat").onclick = () => toggleChat();
  $("chat-close").onclick = () => toggleChat(false);
  $("btn-leave").onclick = () => {
    sounds.unlock();
    exit();
  };
  $("copy-link").onclick = async () => {
    await navigator.clipboard.writeText(`${location.origin}/room/${roomId}`);
    toast("Link copied. It works for people added to this room");
  };

  $("chat-form").onsubmit = (e) => {
    e.preventDefault();
    const text = $("chat-input").value.trim();
    if (!text) return;
    send({ type: "chat", text });
    $("chat-input").value = "";
  };

  document.addEventListener("keydown", (e) => {
    if ($("call").classList.contains("hidden")) return;
    if (e.key === "Escape") closeMenus();
    if (e.target.matches("input:not([type=range]), select") || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "m" || e.key === "M") toggleMic();
    if (e.key === "v" || e.key === "V") toggleCam();
  });
  window.addEventListener("beforeunload", () => { leaving = true; });

  renderMediaButtons();
}

async function initMedia() {
  // Ask for both devices up front; whatever is granted is reused in the call. One after the other:
  // the Android app loses the first question when it gets two at once.
  local.audio = await acquire("audio");
  local.video = prefs.camOn ? await acquire("video") : null;
  if (!local.audio) prefs.micOn = false;
  if (!local.video) prefs.camOn = false;
  if (local.audio) local.audio.enabled = prefs.micOn;
  renderMediaButtons();
}

start();
