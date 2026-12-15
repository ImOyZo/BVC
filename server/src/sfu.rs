//! Client for SFUs that speak the Cloudflare Realtime SFU HTTP API: your own SFU (BSFU)
//! and/or Cloudflare. Docs: https://developers.cloudflare.com/realtime/sfu/https-api/
//!
//! New sessions go to the own SFU first; if it can't create one, Cloudflare is used.
//! A session then stays on the SFU that created it, since tracks can only be pulled
//! between sessions on the same SFU.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde_json::{json, Value};

use crate::config::{Config, SfuCreds, CLOUDFLARE_BASE};

/// How long to skip the own SFU after it failed to create a session.
const OWN_SFU_RETRY_AFTER: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// Your own SFU (BSFU).
    Own,
    /// Cloudflare Realtime SFU.
    Cloudflare,
}

pub struct SfuResponse {
    pub status: StatusCode,
    pub body: Value,
}

pub struct SfuClient {
    http: reqwest::Client,
    own: Option<SfuCreds>,
    cf: Option<SfuCreds>,
    own_down_until: Mutex<Option<Instant>>,
    turn_key_id: Option<String>,
    turn_key_token: Option<String>,
}

impl SfuClient {
    pub fn new(cfg: &Config) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .build()
            .expect("http client");
        Self {
            http,
            own: cfg.own_sfu.clone(),
            cf: cfg.cf_sfu.clone(),
            own_down_until: Mutex::new(None),
            turn_key_id: cfg.cf_turn_key_id.clone(),
            turn_key_token: cfg.cf_turn_key_token.clone(),
        }
    }

    fn creds(&self, b: Backend) -> Option<&SfuCreds> {
        match b {
            Backend::Own => self.own.as_ref(),
            Backend::Cloudflare => self.cf.as_ref(),
        }
    }

    fn own_available(&self) -> bool {
        let mut until = self.own_down_until.lock().unwrap();
        match *until {
            Some(t) if Instant::now() < t => false,
            Some(_) => {
                *until = None;
                true
            }
            None => true,
        }
    }

    /// Call `{base}/apps/{appId}{path}` on the given SFU with its app token.
    pub async fn call(
        &self,
        backend: Backend,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> anyhow::Result<SfuResponse> {
        let c = self
            .creds(backend)
            .ok_or_else(|| anyhow::anyhow!("{backend:?} SFU is not configured"))?;
        let url = format!("{}/apps/{}{}", c.base_url, c.app_id, path);
        let mut req = self.http.request(method, url).bearer_auth(&c.app_token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req.send().await?;
        let status = res.status();
        let text = res.text().await?;
        let body = if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or_else(|_| json!({ "errorDescription": text }))
        };
        Ok(SfuResponse { status, body })
    }

    /// Create a session, trying `preferred` first (the SFU the room already uses), then
    /// the own SFU, then Cloudflare. Returns the SFU that created it and its response.
    pub async fn create_session(
        &self,
        preferred: Option<Backend>,
    ) -> anyhow::Result<(Backend, SfuResponse)> {
        let mut order: Vec<Backend> = Vec::with_capacity(2);
        for b in preferred.into_iter().chain([Backend::Own, Backend::Cloudflare]) {
            if !order.contains(&b) {
                order.push(b);
            }
        }

        let mut last_err = anyhow::anyhow!("no SFU configured");
        for backend in order {
            if self.creds(backend).is_none() {
                continue;
            }
            if backend == Backend::Own && !self.own_available() && preferred != Some(Backend::Own)
            {
                continue;
            }
            match self.call(backend, Method::POST, "/sessions/new", None).await {
                Ok(r) if r.status.is_success() && r.body.get("sessionId").is_some() => {
                    return Ok((backend, r));
                }
                Ok(r) => {
                    last_err = anyhow::anyhow!("{backend:?} SFU returned {}: {}", r.status, r.body);
                }
                Err(e) => {
                    last_err = anyhow::anyhow!("{backend:?} SFU unreachable: {e}");
                }
            }
            tracing::warn!("{last_err}");
            if backend == Backend::Own {
                *self.own_down_until.lock().unwrap() = Some(Instant::now() + OWN_SFU_RETRY_AFTER);
                if self.cf.is_some() {
                    tracing::warn!("falling back to Cloudflare SFU");
                }
            }
        }
        Err(last_err)
    }

    /// Stop everything a session sends and receives. Best effort: sessions also time out.
    pub async fn end_session(&self, backend: Backend, id: &str) {
        let path = format!("/sessions/{id}");
        let Ok(r) = self.call(backend, Method::GET, &path, None).await else { return };
        let mids: Vec<Value> = r.body["tracks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t.get("mid").filter(|m| m.is_string()))
            .map(|mid| json!({ "mid": mid }))
            .collect();
        if mids.is_empty() {
            return;
        }
        let body = json!({ "tracks": mids, "force": true });
        match self.call(backend, Method::PUT, &format!("{path}/tracks/close"), Some(body)).await {
            Ok(r) if r.status.is_success() => {}
            Ok(r) => tracing::debug!("could not end session {id}: {}", r.status),
            Err(e) => tracing::debug!("could not end session {id}: {e}"),
        }
    }

    /// ICE servers for browsers: Cloudflare STUN, plus Cloudflare TURN when a TURN key is set.
    /// TURN relays to any SFU, so this is the same whichever SFU carries the media.
    pub async fn ice_servers(&self) -> Value {
        let stun = json!({ "urls": "stun:stun.cloudflare.com:3478" });

        let (Some(key_id), Some(key_token)) = (&self.turn_key_id, &self.turn_key_token) else {
            return json!([stun]);
        };

        let url = format!("{CLOUDFLARE_BASE}/turn/keys/{key_id}/credentials/generate-ice-servers");
        let res = self
            .http
            .post(url)
            .bearer_auth(key_token)
            .json(&json!({ "ttl": 86400 }))
            .send()
            .await;

        match res {
            Ok(r) if r.status().is_success() => match r.json::<Value>().await {
                Ok(v) => match v.get("iceServers") {
                    Some(Value::Array(arr)) => Value::Array(arr.clone()),
                    Some(obj @ Value::Object(_)) => json!([stun, obj]),
                    _ => json!([stun]),
                },
                Err(e) => {
                    tracing::warn!("TURN response parse error: {e}");
                    json!([stun])
                }
            },
            Ok(r) => {
                tracing::warn!("TURN credential request failed: {}", r.status());
                json!([stun])
            }
            Err(e) => {
                tracing::warn!("TURN credential request error: {e}");
                json!([stun])
            }
        }
    }
}
