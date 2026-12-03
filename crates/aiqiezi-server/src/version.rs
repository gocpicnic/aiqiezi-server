/*
  crates/aiqiezi-server/src/version.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

/// Manual semantic version from `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The UTC build timestamp supplied by the build tooling.
pub const BUILD_DATE: &str = env!("AIQIEZI_BUILD_DATE");

/// Human-readable version including the unique build timestamp.
pub const DISPLAY_VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (build ",
    env!("AIQIEZI_BUILD_DATE"),
    ")"
);
