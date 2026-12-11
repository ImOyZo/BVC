use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;

use crate::cloudflare::CloudflareClient;

pub type Shared = Arc<AppState>;

pub struct AppState {
    pub cf: CloudflareClient,
    pub rooms: Mutex<HashMap<String, Room>>,
    /// Cloudflare session ids created through this server. Requests for any other
    /// session id are rejected, so the proxy can't be used against arbitrary sessions.
    pub sessions: Mutex<HashSet<String>>,
}

impl AppState {
    pub fn new(cf: CloudflareClient) -> Shared {
        Arc::new(Self {
            cf,
            rooms: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashSet::new()),
        })
    }

    pub fn owns_session(&self, id: &str) -> bool {
        self.sessions.lock().unwrap().contains(id)
    }
}

#[derive(Default)]
pub struct Room {
    pub peers: HashMap<String, Peer>,
}

pub struct Peer {
    pub info: PeerInfo,
    pub tx: UnboundedSender<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfo {
    pub track_name: String,
    /// "audio" | "video" | "screen" | "screen-audio"
    pub kind: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerInfo {
    pub id: String,
    pub username: String,
    pub session_id: Option<String>,
    pub tracks: Vec<TrackInfo>,
    pub mic_on: bool,
    pub cam_on: bool,
}

impl Room {
    /// Send a message to everyone in the room, optionally skipping one peer.
    pub fn broadcast(&self, msg: &str, except: Option<&str>) {
        for (id, peer) in &self.peers {
            if Some(id.as_str()) != except {
                let _ = peer.tx.send(msg.to_string());
            }
        }
    }
}
