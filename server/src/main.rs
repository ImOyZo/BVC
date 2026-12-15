mod admin;
mod api;
mod auth;
mod config;
mod db;
mod mail;
mod rooms;
mod sfu;
mod state;
mod ws;

use anyhow::Context;
use axum::{
    routing::{get, patch, post, put},
    Router,
};
use tower_http::{
    cors::CorsLayer,
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();

    let cfg = config::Config::from_env()?;
    match (&cfg.own_sfu, &cfg.cf_sfu) {
        (Some(own), Some(_)) => {
            tracing::info!("SFU: own SFU at {}, Cloudflare as fallback", own.base_url)
        }
        (Some(own), None) => tracing::info!("SFU: own SFU at {} (no fallback)", own.base_url),
        (None, _) => tracing::info!("SFU: Cloudflare only"),
    }
    let pool = db::connect(&cfg.db).await?;
    tracing::info!("database connected");

    // `bvc-web make-admin someone@example.com` creates the first admin.
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {}
        ["make-admin", email] => return make_admin(&pool, email).await,
        _ => anyhow::bail!("usage: bvc-web [make-admin EMAIL]"),
    }

    match &cfg.smtp {
        Some(s) => tracing::info!("password reset emails: {}:{} ({:?})", s.host, s.port, s.security),
        None => tracing::warn!("password reset emails are off (SMTP_HOST is not set)"),
    }
    let auth = auth::Auth::new(pool, &cfg)?;
    let state = state::AppState::new(sfu::SfuClient::new(&cfg), auth);

    // Drop expired logins and old login attempts once an hour.
    let cleanup = state.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            every.tick().await;
            cleanup.auth.cleanup().await;
        }
    });

    let api = Router::new()
        .route("/auth/register", post(auth::register))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/auth/forgot", post(auth::forgot))
        .route("/auth/reset", post(auth::reset))
        .route("/admin/overview", get(admin::overview))
        .route("/admin/users/{id}", patch(admin::update_user).delete(admin::delete_user))
        .route("/admin/rooms", post(admin::create_room))
        .route("/admin/rooms/{id}", patch(admin::rename_room).delete(admin::delete_room))
        .route(
            "/admin/rooms/{room}/members/{user}",
            put(admin::add_member).delete(admin::remove_member),
        )
        .route("/rooms", get(rooms::list))
        .route("/config", get(api::config))
        .route("/sessions/new", post(api::new_session))
        .route("/sessions/{id}", get(api::get_session))
        .route("/sessions/{id}/tracks/new", post(api::new_tracks))
        .route("/sessions/{id}/renegotiate", put(api::renegotiate))
        .route("/sessions/{id}/tracks/close", put(api::close_tracks))
        .route("/rooms/{room}/ws", get(ws::ws_handler));

    // Web client: any unknown path (e.g. /room/abc) falls back to index.html.
    let index = format!("{}/index.html", cfg.web_dir);
    let static_files = ServeDir::new(&cfg.web_dir).fallback(ServeFile::new(index));

    let app = Router::new()
        .nest("/api", api)
        .fallback_service(static_files)
        // Permissive CORS never includes cookies, so other sites can't act as a logged-in user.
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let addr = std::net::SocketAddr::from(([0, 0, 0, 0], cfg.port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("listening on http://localhost:{}", cfg.port);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;
    Ok(())
}

/// Give an existing account admin rights, and approve it.
async fn make_admin(pool: &sqlx::MySqlPool, email: &str) -> anyhow::Result<()> {
    let email = auth::clean_email(email).context("that is not an email address")?;
    let found = sqlx::query(
        "UPDATE users SET is_admin = 1, is_disabled = 0,
                approved_at = COALESCE(approved_at, NOW(3)) WHERE email = ?",
    )
    .bind(&email)
    .execute(pool)
    .await?
    .rows_affected();
    anyhow::ensure!(found == 1, "no account uses {email}; create it in the web app first");
    println!("{email} is now an admin. Log out and in again if you were already logged in.");
    Ok(())
}
