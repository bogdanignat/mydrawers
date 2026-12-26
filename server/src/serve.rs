use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{
    net::TcpListener,
    select,
    signal::unix::{SignalKind, signal},
    sync::oneshot,
    time::sleep,
};

use crate::{AppState, app, auth::bootstrap, config::Config, db, oauth::fetch, repo::oauth_states};

/// How long open requests may take to finish after a stop signal.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(1);

pub async fn run(config: Config) -> anyhow::Result<()> {
    // Before anything else: as PID 1, a signal without a handler is ignored by the kernel.
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let (stop, stopping) = oneshot::channel();

    let db = db::open(&config.database_path).await?;
    bootstrap::run(&db, &config).await?;
    // Expired sign-ins still hold secrets in clear, and no later one may come to clean them up.
    oauth_states::delete_expired(&db).await?;

    let listener = TcpListener::bind(config.bind).await?;
    tracing::info!("listening on {}", listener.local_addr()?);

    let litestream = config.litestream;
    let state = AppState {
        config: Arc::new(config),
        db: db.clone(),
        fetch_document: fetch::from_internet(),
    };
    let service = app(state).into_make_service_with_connect_info::<SocketAddr>();
    let server = axum::serve(listener, service).with_graceful_shutdown(async move {
        select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        tracing::info!("stopping");
        let _ = stop.send(());
    });
    // A stalled client must not hold the process until the container runtime kills it.
    let drain_deadline = async {
        let _ = stopping.await;
        sleep(DRAIN_TIMEOUT).await;
    };

    let result = select! {
        result = server => result,
        () = drain_deadline => {
            tracing::warn!("closing connections that are still open");
            Ok(())
        }
    };
    db::close(&db, litestream).await;
    Ok(result?)
}
