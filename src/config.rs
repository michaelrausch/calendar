//! Configuration: a TOML file, with any value overridable by environment
//! variables of the form `CALENDAR__SECTION__KEY` (e.g. `CALENDAR__OIDC__CLIENT_SECRET`).

use std::{fs, net::SocketAddr, path::Path};

use anyhow::{Context, Result, bail};
use chrono::NaiveTime;
use chrono_tz::Tz;
use serde::Deserialize;
use url::Url;

use crate::secrets::SecretBox;

const ENV_PREFIX: &str = "CALENDAR__";

/// Fully resolved configuration. Deliberately not `Debug`: it holds secrets.
pub struct Config {
    pub listen: SocketAddr,
    pub public_url: Url,
    pub timezone: Tz,
    /// SQLite file holding users, their calendar accounts, settings and sessions.
    pub database: DatabaseConfig,
    pub security: SecurityConfig,
    /// A calendar server for the owner's account, created on their first login
    /// (or at startup, when `owner.subject` is set). Optional: the
    /// owner's account can also be added to the database directly.
    pub radicale: Option<RadicaleConfig>,
    pub oidc: OidcConfig,
    pub owner: OwnerConfig,
    /// Whether anyone who signs in (with a verified email) gets an account.
    /// Off: only the owner and people already in the database can log in.
    pub signups: bool,
    /// Where you are, for sunrise/sunset (the UI's theme follows the sun).
    pub location: Option<Location>,
    /// Links on the Today view, in order.
    pub shortcuts: Vec<Shortcut>,
    /// The Claude API, for the AI features; they're off without it.
    pub ai: Option<AiConfig>,
    /// The Signal bot (needs `ai`); off without it.
    pub signal: Option<SignalConfig>,
    /// Where the terms of service and privacy policy are published.
    pub legal: LegalConfig,
    /// Paddle, for charging people. Without it nobody is charged or locked out.
    pub billing: Option<BillingConfig>,
}

/// Links shown at sign-in; people accept them by signing in.
#[derive(Debug, Clone, Default)]
pub struct LegalConfig {
    pub terms_url: Option<Url>,
    pub privacy_url: Option<Url>,
}

/// Paddle Billing. Not `Debug`: it holds secrets.
#[derive(Clone)]
pub struct BillingConfig {
    /// A server-side API key (Paddle > Developer tools > Authentication).
    pub api_key: String,
    /// The notification destination's secret key, for checking webhooks.
    pub webhook_secret: String,
    /// The price (`pri_...`) people subscribe to.
    pub price_id: String,
    /// The client-side token (`live_...`/`test_...`) the checkout page uses.
    pub client_token: String,
    /// Use Paddle's sandbox instead of the live service.
    pub sandbox: bool,
    /// Days of free use from sign-up, before a subscription is needed.
    pub trial_days: u32,
    /// Paddle's API, `https://api.paddle.com/` (or the sandbox) unless overridden (tests).
    pub api_url: Url,
}

pub const DEFAULT_TRIAL_DAYS: u32 = 14;

/// A signal-cli-rest-api linked to the user's own number.
pub struct SignalConfig {
    /// Base URL of signal-cli-rest-api, e.g. `http://signal-api:8080/`.
    pub url: Url,
    /// The linked account, e.g. `+64211234567`.
    pub number: String,
    /// Sent as `X-Api-Key`, for an API behind a proxy that asks for one.
    pub api_key: Option<String>,
    /// When to send the good-morning message about the day; `None` for never.
    pub morning: Option<NaiveTime>,
    /// When to send the good-night message about tomorrow; `None` for never.
    pub night: Option<NaiveTime>,
    /// Minutes before a timed event to send a reminder; `None` for never.
    pub remind_minutes: Option<u32>,
}

pub const DEFAULT_MORNING: &str = "07:30";
pub const DEFAULT_NIGHT: &str = "21:30";
pub const DEFAULT_REMIND_MINUTES: u32 = 15;

/// Settings for the AI features. Not `Debug`: it holds the API key.
pub struct AiConfig {
    pub api_key: String,
    /// Claude model ID, e.g. `claude-haiku-5-5`.
    pub model: String,
    /// AI requests per person per day (the owner is exempt); 0 for no limit.
    pub daily_limit: u32,
}

pub const DEFAULT_AI_DAILY_LIMIT: u32 = 200;
pub const DEFAULT_AI_MODEL: &str = "claude-haiku-5-5";

/// A quick link on the Today view.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Shortcut {
    pub name: String,
    pub url: String,
    /// `#rrggbb` for its tile; picked from the name when absent.
    pub color: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
}

pub struct SecurityConfig {
    /// Encrypts saved calendar passwords.
    pub encryption_key: SecretBox,
    /// Let people connect calendar servers on private networks. Off by default:
    /// the server would otherwise connect to whatever address a user types in.
    /// (The owner's own server is always allowed.)
    pub allow_private_hosts: bool,
}

pub struct DatabaseConfig {
    /// File path, or `:memory:` (tests).
    pub path: String,
}

pub const DEFAULT_DATABASE_PATH: &str = "calendar.db";

pub struct RadicaleConfig {
    /// Base URL of the Radicale server, always ending in `/`.
    pub url: Url,
    pub username: String,
    pub password: String,
}

pub struct OidcConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// Where signing out also ends the identity provider's own session (Auth0's
    /// `/v2/logout`); `None` signs out of this app only.
    pub logout_url: Option<Url>,
}

/// Who the instance owner is: the one account that may use the Signal bot, owns
/// the public share links and is never billed. Matched by identity-provider
/// subject, or by a *verified* email.
#[derive(Debug, Clone, Default)]
pub struct OwnerConfig {
    pub subject: Option<String>,
    pub email: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default = "default_listen")]
    listen: String,
    public_url: String,
    timezone: String,
    #[serde(default)]
    database: RawDatabase,
    #[serde(default)]
    security: RawSecurity,
    radicale: Option<RawRadicale>,
    oidc: RawOidc,
    #[serde(default)]
    owner: RawOwner,
    signups: Option<Flag>,
    location: Option<RawLocation>,
    #[serde(default)]
    shortcut: Vec<RawShortcut>,
    ai: Option<RawAi>,
    signal: Option<RawSignal>,
    billing: Option<RawBilling>,
    #[serde(default)]
    legal: RawLegal,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawLegal {
    terms_url: Option<String>,
    privacy_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBilling {
    api_key: Option<String>,
    api_key_file: Option<String>,
    webhook_secret: Option<String>,
    webhook_secret_file: Option<String>,
    price_id: String,
    client_token: String,
    /// `live` (default) or `sandbox`.
    environment: Option<String>,
    trial_days: Option<Number>,
    api_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSignal {
    url: String,
    number: String,
    api_key: Option<String>,
    api_key_file: Option<String>,
    morning: Option<String>,
    night: Option<String>,
    remind_minutes: Option<Number>,
}

/// "07:30", or "off" (or empty) for never; `default` when unset.
fn time_of_day(value: Option<String>, default: &str, what: &str) -> Result<Option<NaiveTime>> {
    let v = value.unwrap_or_else(|| default.to_owned());
    let v = v.trim();
    if v.is_empty() || v.eq_ignore_ascii_case("off") {
        return Ok(None);
    }
    NaiveTime::parse_from_str(v, "%H:%M")
        .map(Some)
        .with_context(|| format!("{what} must be a time like 07:30, or \"off\""))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAi {
    api_key: Option<String>,
    api_key_file: Option<String>,
    model: Option<String>,
    daily_limit: Option<Number>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawShortcut {
    name: String,
    url: String,
    color: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLocation {
    latitude: Number,
    longitude: Number,
}

/// A number from TOML, or a string from an environment override.
#[derive(Deserialize)]
#[serde(untagged)]
enum Number {
    Float(f64),
    Int(i64),
    Text(String),
}

impl Number {
    fn get(&self, what: &str, range: f64) -> Result<f64> {
        let v = match self {
            Number::Float(f) => *f,
            Number::Int(i) => *i as f64,
            Number::Text(t) => t
                .trim()
                .parse()
                .with_context(|| format!("{what} must be a number"))?,
        };
        if !v.is_finite() || v.abs() > range {
            bail!("{what} must be between -{range} and {range}");
        }
        Ok(v)
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawSecurity {
    encryption_key: Option<String>,
    encryption_key_file: Option<String>,
    allow_private_hosts: Option<Flag>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawDatabase {
    path: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRadicale {
    url: String,
    username: String,
    password: Option<String>,
    password_file: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOidc {
    issuer: String,
    client_id: String,
    client_secret: Option<String>,
    client_secret_file: Option<String>,
    logout_url: Option<String>,
    // Moved to [owner]; kept only to say so.
    allowed_subject: Option<String>,
    allowed_email: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawOwner {
    subject: Option<String>,
    email: Option<String>,
}

/// A boolean from TOML, or a string from an environment override.
#[derive(Deserialize)]
#[serde(untagged)]
enum Flag {
    Bool(bool),
    Text(String),
}

impl Flag {
    fn get(&self, what: &str) -> Result<bool> {
        match self {
            Flag::Bool(b) => Ok(*b),
            Flag::Text(t) => match t.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => Ok(true),
                "false" | "0" | "no" | "off" | "" => Ok(false),
                _ => bail!("{what} must be true or false"),
            },
        }
    }
}

fn default_listen() -> String {
    "127.0.0.1:8080".into()
}

impl Config {
    /// Load from the file named by `CALENDAR_CONFIG` (default `config.toml`)
    /// plus environment overrides. A missing file is allowed if the
    /// environment supplies everything.
    pub fn load() -> Result<Self> {
        let path = std::env::var("CALENDAR_CONFIG").unwrap_or_else(|_| "config.toml".into());
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e).with_context(|| format!("reading config file {path}")),
        };
        Self::from_parts(&text, std::env::vars())
            .with_context(|| format!("loading config ({path})"))
    }

    pub fn from_parts(
        toml_text: &str,
        env: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self> {
        let mut table: toml::Table = toml::from_str(toml_text).context("parsing TOML")?;
        apply_env_overrides(&mut table, env)?;
        let raw: RawConfig = toml::Value::Table(table)
            .try_into()
            .context("invalid configuration")?;
        raw.resolve()
    }
}

impl RawConfig {
    fn resolve(self) -> Result<Config> {
        let listen = self
            .listen
            .parse()
            .with_context(|| format!("invalid listen address {:?}", self.listen))?;
        let public_url = Url::parse(&self.public_url).context("invalid public_url")?;
        let timezone: Tz = self.timezone.parse().map_err(|_| {
            anyhow::anyhow!(
                "unknown timezone {:?} (use an IANA name like Pacific/Auckland)",
                self.timezone
            )
        })?;

        let radicale = match self.radicale {
            Some(r) => {
                let mut url = Url::parse(&r.url).context("invalid radicale.url")?;
                if !url.path().ends_with('/') {
                    url.set_path(&format!("{}/", url.path()));
                }
                Some(RadicaleConfig {
                    url,
                    username: r.username,
                    password: secret(r.password, r.password_file, "radicale.password")?,
                })
            }
            None => None,
        };
        let security = SecurityConfig {
            encryption_key: SecretBox::from_base64(&secret(
                self.security.encryption_key,
                self.security.encryption_key_file,
                "security.encryption_key",
            )?)
            .context("security.encryption_key")?,
            allow_private_hosts: match &self.security.allow_private_hosts {
                Some(f) => f.get("security.allow_private_hosts")?,
                None => false,
            },
        };
        let database = DatabaseConfig {
            path: self
                .database
                .path
                .map(|p| p.trim().to_owned())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| DEFAULT_DATABASE_PATH.to_owned()),
        };
        let client_secret = secret(
            self.oidc.client_secret,
            self.oidc.client_secret_file,
            "oidc.client_secret",
        )?;

        if self.oidc.allowed_subject.is_some() || self.oidc.allowed_email.is_some() {
            bail!("oidc.allowed_subject and oidc.allowed_email are now owner.subject and owner.email (in an [owner] section)");
        }
        let owner = OwnerConfig {
            subject: self.owner.subject.filter(|s| !s.is_empty()),
            email: self.owner.email.filter(|s| !s.is_empty()),
        };
        let signups = match &self.signups {
            Some(f) => f.get("signups")?,
            None => false,
        };
        if owner.subject.is_none() && owner.email.is_none() && !signups {
            bail!("set owner.subject or owner.email, or signups = true, otherwise nobody could log in");
        }
        let logout_url = match self.oidc.logout_url.filter(|u| !u.is_empty()) {
            Some(u) => Some(
                Url::parse(&u)
                    .ok()
                    .filter(|u| matches!(u.scheme(), "http" | "https"))
                    .context("oidc.logout_url must be an http(s) URL")?,
            ),
            // Auth0 doesn't end its own session from the standard endpoints.
            None => Url::parse(&self.oidc.issuer)
                .ok()
                .filter(|i| i.host_str().is_some_and(|h| h.ends_with(".auth0.com")))
                .and_then(|i| i.join("v2/logout").ok()),
        };

        let location = match &self.location {
            Some(l) => Some(Location {
                latitude: l.latitude.get("location.latitude", 90.0)?,
                longitude: l.longitude.get("location.longitude", 180.0)?,
            }),
            None => None,
        };

        let shortcuts = self
            .shortcut
            .into_iter()
            .map(|s| {
                let url = Url::parse(&s.url)
                    .ok()
                    .filter(|u| matches!(u.scheme(), "http" | "https"))
                    .with_context(|| format!("shortcut {:?}: url must be an http(s) URL", s.name))?;
                let color = match s.color {
                    Some(c) if c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()) => Some(c),
                    Some(c) => bail!("shortcut {:?}: color {c:?} must look like #3366ff", s.name),
                    None => None,
                };
                Ok(Shortcut {
                    name: s.name,
                    url: url.into(),
                    color,
                })
            })
            .collect::<Result<Vec<_>>>()?;

        let ai = match self.ai {
            Some(a) => Some(AiConfig {
                api_key: secret(a.api_key, a.api_key_file, "ai.api_key")?,
                model: a
                    .model
                    .map(|m| m.trim().to_owned())
                    .filter(|m| !m.is_empty())
                    .unwrap_or_else(|| DEFAULT_AI_MODEL.to_owned()),
                daily_limit: match &a.daily_limit {
                    None => DEFAULT_AI_DAILY_LIMIT,
                    Some(n) => {
                        let d = n.get("ai.daily_limit", 1e6)?;
                        if d < 0.0 || d.fract() != 0.0 {
                            bail!("ai.daily_limit must be a whole number (0 for no limit)");
                        }
                        d as u32
                    }
                },
            }),
            None => None,
        };

        let signal = match self.signal {
            Some(s) => {
                if ai.is_none() {
                    bail!("the Signal bot needs the [ai] section");
                }
                let mut url = Url::parse(&s.url)
                    .ok()
                    .filter(|u| matches!(u.scheme(), "http" | "https"))
                    .context("signal.url must be an http(s) URL")?;
                if !url.path().ends_with('/') {
                    url.set_path(&format!("{}/", url.path()));
                }
                let number = s.number.trim().to_owned();
                let digits = number.strip_prefix('+').unwrap_or_default();
                if !(7..=15).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    bail!("signal.number must be a phone number with its country code, like +64211234567");
                }
                let api_key = match (s.api_key, s.api_key_file) {
                    (None, None) => None,
                    (key, file) => Some(secret(key, file, "signal.api_key")?),
                };
                let remind_minutes = match &s.remind_minutes {
                    None => Some(DEFAULT_REMIND_MINUTES),
                    Some(n) => {
                        let m = n.get("signal.remind_minutes", 24.0 * 60.0)?;
                        if m < 0.0 || m.fract() != 0.0 {
                            bail!("signal.remind_minutes must be a whole number of minutes (0 for no reminders)");
                        }
                        (m > 0.0).then_some(m as u32)
                    }
                };
                Some(SignalConfig {
                    url,
                    number,
                    api_key,
                    morning: time_of_day(s.morning, DEFAULT_MORNING, "signal.morning")?,
                    night: time_of_day(s.night, DEFAULT_NIGHT, "signal.night")?,
                    remind_minutes,
                })
            }
            None => None,
        };

        let billing = match self.billing {
            Some(b) => {
                let sandbox = match b.environment.as_deref().map(str::trim) {
                    None | Some("") | Some("live") => false,
                    Some("sandbox") => true,
                    Some(other) => bail!("billing.environment must be \"live\" or \"sandbox\", not {other:?}"),
                };
                let price_id = b.price_id.trim().to_owned();
                if !price_id.starts_with("pri_") {
                    bail!("billing.price_id should look like pri_01abc…");
                }
                let default_url = if sandbox { "https://sandbox-api.paddle.com/" } else { "https://api.paddle.com/" };
                let mut api_url = Url::parse(b.api_url.as_deref().filter(|u| !u.is_empty()).unwrap_or(default_url))
                    .ok()
                    .filter(|u| matches!(u.scheme(), "http" | "https"))
                    .context("billing.api_url must be an http(s) URL")?;
                if !api_url.path().ends_with('/') {
                    api_url.set_path(&format!("{}/", api_url.path()));
                }
                let trial_days = match &b.trial_days {
                    None => DEFAULT_TRIAL_DAYS,
                    Some(n) => {
                        let d = n.get("billing.trial_days", 3650.0)?;
                        if d < 0.0 || d.fract() != 0.0 {
                            bail!("billing.trial_days must be a whole number of days");
                        }
                        d as u32
                    }
                };
                Some(BillingConfig {
                    api_key: secret(b.api_key, b.api_key_file, "billing.api_key")?,
                    webhook_secret: secret(b.webhook_secret, b.webhook_secret_file, "billing.webhook_secret")?,
                    price_id,
                    client_token: b.client_token.trim().to_owned(),
                    sandbox,
                    trial_days,
                    api_url,
                })
            }
            None => None,
        };

        let link = |v: Option<String>, what: &str| -> Result<Option<Url>> {
            v.filter(|u| !u.trim().is_empty())
                .map(|u| {
                    Url::parse(u.trim())
                        .ok()
                        .filter(|u| matches!(u.scheme(), "http" | "https"))
                        .with_context(|| format!("legal.{what} must be an http(s) URL"))
                })
                .transpose()
        };
        let legal = LegalConfig {
            terms_url: link(self.legal.terms_url, "terms_url")?,
            privacy_url: link(self.legal.privacy_url, "privacy_url")?,
        };

        Ok(Config {
            legal,
            ai,
            signal,
            billing,
            location,
            shortcuts,
            listen,
            public_url,
            timezone,
            database,
            security,
            radicale,
            oidc: OidcConfig {
                issuer: self.oidc.issuer,
                client_id: self.oidc.client_id,
                client_secret,
                logout_url,
            },
            owner,
            signups,
        })
    }
}

/// A secret given either inline or as a path to a file (trailing newline trimmed).
fn secret(inline: Option<String>, file: Option<String>, name: &str) -> Result<String> {
    match (inline, file) {
        (Some(_), Some(_)) => bail!("set only one of {name} and {name}_file"),
        (Some(v), None) => Ok(v),
        (None, Some(p)) => Ok(fs::read_to_string(Path::new(&p))
            .with_context(|| format!("reading {name}_file {p}"))?
            .trim_end_matches(['\r', '\n'])
            .to_owned()),
        (None, None) => bail!("missing {name} (or {name}_file)"),
    }
}

fn apply_env_overrides(
    table: &mut toml::Table,
    env: impl IntoIterator<Item = (String, String)>,
) -> Result<()> {
    for (key, value) in env {
        let Some(rest) = key.strip_prefix(ENV_PREFIX) else {
            continue;
        };
        let path: Vec<String> = rest.split("__").map(str::to_ascii_lowercase).collect();
        if path.iter().any(String::is_empty) {
            bail!("malformed config environment variable {key}");
        }
        let (last, parents) = path
            .split_last()
            .expect("split yields at least one segment");
        let mut current = &mut *table;
        for seg in parents {
            current = current
                .entry(seg.clone())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                .as_table_mut()
                .with_context(|| format!("{key}: config key {seg:?} is not a section"))?;
        }
        current.insert(last.clone(), toml::Value::String(value));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = r#"
        public_url = "https://cal.example.com"
        timezone = "Pacific/Auckland"
        [radicale]
        url = "http://127.0.0.1:5232/radicale"
        username = "me"
        password = "pw"
        [security]
        encryption_key = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="
        [oidc]
        issuer = "https://id.example.com"
        client_id = "cid"
        client_secret = "cs"
        [owner]
        subject = "sub-1"
    "#;

    #[test]
    fn billing_is_optional_and_checked() {
        assert!(Config::from_parts(BASE, []).unwrap().billing.is_none());

        let with = |extra: &str| format!("{BASE}\n[billing]\n{extra}");
        let ok = r#"api_key = "k"
            webhook_secret = "w"
            price_id = "pri_01x"
            client_token = "live_t""#;
        let c = Config::from_parts(&with(ok), []).unwrap().billing.unwrap();
        assert!(!c.sandbox);
        assert_eq!(c.trial_days, DEFAULT_TRIAL_DAYS);
        assert_eq!(c.api_url.as_str(), "https://api.paddle.com/");

        let sandbox = Config::from_parts(&with(&format!("{ok}\nenvironment = \"sandbox\"\ntrial_days = 0")), [])
            .unwrap()
            .billing
            .unwrap();
        assert_eq!(sandbox.api_url.as_str(), "https://sandbox-api.paddle.com/");
        assert_eq!(sandbox.trial_days, 0);

        for bad in [
            format!("{ok}\nenvironment = \"staging\""),
            format!("{ok}\ntrial_days = -1"),
            ok.replace("pri_01x", "prod_01x"),
            ok.replace("webhook_secret = \"w\"", ""),
        ] {
            assert!(Config::from_parts(&with(&bad), []).is_err(), "{bad}");
        }
    }

    #[test]
    fn parses_and_normalises() {
        let c = Config::from_parts(BASE, []).unwrap();
        assert_eq!(c.listen.to_string(), "127.0.0.1:8080");
        assert_eq!(c.radicale.unwrap().url.as_str(), "http://127.0.0.1:5232/radicale/");
        assert_eq!(c.timezone, chrono_tz::Pacific::Auckland);
        assert_eq!(c.owner.subject.as_deref(), Some("sub-1"));
        assert!(!c.signups, "signups are closed unless switched on");
        assert!(c.oidc.logout_url.is_none());
        assert_eq!(c.database.path, DEFAULT_DATABASE_PATH);
    }

    #[test]
    fn radicale_and_database_are_optional_or_overridable() {
        let no_radicale = BASE.replace(
            "[radicale]\n        url = \"http://127.0.0.1:5232/radicale\"\n        username = \"me\"\n        password = \"pw\"\n",
            "",
        );
        assert!(!no_radicale.contains("[radicale]"));
        assert!(Config::from_parts(&no_radicale, []).unwrap().radicale.is_none());

        let env = [
            ("CALENDAR__DATABASE__PATH".to_string(), "/data/cal.db".to_string()),
            ("CALENDAR__RADICALE__URL".to_string(), "http://r:5232".to_string()),
            ("CALENDAR__RADICALE__USERNAME".to_string(), "u".to_string()),
            ("CALENDAR__RADICALE__PASSWORD".to_string(), "p".to_string()),
        ];
        let c = Config::from_parts(&no_radicale, env).unwrap();
        assert_eq!(c.database.path, "/data/cal.db");
        assert_eq!(c.radicale.unwrap().username, "u");
    }

    #[test]
    fn env_overrides_and_adds_values() {
        let env = [
            (
                "CALENDAR__OIDC__CLIENT_SECRET".to_string(),
                "from-env".to_string(),
            ),
            ("CALENDAR__LISTEN".to_string(), "0.0.0.0:9000".to_string()),
            ("UNRELATED".to_string(), "x".to_string()),
        ];
        let text = BASE.replace("client_secret = \"cs\"", "");
        let c = Config::from_parts(&text, env).unwrap();
        assert_eq!(c.oidc.client_secret, "from-env");
        assert_eq!(c.listen.to_string(), "0.0.0.0:9000");
    }

    #[test]
    fn security_settings() {
        let c = Config::from_parts(BASE, []).unwrap();
        assert!(!c.security.allow_private_hosts, "private servers are refused unless allowed");

        let on = BASE.replace("[security]", "[security]\n        allow_private_hosts = true");
        assert!(Config::from_parts(&on, []).unwrap().security.allow_private_hosts);

        let none = BASE.replace(
            "[security]\n        encryption_key = \"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=\"\n",
            "",
        );
        assert!(Config::from_parts(&none, []).is_err(), "the key is required");
        let env = [("CALENDAR__SECURITY__ENCRYPTION_KEY".to_string(), "c2hvcnQ=".to_string())];
        let err = Config::from_parts(&none, env).err().unwrap();
        assert!(format!("{err:#}").contains("32 bytes"), "{err:#}");
    }

    #[test]
    fn needs_an_owner_or_open_signups() {
        let text = BASE.replace("subject = \"sub-1\"", "");
        let err = Config::from_parts(&text, []).err().unwrap();
        assert!(format!("{err:#}").contains("owner.subject"));

        let open = format!("signups = true\n{text}");
        assert!(Config::from_parts(&open, []).unwrap().signups);
        let env = [("CALENDAR__SIGNUPS".to_string(), "true".to_string())];
        assert!(Config::from_parts(&text, env).unwrap().signups);
        let bad = [("CALENDAR__SIGNUPS".to_string(), "maybe".to_string())];
        assert!(Config::from_parts(&text, bad).is_err());
    }

    #[test]
    fn the_old_allow_list_keys_say_where_they_went() {
        let text = BASE.replace("[owner]\n        subject = \"sub-1\"", "");
        let old = text.replace("client_secret = \"cs\"", "client_secret = \"cs\"\n        allowed_subject = \"sub-1\"");
        let err = Config::from_parts(&old, []).err().unwrap();
        assert!(format!("{err:#}").contains("[owner]"));
    }

    #[test]
    fn auth0_gets_its_logout_url_by_default() {
        let auth0 = BASE.replace("https://id.example.com", "https://acme.eu.auth0.com/");
        let c = Config::from_parts(&auth0, []).unwrap();
        assert_eq!(c.oidc.logout_url.unwrap().as_str(), "https://acme.eu.auth0.com/v2/logout");

        let custom = auth0.replace(
            "client_secret = \"cs\"",
            "client_secret = \"cs\"\n        logout_url = \"https://login.example.com/v2/logout\"",
        );
        let c = Config::from_parts(&custom, []).unwrap();
        assert_eq!(c.oidc.logout_url.unwrap().as_str(), "https://login.example.com/v2/logout");
    }

    #[test]
    fn location_from_toml_or_env() {
        let c = Config::from_parts(
            &format!("{BASE}\n[location]\nlatitude = -41.29\nlongitude = 174\n"),
            [],
        )
        .unwrap();
        assert_eq!(
            c.location,
            Some(Location {
                latitude: -41.29,
                longitude: 174.0
            })
        );
        let env = [
            (
                "CALENDAR__LOCATION__LATITUDE".to_string(),
                "-36.85".to_string(),
            ),
            (
                "CALENDAR__LOCATION__LONGITUDE".to_string(),
                "174.76".to_string(),
            ),
        ];
        assert_eq!(
            Config::from_parts(BASE, env).unwrap().location,
            Some(Location {
                latitude: -36.85,
                longitude: 174.76
            })
        );
        assert!(
            Config::from_parts(
                &format!("{BASE}\n[location]\nlatitude = 95\nlongitude = 0\n"),
                []
            )
            .is_err()
        );
        assert_eq!(Config::from_parts(BASE, []).unwrap().location, None);
    }

    #[test]
    fn shortcuts() {
        let c = Config::from_parts(
            &format!(
                "{BASE}\n[[shortcut]]\nname = \"Mail\"\nurl = \"https://mail.example.com\"\ncolor = \"#6d4aff\"\n[[shortcut]]\nname = \"Chat\"\nurl = \"https://chat.example.com/x\"\n"
            ),
            [],
        )
        .unwrap();
        assert_eq!(c.shortcuts.len(), 2);
        assert_eq!(c.shortcuts[0].color.as_deref(), Some("#6d4aff"));
        assert_eq!(c.shortcuts[1].url, "https://chat.example.com/x");
        assert!(
            Config::from_parts(&format!("{BASE}\n[[shortcut]]\nname = \"x\"\nurl = \"javascript:alert(1)\"\n"), [])
                .is_err()
        );
        assert!(Config::from_parts(BASE, []).unwrap().shortcuts.is_empty());
    }

    #[test]
    fn ai_section() {
        assert!(Config::from_parts(BASE, []).unwrap().ai.is_none());
        let c = Config::from_parts(&format!("{BASE}\n[ai]\napi_key = \"k\"\n"), []).unwrap();
        let ai = c.ai.unwrap();
        assert_eq!(ai.api_key, "k");
        assert_eq!(ai.model, DEFAULT_AI_MODEL);
        let env = [("CALENDAR__AI__MODEL".to_string(), "claude-haiku-5-5".to_string())];
        let c = Config::from_parts(&format!("{BASE}\n[ai]\napi_key = \"k\"\n"), env).unwrap();
        assert_eq!(c.ai.unwrap().model, "claude-haiku-5-5");
        assert!(Config::from_parts(&format!("{BASE}\n[ai]\nmodel = \"x\"\n"), []).is_err());
    }

    #[test]
    fn signal_section() {
        let ai = "\n[ai]\napi_key = \"k\"\n";
        assert!(Config::from_parts(BASE, []).unwrap().signal.is_none());
        let s = Config::from_parts(
            &format!("{BASE}{ai}[signal]\nurl = \"http://signal-api:8080\"\nnumber = \"+64211234567\"\n"),
            [],
        )
        .unwrap()
        .signal
        .unwrap();
        assert_eq!(s.url.as_str(), "http://signal-api:8080/");
        assert_eq!(s.number, "+64211234567");
        assert_eq!(s.api_key, None);
        let env = [("CALENDAR__SIGNAL__API_KEY".to_string(), "key".to_string())];
        let s = Config::from_parts(&format!("{BASE}{ai}[signal]\nurl = \"http://x\"\nnumber = \"+64211234567\"\n"), env)
            .unwrap()
            .signal
            .unwrap();
        assert_eq!(s.api_key.as_deref(), Some("key"));
        // Daily messages and reminders: on by default, each can be moved or turned off.
        let t = |s: &str| NaiveTime::parse_from_str(s, "%H:%M").unwrap();
        assert_eq!((s.morning, s.night, s.remind_minutes), (Some(t("07:30")), Some(t("21:30")), Some(15)));
        let s = Config::from_parts(
            &format!("{BASE}{ai}[signal]\nurl = \"http://x\"\nnumber = \"+64211234567\"\nmorning = \"06:45\"\nnight = \"off\"\nremind_minutes = 0\n"),
            [],
        )
        .unwrap()
        .signal
        .unwrap();
        assert_eq!((s.morning, s.night, s.remind_minutes), (Some(t("06:45")), None, None));
        let env = [("CALENDAR__SIGNAL__REMIND_MINUTES".to_string(), "10".to_string())];
        let s = Config::from_parts(&format!("{BASE}{ai}[signal]\nurl = \"http://x\"\nnumber = \"+64211234567\"\n"), env)
            .unwrap()
            .signal
            .unwrap();
        assert_eq!(s.remind_minutes, Some(10));
        assert!(Config::from_parts(&format!("{BASE}{ai}[signal]\nurl = \"http://x\"\nnumber = \"+64211234567\"\nmorning = \"7.30am\"\n"), []).is_err());
        // Needs [ai], and a number with its country code.
        assert!(Config::from_parts(&format!("{BASE}\n[signal]\nurl = \"http://x\"\nnumber = \"+64211234567\"\n"), []).is_err());
        assert!(Config::from_parts(&format!("{BASE}{ai}[signal]\nurl = \"http://x\"\nnumber = \"0211234567\"\n"), []).is_err());
    }

    #[test]
    fn rejects_bad_timezone() {
        let text = BASE.replace("Pacific/Auckland", "Mars/Olympus");
        assert!(Config::from_parts(&text, []).is_err());
    }
}
