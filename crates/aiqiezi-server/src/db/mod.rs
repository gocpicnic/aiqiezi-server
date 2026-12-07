/*
  crates/aiqiezi-server/src/db/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

pub mod assets;
pub mod auth;
pub mod clients;
mod database;
pub mod vfs;

#[allow(unused_imports)]
pub use database::{Database, DatabaseStatus, Health, MigrationStatus, MIGRATOR};
