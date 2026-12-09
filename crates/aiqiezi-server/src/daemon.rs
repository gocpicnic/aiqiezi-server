/*
  crates/aiqiezi-server/src/daemon.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use tracing::{info, warn};

use crate::config::Config;
use crate::db::Database;
use crate::endpoint;
use crate::local_control::{LocalServer, LocalState};
use crate::lock::InstanceLock;
use crate::media::MediaStore;
use crate::shutdown::Shutdown;

/// Run the single daemon process with the iroh and local control listeners.
pub async fn run(config: &Config) -> anyhow::Result<()> {
    let configured_lock_path = config.server_lock_path();
    let lock = InstanceLock::acquire(&config.runtime_dir)?;
    debug_assert_eq!(lock.path(), configured_lock_path);
    info!(
        lock = %configured_lock_path.display(),
        "instance lock acquired"
    );

    let db = Database::connect(&config.database_url).await?;
    info!("database connected");
    if let Err(error) = prepare_database(config, &db).await {
        db.close().await;
        return Err(error);
    }

    let media = match MediaStore::load_with_shard_depth(&config.media_dir, config.media_shard_depth)
        .await
    {
        Ok(media) => media,
        Err(error) => {
            db.close().await;
            return Err(error);
        }
    };
    info!(
        media_dir = %config.media_dir.display(),
        shard_depth = config.media_shard_depth,
        "media store loaded"
    );

    let shutdown = Shutdown::new();
    let running_endpoint = match endpoint::start(config, db.clone(), media.clone()).await {
        Ok(endpoint) => endpoint,
        Err(error) => {
            media.shutdown().await;
            db.close().await;
            return Err(error);
        }
    };
    let local_control = match LocalServer::bind(
        config.local_socket_path(),
        LocalState::new(
            running_endpoint.id(),
            shutdown.clone(),
            running_endpoint.auth(),
            Some(db.clone()),
            Some(media.clone()),
        ),
    ) {
        Ok(local_control) => local_control,
        Err(error) => {
            running_endpoint.shutdown().await?;
            db.close().await;
            return Err(error);
        }
    };

    info!(
        socket = %config.local_socket_path().display(),
        "local control socket listening"
    );
    info!(
        data_dir = %config.data_dir.display(),
        "aiqiezi-server is running"
    );

    let downloads_task = tokio::spawn(crate::downloads::run(
        db.clone(),
        media.clone(),
        running_endpoint.endpoint(),
        running_endpoint.auth(),
        running_endpoint.download_notify(),
        config.download_concurrency,
        shutdown.clone(),
    ));

    let mut local_task = tokio::spawn(local_control.serve());
    let mut signal_task = tokio::spawn(wait_for_signal(shutdown.clone()));
    let mut local_finished = false;

    tokio::select! {
        result = &mut local_task => {
            log_local_result(result);
            local_finished = true;
        }
        _ = &mut signal_task => {}
    }

    shutdown.trigger();
    signal_task.abort();

    if let Err(error) = downloads_task.await {
        warn!("asset download manager task failed: {error}");
    }

    if !local_finished {
        if let Err(error) = local_task.await {
            warn!("local control task failed during shutdown: {error}");
        }
    }

    running_endpoint.shutdown().await?;
    db.close().await;
    info!("shutdown complete");
    drop(lock);
    Ok(())
}

async fn prepare_database(config: &Config, db: &Database) -> anyhow::Result<()> {
    if config.auto_migrate {
        warn!("AIQIEZI_AUTO_MIGRATE is enabled; applying migrations at startup");
        let status = db.migrate().await?;
        info!(
            applied = status.applied,
            pending = status.pending,
            "database migrations applied at startup"
        );
        return Ok(());
    }

    let status = db.ensure_current().await?;
    info!(applied = status.applied, "database migrations are current");
    Ok(())
}

fn log_local_result(result: Result<anyhow::Result<()>, tokio::task::JoinError>) {
    match result {
        Ok(Ok(())) => info!("local control socket stopped"),
        Ok(Err(error)) => warn!("local control socket failed: {error}"),
        Err(error) => warn!("local control task failed: {error}"),
    }
}

async fn wait_for_signal(shutdown: Shutdown) {
    #[cfg(unix)]
    let signal = {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("install SIGTERM handler");

        tokio::select! {
            _ = tokio::signal::ctrl_c() => "Ctrl+C",
            _ = terminate.recv() => "SIGTERM",
        }
    };

    #[cfg(not(unix))]
    let signal = {
        tokio::signal::ctrl_c().await.ok();
        "Ctrl+C"
    };

    info!("received {signal}, shutting down");
    shutdown.trigger();
}
