//! HTTP routes the web/desktop clients call. Each one forwards to the Cloudflare
//! Realtime SFU API, adding the secret app token server-side so it never reaches clients.

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use reqwest::Method;
use serde_json::{json, Value};

use crate::state::Shared;

fn error(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "errorDescription": msg.into() }))).into_response()
}

fn relay(res: anyhow::Result<crate::cloudflare::CfResponse>) -> Response {
    match res {
        Ok(r) => {
            let status =
                StatusCode::from_u16(r.status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            (status, Json(r.body)).into_response()
        }
        Err(e) => {
            tracing::error!("cloudflare request failed: {e}");
            error(StatusCode::BAD_GATEWAY, "could not reach Cloudflare")
        }
    }
}

fn check_session(state: &Shared, id: &str) -> Result<(), Response> {
    if state.owns_session(id) {
        Ok(())
    } else {
        Err(error(StatusCode::NOT_FOUND, "unknown session"))
    }
}

/// GET /api/config
pub async fn config(State(state): State<Shared>) -> Json<Value> {
    Json(json!({ "iceServers": state.cf.ice_servers().await }))
}

/// POST /api/sessions/new
pub async fn new_session(State(state): State<Shared>) -> Response {
    let res = state.cf.sfu(Method::POST, "/sessions/new", None).await;
    if let Ok(r) = &res {
        if let Some(id) = r.body.get("sessionId").and_then(Value::as_str) {
            state.sessions.lock().unwrap().insert(id.to_string());
        }
    }
    relay(res)
}

/// POST /api/sessions/{id}/tracks/new — push local tracks or pull remote ones.
pub async fn new_tracks(
    State(state): State<Shared>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = check_session(&state, &id) {
        return r;
    }
    // Remote tracks may only be pulled from sessions this server created.
    if let Some(tracks) = body.get("tracks").and_then(Value::as_array) {
        for t in tracks {
            if t.get("location").and_then(Value::as_str) == Some("remote") {
                let sid = t.get("sessionId").and_then(Value::as_str).unwrap_or("");
                if let Err(r) = check_session(&state, sid) {
                    return r;
                }
            }
        }
    }
    relay(
        state
            .cf
            .sfu(Method::POST, &format!("/sessions/{id}/tracks/new"), Some(body))
            .await,
    )
}

/// PUT /api/sessions/{id}/renegotiate
pub async fn renegotiate(
    State(state): State<Shared>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = check_session(&state, &id) {
        return r;
    }
    relay(
        state
            .cf
            .sfu(Method::PUT, &format!("/sessions/{id}/renegotiate"), Some(body))
            .await,
    )
}

/// PUT /api/sessions/{id}/tracks/close
pub async fn close_tracks(
    State(state): State<Shared>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = check_session(&state, &id) {
        return r;
    }
    relay(
        state
            .cf
            .sfu(Method::PUT, &format!("/sessions/{id}/tracks/close"), Some(body))
            .await,
    )
}

/// GET /api/sessions/{id}
pub async fn get_session(State(state): State<Shared>, Path(id): Path<String>) -> Response {
    if let Err(r) = check_session(&state, &id) {
        return r;
    }
    relay(state.cf.sfu(Method::GET, &format!("/sessions/{id}"), None).await)
}
