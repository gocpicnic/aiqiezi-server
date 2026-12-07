/*
  crates/aiqiezi-server/src/downloads/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

mod completion;
mod manager;
mod queue;
mod worker;

pub(crate) use manager::run;
