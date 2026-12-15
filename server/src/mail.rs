//! Outgoing email over SMTP. Works with any provider that takes a username and password.

use std::time::Duration;

use anyhow::{Context, Result};
use lettre::message::{header::ContentType, Mailbox};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::config::{SmtpConfig, SmtpSecurity};

pub struct Mailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

impl Mailer {
    pub fn new(cfg: &SmtpConfig) -> Result<Self> {
        type Smtp = AsyncSmtpTransport<Tokio1Executor>;
        let mut builder = match cfg.security {
            SmtpSecurity::Tls => Smtp::relay(&cfg.host)?,
            // Refuses to continue if the server doesn't offer encryption.
            SmtpSecurity::StartTls => Smtp::starttls_relay(&cfg.host)?,
            SmtpSecurity::None => Smtp::builder_dangerous(&cfg.host),
        }
        .port(cfg.port)
        .timeout(Some(Duration::from_secs(20)));
        if let (Some(user), Some(password)) = (&cfg.username, &cfg.password) {
            builder = builder.credentials(Credentials::new(user.clone(), password.clone()));
        }
        Ok(Self {
            transport: builder.build(),
            from: cfg
                .from
                .parse()
                .context("SMTP_FROM must look like BVC <no-reply@example.com>")?,
        })
    }

    pub async fn send(&self, to: &str, subject: &str, text: String) -> Result<()> {
        let message = Message::builder()
            .from(self.from.clone())
            .to(Mailbox::new(None, to.parse().context("bad recipient address")?))
            .subject(subject)
            .header(ContentType::TEXT_PLAIN)
            .body(text)?;
        self.transport.send(message).await?;
        Ok(())
    }
}
