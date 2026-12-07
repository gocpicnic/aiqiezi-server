/*
  crates/aiqiezi-server/src/downloads/completion.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::time::Duration;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::{info, warn};
use uuid::Uuid;

use crate::db::Database;
use crate::shutdown::Shutdown;

const COMPLETION_BATCH_SIZE: usize = 128;
const COMPLETION_CHANNEL_CAPACITY: usize = 1024;
const COMPLETION_FLUSH_INTERVAL: Duration = Duration::from_secs(5);

pub(super) fn spawn(db: Database, shutdown: Shutdown) -> (mpsc::Sender<Uuid>, JoinHandle<()>) {
    let (tx, rx) = mpsc::channel(COMPLETION_CHANNEL_CAPACITY);
    let handle = tokio::spawn(completion_writer(db, rx, shutdown));
    (tx, handle)
}

async fn completion_writer(db: Database, mut rx: mpsc::Receiver<Uuid>, shutdown: Shutdown) {
    let mut pending = Vec::with_capacity(COMPLETION_BATCH_SIZE);
    let mut ticker = tokio::time::interval(COMPLETION_FLUSH_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = shutdown.wait() => {
                flush_completions(&db, &mut pending).await;
                break;
            }
            received = rx.recv() => {
                match received {
                    Some(id) => {
                        pending.push(id);
                        if pending.len() >= COMPLETION_BATCH_SIZE {
                            flush_completions(&db, &mut pending).await;
                        }
                    }
                    None => {
                        flush_completions(&db, &mut pending).await;
                        break;
                    }
                }
            }
            _ = ticker.tick() => {
                if !pending.is_empty() {
                    flush_completions(&db, &mut pending).await;
                }
            }
        }
    }
}

async fn flush_completions(db: &Database, pending: &mut Vec<Uuid>) {
    if pending.is_empty() {
        return;
    }
    let count = pending.len();
    for attempt in 1..=3 {
        match db.mark_assets_complete(pending).await {
            Ok(updated) if updated as usize == count => {
                info!(count, "asset completion batch recorded");
                pending.clear();
                return;
            }
            Ok(updated) => {
                warn!(count, updated, "asset completion batch partially recorded");
                pending.clear();
                return;
            }
            Err(error) if attempt < 3 => {
                warn!(
                    attempt,
                    count, "record asset completion batch failed: {error:#}; retrying"
                );
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(error) => {
                warn!(
                    count,
                    "record asset completion batch failed: {error:#}; assets remain claimed"
                );
                pending.clear();
                return;
            }
        }
    }
}
