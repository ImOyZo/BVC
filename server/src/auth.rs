//! Accounts and login sessions.
//!
//! The browser holds a random token in an HttpOnly cookie; the database only stores its
//! SHA-256. Handlers that need a signed-in user take an [`AuthUser`] argument, and admin
//! handlers take an [`AdminUser`].

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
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

use crate::config::Config;
use crate::mail::Mailer;
use crate::state::Shared;

const COOKIE: &str = "bvc_session";
const SESSION_DAYS: u32 = 30;
/// Failed logins allowed per 15 minutes before answering 429.
const MAX_FAILS_PER_EMAIL: i64 = 10;
const MAX_FAILS_PER_IP: i64 = 30;
const MAX_RESETS_PER_HOUR: i64 = 3;
/// How long a checked session is trusted without asking the database again. Starting a
/// call makes many requests in a row, and the database may be far away.
const CACHE_TTL: Duration = Duration::from_secs(30);

type TokenHash = [u8; 32];

pub struct Auth {
    pub db: MySqlPool,
    trust_proxy: bool,
    /// Sends password resets. None when SMTP isn't configured.
    mailer: Option<Mailer>,
    /// Where reset links point. Never taken from the request, which an attacker controls.
    public_url: String,
    cache: Mutex<HashMap<TokenHash, (AuthUser, Instant)>>,
    /// Counts [`Auth::forget_cached`] calls, so a lookup that was already running can't put
    /// outdated permissions back in the cache.
    cache_version: AtomicU64,
    /// Argon2 is deliberately heavy, so only a few hashes run at once.
    hash_slots: Semaphore,
    /// Checked when the account doesn't exist, so both cases take equally long.
    dummy_hash: String,
}

impl Auth {
    pub fn new(db: MySqlPool, cfg: &Config) -> anyhow::Result<Self> {
        Ok(Self {
            db,
            trust_proxy: cfg.trust_proxy,
            mailer: cfg.smtp.as_ref().map(Mailer::new).transpose()?,
            public_url: cfg.public_url.clone().unwrap_or_default(),
            cache: Mutex::new(HashMap::new()),
            cache_version: AtomicU64::new(0),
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
        let version = self.version();
        let row: Option<(u64, u64, Option<String>, String, bool)> = sqlx::query_as(
            "SELECT s.id, u.id, u.email, u.display_name, u.is_admin
             FROM user_sessions s JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = ? AND s.revoked_at IS NULL
               AND s.expires_at > NOW(3)
               AND u.is_disabled = 0 AND u.approved_at IS NOT NULL",
        )
        .bind(&token[..])
        .fetch_optional(&self.db)
        .await?;
        let Some((session_id, id, email, display_name, is_admin)) = row else {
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

        let user = AuthUser { id, email: email.unwrap_or_default(), display_name, is_admin };
        let mut cache = self.cache.lock().unwrap();
        if self.version() == version {
            cache.insert(*token, (user.clone(), Instant::now()));
        }
        Ok(Some(user))
    }

    /// Changes whenever accounts or room access may have changed.
    pub fn version(&self) -> u64 {
        self.cache_version.load(Ordering::SeqCst)
    }

    /// Make every login be checked against the database again. Call after changing accounts.
    pub fn forget_cached(&self) {
        let mut cache = self.cache.lock().unwrap();
        self.cache_version.fetch_add(1, Ordering::SeqCst);
        cache.clear();
    }

    /// Email a reset link if `email` belongs to a usable account.
    async fn send_reset(&self, email: &str) -> anyhow::Result<()> {
        let Some(mailer) = &self.mailer else { return Ok(()) };
        let account: Option<(u64, String)> = sqlx::query_as(
            "SELECT id, display_name FROM users WHERE email = ? AND is_disabled = 0",
        )
        .bind(email)
        .fetch_optional(&self.db)
        .await?;
        let Some((user_id, name)) = account else { return Ok(()) };

        let token = new_token();
        // Insert first and count after, so parallel requests all count towards the limit.
        let id = sqlx::query(
            "INSERT INTO password_resets (user_id, token_hash, expires_at)
             VALUES (?, ?, NOW(3) + INTERVAL 1 HOUR)",
        )
        .bind(user_id)
        .bind(&hash_token(&token)[..])
        .execute(&self.db)
        .await?
        .last_insert_id();
        let (recent,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM password_resets
             WHERE user_id = ? AND created_at > NOW(3) - INTERVAL 1 HOUR",
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await?;
        if recent > MAX_RESETS_PER_HOUR {
            sqlx::query("DELETE FROM password_resets WHERE id = ?")
                .bind(id)
                .execute(&self.db)
                .await?;
            tracing::warn!(user_id, "too many password reset requests, email not sent");
            return Ok(());
        }

        // After the #, so the token never shows up in a proxy's or server's access log.
        let link = format!("{}/reset#{token}", self.public_url);
        let text = format!(
            "Hi {name},\n\n\
             Open this link to choose a new BVC password. It works once, within the next hour:\n\n\
             {link}\n\n\
             If you didn't ask for this, ignore this email. Your password stays the same.\n"
        );
        mailer.send(email, "Reset your BVC password", text).await?;
        tracing::info!(user_id, "password reset email sent");
        Ok(())
    }

    /// Create a login session and return the Set-Cookie value.
    async fn start_session(&self, user_id: u64, client: &Client) -> Result<String, AuthError> {
        let token = new_token();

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

    async fn hash(&self, password: String) -> Result<String, AuthError> {
        self.heavy(move || hash_password(&password))
            .await?
            .map_err(|_| AuthError::Internal)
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
            "DELETE FROM password_resets WHERE created_at < NOW(3) - INTERVAL 1 DAY",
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
    NotApproved,
    NotAdmin,
    EmailTaken,
    RoomNameTaken,
    NotFound,
    EmailOff,
    BadResetLink,
    TooManyAttempts,
    Database(sqlx::Error),
    Internal,
}

const BAD_EMAIL: AuthError = AuthError::BadInput("Enter a valid email address");

impl AuthError {
    /// For writes that can only clash on the email column.
    pub fn or_email_taken(e: sqlx::Error) -> Self {
        match &e {
            sqlx::Error::Database(d) if d.is_unique_violation() => Self::EmailTaken,
            _ => Self::Database(e),
        }
    }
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
            Self::WrongCredentials => (StatusCode::UNAUTHORIZED, "Wrong email or password"),
            Self::Disabled => (StatusCode::FORBIDDEN, "This account is disabled"),
            Self::NotApproved => (
                StatusCode::FORBIDDEN,
                "Your account is still waiting for an admin to approve it",
            ),
            Self::NotAdmin => (StatusCode::FORBIDDEN, "Only admins can do that"),
            Self::EmailTaken => (StatusCode::CONFLICT, "That email already has an account"),
            Self::RoomNameTaken => (StatusCode::CONFLICT, "There is already a room with that name"),
            Self::NotFound => (StatusCode::NOT_FOUND, "That no longer exists"),
            Self::EmailOff => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Password reset emails are not set up on this server",
            ),
            Self::BadResetLink => (
                StatusCode::BAD_REQUEST,
                "This reset link is no longer valid. Ask for a new one",
            ),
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
    pub email: String,
    pub display_name: String,
    pub is_admin: bool,
}

impl AuthUser {
    fn json(&self) -> serde_json::Value {
        json!({ "user": {
            "id": self.id,
            "email": self.email,
            "displayName": self.display_name,
            "isAdmin": self.is_admin,
        } })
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

/// A signed-in admin. Using this as a handler argument makes the route admin-only.
pub struct AdminUser(pub AuthUser);

impl FromRequestParts<Shared> for AdminUser {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, AuthError> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if user.is_admin {
            Ok(Self(user))
        } else {
            Err(AuthError::NotAdmin)
        }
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
    email: String,
    password: String,
    display_name: String,
}

/// POST /api/auth/register - create an account. It can log in once an admin approves it.
pub async fn register(
    State(state): State<Shared>,
    Json(body): Json<RegisterBody>,
) -> Result<Response, AuthError> {
    let email = clean_email(&body.email).ok_or(BAD_EMAIL)?;
    check_password_length(&body.password)?;
    let display_name = body.display_name.trim().to_string();
    if !(1..=32).contains(&display_name.chars().count())
        || display_name.chars().any(char::is_control)
    {
        return Err(AuthError::BadInput("Display name must be 1-32 characters"));
    }

    let auth = &state.auth;
    let hash = auth.hash(body.password).await?;
    sqlx::query("INSERT INTO users (email, display_name, password_hash) VALUES (?, ?, ?)")
        .bind(&email)
        .bind(&display_name)
        .bind(&hash)
        .execute(&auth.db)
        .await
        .map_err(AuthError::or_email_taken)?;
    tracing::info!(%email, "registered, waiting for approval");
    Ok((StatusCode::CREATED, Json(json!({ "pending": true }))).into_response())
}

#[derive(Deserialize)]
pub struct LoginBody {
    email: String,
    password: String,
}

/// POST /api/auth/login
pub async fn login(
    State(state): State<Shared>,
    client: Client,
    Json(body): Json<LoginBody>,
) -> Result<Response, AuthError> {
    let email = clean_email(&body.email).ok_or(AuthError::WrongCredentials)?;
    if body.password.chars().count() > 128 {
        return Err(AuthError::WrongCredentials);
    }
    let auth = &state.auth;

    // Record the attempt as failed before checking anything, so parallel guesses all
    // count towards the limit. It is marked successful below.
    let attempt = sqlx::query("INSERT INTO login_attempts (email, ip, success) VALUES (?, ?, 0)")
        .bind(&email)
        .bind(client.ip_bytes())
        .execute(&auth.db)
        .await?
        .last_insert_id();
    let (by_email, by_ip): (i64, i64) = sqlx::query_as(
        "SELECT
           (SELECT COUNT(*) FROM login_attempts
             WHERE email = ? AND success = 0 AND created_at > NOW(3) - INTERVAL 15 MINUTE),
           (SELECT COUNT(*) FROM login_attempts
             WHERE ip = ? AND success = 0 AND created_at > NOW(3) - INTERVAL 15 MINUTE)",
    )
    .bind(&email)
    .bind(client.ip_bytes())
    .fetch_one(&auth.db)
    .await?;
    if by_email > MAX_FAILS_PER_EMAIL || by_ip > MAX_FAILS_PER_IP {
        // Refused attempts don't count, otherwise retrying would extend the wait forever.
        sqlx::query("DELETE FROM login_attempts WHERE id = ?")
            .bind(attempt)
            .execute(&auth.db)
            .await?;
        return Err(AuthError::TooManyAttempts);
    }

    // password_hash has a binary collation, so it is read as bytes.
    let row: Option<(u64, String, Vec<u8>, bool, bool, bool)> = sqlx::query_as(
        "SELECT id, display_name, password_hash, is_admin, is_disabled, approved_at IS NOT NULL
         FROM users WHERE email = ?",
    )
    .bind(&email)
    .fetch_optional(&auth.db)
    .await?;
    let stored = match &row {
        Some(r) => String::from_utf8_lossy(&r.2).into_owned(),
        None => auth.dummy_hash.clone(),
    };
    let password = body.password;
    let matches = auth.heavy(move || verify_password(&password, &stored)).await?;

    let Some((id, display_name, _, is_admin, disabled, approved)) = row.filter(|_| matches) else {
        return Err(AuthError::WrongCredentials);
    };
    sqlx::query("UPDATE login_attempts SET success = 1 WHERE id = ?")
        .bind(attempt)
        .execute(&auth.db)
        .await?;
    if disabled {
        return Err(AuthError::Disabled);
    }
    if !approved {
        return Err(AuthError::NotApproved);
    }
    // Keep updated_at for real profile changes.
    sqlx::query("UPDATE users SET last_login_at = NOW(3), updated_at = updated_at WHERE id = ?")
        .bind(id)
        .execute(&auth.db)
        .await?;

    let set_cookie = auth.start_session(id, &client).await?;
    tracing::info!(%email, "logged in");
    let user = AuthUser { id, email, display_name, is_admin };
    Ok(([(header::SET_COOKIE, set_cookie)], Json(user.json())).into_response())
}

#[derive(Deserialize)]
pub struct ForgotBody {
    email: String,
}

/// POST /api/auth/forgot - email a password reset link.
///
/// The answer is the same whether or not the account exists. The work happens afterwards,
/// so the response time doesn't tell either.
pub async fn forgot(
    State(state): State<Shared>,
    Json(body): Json<ForgotBody>,
) -> Result<StatusCode, AuthError> {
    let email = clean_email(&body.email).ok_or(BAD_EMAIL)?;
    if state.auth.mailer.is_none() {
        return Err(AuthError::EmailOff);
    }
    tokio::spawn(async move {
        if let Err(e) = state.auth.send_reset(&email).await {
            tracing::error!("password reset email not sent: {e:#}");
        }
    });
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
pub struct ResetBody {
    token: String,
    password: String,
}

/// POST /api/auth/reset - set a new password with the token from the emailed link.
pub async fn reset(
    State(state): State<Shared>,
    Json(body): Json<ResetBody>,
) -> Result<StatusCode, AuthError> {
    check_password_length(&body.password)?;
    let auth = &state.auth;
    let token = hash_token(&body.token);

    // Check the token before hashing, so made-up tokens stay cheap.
    let valid: Option<(u64,)> = sqlx::query_as(
        "SELECT user_id FROM password_resets WHERE token_hash = ? AND expires_at > NOW(3)",
    )
    .bind(&token[..])
    .fetch_optional(&auth.db)
    .await?;
    let (user_id,) = valid.ok_or(AuthError::BadResetLink)?;
    let hash = auth.hash(body.password).await?;

    let mut tx = auth.db.begin().await?;
    // Deleting the row is what uses up the link, so two requests can't both succeed.
    let used = sqlx::query("DELETE FROM password_resets WHERE token_hash = ?")
        .bind(&token[..])
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if used == 0 {
        return Err(AuthError::BadResetLink);
    }
    for sql in [
        "DELETE FROM password_resets WHERE user_id = ?",
        // Log out every device, in case someone else knew the old password.
        "UPDATE user_sessions SET revoked_at = NOW(3) WHERE user_id = ? AND revoked_at IS NULL",
        "DELETE FROM login_attempts WHERE email = (SELECT email FROM users WHERE id = ?)",
    ] {
        sqlx::query(sql).bind(user_id).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
        .bind(&hash)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    auth.forget_cached();
    state.kick(Some(user_id), None, "Your password was changed. Please log in again.");
    tracing::info!(user_id, "password reset");
    Ok(StatusCode::NO_CONTENT)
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

/// Trimmed and lowercased, or None if it isn't an email address. ASCII only: the database
/// treats "é" and "e" as equal, which must not make two people's addresses match.
pub fn clean_email(email: &str) -> Option<String> {
    let email = email.trim().to_ascii_lowercase();
    let ok = email.len() <= 254
        && email.bytes().all(|b| b.is_ascii_graphic())
        && email.parse::<lettre::Address>().is_ok();
    ok.then_some(email)
}

fn check_password_length(password: &str) -> Result<(), AuthError> {
    if (8..=128).contains(&password.chars().count()) {
        Ok(())
    } else {
        Err(AuthError::BadInput("Password must be 8-128 characters"))
    }
}

/// 256 random bits as hex.
fn new_token() -> String {
    let mut raw = [0u8; 32];
    OsRng.fill_bytes(&mut raw);
    raw.iter().map(|b| format!("{b:02x}")).collect()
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
    fn emails() {
        assert_eq!(clean_email(" Bob.X+1@Example.com ").as_deref(), Some("bob.x+1@example.com"));
        let long = format!("{}@example.com", "x".repeat(250));
        for bad in ["", "bob", "bob@", "a b@example.com", "bob@example.com\r\nBcc: x@y.z", "josé@example.com", &long] {
            assert_eq!(clean_email(bad), None, "{bad}");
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
