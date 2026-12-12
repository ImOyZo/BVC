use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;

use crate::auth::Auth;
use crate::sfu::{Backend, SfuClient};

pub type Shared = Arc<AppState>;

/// An SFU session created through this server.
#[derive(Clone, Copy)]
pub struct SfuSession {
    pub backend: Backend,
    /// The account that created it; only they may change it.
    pub user_id: u64,
}

pub struct AppState {
    pub auth: Auth,
    pub sfu: SfuClient,
    pub rooms: Mutex<HashMap<String, Room>>,
    /// SFU session ids created through this server, and who owns each. Requests
    /// for any other session id are rejected, so the proxy can't be used against
    /// arbitrary sessions.
    pub sessions: Mutex<HashMap<String, SfuSession>>,
}

impl AppState {
    pub fn new(sfu: SfuClient, auth: Auth) -> Shared {
        Arc::new(Self {
            auth,
            sfu,
            rooms: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
        })
    }

    pub fn session(&self, id: &str) -> Option<SfuSession> {
        self.sessions.lock().unwrap().get(id).copied()
    }

    pub fn owns_session(&self, user_id: u64, id: &str) -> bool {
        self.session(id).is_some_and(|s| s.user_id == user_id)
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
    pub user_id: u64,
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
    /// The account's display name.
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
