use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;

use crate::sfu::{Backend, SfuClient};

pub type Shared = Arc<AppState>;

pub struct AppState {
    pub sfu: SfuClient,
    pub rooms: Mutex<HashMap<String, Room>>,
    /// SFU session ids created through this server, and which SFU holds each. Requests
    /// for any other session id are rejected, so the proxy can't be used against
    /// arbitrary sessions.
    pub sessions: Mutex<HashMap<String, Backend>>,
}

impl AppState {
    pub fn new(sfu: SfuClient) -> Shared {
        Arc::new(Self {
            sfu,
            rooms: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
        })
    }

    pub fn session_backend(&self, id: &str) -> Option<Backend> {
        self.sessions.lock().unwrap().get(id).copied()
    }

    pub fn owns_session(&self, id: &str) -> bool {
        self.session_backend(id).is_some()
    }
}

#[derive(Default)]
pub struct Room {
    pub peers: HashMap<String, Peer>,
    /// The SFU this room's media runs on. Everyone in a room must use the same SFU,
    /// since tracks can't be pulled across SFUs. Cleared when the room empties.
    pub backend: Option<Backend>,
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
