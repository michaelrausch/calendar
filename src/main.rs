use anyhow::Context;
use calendar::{config::Config, state::AppState};
use tokio::net::TcpListener;
use tower_sessions::session_store::ExpiredDeletion;
use tower_sessions_sqlx_store::SqliteStore;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("calendar=info")),
        )
        .init();

    let config = Config::load()?;
    let state = AppState::new(&config).await?;

    // Not fatal: the calendar server may come up after us. Discovery is retried on first use.
    match state.owner_state().await {
        Ok(owner) => {
            if let Err(e) = owner.caldav.calendar_home().await {
                tracing::warn!(error = %e, "could not reach the owner's calendar server yet");
            }
        }
        Err(e) => tracing::info!(reason = %e, "no owner calendar account yet"),
    }

    // Expired login sessions are deleted hourly.
    tokio::spawn(
        SqliteStore::new(state.store.pool().clone())
            .continuously_delete_expired(std::time::Duration::from_secs(3600)),
    );

    if let Some(signal) = config.signal {
        tokio::spawn(calendar::signal::run(state.clone(), signal));
    }

    let listener = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("binding {}", config.listen))?;
    tracing::info!(listen = %config.listen, public_url = %config.public_url, "listening");
    axum::serve(listener, calendar::app(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("install Ctrl-C handler")
    };
    #[cfg(unix)]
    let term = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}
