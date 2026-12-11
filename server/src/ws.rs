//! Room presence / signaling over WebSocket.
//!
//! The media itself never touches this server: browsers send/receive media directly
//! with the SFU (your own or Cloudflare's). This socket only tells everyone in a room who
//! is present, which SFU session + track names each person publishes, mute state, and chat.

use axum::{
    extract::{
        ws::{Message, WebSocket},
        Path, Query, State, WebSocketUpgrade,
    },
    http::StatusCode,
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;

use crate::state::{Peer, PeerInfo, Shared, TrackInfo};

#[derive(Deserialize)]
pub struct JoinQuery {
    username: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum ClientMsg {
    /// Announce tracks pushed to Cloudflare (adds to the existing list).
    #[serde(rename_all = "camelCase")]
    Publish {
        session_id: String,
        tracks: Vec<TrackInfo>,
    },
    /// Remove tracks that were closed (e.g. screen share stopped).
    #[serde(rename_all = "camelCase")]
    Unpublish { track_names: Vec<String> },
    #[serde(rename_all = "camelCase")]
    State { mic_on: bool, cam_on: bool },
    Chat { text: String },
    Ping,
}

pub fn valid_room(room: &str) -> bool {
    !room.is_empty()
        && room.len() <= 64
        && room
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    Path(room): Path<String>,
    Query(q): Query<JoinQuery>,
    State(state): State<Shared>,
) -> Response {
    let username = q.username.trim().to_string();
    if username.is_empty() || username.chars().count() > 32 {
        return (StatusCode::BAD_REQUEST, "username must be 1-32 characters").into_response();
    }
    if !valid_room(&room) {
        return (
            StatusCode::BAD_REQUEST,
            "room must be 1-64 characters: letters, digits, - or _",
        )
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_socket(socket, state, room, username))
}

async fn handle_socket(socket: WebSocket, state: Shared, room_id: String, username: String) {
    let peer_id = uuid::Uuid::new_v4().to_string();
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    let info = PeerInfo {
        id: peer_id.clone(),
        username: username.clone(),
        session_id: None,
        tracks: vec![],
        mic_on: true,
        cam_on: true,
    };

    // Join: send welcome with current peers, tell others we arrived.
    {
        let mut rooms = state.rooms.lock().unwrap();
        let room = rooms.entry(room_id.clone()).or_default();
        let others: Vec<PeerInfo> = room.peers.values().map(|p| p.info.clone()).collect();
        let _ = tx.send(
            json!({ "type": "welcome", "selfId": peer_id, "room": room_id, "peers": others })
                .to_string(),
        );
        room.broadcast(
            &json!({ "type": "peer-joined", "peer": info }).to_string(),
            None,
        );
        room.peers.insert(peer_id.clone(), Peer { info, tx });
    }
    tracing::info!(room = %room_id, peer = %peer_id, %username, "joined");

    // Writer task: forward queued messages to the socket.
    let mut writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sink.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });

    // Reader loop.
    let reader_state = state.clone();
    let reader_room = room_id.clone();
    let reader_peer = peer_id.clone();
    let mut reader = tokio::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            let text = match msg {
                Message::Text(t) => t,
                Message::Close(_) => break,
                _ => continue,
            };
            match serde_json::from_str::<ClientMsg>(&text) {
                Ok(m) => handle_client_msg(&reader_state, &reader_room, &reader_peer, m),
                Err(e) => tracing::debug!("bad client message: {e}"),
            }
        }
    });

    tokio::select! {
        _ = &mut writer => reader.abort(),
        _ = &mut reader => writer.abort(),
    }

    // Leave.
    let mut rooms = state.rooms.lock().unwrap();
    if let Some(room) = rooms.get_mut(&room_id) {
        if let Some(peer) = room.peers.remove(&peer_id) {
            if let Some(sid) = &peer.info.session_id {
                state.sessions.lock().unwrap().remove(sid);
            }
        }
        room.broadcast(
            &json!({ "type": "peer-left", "peerId": peer_id }).to_string(),
            None,
        );
        if room.peers.is_empty() {
            rooms.remove(&room_id);
        }
    }
    tracing::info!(room = %room_id, peer = %peer_id, "left");
}

fn handle_client_msg(state: &Shared, room_id: &str, peer_id: &str, msg: ClientMsg) {
    let mut rooms = state.rooms.lock().unwrap();
    let Some(room) = rooms.get_mut(room_id) else { return };

    // Each arm yields (message to broadcast, whether to skip the sender).
    let out: Option<(String, bool)> = {
        let Some(peer) = room.peers.get_mut(peer_id) else { return };
        let peer_updated = |info: &PeerInfo| {
            Some((json!({ "type": "peer-updated", "peer": info }).to_string(), true))
        };
        match msg {
            ClientMsg::Publish { session_id, tracks } => {
                if !state.owns_session(&session_id) {
                    let _ = peer.tx.send(
                        json!({ "type": "error", "message": "unknown session" }).to_string(),
                    );
                    return;
                }
                peer.info.session_id = Some(session_id);
                for t in tracks {
                    if !peer.info.tracks.iter().any(|x| x.track_name == t.track_name) {
                        peer.info.tracks.push(t);
                    }
                }
                peer_updated(&peer.info)
            }
            ClientMsg::Unpublish { track_names } => {
                peer.info
                    .tracks
                    .retain(|t| !track_names.contains(&t.track_name));
                peer_updated(&peer.info)
            }
            ClientMsg::State { mic_on, cam_on } => {
                peer.info.mic_on = mic_on;
                peer.info.cam_on = cam_on;
                peer_updated(&peer.info)
            }
            ClientMsg::Chat { text } => {
                let text: String = text.trim().chars().take(2000).collect();
                if text.is_empty() {
                    return;
                }
                let msg = json!({
                    "type": "chat",
                    "from": { "id": peer.info.id, "username": peer.info.username },
                    "text": text,
                    "ts": std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0),
                });
                Some((msg.to_string(), false))
            }
            ClientMsg::Ping => {
                let _ = peer.tx.send(json!({ "type": "pong" }).to_string());
                None
            }
        }
    };

    if let Some((msg, skip_self)) = out {
        room.broadcast(&msg, skip_self.then_some(peer_id));
    }
}
