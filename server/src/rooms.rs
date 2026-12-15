//! Which rooms exist and who may see them. Rooms are created by admins (see `admin.rs`).

use axum::{extract::State, Json};
use serde_json::{json, Value};

use crate::auth::{AuthError, AuthUser};
use crate::state::{RoomId, Shared};

/// The room's name if this user may join it right now, straight from the database.
pub async fn access(
    state: &Shared,
    user_id: u64,
    room_id: RoomId,
) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(String,)> = sqlx::query_as(
        "SELECT r.name FROM rooms r JOIN users u ON u.id = ?
         WHERE r.id = ? AND u.is_disabled = 0 AND u.approved_at IS NOT NULL
           AND (u.is_admin = 1 OR EXISTS (
             SELECT 1 FROM room_members m WHERE m.room_id = r.id AND m.user_id = u.id))",
    )
    .bind(user_id)
    .bind(room_id)
    .fetch_optional(&state.auth.db)
    .await?;
    Ok(row.map(|(name,)| name))
}

/// GET /api/rooms - the rooms this user can join, and who is in them.
pub async fn list(user: AuthUser, State(state): State<Shared>) -> Result<Json<Value>, AuthError> {
    let rows: Vec<(u64, String)> = sqlx::query_as(
        "SELECT r.id, r.name FROM rooms r
         WHERE ? OR EXISTS (
           SELECT 1 FROM room_members m WHERE m.room_id = r.id AND m.user_id = ?)
         ORDER BY r.name",
    )
    .bind(user.is_admin)
    .bind(user.id)
    .fetch_all(&state.auth.db)
    .await?;

    let live = state.rooms.lock().unwrap();
    let rooms: Vec<Value> = rows
        .into_iter()
        .map(|(id, name)| {
            let mut people: Vec<&str> = live
                .get(&id)
                .map(|r| r.peers.values().map(|p| p.info.username.as_str()).collect())
                .unwrap_or_default();
            people.sort_unstable();
            json!({ "id": id, "name": name, "people": people })
        })
        .collect();
    Ok(Json(json!({ "rooms": rooms })))
}
