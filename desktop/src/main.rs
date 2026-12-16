//! BVC desktop app: a window that opens your BVC server, so logins, cookies and WebSockets work
//! exactly as in a browser tab.
//!
//! The server's address comes from, in order:
//!   1. `BVC_SERVER_URL` when the app starts (for testing),
//!   2. `BVC_SERVER_URL` when the app was built,
//!   3. the page in `ui/`, which asks for it once and remembers it.
//!
//! Released apps update themselves when they start. The release workflow adds the settings for
//! that, so an app you build yourself doesn't update.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::time::Duration;

use tauri::{
    webview::PageLoadEvent, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
use tauri_plugin_updater::UpdaterExt;

fn server_url() -> Option<Url> {
    let address = std::env::var("BVC_SERVER_URL")
        .ok()
        .or_else(|| option_env!("BVC_SERVER_URL").map(str::to_owned))?;
    let url = Url::parse(address.trim()).ok()?;
    // The camera and microphone only work on https, except on this computer.
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
    (url.scheme() == "https" || (url.scheme() == "http" && local)).then_some(url)
}

/// Install a newer version if there is one. That closes the app and starts the new version, so
/// this only returns when there is nothing to install.
async fn update(window: &WebviewWindow) -> tauri_plugin_updater::Result<()> {
    let updater = window
        .updater_builder()
        .timeout(Duration::from_secs(5))
        .build()?;
    let Some(mut update) = updater.check().await? else {
        return Ok(());
    };
    update.timeout = Some(Duration::from_secs(120)); // for the download
    let _ = window.eval(format!("show('Updating to version {}…')", update.version));
    update.download_and_install(|_, _| {}, || {}).await
}

/// Runs when `ui/update.html` has loaded: update, or go on to the server.
async fn update_then_open(window: WebviewWindow, update_page: Url) {
    // Without an internet connection or a release, the installed version has to do.
    if let Err(error) = update(&window).await {
        eprintln!("could not update: {error}");
    }
    let next = server_url().or_else(|| update_page.join("index.html").ok());
    if let Some(url) = next {
        let _ = window.navigate(url);
    }
}

fn main() {
    tauri::Builder::default()
        // Installing an update closes every BVC window, so a second one could end a call.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .setup(|app| {
            let page = if app.config().plugins.0.contains_key("updater") {
                app.handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())?;
                WebviewUrl::App("update.html".into())
            } else {
                match server_url() {
                    Some(url) => WebviewUrl::External(url),
                    None => WebviewUrl::App("index.html".into()),
                }
            };
            WebviewWindowBuilder::new(app, "main", page)
                .title("BVC")
                .inner_size(1280.0, 800.0)
                .min_inner_size(360.0, 520.0)
                .on_page_load(|window, page| {
                    let ours = page.url().host_str() == Some("tauri.localhost");
                    if ours
                        && page.url().path() == "/update.html"
                        && page.event() == PageLoadEvent::Finished
                    {
                        tauri::async_runtime::spawn(update_then_open(window, page.url().clone()));
                    }
                })
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("could not start BVC");
}
