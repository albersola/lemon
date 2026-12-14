mod api;
mod chat;
mod config;
mod db;
mod session;
mod shell;
mod state;
mod workspace;

use std::time::Duration;

use axum::serve::ListenerExt;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("installing SIGTERM handler");
    tokio::select! {
        _ = ctrl_c => tracing::info!("received Ctrl+C, shutting down"),
        _ = term.recv() => tracing::info!("received SIGTERM, shutting down"),
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if matches!(args.get(1).map(String::as_str), Some("--version" | "-V")) {
        println!("lemon {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    tokio::runtime::Runtime::new()?.block_on(serve())
}

async fn serve() -> anyhow::Result<()> {
    let dotenv = dotenvy::dotenv();

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("lemon=info")))
        .init();

    match dotenv {
        Ok(path) => tracing::info!(path = %path.display(), "loaded .env"),
        Err(e) if e.not_found() => {}
        Err(e) => tracing::warn!("ignoring .env: {e}"),
    }

    let config = config::Config::from_env();
    let db = db::Db::open(&config.db)?;
    let rows = db.load_sessions().await?;
    tracing::info!(path = %config.db.display(), sessions = rows.len(), "database opened");
    let listener = tokio::net::TcpListener::bind((config.host.as_str(), config.port)).await?;
    let addr = listener.local_addr()?;
    tracing::info!(
        roots = ?config.roots,
        worktrees = %config.worktrees.display(),
        "lemon listening on http://{addr}"
    );
    if config.token.is_none() {
        if addr.ip().is_loopback() {
            tracing::warn!("LEMON_TOKEN is not set: no auth, anyone with access to this machine can run commands");
        } else {
            tracing::warn!(
                "LEMON_TOKEN is not set and bound to a non-loopback address: anyone who can reach {addr} can run commands"
            );
        }
    }

    let state = state::AppState::new(config, db);
    state.restore(rows);
    tokio::spawn(state.clone().ticker());

    let stopping = CancellationToken::new();
    let listener = listener.tap_io(|stream| {
        if let Err(error) = stream.set_nodelay(true) {
            tracing::debug!(%error, "could not enable TCP_NODELAY");
        }
    });
    let mut server = tokio::spawn(
        axum::serve(listener, api::router(state.clone()))
            .with_graceful_shutdown(stopping.clone().cancelled_owned())
            .into_future(),
    );

    tokio::select! {
        _ = shutdown_signal() => {}
        res = &mut server => {
            res??;
            return Ok(());
        }
    }

    stopping.cancel();
    state.shutdown_sessions().await;
    if let Err(e) = state.db.flush().await {
        tracing::error!("flushing the database: {e:#}");
    }
    state.shutdown.cancel();
    if tokio::time::timeout(Duration::from_secs(2), server).await.is_err() {
        tracing::warn!("connections still open after shutdown, exiting anyway");
    }
    tracing::info!("bye");
    Ok(())
}
