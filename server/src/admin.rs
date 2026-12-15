//! Admin panel API: approve and manage accounts, create rooms, choose who can join them.
//!
//! After a change that takes access away, always call `auth.forget_cached()` and then
//! `state.kick(...)`, in that order. `ws.rs` relies on it to not let anyone slip in between.

use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::{clean_email, AdminUser, AuthError};
use crate::rooms::access;
use crate::state::{RoomId, Shared};

type Done = Result<StatusCode, AuthError>;

/// id, email, username, display name, admin, disabled, approved, created, last login (ms).
type UserRow = (u64, Option<String>, Option<String>, String, bool, bool, bool, i64, Option<i64>);

/// GET /api/admin/overview - every account, and every room with its members.
pub async fn overview(
    _admin: AdminUser,
    State(state): State<Shared>,
) -> Result<Json<Value>, AuthError> {
    let db = &state.auth.db;
    let users: Vec<UserRow> = sqlx::query_as(
        "SELECT id, email, username, display_name, is_admin, is_disabled,
                approved_at IS NOT NULL,
                CAST(UNIX_TIMESTAMP(created_at) * 1000 AS SIGNED),
                CAST(UNIX_TIMESTAMP(last_login_at) * 1000 AS SIGNED)
         FROM users ORDER BY display_name, id",
    )
    .fetch_all(db)
    .await?;
    let rooms: Vec<(u64, String)> = sqlx::query_as("SELECT id, name FROM rooms ORDER BY name")
        .fetch_all(db)
        .await?;
    let members: Vec<(u64, u64)> = sqlx::query_as("SELECT room_id, user_id FROM room_members")
        .fetch_all(db)
        .await?;

    let users: Vec<Value> = users
        .into_iter()
        .map(|(id, email, username, name, is_admin, disabled, approved, created, last_login)| {
            json!({
                "id": id,
                "email": email,
                "username": username,
                "displayName": name,
                "isAdmin": is_admin,
                "disabled": disabled,
                "approved": approved,
                "createdAt": created,
                "lastLoginAt": last_login,
            })
        })
        .collect();
    let rooms: Vec<Value> = rooms
        .into_iter()
        .map(|(id, name)| {
            let ids: Vec<u64> = members.iter().filter(|m| m.0 == id).map(|m| m.1).collect();
            json!({ "id": id, "name": name, "memberIds": ids })
        })
        .collect();
    Ok(Json(json!({ "users": users, "rooms": rooms })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserChanges {
    /// Let a new account log in.
    #[serde(default)]
    approve: bool,
    is_admin: Option<bool>,
    disabled: Option<bool>,
    email: Option<String>,
}

/// PATCH /api/admin/users/{id}
pub async fn update_user(
    AdminUser(admin): AdminUser,
    State(state): State<Shared>,
    Path(id): Path<u64>,
    Json(body): Json<UserChanges>,
) -> Done {
    // Nobody can remove their own admin rights, so there is always an admin left.
    if id == admin.id && (body.is_admin == Some(false) || body.disabled == Some(true)) {
        return Err(AuthError::BadInput("You can't do that to your own account"));
    }
    let email = body
        .email
        .map(|e| clean_email(&e).ok_or(AuthError::BadInput("Enter a valid email address")))
        .transpose()?;

    let mut tx = state.auth.db.begin().await?;
    let exists: Option<(u64,)> = sqlx::query_as("SELECT id FROM users WHERE id = ? FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    if exists.is_none() {
        return Err(AuthError::NotFound);
    }
    if body.approve {
        sqlx::query("UPDATE users SET approved_at = COALESCE(approved_at, NOW(3)) WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(on) = body.is_admin {
        sqlx::query("UPDATE users SET is_admin = ? WHERE id = ?")
            .bind(on)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(on) = body.disabled {
        sqlx::query("UPDATE users SET is_disabled = ? WHERE id = ?")
            .bind(on)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(email) = &email {
        sqlx::query("UPDATE users SET email = ? WHERE id = ?")
            .bind(email)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(AuthError::or_email_taken)?;
        // Links already sent to the old address must stop working.
        sqlx::query("DELETE FROM password_resets WHERE user_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    tracing::info!(
        admin = admin.id, user = id, approve = body.approve, is_admin = ?body.is_admin,
        disabled = ?body.disabled, email_changed = email.is_some(), "account changed"
    );

    state.auth.forget_cached();
    if body.disabled == Some(true) {
        state.kick(Some(id), None, "Your account was disabled.");
    } else if body.is_admin == Some(false) {
        // Admins can be in rooms they were never added to.
        for room in state.rooms_with(id) {
            if access(&state, id, room).await?.is_none() {
                state.kick(Some(id), Some(room), "You no longer have access to this room.");
            }
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// DELETE /api/admin/users/{id} - delete an account, or reject a new one.
pub async fn delete_user(
    AdminUser(admin): AdminUser,
    State(state): State<Shared>,
    Path(id): Path<u64>,
) -> Done {
    if id == admin.id {
        return Err(AuthError::BadInput("You can't delete your own account"));
    }
    let deleted = sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(id)
        .execute(&state.auth.db)
        .await?
        .rows_affected();
    if deleted == 0 {
        return Err(AuthError::NotFound);
    }
    tracing::info!(admin = admin.id, user = id, "account deleted");
    state.auth.forget_cached();
    state.kick(Some(id), None, "Your account was deleted.");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct RoomBody {
    name: String,
}

impl RoomBody {
    fn name(&self) -> Result<&str, AuthError> {
        let name = self.name.trim();
        if (1..=64).contains(&name.chars().count()) && !name.chars().any(char::is_control) {
            Ok(name)
        } else {
            Err(AuthError::BadInput("Room name must be 1-64 characters"))
        }
    }
}

fn or_name_taken(e: sqlx::Error) -> AuthError {
    match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => AuthError::RoomNameTaken,
        _ => AuthError::Database(e),
    }
}

/// POST /api/admin/rooms
pub async fn create_room(
    AdminUser(admin): AdminUser,
    State(state): State<Shared>,
    Json(body): Json<RoomBody>,
) -> Result<(StatusCode, Json<Value>), AuthError> {
    let id = sqlx::query("INSERT INTO rooms (name) VALUES (?)")
        .bind(body.name()?)
        .execute(&state.auth.db)
        .await
        .map_err(or_name_taken)?
        .last_insert_id();
    tracing::info!(admin = admin.id, room = id, "room created");
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

/// PATCH /api/admin/rooms/{id} - rename.
pub async fn rename_room(
    _admin: AdminUser,
    State(state): State<Shared>,
    Path(id): Path<RoomId>,
    Json(body): Json<RoomBody>,
) -> Done {
    let found = sqlx::query("UPDATE rooms SET name = ? WHERE id = ?")
        .bind(body.name()?)
        .bind(id)
        .execute(&state.auth.db)
        .await
        .map_err(or_name_taken)?
        .rows_affected();
    if found == 0 {
        return Err(AuthError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// DELETE /api/admin/rooms/{id}
pub async fn delete_room(
    AdminUser(admin): AdminUser,
    State(state): State<Shared>,
    Path(id): Path<RoomId>,
) -> Done {
    let deleted = sqlx::query("DELETE FROM rooms WHERE id = ?")
        .bind(id)
        .execute(&state.auth.db)
        .await?
        .rows_affected();
    if deleted == 0 {
        return Err(AuthError::NotFound);
    }
    tracing::info!(admin = admin.id, room = id, "room deleted");
    state.auth.forget_cached();
    state.kick(None, Some(id), "This room was deleted.");
    Ok(StatusCode::NO_CONTENT)
}

/// PUT /api/admin/rooms/{room}/members/{user}
pub async fn add_member(
    _admin: AdminUser,
    State(state): State<Shared>,
    Path((room, user)): Path<(RoomId, u64)>,
) -> Done {
    // Selecting the ids makes a deleted room or account a 404 instead of a database error.
    let matched = sqlx::query(
        "INSERT INTO room_members (room_id, user_id)
         SELECT r.id, u.id FROM rooms r JOIN users u ON u.id = ? WHERE r.id = ?
         ON DUPLICATE KEY UPDATE user_id = VALUES(user_id)",
    )
    .bind(user)
    .bind(room)
    .execute(&state.auth.db)
    .await?
    .rows_affected();
    if matched == 0 {
        return Err(AuthError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// DELETE /api/admin/rooms/{room}/members/{user}
pub async fn remove_member(
    _admin: AdminUser,
    State(state): State<Shared>,
    Path((room, user)): Path<(RoomId, u64)>,
) -> Done {
    sqlx::query("DELETE FROM room_members WHERE room_id = ? AND user_id = ?")
        .bind(room)
        .bind(user)
        .execute(&state.auth.db)
        .await?;
    state.auth.forget_cached();
    // Admins keep access to every room.
    if access(&state, user, room).await?.is_none() {
        state.kick(Some(user), Some(room), "You no longer have access to this room.");
    }
    Ok(StatusCode::NO_CONTENT)
}
