use anyhow::Context;
use calendar::{config::Config, state::AppState};
use tokio::net::TcpListener;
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

    // Not fatal: Radicale may come up after us. Discovery is retried on first use.
    if let Err(e) = state.caldav.calendar_home().await {
        tracing::warn!(error = %e, "could not reach Radicale yet");
    }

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
