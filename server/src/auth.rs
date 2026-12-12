//! Accounts and login sessions.
//!
//! The browser holds a random token in an HttpOnly cookie; the database only stores its
//! SHA-256. Handlers that need a signed-in user take an [`AuthUser`] argument.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::password_hash::rand_core::{OsRng, RngCore};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::{
    extract::{ConnectInfo, FromRequestParts, State},
    http::{header, request::Parts, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::MySqlPool;
use tokio::sync::Semaphore;

use crate::state::Shared;

const COOKIE: &str = "bvc_session";
const SESSION_DAYS: u32 = 30;
/// Failed logins allowed per 15 minutes before answering 429.
const MAX_FAILS_PER_USERNAME: i64 = 10;
const MAX_FAILS_PER_IP: i64 = 30;
/// How long a checked session is trusted without asking the database again. Starting a
/// call makes many requests in a row, and the database may be far away.
const CACHE_TTL: Duration = Duration::from_secs(30);

type TokenHash = [u8; 32];

pub struct Auth {
    db: MySqlPool,
    trust_proxy: bool,
    cache: Mutex<HashMap<TokenHash, (AuthUser, Instant)>>,
    /// Argon2 is deliberately heavy, so only a few hashes run at once.
    hash_slots: Semaphore,
    /// Checked when the username doesn't exist, so both cases take equally long.
    dummy_hash: String,
}

impl Auth {
    pub fn new(db: MySqlPool, trust_proxy: bool) -> anyhow::Result<Self> {
        Ok(Self {
            db,
            trust_proxy,
            cache: Mutex::new(HashMap::new()),
            hash_slots: Semaphore::new(4),
            dummy_hash: hash_password("not a real password")
                .map_err(|e| anyhow::anyhow!("argon2: {e}"))?,
        })
    }

    async fn find_session(&self, token: &TokenHash) -> Result<Option<AuthUser>, AuthError> {
        if let Some((user, at)) = self.cache.lock().unwrap().get(token) {
            if at.elapsed() < CACHE_TTL {
                return Ok(Some(user.clone()));
            }
        }
        let row: Option<(u64, u64, String, String)> = sqlx::query_as(
            "SELECT s.id, u.id, u.username, u.display_name
             FROM user_sessions s JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = ? AND s.revoked_at IS NULL
               AND s.expires_at > NOW(3) AND u.is_disabled = 0",
        )
        .bind(&token[..])
        .fetch_optional(&self.db)
        .await?;
        let Some((session_id, id, username, display_name)) = row else {
            self.cache.lock().unwrap().remove(token);
            return Ok(None);
        };
        // At most one write per session every 5 minutes.
        sqlx::query(
            "UPDATE user_sessions SET last_seen_at = NOW(3)
             WHERE id = ? AND last_seen_at < NOW(3) - INTERVAL 5 MINUTE",
        )
        .bind(session_id)
        .execute(&self.db)
        .await?;

        let user = AuthUser { id, username, display_name };
        self.cache
            .lock()
            .unwrap()
            .insert(*token, (user.clone(), Instant::now()));
        Ok(Some(user))
    }

    /// Create a login session and return the Set-Cookie value.
    async fn start_session(&self, user_id: u64, client: &Client) -> Result<String, AuthError> {
        let mut raw = [0u8; 32];
        OsRng.fill_bytes(&mut raw);
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();

        sqlx::query(
            "INSERT INTO user_sessions (user_id, token_hash, expires_at, ip, user_agent)
             VALUES (?, ?, NOW(3) + INTERVAL ? DAY, ?, ?)",
        )
        .bind(user_id)
        .bind(&hash_token(&token)[..])
        .bind(SESSION_DAYS)
        .bind(client.ip_bytes())
        .bind(&client.user_agent)
        .execute(&self.db)
        .await?;
        Ok(cookie(&token, SESSION_DAYS * 86_400, client.https))
    }

    /// Run a password hash/verify off the async threads, a few at a time.
    async fn heavy<T: Send + 'static>(
        &self,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, AuthError> {
        let _slot = self.hash_slots.acquire().await.map_err(|_| AuthError::Internal)?;
        tokio::task::spawn_blocking(f).await.map_err(|_| AuthError::Internal)
    }

    /// Delete expired rows. Called periodically from `main`.
    pub async fn cleanup(&self) {
        self.cache
            .lock()
            .unwrap()
            .retain(|_, (_, at)| at.elapsed() < CACHE_TTL);
        for sql in [
            "DELETE FROM user_sessions WHERE expires_at < NOW(3)",
            "DELETE FROM login_attempts WHERE created_at < NOW(3) - INTERVAL 1 DAY",
        ] {
            if let Err(e) = sqlx::query(sql).execute(&self.db).await {
                tracing::warn!("auth cleanup failed: {e}");
            }
        }
    }
}

// ---------------------------------------------------------------- errors

pub enum AuthError {
    BadInput(&'static str),
    NotSignedIn,
    WrongCredentials,
    Disabled,
    UsernameTaken,
    TooManyAttempts,
    Database(sqlx::Error),
    Internal,
}

impl From<sqlx::Error> for AuthError {
    fn from(e: sqlx::Error) -> Self {
        Self::Database(e)
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            Self::BadInput(m) => (StatusCode::BAD_REQUEST, m),
            Self::NotSignedIn => (StatusCode::UNAUTHORIZED, "please log in"),
            Self::WrongCredentials => (StatusCode::UNAUTHORIZED, "Wrong username or password"),
            Self::Disabled => (StatusCode::FORBIDDEN, "This account is disabled"),
            Self::UsernameTaken => (StatusCode::CONFLICT, "That username is already taken"),
            Self::TooManyAttempts => (
                StatusCode::TOO_MANY_REQUESTS,
                "Too many failed logins. Try again in 15 minutes",
            ),
            Self::Database(e) => {
                tracing::error!("database error: {e}");
                (StatusCode::SERVICE_UNAVAILABLE, "The database is not available right now")
            }
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong"),
        };
        (status, Json(json!({ "errorDescription": msg }))).into_response()
    }
}

// ---------------------------------------------------------------- extractors

/// The signed-in user. Using this as a handler argument makes the route require login.
#[derive(Clone, Debug)]
pub struct AuthUser {
    pub id: u64,
    pub username: String,
    pub display_name: String,
}

impl AuthUser {
    fn json(&self) -> serde_json::Value {
        json!({ "user": { "username": self.username, "displayName": self.display_name } })
    }
}

impl FromRequestParts<Shared> for AuthUser {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, AuthError> {
        let token = token_from(&parts.headers).ok_or(AuthError::NotSignedIn)?;
        state
            .auth
            .find_session(&hash_token(token))
            .await?
            .ok_or(AuthError::NotSignedIn)
    }
}

/// Who is making the request, for session records and login throttling.
pub struct Client {
    ip: Option<IpAddr>,
    user_agent: Option<String>,
    https: bool,
}

impl Client {
    /// Same byte format as MySQL's INET6_ATON().
    fn ip_bytes(&self) -> Option<Vec<u8>> {
        self.ip.map(|ip| match ip {
            IpAddr::V4(v4) => v4.octets().to_vec(),
            IpAddr::V6(v6) => v6.octets().to_vec(),
        })
    }
}

impl FromRequestParts<Shared> for Client {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, Self::Rejection> {
        let get = |name: &str| parts.headers.get(name).and_then(|v| v.to_str().ok());
        // The last X-Forwarded-For entry is the one our own proxy added; earlier ones can
        // be forged by the client. Ignored completely unless TRUST_PROXY is on.
        let forwarded = state
            .auth
            .trust_proxy
            .then(|| get("x-forwarded-for"))
            .flatten()
            .and_then(|v| v.rsplit(',').next())
            .and_then(|v| v.trim().parse::<IpAddr>().ok());
        let direct = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip());
        Ok(Self {
            ip: forwarded.or(direct).map(|ip| ip.to_canonical()),
            user_agent: get("user-agent").map(|v| v.chars().take(255).collect()),
            https: get("x-forwarded-proto") == Some("https"),
        })
    }
}

// ---------------------------------------------------------------- routes

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterBody {
    username: String,
    password: String,
    display_name: Option<String>,
}

/// POST /api/auth/register - create an account and log in.
pub async fn register(
    State(state): State<Shared>,
    client: Client,
    Json(body): Json<RegisterBody>,
) -> Result<Response, AuthError> {
    let username = body.username.trim().to_string();
    if !valid_username(&username) {
        return Err(AuthError::BadInput(
            "Username must be 3-32 characters: letters, digits, dot, - or _",
        ));
    }
    if !(8..=128).contains(&body.password.chars().count()) {
        return Err(AuthError::BadInput("Password must be 8-128 characters"));
    }
    let display_name = body
        .display_name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| username.clone());
    if display_name.chars().count() > 32 || display_name.chars().any(char::is_control) {
        return Err(AuthError::BadInput("Display name must be at most 32 characters"));
    }

    let auth = &state.auth;
    let password = body.password;
    let hash = auth
        .heavy(move || hash_password(&password))
        .await?
        .map_err(|_| AuthError::Internal)?;

    let id = sqlx::query(
        "INSERT INTO users (username, display_name, password_hash, last_login_at)
         VALUES (?, ?, ?, NOW(3))",
    )
    .bind(&username)
    .bind(&display_name)
    .bind(&hash)
    .execute(&auth.db)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => AuthError::UsernameTaken,
        _ => AuthError::Database(e),
    })?
    .last_insert_id();

    let set_cookie = auth.start_session(id, &client).await?;
    tracing::info!(%username, "registered");
    let user = AuthUser { id, username, display_name };
    Ok((
        StatusCode::CREATED,
        [(header::SET_COOKIE, set_cookie)],
        Json(user.json()),
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct LoginBody {
    username: String,
    password: String,
}

/// POST /api/auth/login
pub async fn login(
    State(state): State<Shared>,
    client: Client,
    Json(body): Json<LoginBody>,
) -> Result<Response, AuthError> {
    let username = body.username.trim().to_string();
    if !valid_username(&username) || body.password.chars().count() > 128 {
        return Err(AuthError::WrongCredentials);
    }
    let auth = &state.auth;

    // Record the attempt as failed before checking anything, so parallel guesses all
    // count towards the limit. It is marked successful below.
    let attempt = sqlx::query("INSERT INTO login_attempts (username, ip, success) VALUES (?, ?, 0)")
        .bind(&username)
        .bind(client.ip_bytes())
        .execute(&auth.db)
        .await?
        .last_insert_id();
    let (by_name, by_ip): (i64, i64) = sqlx::query_as(
        "SELECT
           (SELECT COUNT(*) FROM login_attempts
             WHERE username = ? AND success = 0 AND created_at > NOW(3) - INTERVAL 15 MINUTE),
           (SELECT COUNT(*) FROM login_attempts
             WHERE ip = ? AND success = 0 AND created_at > NOW(3) - INTERVAL 15 MINUTE)",
    )
    .bind(&username)
    .bind(client.ip_bytes())
    .fetch_one(&auth.db)
    .await?;
    if by_name > MAX_FAILS_PER_USERNAME || by_ip > MAX_FAILS_PER_IP {
        // Refused attempts don't count, otherwise retrying would extend the wait forever.
        sqlx::query("DELETE FROM login_attempts WHERE id = ?")
            .bind(attempt)
            .execute(&auth.db)
            .await?;
        return Err(AuthError::TooManyAttempts);
    }

    // password_hash has a binary collation, so it is read as bytes.
    let row: Option<(u64, String, String, Vec<u8>, bool)> = sqlx::query_as(
        "SELECT id, username, display_name, password_hash, is_disabled
         FROM users WHERE username = ?",
    )
    .bind(&username)
    .fetch_optional(&auth.db)
    .await?;
    let stored = match &row {
        Some(r) => String::from_utf8_lossy(&r.3).into_owned(),
        None => auth.dummy_hash.clone(),
    };
    let password = body.password;
    let matches = auth.heavy(move || verify_password(&password, &stored)).await?;

    let Some((id, username, display_name, _, disabled)) = row.filter(|_| matches) else {
        return Err(AuthError::WrongCredentials);
    };
    sqlx::query("UPDATE login_attempts SET success = 1 WHERE id = ?")
        .bind(attempt)
        .execute(&auth.db)
        .await?;
    if disabled {
        return Err(AuthError::Disabled);
    }
    // Keep updated_at for real profile changes.
    sqlx::query("UPDATE users SET last_login_at = NOW(3), updated_at = updated_at WHERE id = ?")
        .bind(id)
        .execute(&auth.db)
        .await?;

    let set_cookie = auth.start_session(id, &client).await?;
    tracing::info!(%username, "logged in");
    let user = AuthUser { id, username, display_name };
    Ok(([(header::SET_COOKIE, set_cookie)], Json(user.json())).into_response())
}

/// POST /api/auth/logout
pub async fn logout(
    State(state): State<Shared>,
    client: Client,
    headers: HeaderMap,
) -> Result<Response, AuthError> {
    if let Some(token) = token_from(&headers) {
        let hash = hash_token(token);
        sqlx::query(
            "UPDATE user_sessions SET revoked_at = NOW(3)
             WHERE token_hash = ? AND revoked_at IS NULL",
        )
        .bind(&hash[..])
        .execute(&state.auth.db)
        .await?;
        state.auth.cache.lock().unwrap().remove(&hash);
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, cookie("", 0, client.https))],
    )
        .into_response())
}

/// GET /api/auth/me
pub async fn me(user: AuthUser) -> Json<serde_json::Value> {
    Json(user.json())
}

// ---------------------------------------------------------------- helpers

fn valid_username(name: &str) -> bool {
    (3..=32).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn hash_password(password: &str) -> Result<String, argon2::password_hash::Error> {
    let salt = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)?
        .to_string())
}

fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .and_then(|h| Argon2::default().verify_password(password.as_bytes(), &h))
        .is_ok()
}

fn hash_token(token: &str) -> TokenHash {
    Sha256::digest(token.as_bytes()).into()
}

fn token_from(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, value)| value)
}

/// SameSite=Lax keeps other websites from using the cookie for requests or WebSockets.
fn cookie(value: &str, max_age: u32, https: bool) -> String {
    let secure = if https { "; Secure" } else { "" };
    format!("{COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_round_trip() {
        let hash = hash_password("correct horse").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("correct horse", &hash));
        assert!(!verify_password("wrong horse", &hash));
        assert!(!verify_password("correct horse", "garbage"));
    }

    #[test]
    fn usernames() {
        for ok in ["bob", "a.b-c_9", &"x".repeat(32)] {
            assert!(valid_username(ok), "{ok}");
        }
        for bad in ["ab", "has space", "emoji😀", "<b>x</b>", &"x".repeat(33)] {
            assert!(!valid_username(bad), "{bad}");
        }
    }

    #[test]
    fn finds_token_among_cookies() {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, "a=1; bvc_session=tok; b=2".parse().unwrap());
        assert_eq!(token_from(&h), Some("tok"));
        h.insert(header::COOKIE, "xbvc_session=tok".parse().unwrap());
        assert_eq!(token_from(&h), None);
    }
}
