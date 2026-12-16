//! BVC desktop app: a window that opens your BVC server, so logins, cookies and WebSockets work
//! exactly as in a browser tab.
//!
//! The server's address comes from, in order:
//!   1. `BVC_SERVER_URL` when the app starts (for testing),
//!   2. `BVC_SERVER_URL` when the app was built,
//!   3. the page in `ui/`, which asks for it once and remembers it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::{Url, WebviewUrl, WebviewWindowBuilder};

fn server_url() -> Option<Url> {
    let address = std::env::var("BVC_SERVER_URL")
        .ok()
        .or_else(|| option_env!("BVC_SERVER_URL").map(str::to_owned))?;
    let url = Url::parse(address.trim()).ok()?;
    // The camera and microphone only work on https, except on this computer.
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
    (url.scheme() == "https" || (url.scheme() == "http" && local)).then_some(url)
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let page = match server_url() {
                Some(url) => WebviewUrl::External(url),
                None => WebviewUrl::App("index.html".into()),
            };
            WebviewWindowBuilder::new(app, "main", page)
                .title("BVC")
                .inner_size(1280.0, 800.0)
                .min_inner_size(360.0, 520.0)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("could not start BVC");
}
