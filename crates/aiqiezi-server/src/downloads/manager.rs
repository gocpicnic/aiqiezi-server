/*
  crates/aiqiezi-server/src/downloads/manager.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use iroh::Endpoint;
use iroh_blobs::api::downloader::Downloader;
use tokio::sync::{mpsc, Notify};
use tokio::task::JoinSet;
use tracing::{info, warn};
use uuid::Uuid;

use super::{completion, queue, worker};
use crate::auth::AuthState;
use crate::db::Database;
use crate::media::MediaStore;
use crate::shutdown::Shutdown;

const POLL_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub(super) struct DownloadContext {
    pub(super) db: Database,
    pub(super) media: MediaStore,
    pub(super) downloader: Downloader,
    pub(super) auth: AuthState,
    pub(super) completion_tx: mpsc::Sender<Uuid>,
}

/// Poll PostgreSQL for queued assets and download them from whitelisted clients.
pub(crate) async fn run(
    db: Database,
    media: MediaStore,
    endpoint: Endpoint,
    auth: AuthState,
    notify: Arc<Notify>,
    concurrency: usize,
    shutdown: Shutdown,
) {
    let concurrency = concurrency.max(1);
    info!(concurrency, "asset download manager starting");

    match db.reset_downloading_assets().await {
        Ok(0) => {}
        Ok(count) => info!(count, "reset interrupted asset downloads to pending"),
        Err(error) => warn!("reset interrupted asset downloads failed: {error:#}"),
    }

    let (completion_tx, completion_task) = completion::spawn(db.clone(), shutdown.clone());
    let context = DownloadContext {
        db: db.clone(),
        media: media.clone(),
        downloader: media.downloader(&endpoint),
        auth,
        completion_tx,
    };

    let mut queue = VecDeque::new();
    let mut tasks = JoinSet::new();
    loop {
        queue::fill_queue(&db, &mut queue, concurrency).await;
        worker::spawn_downloads(&context, &mut tasks, &mut queue, concurrency);

        let notified = notify.notified();
        tokio::select! {
            _ = shutdown.wait() => break,
            Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                if let Err(error) = result {
                    warn!("asset download task failed: {error}");
                }
            }
            _ = notified => {}
            _ = tokio::time::sleep(POLL_INTERVAL) => {}
        }
    }

    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    drop(context);
    if let Err(error) = completion_task.await {
        warn!("asset completion writer task failed: {error}");
    }
    info!(buffered = queue.len(), "asset download manager stopped");
}
