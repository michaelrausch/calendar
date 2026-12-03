//! Login through an OpenID Connect provider (Auth0, or any other; authorization
//! code flow with PKCE), signup, sessions, and the middleware that protects the API.

use anyhow::Context;
use axum::{
    Router,
    extract::{Query, Request, State},
    http::{Method, StatusCode},
    Json,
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

use crate::{
    config::{Config, OwnerConfig},
    error::AppError,
    state::AppState,
};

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
    owner: OwnerConfig,
    signups: bool,
    /// Where to send the browser after signing out, to end the provider's session too.
    logout_redirect: Option<Url>,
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
    pub async fn discover(config: &Config) -> anyhow::Result<Self> {
        let (cfg, public_url) = (&config.oidc, &config.public_url);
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
        // Auth0's /v2/logout takes the client and where to come back to (which
        // must be listed under "Allowed Logout URLs" in the Auth0 application).
        let logout_redirect = cfg.logout_url.clone().map(|mut u| {
            u.query_pairs_mut()
                .append_pair("client_id", &cfg.client_id)
                .append_pair("returnTo", public_url.as_str());
            u
        });
        Ok(Self {
            client,
            http,
            owner: config.owner.clone(),
            signups: config.signups,
            logout_redirect,
        })
    }

    fn is_owner(&self, sub: &str, email: Option<&str>, email_verified: Option<bool>) -> bool {
        is_owner(&self.owner, sub, email, email_verified)
    }
}

/// The owner is the login whose subject matches, or whose email matches *and*
/// the provider says it is verified.
fn is_owner(
    owner: &OwnerConfig,
    sub: &str,
    email: Option<&str>,
    email_verified: Option<bool>,
) -> bool {
    if owner.subject.as_deref() == Some(sub) {
        return true;
    }
    match (owner.email.as_deref(), email) {
        (Some(wanted), Some(email)) => {
            email_verified == Some(true) && wanted.eq_ignore_ascii_case(email)
        }
        _ => false,
    }
}

/// Who may log in: the owner, anyone already in the database, and (when
/// signups are open) anyone whose email the provider has verified.
#[derive(Debug, PartialEq)]
enum Admission {
    Welcome,
    VerifyEmail,
    Denied,
}

fn admission(
    owner: bool,
    known: bool,
    signups: bool,
    email: Option<&str>,
    email_verified: Option<bool>,
) -> Admission {
    if owner || known {
        Admission::Welcome
    } else if !signups {
        Admission::Denied
    } else if email.is_some() && email_verified == Some(true) {
        Admission::Welcome
    } else {
        Admission::VerifyEmail
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/login", get(login))
        .route("/auth/callback", get(callback))
        .route("/auth/logout", post(logout))
        .route("/auth/info", get(info))
}

#[derive(Deserialize)]
struct LoginParams {
    /// `/auth/login?signup=1` opens the provider on its signup form (Auth0's `screen_hint`).
    signup: Option<String>,
}

async fn login(
    State(state): State<AppState>,
    session: Session,
    Query(params): Query<LoginParams>,
) -> Result<Redirect, AppError> {
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let mut request = state
        .oidc
        .client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .add_scope(Scope::new("email".into()))
        .add_scope(Scope::new("profile".into()))
        .set_pkce_challenge(challenge);
    if state.oidc.signups && params.signup.is_some() {
        request = request.add_extra_param("screen_hint", "signup");
    }
    let (url, csrf, nonce) = request.url();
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
    let verified = claims.email_verified();
    let is_owner = oidc.is_owner(sub, email, verified);
    let known = state.store.user_by_sub(sub).await?.is_some();
    match admission(is_owner, known, oidc.signups, email, verified) {
        Admission::Welcome => {}
        Admission::VerifyEmail => {
            tracing::info!(sub, "signup waiting for a verified email");
            return Ok((
                StatusCode::FORBIDDEN,
                "Please verify your email address (check your inbox for the message from us), then sign in again.",
            )
                .into_response());
        }
        Admission::Denied => {
            // Logged so the owner can find the values to put in owner.subject / owner.email.
            tracing::warn!(sub, email, email_verified = ?verified, "login denied: user not allowed");
            return Ok((
                StatusCode::FORBIDDEN,
                "This account is not allowed to use this calendar.",
            )
                .into_response());
        }
    }
    if !known {
        tracing::info!(sub, "new account");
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

#[derive(Serialize)]
struct LoggedOut {
    /// Where to send the browser next to end the provider's session as well
    /// (Auth0 keeps you signed in otherwise); `null` when there is nowhere to go.
    redirect: Option<String>,
}

#[derive(Serialize)]
struct Info {
    /// Whether anyone can create an account (so the sign-in page offers it).
    signups: bool,
    terms_url: Option<String>,
    privacy_url: Option<String>,
}

/// What the sign-in page needs before anyone is logged in.
async fn info(State(state): State<AppState>) -> Json<Info> {
    Json(Info {
        signups: state.oidc.signups,
        terms_url: state.legal.terms_url.as_ref().map(|u| u.to_string()),
        privacy_url: state.legal.privacy_url.as_ref().map(|u| u.to_string()),
    })
}

async fn logout(State(state): State<AppState>, session: Session) -> Result<Json<LoggedOut>, AppError> {
    session.flush().await?;
    Ok(Json(LoggedOut {
        redirect: state.oidc.logout_redirect.as_ref().map(|u| u.to_string()),
    }))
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
    // Webhooks come from servers, not browsers; they carry a signature instead.
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS)
        || req.uri().path().starts_with("/webhooks/");
    if !safe && !req.headers().contains_key("x-requested-with") {
        return Err(AppError::Forbidden("missing X-Requested-With header"));
    }
    Ok(next.run(req).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(subject: Option<&str>, email: Option<&str>) -> OwnerConfig {
        OwnerConfig { subject: subject.map(Into::into), email: email.map(Into::into) }
    }

    #[test]
    fn owner_rules() {
        let by_sub = owner(Some("abc"), None);
        assert!(is_owner(&by_sub, "abc", None, None));
        assert!(!is_owner(&by_sub, "abd", Some("me@x.org"), Some(true)));

        let by_email = owner(None, Some("Me@X.org"));
        let check = |email, verified| is_owner(&by_email, "any", email, verified);
        assert!(check(Some("me@x.org"), Some(true)));
        assert!(!check(Some("me@x.org"), Some(false)), "unverified email must not match");
        assert!(!check(Some("me@x.org"), None));
        assert!(!check(None, Some(true)));

        assert!(!is_owner(&owner(None, None), "any", Some("me@x.org"), Some(true)));
    }

    #[test]
    fn admission_rules() {
        use Admission::*;
        let me = Some("me@x.org");
        // The owner and people already in the database always get in.
        assert_eq!(admission(true, false, false, None, None), Welcome);
        assert_eq!(admission(false, true, false, None, None), Welcome);
        // Closed signups turn everyone else away, verified or not.
        assert_eq!(admission(false, false, false, me, Some(true)), Denied);
        // Open signups need a verified email.
        assert_eq!(admission(false, false, true, me, Some(true)), Welcome);
        assert_eq!(admission(false, false, true, me, Some(false)), VerifyEmail);
        assert_eq!(admission(false, false, true, me, None), VerifyEmail);
        assert_eq!(admission(false, false, true, None, Some(true)), VerifyEmail);
    }
}
