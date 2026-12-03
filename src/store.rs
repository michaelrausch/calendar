//! The database: users, their calendar accounts and settings (sessions live in
//! the same file, managed by `tower-sessions-sqlx-store`).
//!
//! SQLite for now. Everything that touches SQL is in this file, and the schema
//! (`migrations/`) sticks to portable types, so moving to Postgres later means
//! changing this module and the migrations, not the handlers.

use std::{str::FromStr, time::Duration};

use anyhow::Context;
use chrono::Utc;
use chrono_tz::Tz;
use sqlx::{
    FromRow, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use tower_sessions_sqlx_store::SqliteStore;

use crate::{
    config::{Location, Shortcut},
    secrets::SecretBox,
};

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
    secrets: SecretBox,
}

/// A person who has signed in (or been added by hand).
#[derive(Debug, Clone, FromRow)]
pub struct UserRow {
    pub id: String,
    pub sub: String,
    pub email: Option<String>,
    pub name: Option<String>,
    pub is_owner: bool,
    /// Unix seconds.
    pub created_at: i64,
}

/// A CalDAV server login belonging to a user. Not `Debug`: it holds the
/// password, which is decrypted when read and encrypted in the database.
#[derive(Clone, PartialEq, Eq)]
pub struct AccountRow {
    pub id: String,
    pub user_id: String,
    pub url: String,
    pub username: String,
    pub password: String,
}

/// An account as stored: the password is encrypted.
#[derive(FromRow)]
struct StoredAccount {
    id: String,
    user_id: String,
    url: String,
    username: String,
    password: String,
}

/// Whose event a public share link opens.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct ShareRow {
    pub user_id: String,
    pub calendar: String,
    pub resource: String,
}

/// One of a user's public share links.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct ShareLink {
    pub token: String,
    pub calendar: String,
    pub resource: String,
}

/// A person's paid plan, as the payment provider last reported it.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct SubscriptionRow {
    pub user_id: String,
    pub customer_id: String,
    pub subscription_id: String,
    /// `active`, `trialing`, `past_due`, `paused` or `canceled`.
    pub status: String,
    /// Unix seconds when a scheduled cancellation or pause takes effect.
    pub ends_at: Option<i64>,
    /// Unix microseconds the provider says this was true at.
    pub occurred_at: i64,
}

/// What a person can set for themselves.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub timezone: Tz,
    pub location: Option<Location>,
    pub shortcuts: Vec<Shortcut>,
}

#[derive(FromRow)]
struct SettingsRow {
    timezone: String,
    latitude: Option<f64>,
    longitude: Option<f64>,
    shortcuts: String,
}

impl Store {
    /// Open (creating if needed) the database at `path` and bring its schema
    /// up to date. `:memory:` gives a private in-memory database (for tests).
    pub async fn open(path: &str, secrets: SecretBox) -> anyhow::Result<Self> {
        let (options, max_connections) = if path == ":memory:" {
            // A named shared-cache database, so every connection in the pool sees it.
            let name = format!("file:mem-{}?mode=memory&cache=shared", uuid::Uuid::new_v4());
            (SqliteConnectOptions::from_str(&name)?, 4)
        } else {
            (SqliteConnectOptions::new().filename(path).create_if_missing(true), 8)
        };
        let options = options
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(max_connections)
            .connect_with(options)
            .await
            .with_context(|| format!("opening database {path}"))?;
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .context("migrating the database")?;
        SqliteStore::new(pool.clone())
            .migrate()
            .await
            .context("creating the session table")?;
        let store = Self { pool, secrets };
        store.seal_legacy_passwords().await?;
        Ok(store)
    }

    /// Encrypt passwords saved before encryption existed.
    async fn seal_legacy_passwords(&self) -> anyhow::Result<()> {
        let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, password FROM caldav_accounts")
            .fetch_all(&self.pool)
            .await
            .context("checking saved passwords")?;
        for (id, password) in rows.into_iter().filter(|(_, p)| !SecretBox::is_sealed(p)) {
            sqlx::query("UPDATE caldav_accounts SET password = $1 WHERE id = $2")
                .bind(self.secrets.seal(&password, &id))
                .bind(&id)
                .execute(&self.pool)
                .await
                .context("encrypting a saved password")?;
            tracing::info!("encrypted a calendar password that was saved in plain text");
        }
        Ok(())
    }

    fn unseal(&self, row: StoredAccount) -> anyhow::Result<AccountRow> {
        let password = self
            .secrets
            .open(&row.password, &row.id)
            .context("reading a saved calendar password")?;
        Ok(AccountRow { id: row.id, user_id: row.user_id, url: row.url, username: row.username, password })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    // ---- users ----

    /// Create the user for `sub`, or update the name and email we know for them.
    /// `owner` marks them as the instance owner; it never un-marks one.
    pub async fn upsert_user(
        &self,
        sub: &str,
        name: Option<&str>,
        email: Option<&str>,
        owner: bool,
    ) -> anyhow::Result<UserRow> {
        sqlx::query_as(
            "INSERT INTO users (id, sub, email, name, is_owner, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (sub) DO UPDATE SET \
               email = COALESCE(excluded.email, users.email), \
               name = COALESCE(excluded.name, users.name), \
               is_owner = CASE WHEN excluded.is_owner = 1 THEN 1 ELSE users.is_owner END \
             RETURNING id, sub, email, name, is_owner, created_at",
        )
            .bind(uuid::Uuid::new_v4().to_string())
            .bind(sub)
            .bind(email)
            .bind(name)
            .bind(i64::from(owner))
            .bind(Utc::now().timestamp())
            .fetch_one(&self.pool)
            .await
            .context("saving the user")
    }

    pub async fn user_by_sub(&self, sub: &str) -> anyhow::Result<Option<UserRow>> {
        sqlx::query_as("SELECT id, sub, email, name, is_owner, created_at FROM users WHERE sub = $1")
            .bind(sub)
            .fetch_optional(&self.pool)
            .await
            .context("looking up a user")
    }

    pub async fn user_by_id(&self, id: &str) -> anyhow::Result<Option<UserRow>> {
        sqlx::query_as("SELECT id, sub, email, name, is_owner, created_at FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .context("looking up a user")
    }

    /// The instance owner (the earliest user marked as one).
    pub async fn owner(&self) -> anyhow::Result<Option<UserRow>> {
        sqlx::query_as(
            "SELECT id, sub, email, name, is_owner, created_at FROM users \
             WHERE is_owner = 1 ORDER BY created_at, id LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await
        .context("looking up the owner")
    }

    // ---- calendar accounts ----

    /// The user's calendar account (their first, until several are supported).
    pub async fn account_for(&self, user_id: &str) -> anyhow::Result<Option<AccountRow>> {
        let row: Option<StoredAccount> = sqlx::query_as(
            "SELECT id, user_id, url, username, password FROM caldav_accounts \
             WHERE user_id = $1 ORDER BY created_at, id LIMIT 1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .context("looking up the calendar account")?;
        row.map(|r| self.unseal(r)).transpose()
    }

    /// Make `url`/`username`/`password` the user's only calendar account,
    /// replacing any they had (all in one transaction).
    pub async fn replace_account(
        &self,
        user_id: &str,
        url: &str,
        username: &str,
        password: &str,
    ) -> anyhow::Result<AccountRow> {
        let id = uuid::Uuid::new_v4().to_string();
        let mut tx = self.pool.begin().await.context("saving the calendar account")?;
        sqlx::query("DELETE FROM caldav_accounts WHERE user_id = $1")
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .context("removing the old calendar account")?;
        sqlx::query(
            "INSERT INTO caldav_accounts (id, user_id, url, username, password, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&id)
        .bind(user_id)
        .bind(url)
        .bind(username)
        .bind(self.secrets.seal(password, &id))
        .bind(Utc::now().timestamp())
        .execute(&mut *tx)
        .await
        .context("saving the calendar account")?;
        tx.commit().await.context("saving the calendar account")?;
        Ok(AccountRow {
            id,
            user_id: user_id.to_owned(),
            url: url.to_owned(),
            username: username.to_owned(),
            password: password.to_owned(),
        })
    }

    /// Disconnect the user's calendar account(s). Returns whether there was one.
    pub async fn delete_accounts(&self, user_id: &str) -> anyhow::Result<bool> {
        let done = sqlx::query("DELETE FROM caldav_accounts WHERE user_id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await
            .context("removing the calendar account")?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn add_account(
        &self,
        user_id: &str,
        url: &str,
        username: &str,
        password: &str,
    ) -> anyhow::Result<AccountRow> {
        let id = uuid::Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO caldav_accounts (id, user_id, url, username, password, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&id)
        .bind(user_id)
        .bind(url)
        .bind(username)
        .bind(self.secrets.seal(password, &id))
        .bind(Utc::now().timestamp())
        .execute(&self.pool)
        .await
        .context("saving the calendar account")?;
        Ok(AccountRow {
            id,
            user_id: user_id.to_owned(),
            url: url.to_owned(),
            username: username.to_owned(),
            password: password.to_owned(),
        })
    }

    // ---- shares ----

    /// Record that `token` opens the user's `calendar`/`resource`. Sharing the
    /// same item again keeps its token, so this is safe to repeat.
    pub async fn add_share(
        &self,
        user_id: &str,
        token: &str,
        calendar: &str,
        resource: &str,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO shares (token, user_id, calendar, resource, created_at) \
             VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (token) DO UPDATE SET calendar = excluded.calendar, resource = excluded.resource \
             WHERE shares.user_id = excluded.user_id",
        )
        .bind(token)
        .bind(user_id)
        .bind(calendar)
        .bind(resource)
        .bind(Utc::now().timestamp())
        .execute(&self.pool)
        .await
        .context("saving the share link")?;
        Ok(())
    }

    pub async fn share(&self, token: &str) -> anyhow::Result<Option<ShareRow>> {
        sqlx::query_as("SELECT user_id, calendar, resource FROM shares WHERE token = $1")
            .bind(token)
            .fetch_optional(&self.pool)
            .await
            .context("looking up a share link")
    }

    /// Forget the links for one of the user's items (it was unshared).
    pub async fn remove_shares(&self, user_id: &str, calendar: &str, resource: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM shares WHERE user_id = $1 AND calendar = $2 AND resource = $3")
            .bind(user_id)
            .bind(calendar)
            .bind(resource)
            .execute(&self.pool)
            .await
            .context("removing the share link")?;
        Ok(())
    }

    // ---- leaving ----

    /// Every share link the user has made.
    pub async fn shares_for(&self, user_id: &str) -> anyhow::Result<Vec<ShareLink>> {
        sqlx::query_as(
            "SELECT token, calendar, resource FROM shares WHERE user_id = $1 ORDER BY created_at, token",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .context("listing share links")
    }

    /// Delete a user and, through the foreign keys, everything of theirs:
    /// calendar account, settings, share links and subscription record.
    pub async fn delete_user(&self, user_id: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await
            .context("deleting the user")?;
        Ok(())
    }

    // ---- billing ----

    /// The user's subscription as last reported by the payment provider.
    pub async fn subscription(&self, user_id: &str) -> anyhow::Result<Option<SubscriptionRow>> {
        sqlx::query_as(
            "SELECT user_id, customer_id, subscription_id, status, ends_at, occurred_at \
             FROM subscriptions WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .context("loading the subscription")
    }

    /// Whoever the payment provider's customer is, if we've seen them before.
    pub async fn user_for_customer(&self, customer_id: &str) -> anyhow::Result<Option<String>> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT user_id FROM subscriptions WHERE customer_id = $1 LIMIT 1")
                .bind(customer_id)
                .fetch_optional(&self.pool)
                .await
                .context("looking up a customer")?;
        Ok(row.map(|r| r.0))
    }

    /// Record what the provider says about a user's subscription. An event
    /// older than the one already stored is ignored (they can arrive out of
    /// order); replaying the same one changes nothing. Returns whether it was applied.
    pub async fn save_subscription(&self, s: &SubscriptionRow) -> anyhow::Result<bool> {
        let done = sqlx::query(
            "INSERT INTO subscriptions (user_id, customer_id, subscription_id, status, ends_at, occurred_at) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (user_id) DO UPDATE SET \
               customer_id = excluded.customer_id, subscription_id = excluded.subscription_id, \
               status = excluded.status, ends_at = excluded.ends_at, occurred_at = excluded.occurred_at \
             WHERE excluded.occurred_at >= subscriptions.occurred_at",
        )
        .bind(&s.user_id)
        .bind(&s.customer_id)
        .bind(&s.subscription_id)
        .bind(&s.status)
        .bind(s.ends_at)
        .bind(s.occurred_at)
        .execute(&self.pool)
        .await
        .context("saving the subscription")?;
        Ok(done.rows_affected() > 0)
    }

    // ---- settings ----

    /// The user's saved settings, if they have any.
    pub async fn settings(&self, user_id: &str) -> anyhow::Result<Option<Settings>> {
        let row: Option<SettingsRow> = sqlx::query_as(
            "SELECT timezone, latitude, longitude, shortcuts FROM user_settings WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .context("loading settings")?;
        row.map(|r| {
            Ok(Settings {
                timezone: r
                    .timezone
                    .parse()
                    .map_err(|_| anyhow::anyhow!("saved timezone {:?} is unknown", r.timezone))?,
                location: r
                    .latitude
                    .zip(r.longitude)
                    .map(|(latitude, longitude)| Location { latitude, longitude }),
                shortcuts: serde_json::from_str(&r.shortcuts).context("saved shortcuts are invalid")?,
            })
        })
        .transpose()
    }

    pub async fn save_settings(&self, user_id: &str, s: &Settings) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO user_settings (user_id, timezone, latitude, longitude, shortcuts) \
             VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (user_id) DO UPDATE SET \
               timezone = excluded.timezone, latitude = excluded.latitude, \
               longitude = excluded.longitude, shortcuts = excluded.shortcuts",
        )
        .bind(user_id)
        .bind(s.timezone.name())
        .bind(s.location.map(|l| l.latitude))
        .bind(s.location.map(|l| l.longitude))
        .bind(serde_json::to_string(&s.shortcuts)?)
        .execute(&self.pool)
        .await
        .context("saving settings")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets() -> SecretBox {
        SecretBox::from_bytes([9; 32])
    }

    async fn store() -> Store {
        Store::open(":memory:", secrets()).await.unwrap()
    }

    #[tokio::test]
    async fn upsert_keeps_identity_and_never_unmarks_the_owner() {
        let s = store().await;
        let a = s.upsert_user("sub-1", Some("Ann"), Some("a@x.org"), false).await.unwrap();
        assert!(!a.is_owner);

        let b = s.upsert_user("sub-1", None, None, true).await.unwrap();
        assert_eq!(a.id, b.id, "same sub, same user");
        assert!(b.is_owner);
        assert_eq!(b.name.as_deref(), Some("Ann"), "a missing name doesn't erase the known one");
        assert_eq!(b.email.as_deref(), Some("a@x.org"));

        let c = s.upsert_user("sub-1", Some("Ann B"), None, false).await.unwrap();
        assert!(c.is_owner, "a later ordinary login keeps the owner mark");
        assert_eq!(c.name.as_deref(), Some("Ann B"));

        assert_eq!(s.owner().await.unwrap().unwrap().id, a.id);
        assert!(s.user_by_sub("nope").await.unwrap().is_none());
        assert_eq!(s.user_by_id(&a.id).await.unwrap().unwrap().sub, "sub-1");
    }

    #[tokio::test]
    async fn accounts_belong_to_their_user() {
        let s = store().await;
        let a = s.upsert_user("a", None, None, false).await.unwrap();
        let b = s.upsert_user("b", None, None, false).await.unwrap();
        assert!(s.account_for(&a.id).await.unwrap().is_none());

        let acct = s.add_account(&a.id, "http://r/", "ann", "pw").await.unwrap();
        assert_eq!(s.account_for(&a.id).await.unwrap().unwrap().id, acct.id);
        assert!(s.account_for(&b.id).await.unwrap().is_none(), "b can't see a's account");
    }

    #[tokio::test]
    async fn passwords_are_encrypted_in_the_database() {
        let s = store().await;
        let u = s.upsert_user("a", None, None, false).await.unwrap();
        let acct = s.add_account(&u.id, "http://r/", "ann", "s3cret-pw").await.unwrap();

        let (raw,): (String,) = sqlx::query_as("SELECT password FROM caldav_accounts WHERE id = $1")
            .bind(&acct.id)
            .fetch_one(s.pool())
            .await
            .unwrap();
        assert!(raw.starts_with("v1:") && !raw.contains("s3cret-pw"), "{raw}");
        assert_eq!(s.account_for(&u.id).await.unwrap().unwrap().password, "s3cret-pw");

        // Moving the ciphertext to another account doesn't decrypt.
        let other = s.upsert_user("b", None, None, false).await.unwrap();
        let theirs = s.add_account(&other.id, "http://r/", "bob", "x").await.unwrap();
        sqlx::query("UPDATE caldav_accounts SET password = $1 WHERE id = $2")
            .bind(&raw)
            .bind(&theirs.id)
            .execute(s.pool())
            .await
            .unwrap();
        assert!(s.account_for(&other.id).await.is_err());
    }

    #[tokio::test]
    async fn plain_text_passwords_from_before_encryption_are_sealed_on_open() {
        let dir = std::env::temp_dir().join(format!("calendar-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("db.sqlite");
        let path = path.to_str().unwrap();

        let s = Store::open(path, secrets()).await.unwrap();
        let u = s.upsert_user("a", None, None, false).await.unwrap();
        let acct = s.add_account(&u.id, "http://r/", "ann", "x").await.unwrap();
        sqlx::query("UPDATE caldav_accounts SET password = 'old-plain' WHERE id = $1")
            .bind(&acct.id)
            .execute(s.pool())
            .await
            .unwrap();
        drop(s);

        let s = Store::open(path, secrets()).await.unwrap();
        assert_eq!(s.account_for(&u.id).await.unwrap().unwrap().password, "old-plain");
        let (raw,): (String,) = sqlx::query_as("SELECT password FROM caldav_accounts")
            .fetch_one(s.pool())
            .await
            .unwrap();
        assert!(raw.starts_with("v1:"), "now encrypted");

        // A different key can't read it.
        drop(s);
        let wrong = Store::open(path, SecretBox::from_bytes([1; 32])).await.unwrap();
        assert!(wrong.account_for(&u.id).await.is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn replacing_and_deleting_accounts() {
        let s = store().await;
        let u = s.upsert_user("a", None, None, false).await.unwrap();
        let first = s.replace_account(&u.id, "http://one/", "ann", "p1").await.unwrap();
        let second = s.replace_account(&u.id, "http://two/", "ann", "p2").await.unwrap();
        assert_ne!(first.id, second.id);

        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM caldav_accounts WHERE user_id = $1")
            .bind(&u.id)
            .fetch_one(s.pool())
            .await
            .unwrap();
        assert_eq!(n, 1, "only the new account is kept");
        let now = s.account_for(&u.id).await.unwrap().unwrap();
        assert_eq!((now.url.as_str(), now.password.as_str()), ("http://two/", "p2"));

        assert!(s.delete_accounts(&u.id).await.unwrap());
        assert!(!s.delete_accounts(&u.id).await.unwrap(), "nothing left to delete");
        assert!(s.account_for(&u.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn share_links_belong_to_one_user() {
        let s = store().await;
        let a = s.upsert_user("a", None, None, false).await.unwrap();
        let b = s.upsert_user("b", None, None, false).await.unwrap();

        s.add_share(&a.id, "tok", "work", "abc.ics").await.unwrap();
        s.add_share(&a.id, "tok", "work", "abc.ics").await.unwrap(); // again: fine
        let row = s.share("tok").await.unwrap().unwrap();
        assert_eq!((row.user_id.as_str(), row.calendar.as_str(), row.resource.as_str()), (a.id.as_str(), "work", "abc.ics"));
        assert!(s.share("nope").await.unwrap().is_none());

        // Someone else can't take over a token, nor remove the owner's link.
        s.add_share(&b.id, "tok", "mine", "x.ics").await.unwrap();
        assert_eq!(s.share("tok").await.unwrap().unwrap().user_id, a.id);
        s.remove_shares(&b.id, "work", "abc.ics").await.unwrap();
        assert!(s.share("tok").await.unwrap().is_some());

        s.remove_shares(&a.id, "work", "abc.ics").await.unwrap();
        assert!(s.share("tok").await.unwrap().is_none());

        // Deleting the user takes their links with them.
        s.add_share(&a.id, "t2", "work", "abc.ics").await.unwrap();
        sqlx::query("DELETE FROM users WHERE id = $1").bind(&a.id).execute(s.pool()).await.unwrap();
        assert!(s.share("t2").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn settings_round_trip() {
        let s = store().await;
        let u = s.upsert_user("a", None, None, false).await.unwrap();
        assert!(s.settings(&u.id).await.unwrap().is_none());

        let mut want = Settings {
            timezone: chrono_tz::Pacific::Auckland,
            location: Some(Location { latitude: -41.29, longitude: 174.78 }),
            shortcuts: vec![Shortcut { name: "Mail".into(), url: "https://m.example/".into(), color: None }],
        };
        s.save_settings(&u.id, &want).await.unwrap();
        assert_eq!(s.settings(&u.id).await.unwrap().unwrap(), want);

        want.location = None;
        want.shortcuts.clear();
        s.save_settings(&u.id, &want).await.unwrap();
        assert_eq!(s.settings(&u.id).await.unwrap().unwrap(), want);
    }

    #[tokio::test]
    async fn deleting_a_user_removes_their_data() {
        let s = store().await;
        let u = s.upsert_user("a", None, None, false).await.unwrap();
        s.add_account(&u.id, "http://r/", "ann", "pw").await.unwrap();
        sqlx::query("DELETE FROM users WHERE id = $1").bind(&u.id).execute(s.pool()).await.unwrap();
        assert!(s.account_for(&u.id).await.unwrap().is_none());
    }
}
