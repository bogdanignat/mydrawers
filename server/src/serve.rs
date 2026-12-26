use std::{io, sync::Arc, time::Duration};

use tokio::{
    net::TcpListener,
    select,
    signal::unix::{SignalKind, signal},
    sync::oneshot,
    time::sleep,
};

use crate::{AppState, app, config::Config};

/// How long open requests may take to finish after a stop signal.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(1);

pub async fn run(config: Config) -> io::Result<()> {
    // Before anything else: as PID 1, a signal without a handler is ignored by the kernel.
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let (stop, stopping) = oneshot::channel();

    let listener = TcpListener::bind(config.bind).await?;
    tracing::info!("listening on {}", listener.local_addr()?);

    let state = AppState {
        config: Arc::new(config),
    };
    let server = axum::serve(listener, app(state)).with_graceful_shutdown(async move {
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

    select! {
        result = server => result,
        () = drain_deadline => {
            tracing::warn!("closing connections that are still open");
            Ok(())
        }
    }
}
