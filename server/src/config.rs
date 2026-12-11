use anyhow::{Context, Result};

#[derive(Clone, Debug)]
pub struct Config {
    pub cf_app_id: String,
    pub cf_app_token: String,
    pub cf_turn_key_id: Option<String>,
    pub cf_turn_key_token: Option<String>,
    pub port: u16,
    pub web_dir: String,
}

fn opt_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            cf_app_id: opt_env("CF_APP_ID").context("CF_APP_ID is not set (see .env.example)")?,
            cf_app_token: opt_env("CF_APP_TOKEN")
                .context("CF_APP_TOKEN is not set (see .env.example)")?,
            cf_turn_key_id: opt_env("CF_TURN_KEY_ID"),
            cf_turn_key_token: opt_env("CF_TURN_KEY_TOKEN"),
            port: opt_env("PORT")
                .map(|p| p.parse())
                .transpose()
                .context("PORT must be a number")?
                .unwrap_or(8080),
            web_dir: opt_env("WEB_DIR").unwrap_or_else(|| "web".to_string()),
        })
    }
}
