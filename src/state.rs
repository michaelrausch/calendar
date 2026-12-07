use std::{ops::Deref, sync::Arc};

use anyhow::Context;
use chrono_tz::Tz;

use crate::{
    ai::Ai,
    auth::Oidc,
    caldav::CalDavClient,
    config::{Config, Location, Shortcut},
    weather::Weather,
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
    /// Whether tasks are enabled (`tasks` in the config).
    pub tasks: bool,
    pub weather: Weather,
    /// The AI features; `None` when `[ai]` isn't configured.
    pub ai: Option<Ai>,
}

impl AppState {
    pub async fn new(config: &Config) -> anyhow::Result<Self> {
        let caldav = CalDavClient::new(
            config.radicale.url.clone(),
            config.radicale.username.clone(),
            config.radicale.password.clone(),
        )
        .context("creating CalDAV client")?
        .with_tasks(config.tasks);
        let oidc = Oidc::discover(&config.oidc, &config.public_url).await?;
        Ok(Self(Arc::new(Inner {
            caldav,
            oidc,
            timezone: config.timezone,
            location: config.location,
            shortcuts: config.shortcuts.clone(),
            tasks: config.tasks,
            secure_cookies: config.public_url.scheme() == "https",
            weather: Weather::new(config.location, config.timezone)?,
            ai: config.ai.as_ref().map(Ai::new).transpose()?,
        })))
    }
}

impl Deref for AppState {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}
