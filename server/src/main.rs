mod api;
mod auth;
mod config;
mod db;
mod sfu;
mod state;
mod ws;

use axum::{
    routing::{get, post, put},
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
    let auth = auth::Auth::new(pool, cfg.trust_proxy)?;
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
