use anyhow::{bail, Context, Result};

/// Credentials for one SFU that speaks the Cloudflare Realtime SFU HTTP API.
#[derive(Clone, Debug)]
pub struct SfuCreds {
    /// API base, e.g. `http://127.0.0.1:9000/v1` (BSFU) or `https://rtc.live.cloudflare.com/v1`.
    pub base_url: String,
    pub app_id: String,
    pub app_token: String,
}

/// MySQL/MariaDB connection. No Debug, so the password can't end up in a log.
#[derive(Clone)]
pub struct DbConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub database: String,
    /// Path to the CA certificate (PEM) the database server's certificate is checked with.
    pub ca_cert: Option<String>,
}

#[derive(Clone)]
pub struct Config {
    pub db: DbConfig,
    /// Take client addresses from X-Forwarded-For (only when behind your own proxy).
    pub trust_proxy: bool,
    /// Your own SFU (BSFU). Tried first.
    pub own_sfu: Option<SfuCreds>,
    /// Cloudflare Realtime SFU. Fallback when the own SFU is down or not configured.
    pub cf_sfu: Option<SfuCreds>,
    /// Cloudflare TURN key (independent of which SFU carries the media).
    pub cf_turn_key_id: Option<String>,
    pub cf_turn_key_token: Option<String>,
    pub port: u16,
    pub web_dir: String,
}

pub const CLOUDFLARE_BASE: &str = "https://rtc.live.cloudflare.com/v1";

fn opt_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// All three values, or none. Half a configuration is an error, not a silent "off".
fn creds(base: Option<String>, id_var: &str, token_var: &str) -> Result<Option<SfuCreds>> {
    match (base, opt_env(id_var), opt_env(token_var)) {
        (Some(base_url), Some(app_id), Some(app_token)) => Ok(Some(SfuCreds {
            base_url: base_url.trim_end_matches('/').to_string(),
            app_id,
            app_token,
        })),
        (_, None, None) => Ok(None),
        _ => bail!("set both {id_var} and {token_var} (or neither)"),
    }
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let own_base = opt_env("SFU_BASE_URL");
        let own_sfu = match own_base {
            Some(_) => Some(
                creds(own_base, "SFU_APP_ID", "SFU_APP_TOKEN")?.context(
                    "SFU_BASE_URL is set, so SFU_APP_ID and SFU_APP_TOKEN are required",
                )?,
            ),
            None => {
                if opt_env("SFU_APP_ID").is_some() || opt_env("SFU_APP_TOKEN").is_some() {
                    bail!("SFU_APP_ID/SFU_APP_TOKEN are set but SFU_BASE_URL is missing");
                }
                None
            }
        };
        // CF_BASE_URL is only for testing the fallback against another Cloudflare-compatible SFU.
        let cf_base = opt_env("CF_BASE_URL").unwrap_or_else(|| CLOUDFLARE_BASE.to_string());
        let cf_sfu = creds(Some(cf_base), "CF_APP_ID", "CF_APP_TOKEN")?;

        if own_sfu.is_none() && cf_sfu.is_none() {
            bail!(
                "no SFU configured: set SFU_BASE_URL/SFU_APP_ID/SFU_APP_TOKEN (your own SFU) \
                 and/or CF_APP_ID/CF_APP_TOKEN (Cloudflare) - see .env.example"
            );
        }

        let required =
            |name: &str| opt_env(name).with_context(|| format!("{name} is not set (see .env.example)"));
        let db = DbConfig {
            host: required("DB_HOST")?,
            port: opt_env("DB_PORT")
                .map(|p| p.parse())
                .transpose()
                .context("DB_PORT must be a number")?
                .unwrap_or(3306),
            username: required("DB_USERNAME")?,
            password: std::env::var("DB_PASSWORD").unwrap_or_default(),
            database: required("DB_DATABASE")?,
            ca_cert: opt_env("CA_CERT"),
        };

        Ok(Self {
            db,
            trust_proxy: matches!(opt_env("TRUST_PROXY").as_deref(), Some("1" | "true")),
            own_sfu,
            cf_sfu,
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
