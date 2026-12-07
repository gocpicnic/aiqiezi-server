/*
  crates/aiqiezi-server/src/downloads/queue.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::collections::VecDeque;

use tracing::{info, warn};

use crate::db::assets::AssetRecord;
use crate::db::Database;

const CLAIM_BATCH_SIZE: usize = 1024;

pub(super) async fn fill_queue(
    db: &Database,
    queue: &mut VecDeque<AssetRecord>,
    concurrency: usize,
) {
    if queue.len() >= concurrency {
        return;
    }
    match db.claim_download_candidates(CLAIM_BATCH_SIZE as i64).await {
        Ok(candidates) if !candidates.is_empty() => {
            info!(
                claimed = candidates.len(),
                buffered = queue.len() + candidates.len(),
                "claimed asset downloads"
            );
            queue.extend(candidates);
        }
        Ok(_) => {}
        Err(error) => warn!("claim asset downloads failed: {error:#}"),
    }
}
