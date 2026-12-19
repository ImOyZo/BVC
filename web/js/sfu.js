// Client for the SFU (your own BSFU or Cloudflare Realtime), talking through our Rust
// backend (/api/sessions/...). One RTCPeerConnection per user carries every track we send
// and receive.

/**
 * Offer only `mimeType` (plus retransmission) for this track. Just listing it first isn't
 * enough: the SFU answers in its own order, and browsers send the answer's first codec.
 */
function useCodec(transceiver, mimeType) {
  const codecs = RTCRtpReceiver.getCapabilities?.("video")?.codecs ?? [];
  const is = (c, type) => c.mimeType.toLowerCase() === type.toLowerCase();
  if (!transceiver.setCodecPreferences || !codecs.some((c) => is(c, mimeType))) return;
  try {
    transceiver.setCodecPreferences(codecs.filter((c) => is(c, mimeType) || is(c, "video/rtx")));
  } catch (e) {
    console.warn("codec not applied, using the default", e);
  }
}

/** What to give up first when the connection or the computer can't keep up. */
async function setDegradation(sender, degradationPreference) {
  try {
    await sender.setParameters({ ...sender.getParameters(), degradationPreference });
  } catch (e) {
    // Older browsers don't know this one and refuse it.
    if (degradationPreference === "maintain-framerate-and-resolution") return setDegradation(sender, "maintain-framerate");
    console.warn("degradationPreference not applied", e);
  }
}

export class SfuClient {
  /**
   * @param {object} opts
   * @param {string} opts.apiBase   e.g. "" (same origin) or "https://call.example.com"
   * @param {RTCIceServer[]} opts.iceServers
   * @param {(track: MediaStreamTrack, mid: string) => void} opts.onTrack
   * @param {number} opts.room       room id, so everyone in a room lands on the same SFU
   */
  constructor({ apiBase, iceServers, onTrack, room }) {
    this.apiBase = apiBase;
    this.onTrack = onTrack;
    this.room = room;
    this.sessionId = null;
    this.pc = new RTCPeerConnection({ iceServers, bundlePolicy: "max-bundle" });
    this.pc.ontrack = (e) => this.onTrack(e.track, e.transceiver.mid);
    // All SDP negotiations must run one at a time on a single peer connection.
    this._queue = Promise.resolve();
  }

  _serial(fn) {
    const run = this._queue.then(fn, fn);
    this._queue = run.catch(() => {});
    return run;
  }

  async _api(method, path, body, timeout = 15000) {
    const res = await fetch(`${this.apiBase}/api${path}`, {
      method,
      headers: body ? { "Content-Type": "application/json" } : {},
      body: body ? JSON.stringify(body) : undefined,
      signal: AbortSignal.timeout(timeout), // a dropped network can leave requests hanging
    });
    const json = await res.json().catch(() => ({}));
    if (!res.ok || json.errorCode) {
      throw new Error(json.errorDescription || json.errorCode || `HTTP ${res.status}`);
    }
    return json;
  }

  async connect() {
    const { sessionId } = await this._api("POST", `/sessions/new?room=${this.room}`, undefined, 8000);
    this.sessionId = sessionId;
    return sessionId;
  }

  /** Resolve once ICE is connected, has failed, or after timeoutMs. */
  waitForConnected(timeoutMs = 8000) {
    const pc = this.pc;
    const ok = () => ["connected", "completed", "failed"].includes(pc.iceConnectionState);
    if (ok()) return Promise.resolve();
    return new Promise((resolve) => {
      const done = () => {
        pc.removeEventListener("iceconnectionstatechange", check);
        clearTimeout(t);
        resolve();
      };
      const check = () => ok() && done();
      const t = setTimeout(done, timeoutMs);
      pc.addEventListener("iceconnectionstatechange", check);
    });
  }

  /**
   * Send local tracks to the SFU.
   * @param {{track: MediaStreamTrack|null, kind: "audio"|"video", trackName: string}[]} items
   *   `track` may be null to reserve a sender (filled later with replaceTrack).
   *   Optional per item: `encoding` (e.g. { maxBitrate, maxFramerate }), `codec` (the
   *   video codec to use, e.g. "video/H264") and `degradationPreference`.
   * @returns {Promise<{trackName: string, mid: string, transceiver: RTCRtpTransceiver}[]>}
   */
  pushTracks(items) {
    return this._serial(async () => {
      const transceivers = items.map((it) => {
        const t = this.pc.addTransceiver(it.track ?? it.kind, {
          direction: "sendonly",
          ...(it.encoding && { sendEncodings: [it.encoding] }),
        });
        if (it.codec) useCodec(t, it.codec);
        return t;
      });
      await this.pc.setLocalDescription(await this.pc.createOffer());
      const res = await this._offerOrRollback(() =>
        this._api("POST", `/sessions/${this.sessionId}/tracks/new`, {
          sessionDescription: { type: "offer", sdp: this.pc.localDescription.sdp },
          tracks: transceivers.map((t, i) => ({
            location: "local",
            mid: t.mid,
            trackName: items[i].trackName,
          })),
        })
      );
      await this._applyRemote(res);
      for (const [i, t] of transceivers.entries()) {
        if (items[i].degradationPreference) {
          await setDegradation(t.sender, items[i].degradationPreference);
        }
      }
      return transceivers.map((t, i) => ({
        trackName: items[i].trackName,
        mid: t.mid,
        transceiver: t,
      }));
    });
  }

  /**
   * Receive tracks another participant published.
   * `beforeTrack(mid, item)` is called for each track before media arrives so the caller
   * can map the mid to a participant before `onTrack` fires.
   * @param {{sessionId: string, trackName: string}[]} items
   * @returns {Promise<{trackName: string, sessionId: string, mid?: string, error?: string}[]>}
   */
  pullTracks(items, beforeTrack) {
    return this._serial(async () => {
      const res = await this._api("POST", `/sessions/${this.sessionId}/tracks/new`, {
        tracks: items.map((it) => ({
          location: "remote",
          sessionId: it.sessionId,
          trackName: it.trackName,
        })),
      });
      const results = (res.tracks || []).map((t) => ({
        trackName: t.trackName,
        sessionId: t.sessionId,
        mid: t.errorCode ? undefined : t.mid,
        error: t.errorCode ? t.errorDescription || t.errorCode : undefined,
      }));
      for (const r of results) if (r.mid) beforeTrack?.(r.mid, r);
      await this._applyRemote(res);
      return results;
    });
  }

  /** Stop sending/receiving the tracks on these mids. */
  closeTracks(mids) {
    if (!mids.length) return Promise.resolve();
    return this._serial(async () => {
      for (const t of this.pc.getTransceivers()) {
        if (mids.includes(t.mid) && t.currentDirection !== "stopped") t.stop();
      }
      await this.pc.setLocalDescription(await this.pc.createOffer());
      const res = await this._offerOrRollback(() =>
        this._api("PUT", `/sessions/${this.sessionId}/tracks/close`, {
          tracks: mids.map((mid) => ({ mid })),
          sessionDescription: { type: "offer", sdp: this.pc.localDescription.sdp },
          force: false,
        })
      );
      await this._applyRemote(res);
    });
  }

  /** Run the API call for a local offer; if it fails, roll back so the next negotiation can run. */
  async _offerOrRollback(call) {
    try {
      return await call();
    } catch (e) {
      if (this.pc.signalingState === "have-local-offer") {
        await this.pc.setLocalDescription({ type: "rollback" }).catch(() => {});
      }
      throw e;
    }
  }

  /** Apply the SFU's SDP: an answer to our offer, or a new offer we must answer. */
  async _applyRemote(res) {
    const sd = res.sessionDescription;
    if (!sd) return;
    if (sd.type === "answer") {
      await this.pc.setRemoteDescription(sd);
    } else if (sd.type === "offer") {
      await this.pc.setRemoteDescription(sd);
      await this.pc.setLocalDescription(await this.pc.createAnswer());
      const r = await this._api("PUT", `/sessions/${this.sessionId}/renegotiate`, {
        sessionDescription: { type: "answer", sdp: this.pc.localDescription.sdp },
      });
      if (r.sessionDescription?.type === "answer") {
        await this.pc.setRemoteDescription(r.sessionDescription);
      }
    }
  }

  close() {
    this.pc.close();
  }
}
