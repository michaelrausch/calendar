use std::{
    collections::HashMap,
    ops::Deref,
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::Context;
use axum::{extract::FromRequestParts, http::request::Parts};
use chrono_tz::Tz;
use url::Url;

use crate::{
    ai::Ai,
    auth::{Oidc, User},
    billing::{Access, Billing, access_for},
    caldav::{CalDavClient, HostPolicy},
    config::{Config, Location, Shortcut},
    error::AppError,
    store::{AccountRow, Settings, Store, UserRow},
    weather::Weather,
};

/// Server-wide state. Everything specific to one person (their calendar
/// account, time zone, location…) is in [`UserState`], which handlers get by
/// taking it as an argument.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub store: Store,
    pub oidc: Oidc,
    /// The time zone for people who haven't chosen one.
    pub default_timezone: Tz,
    pub secure_cookies: bool,
    /// Whether people other than the owner may connect private-network servers.
    allow_private_hosts: bool,
    /// Recent attempts to connect a calendar server, for rate limiting.
    pub connect_attempts: crate::api::account::Attempts,
    /// The AI features; `None` when `[ai]` isn't configured.
    pub ai: Option<Ai>,
    /// Links to the terms and privacy policy, shown at sign-in.
    pub legal: crate::config::LegalConfig,
    /// Paddle; `None` when `[billing]` isn't configured (then nobody is charged).
    pub billing: Option<Billing>,
    /// What the owner's account is created from, from the config file.
    owner_seed: OwnerSeed,
    /// CalDAV clients by account id, so each keeps its discovered calendar home.
    /// An entry is replaced when its account row changes.
    clients: Mutex<HashMap<String, CachedClient>>,
    /// Forecast sources by user id, so each keeps its cache.
    weather: Mutex<HashMap<String, CachedWeather>>,
}

/// A CalDAV client with the account row and policy it was made from.
type CachedClient = (AccountRow, HostPolicy, Arc<CalDavClient>);

/// A forecast source with the location and zone it was made for.
type CachedWeather = (Option<Location>, Tz, Arc<Weather>);

struct OwnerSeed {
    /// `(url, username, password)` of the owner's calendar server.
    account: Option<(String, String, String)>,
    location: Option<Location>,
    shortcuts: Vec<Shortcut>,
    /// The owner's identity-provider subject, when the config names one, so
    /// the owner exists (and the Signal bot can work) before they first log in.
    subject: Option<String>,
}

impl AppState {
    pub async fn new(config: &Config) -> anyhow::Result<Self> {
        let store = Store::open(&config.database.path, config.security.encryption_key.clone()).await?;
        let oidc = Oidc::discover(config).await?;
        let state = Self(Arc::new(Inner {
            store,
            oidc,
            default_timezone: config.timezone,
            secure_cookies: config.public_url.scheme() == "https",
            allow_private_hosts: config.security.allow_private_hosts,
            connect_attempts: Default::default(),
            ai: config.ai.as_ref().map(Ai::new).transpose()?,
            legal: config.legal.clone(),
            billing: config.billing.as_ref().map(Billing::new).transpose()?,
            owner_seed: OwnerSeed {
                account: config
                    .radicale
                    .as_ref()
                    .map(|r| (r.url.to_string(), r.username.clone(), r.password.clone())),
                location: config.location,
                shortcuts: config.shortcuts.clone(),
                subject: config.owner.subject.clone(),
            },
            clients: Mutex::default(),
            weather: Mutex::default(),
        }));
        if let Some(sub) = &state.owner_seed.subject {
            let owner = state.store.upsert_user(sub, None, None, true).await?;
            state.seed_owner(&owner).await?;
        }
        Ok(state)
    }

    /// Give the owner the calendar account and settings from the config file,
    /// unless they already have their own. Safe to call on every login.
    pub async fn seed_owner(&self, user: &UserRow) -> anyhow::Result<()> {
        if !user.is_owner {
            return Ok(());
        }
        let seed = &self.owner_seed;
        if let Some((url, username, password)) = &seed.account
            && self.store.account_for(&user.id).await?.is_none()
        {
            self.store.add_account(&user.id, url, username, password).await?;
            tracing::info!("created the owner's calendar account from the config file");
        }
        if self.store.settings(&user.id).await?.is_none() {
            let settings = Settings {
                timezone: self.default_timezone,
                location: seed.location,
                shortcuts: seed.shortcuts.clone(),
            };
            self.store.save_settings(&user.id, &settings).await?;
        }
        Ok(())
    }

    /// A person's settings, or the defaults if they haven't saved any.
    pub async fn settings_for(&self, user_id: &str) -> anyhow::Result<Settings> {
        Ok(match self.store.settings(user_id).await? {
            Some(s) => s,
            None => Settings {
                timezone: self.default_timezone,
                location: None,
                shortcuts: Vec::new(),
            },
        })
    }

    /// Drop what is cached in memory for a person (after they delete their account).
    pub async fn forget(&self, user_id: &str) {
        if let Ok(Some(account)) = self.store.account_for(user_id).await {
            self.clients.lock().unwrap_or_else(PoisonError::into_inner).remove(&account.id);
        }
        self.weather.lock().unwrap_or_else(PoisonError::into_inner).remove(user_id);
    }

    /// What a person may do: free, on trial, subscribed, or locked out.
    pub async fn access(&self, user: &UserRow) -> anyhow::Result<Access> {
        let Some(billing) = &self.billing else { return Ok(Access::Free) };
        let subscription = self.store.subscription(&user.id).await?;
        Ok(access_for(Some(&billing.config), user, subscription.as_ref(), chrono::Utc::now().timestamp()))
    }

    /// Everything needed to act for one person. Fails with
    /// [`AppError::PaymentRequired`] when their trial is over and they haven't
    /// subscribed, and [`AppError::NotConnected`] if they have no calendar
    /// account yet.
    pub async fn user_state(&self, user_id: &str) -> Result<UserState, AppError> {
        let user = self
            .store
            .user_by_id(user_id)
            .await?
            .ok_or(AppError::Unauthorized)?;
        if !self.access(&user).await?.allowed() {
            return Err(AppError::PaymentRequired("your free trial has ended; subscribe to keep using the calendar"));
        }
        let account = self
            .store
            .account_for(user_id)
            .await?
            .ok_or_else(|| AppError::NotConnected("no calendar account is connected yet".into()))?;
        let settings = self.settings_for(user_id).await?;
        Ok(UserState {
            caldav: self.client_for(account, self.host_policy(user.is_owner))?,
            weather: self.weather_for(user_id, settings.location, settings.timezone)?,
            user_id: user_id.to_owned(),
            is_owner: user.is_owner,
            timezone: settings.timezone,
            location: settings.location,
            shortcuts: settings.shortcuts,
            app: self.clone(),
        })
    }

    /// [`Self::user_state`] for the instance owner: what the Signal bot and
    /// the public share pages act as.
    pub async fn owner_state(&self) -> Result<UserState, AppError> {
        let owner = self
            .store
            .owner()
            .await?
            .ok_or_else(|| AppError::NotConnected("the owner hasn't signed in yet".into()))?;
        self.user_state(&owner.id).await
    }

    /// Where a person's calendar server may be: the owner's is their own
    /// choice (often on the private network); other people's must be public
    /// unless the config allows otherwise.
    pub fn host_policy(&self, is_owner: bool) -> HostPolicy {
        if is_owner || self.allow_private_hosts {
            HostPolicy::Any
        } else {
            HostPolicy::PublicOnly
        }
    }

    fn client_for(&self, account: AccountRow, policy: HostPolicy) -> Result<Arc<CalDavClient>, AppError> {
        let mut clients = self.clients.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((seen, seen_policy, client)) = clients.get(&account.id)
            && *seen == account
            && *seen_policy == policy
        {
            return Ok(client.clone());
        }
        let url = Url::parse(&account.url).context("the saved calendar server URL is invalid")?;
        let client = Arc::new(CalDavClient::new(
            url,
            account.username.clone(),
            account.password.clone(),
            policy,
        )?);
        clients.insert(account.id.clone(), (account, policy, client.clone()));
        Ok(client)
    }

    fn weather_for(
        &self,
        user_id: &str,
        location: Option<Location>,
        tz: Tz,
    ) -> Result<Arc<Weather>, AppError> {
        let mut all = self.weather.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((l, t, w)) = all.get(user_id)
            && *l == location
            && *t == tz
        {
            return Ok(w.clone());
        }
        let w = Arc::new(Weather::new(location, tz)?);
        all.insert(user_id.to_owned(), (location, tz, w.clone()));
        Ok(w)
    }
}

impl Deref for AppState {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

/// The server-wide state plus one person's calendar account and settings.
/// Handlers take it as an extractor (for the logged-in user); the Signal bot
/// and the public share pages get the owner's from [`AppState::owner_state`].
///
/// Its own fields come first, so `state.caldav` is *this person's* client and
/// `state.timezone` their zone; anything else falls through to [`Inner`].
#[derive(Clone)]
pub struct UserState {
    app: AppState,
    pub user_id: String,
    pub is_owner: bool,
    pub caldav: Arc<CalDavClient>,
    pub weather: Arc<Weather>,
    pub timezone: Tz,
    pub location: Option<Location>,
    pub shortcuts: Vec<Shortcut>,
}

impl Deref for UserState {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.app
    }
}

impl FromRequestParts<AppState> for UserState {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let user = parts.extensions.get::<User>().ok_or(AppError::Unauthorized)?;
        state.user_state(&user.id).await
    }
}
