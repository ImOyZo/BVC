//! HTTP routes the web/desktop clients call. Each one forwards to the SFU that holds the
//! session (your own SFU or Cloudflare), adding the secret app token server-side so it
//! never reaches clients.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::AuthUser;
use crate::sfu::SfuResponse;
use crate::state::{RoomId, SfuSession, Shared};

fn error(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "errorDescription": msg.into() }))).into_response()
}

fn relay(res: anyhow::Result<SfuResponse>) -> Response {
    match res {
        Ok(r) => {
            let status =
                StatusCode::from_u16(r.status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            (status, Json(r.body)).into_response()
        }
        Err(e) => {
            tracing::error!("SFU request failed: {e}");
            error(StatusCode::BAD_GATEWAY, "could not reach the SFU")
        }
    }
}

fn unknown_session() -> Response {
    error(StatusCode::NOT_FOUND, "unknown session")
}

/// Session `id`, if this user created it.
fn own_session(state: &Shared, user: &AuthUser, id: &str) -> Result<SfuSession, Response> {
    state
        .session(id)
        .filter(|s| s.user_id == user.id)
        .ok_or_else(unknown_session)
}

/// GET /api/config
pub async fn config(_user: AuthUser, State(state): State<Shared>) -> Json<Value> {
    Json(json!({ "iceServers": state.sfu.ice_servers().await }))
}

#[derive(Deserialize)]
pub struct NewSessionQuery {
    room: RoomId,
}

/// POST /api/sessions/new?room={id}
///
/// Only for people who are in the room. Uses the SFU the room is already on; otherwise
/// your own SFU, falling back to Cloudflare.
pub async fn new_session(
    user: AuthUser,
    State(state): State<Shared>,
    Query(q): Query<NewSessionQuery>,
) -> Response {
    let not_in_room = || error(StatusCode::FORBIDDEN, "join the room first");
    let pinned = match state.rooms.lock().unwrap().get(&q.room) {
        Some(room) if room.has_user(user.id) => room.backend,
        _ => return not_in_room(),
    };

    let (backend, res) = match state.sfu.create_session(pinned).await {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("could not create an SFU session: {e}");
            return error(StatusCode::BAD_GATEWAY, "no SFU is available");
        }
    };
    let Some(id) = res.body.get("sessionId").and_then(Value::as_str) else {
        return relay(Ok(res));
    };

    {
        let mut rooms = state.rooms.lock().unwrap();
        // They may have left or been removed while the SFU was answering.
        let Some(room) = rooms.get_mut(&q.room).filter(|r| r.has_user(user.id)) else {
            return not_in_room();
        };
        if room.backend != Some(backend) {
            if let Some(old) = room.backend {
                tracing::warn!(room = q.room, "room moved from {old:?} SFU to {backend:?} SFU");
            }
            room.backend = Some(backend);
        }
        state.sessions.lock().unwrap().insert(
            id.to_string(),
            SfuSession { backend, user_id: user.id, room: q.room },
        );
    }
    tracing::info!(room = q.room, session = %id, "session on {backend:?} SFU");
    relay(Ok(res))
}

/// POST /api/sessions/{id}/tracks/new — push local tracks or pull remote ones.
pub async fn new_tracks(
    user: AuthUser,
    State(state): State<Shared>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let SfuSession { backend, room, .. } = match own_session(&state, &user, &id) {
        Ok(s) => s,
        Err(r) => return r,
    };
    // Remote tracks may only be pulled from sessions in the same room, on the same SFU.
    if let Some(tracks) = body.get("tracks").and_then(Value::as_array) {
        for t in tracks {
            if t.get("location").and_then(Value::as_str) == Some("remote") {
                let sid = t.get("sessionId").and_then(Value::as_str).unwrap_or("");
                match state.session(sid) {
                    Some(s) if s.room == room && s.backend == backend => {}
                    Some(s) if s.room == room => {
                        return error(
                            StatusCode::CONFLICT,
                            "that track is on a different SFU; rejoin the room",
                        )
                    }
                    _ => return unknown_session(),
                }
            }
        }
    }
    relay(
        state
            .sfu
            .call(backend, Method::POST, &format!("/sessions/{id}/tracks/new"), Some(body))
            .await,
    )
}

/// PUT /api/sessions/{id}/renegotiate
pub async fn renegotiate(
    user: AuthUser,
    State(state): State<Shared>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let backend = match own_session(&state, &user, &id) {
        Ok(s) => s.backend,
        Err(r) => return r,
    };
    relay(
        state
            .sfu
            .call(backend, Method::PUT, &format!("/sessions/{id}/renegotiate"), Some(body))
            .await,
    )
}

/// PUT /api/sessions/{id}/tracks/close
pub async fn close_tracks(
    user: AuthUser,
    State(state): State<Shared>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let backend = match own_session(&state, &user, &id) {
        Ok(s) => s.backend,
        Err(r) => return r,
    };
    relay(
        state
            .sfu
            .call(backend, Method::PUT, &format!("/sessions/{id}/tracks/close"), Some(body))
            .await,
    )
}

/// GET /api/sessions/{id}
pub async fn get_session(
    user: AuthUser,
    State(state): State<Shared>,
    Path(id): Path<String>,
) -> Response {
    let backend = match own_session(&state, &user, &id) {
        Ok(s) => s.backend,
        Err(r) => return r,
    };
    relay(
        state
            .sfu
            .call(backend, Method::GET, &format!("/sessions/{id}"), None)
            .await,
    )
}
