use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{
    net::TcpListener,
    select,
    signal::unix::{SignalKind, signal},
    sync::watch,
    time::sleep,
};

use crate::{
    AppState, app,
    auth::bootstrap,
    config::Config,
    db,
    drawers::files,
    events::worker,
    oauth::fetch,
    outbound::{download, webhook},
    repo::oauth_states,
    storage::Storage,
    tasks::inbox,
};

/// How long open requests and webhooks may take to finish after a stop signal.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(1);

pub async fn run(config: Config) -> anyhow::Result<()> {
    // Before anything else: as PID 1, a signal without a handler is ignored by the kernel.
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let (stop, mut stopping) = watch::channel(false);

    let storage = config.s3.clone().map(Storage::s3).transpose()?;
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
        post_webhook: webhook::to_internet(),
        download_file: download::from_internet(),
        upload_slots: files::slots_for_apps(),
        browser_slots: files::slots_for_browsers(),
        storage,
    };
    let modules = state.config.modules.clone();
    let has_events = inbox::is_used_by(&modules);
    let post = state.post_webhook.clone();
    let events = worker::run(db.clone(), post, modules, stopping.clone());
    let mut events = has_events.then(|| tokio::spawn(events));
    // Not before listening, because the storage may be slow to answer.
    let sweep = {
        let (db, storage) = (db.clone(), state.storage.clone());
        tokio::spawn(async move { files::sweep_all(&db, storage.as_ref()).await })
    };
    let service = app(state).into_make_service_with_connect_info::<SocketAddr>();
    let server = axum::serve(listener, service).with_graceful_shutdown(async move {
        select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        tracing::info!("stopping");
        let _ = stop.send(true);
    });
    // A stalled client must not hold the process until the container runtime kills it.
    let drain_deadline = async {
        let _ = stopping.changed().await;
        sleep(DRAIN_TIMEOUT).await;
    };

    let everything = async {
        let result = server.await;
        if let Some(events) = &mut events {
            let _ = events.await;
        }
        result
    };

    let result = select! {
        result = everything => result,
        () = drain_deadline => {
            tracing::warn!("closing connections that are still open");
            Ok(())
        }
    };
    // What is not finished continues after the next start.
    if let Some(events) = events.filter(|events| !events.is_finished()) {
        events.abort();
        let _ = events.await;
    }
    sweep.abort();
    let _ = sweep.await;
    db::close(&db, litestream).await;
    Ok(result?)
}
