//! Login through PocketID (OIDC authorization code flow with PKCE), sessions,
//! and the middleware that protects the API.

use anyhow::Context;
use axum::{
    Router,
    extract::{Query, Request, State},
    http::{Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet, EndpointNotSet,
    EndpointSet, IssuerUrl, Nonce, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope,
    TokenResponse,
    core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata},
};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use url::Url;

use crate::{config::OidcConfig, error::AppError, state::AppState};

type OidcClient = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

const PENDING_KEY: &str = "oidc_pending";
const USER_KEY: &str = "user";

pub struct Oidc {
    client: OidcClient,
    http: reqwest::Client,
    allowed_subject: Option<String>,
    allowed_email: Option<String>,
}

/// The logged-in user, stored in the session and added to API requests.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    /// Our id for them (`users.id`), not the identity provider's.
    pub id: String,
    pub sub: String,
    pub name: Option<String>,
    pub email: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct PendingLogin {
    state: String,
    nonce: String,
    pkce_verifier: String,
}

#[derive(Deserialize)]
struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

impl Oidc {
    /// Fetch the provider's discovery document and signing keys.
    pub async fn discover(cfg: &OidcConfig, public_url: &Url) -> anyhow::Result<Self> {
        // No redirects when talking to the identity provider (recommended by openidconnect to avoid SSRF).
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(15))
            .build()?;
        let issuer = IssuerUrl::new(cfg.issuer.clone()).context("invalid oidc.issuer")?;
        let metadata = CoreProviderMetadata::discover_async(issuer, &http)
            .await
            .with_context(|| format!("OIDC discovery for {} failed", cfg.issuer))?;
        let redirect = public_url
            .join("auth/callback")
            .context("building redirect URL")?;
        let client = CoreClient::from_provider_metadata(
            metadata,
            ClientId::new(cfg.client_id.clone()),
            Some(ClientSecret::new(cfg.client_secret.clone())),
        )
        .set_redirect_uri(RedirectUrl::from_url(redirect));
        Ok(Self {
            client,
            http,
            allowed_subject: cfg.allowed_subject.clone(),
            allowed_email: cfg.allowed_email.clone(),
        })
    }

    fn is_allowed(&self, sub: &str, email: Option<&str>, email_verified: Option<bool>) -> bool {
        is_allowed(
            self.allowed_subject.as_deref(),
            self.allowed_email.as_deref(),
            sub,
            email,
            email_verified,
        )
    }
}

/// A login is allowed if the subject matches, or the email matches *and* the
/// provider says it is verified.
fn is_allowed(
    allowed_subject: Option<&str>,
    allowed_email: Option<&str>,
    sub: &str,
    email: Option<&str>,
    email_verified: Option<bool>,
) -> bool {
    if allowed_subject == Some(sub) {
        return true;
    }
    match (allowed_email, email) {
        (Some(allowed), Some(email)) => {
            email_verified == Some(true) && allowed.eq_ignore_ascii_case(email)
        }
        _ => false,
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/login", get(login))
        .route("/auth/callback", get(callback))
        .route("/auth/logout", post(logout))
}

async fn login(State(state): State<AppState>, session: Session) -> Result<Redirect, AppError> {
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, csrf, nonce) = state
        .oidc
        .client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .add_scope(Scope::new("email".into()))
        .add_scope(Scope::new("profile".into()))
        .set_pkce_challenge(challenge)
        .url();
    let pending = PendingLogin {
        state: csrf.secret().clone(),
        nonce: nonce.secret().clone(),
        pkce_verifier: verifier.secret().clone(),
    };
    session.insert(PENDING_KEY, pending).await?;
    Ok(Redirect::to(url.as_str()))
}

async fn callback(
    State(state): State<AppState>,
    session: Session,
    Query(params): Query<CallbackParams>,
) -> Result<Response, AppError> {
    if let Some(err) = params.error {
        let detail = params.error_description.unwrap_or_default();
        tracing::warn!(error = %err, %detail, "identity provider returned an error");
        return Err(AppError::BadRequest(
            format!("login failed: {err} {detail}").trim().to_owned(),
        ));
    }
    let pending: PendingLogin = session.remove(PENDING_KEY).await?.ok_or_else(|| {
        AppError::BadRequest("no login in progress; start again at /auth/login".into())
    })?;
    let (Some(code), Some(returned_state)) = (params.code, params.state) else {
        return Err(AppError::BadRequest("missing code or state".into()));
    };
    if returned_state != pending.state {
        return Err(AppError::BadRequest(
            "login state mismatch; start again at /auth/login".into(),
        ));
    }

    let oidc = &state.oidc;
    let token = oidc
        .client
        .exchange_code(AuthorizationCode::new(code))
        .context("identity provider has no token endpoint")?
        .set_pkce_verifier(PkceCodeVerifier::new(pending.pkce_verifier))
        .request_async(&oidc.http)
        .await
        .context("exchanging authorization code")?;
    let id_token = token
        .id_token()
        .context("identity provider returned no ID token")?;
    let claims = id_token
        .claims(&oidc.client.id_token_verifier(), &Nonce::new(pending.nonce))
        .context("verifying ID token")?;

    let sub = claims.subject().as_str();
    let email = claims.email().map(|e| e.as_str());
    // The owner matches the config; anyone else must already have been added
    // to the database.
    let is_owner = oidc.is_allowed(sub, email, claims.email_verified());
    if !is_owner && state.store.user_by_sub(sub).await?.is_none() {
        // Logged so the owner can find the values to put in allowed_subject / allowed_email.
        tracing::warn!(sub, email, email_verified = ?claims.email_verified(), "login denied: user not allowed");
        return Ok((
            StatusCode::FORBIDDEN,
            "This account is not allowed to use this calendar.",
        )
            .into_response());
    }

    let name = claims
        .name()
        .and_then(|n| n.get(None))
        .map(|n| n.as_str().to_owned());
    let row = state
        .store
        .upsert_user(sub, name.as_deref(), email, is_owner)
        .await?;
    state.seed_owner(&row).await?;
    let user = User {
        id: row.id,
        sub: sub.to_owned(),
        name: row.name,
        email: row.email,
    };
    tracing::info!(sub, user = %user.id, "user logged in");
    session.cycle_id().await?; // prevent session fixation
    session.insert(USER_KEY, user).await?;
    Ok(Redirect::to("/").into_response())
}

async fn logout(session: Session) -> Result<StatusCode, AppError> {
    session.flush().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Reject API requests without a logged-in session; make the user available
/// to handlers as `Extension<User>`.
pub async fn require_user(
    session: Session,
    mut req: Request,
    next: Next,
) -> Result<Response, AppError> {
    let user: User = session.get(USER_KEY).await?.ok_or(AppError::Unauthorized)?;
    req.extensions_mut().insert(user);
    Ok(next.run(req).await)
}

/// CSRF protection: state-changing requests must carry `X-Requested-With`,
/// which a cross-site form or navigation cannot set (and a cross-site fetch
/// cannot set without a CORS preflight, which we never approve).
pub async fn require_csrf_header(req: Request, next: Next) -> Result<Response, AppError> {
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe && !req.headers().contains_key("x-requested-with") {
        return Err(AppError::Forbidden("missing X-Requested-With header"));
    }
    Ok(next.run(req).await)
}

#[cfg(test)]
mod tests {
    use super::is_allowed;

    #[test]
    fn allow_rules() {
        assert!(is_allowed(Some("abc"), None, "abc", None, None));
        assert!(!is_allowed(
            Some("abc"),
            None,
            "abd",
            Some("me@x.org"),
            Some(true)
        ));

        let by_email = |email, verified| is_allowed(None, Some("Me@X.org"), "any", email, verified);
        assert!(by_email(Some("me@x.org"), Some(true)));
        assert!(
            !by_email(Some("me@x.org"), Some(false)),
            "unverified email must not match"
        );
        assert!(!by_email(Some("me@x.org"), None));
        assert!(!by_email(None, Some(true)));
    }
}
