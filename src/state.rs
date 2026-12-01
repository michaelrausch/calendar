use std::{ops::Deref, sync::Arc};

use anyhow::Context;
use chrono_tz::Tz;

use crate::{
    auth::Oidc,
    caldav::CalDavClient,
    config::{Config, Location, Shortcut},
};

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub caldav: CalDavClient,
    pub oidc: Oidc,
    pub timezone: Tz,
    pub location: Option<Location>,
    pub shortcuts: Vec<Shortcut>,
    pub secure_cookies: bool,
    /// For outside services (the weather).
    pub http: reqwest::Client,
    /// Last forecast from Open-Meteo and when it was fetched.
    pub weather: tokio::sync::Mutex<Option<(std::time::Instant, serde_json::Value)>>,
}

impl AppState {
    pub async fn new(config: &Config) -> anyhow::Result<Self> {
        let caldav = CalDavClient::new(
            config.radicale.url.clone(),
            config.radicale.username.clone(),
            config.radicale.password.clone(),
        )
        .context("creating CalDAV client")?;
        let oidc = Oidc::discover(&config.oidc, &config.public_url).await?;
        Ok(Self(Arc::new(Inner {
            caldav,
            oidc,
            timezone: config.timezone,
            location: config.location,
            shortcuts: config.shortcuts.clone(),
            secure_cookies: config.public_url.scheme() == "https",
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .context("creating HTTP client")?,
            weather: tokio::sync::Mutex::new(None),
        })))
    }
}

impl Deref for AppState {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}
