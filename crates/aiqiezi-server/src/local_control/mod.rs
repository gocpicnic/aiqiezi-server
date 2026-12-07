/*
  crates/aiqiezi-server/src/local_control/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

pub mod client;
mod commands;
mod server;
#[cfg(test)]
pub(crate) mod test_support;

pub(crate) use server::{LocalServer, LocalState};
