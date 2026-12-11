//! Thin client for the Cloudflare Realtime SFU (formerly "Calls") HTTP API.
//! Docs: https://developers.cloudflare.com/realtime/sfu/https-api/

use reqwest::{Method, StatusCode};
use serde_json::{json, Value};

use crate::config::Config;

const SFU_BASE: &str = "https://rtc.live.cloudflare.com/v1";

#[derive(Clone)]
pub struct CloudflareClient {
    http: reqwest::Client,
    app_id: String,
    app_token: String,
    turn_key_id: Option<String>,
    turn_key_token: Option<String>,
}

pub struct CfResponse {
    pub status: StatusCode,
    pub body: Value,
}

impl CloudflareClient {
    pub fn new(cfg: &Config) -> Self {
        Self {
            http: reqwest::Client::new(),
            app_id: cfg.cf_app_id.clone(),
            app_token: cfg.cf_app_token.clone(),
            turn_key_id: cfg.cf_turn_key_id.clone(),
            turn_key_token: cfg.cf_turn_key_token.clone(),
        }
    }

    /// Call `{SFU_BASE}/apps/{appId}{path}` with the app token.
    pub async fn sfu(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> anyhow::Result<CfResponse> {
        let url = format!("{SFU_BASE}/apps/{}{}", self.app_id, path);
        let mut req = self
            .http
            .request(method, url)
            .bearer_auth(&self.app_token);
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
        Ok(CfResponse { status, body })
    }

    /// ICE servers for the browser. Always includes Cloudflare STUN; adds TURN when configured.
    pub async fn ice_servers(&self) -> Value {
        let stun = json!({ "urls": "stun:stun.cloudflare.com:3478" });

        let (Some(key_id), Some(key_token)) = (&self.turn_key_id, &self.turn_key_token) else {
            return json!([stun]);
        };

        let url = format!(
            "{SFU_BASE}/turn/keys/{key_id}/credentials/generate-ice-servers"
        );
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
