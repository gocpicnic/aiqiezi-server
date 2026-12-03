/*
  crates/aiqiezi-server/src/db/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::collections::BTreeSet;
use std::str::FromStr;
use std::time::Duration;

use anyhow::Context;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use tracing::warn;

pub mod assets;
pub mod clients;
pub mod vfs;

pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

const MAX_CONNECTIONS: u32 = 10;
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);
const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);

/// The PostgreSQL connection pool used by the daemon and one-shot commands.
#[derive(Clone)]
pub struct Database {
    pool: PgPool,
}

/// Result of a reachability check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Ok,
    Unavailable,
}

impl Health {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Comparison between embedded migrations and the applied set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationStatus {
    pub applied: usize,
    pub pending: usize,
    pub applied_versions: Vec<i64>,
    pub pending_versions: Vec<i64>,
}

impl MigrationStatus {
    pub fn is_current(&self) -> bool {
        self.pending == 0
    }

    pub fn as_str(&self) -> &'static str {
        if self.is_current() {
            "current"
        } else {
            "pending"
        }
    }
}

/// Combined database and migration state for status and health commands.
#[derive(Debug, Clone)]
pub struct DatabaseStatus {
    pub health: Health,
    pub migrations: Option<MigrationStatus>,
}

impl Database {
    pub async fn connect(database_url: &str) -> anyhow::Result<Self> {
        let options = PgConnectOptions::from_str(database_url)
            .context("parse AIQIEZI_DATABASE_URL")?
            .application_name("aiqiezi-server");
        let pool = PgPoolOptions::new()
            .max_connections(MAX_CONNECTIONS)
            .acquire_timeout(ACQUIRE_TIMEOUT)
            .connect_with(options)
            .await
            .context("connect to PostgreSQL")?;

        Ok(Self { pool })
    }

    #[cfg(test)]
    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn ping(&self) -> anyhow::Result<()> {
        sqlx::query("select 1")
            .execute(&self.pool)
            .await
            .context("ping PostgreSQL")?;
        Ok(())
    }

    /// Apply every pending migration.
    pub async fn migrate(&self) -> anyhow::Result<MigrationStatus> {
        MIGRATOR
            .run(&self.pool)
            .await
            .context("apply database migrations")?;
        self.migration_status().await
    }

    /// Compare the embedded migration set with `_sqlx_migrations`.
    pub async fn migration_status(&self) -> anyhow::Result<MigrationStatus> {
        let embedded = MIGRATOR
            .iter()
            .map(|migration| migration.version)
            .collect::<Vec<_>>();
        let applied = applied_versions(&self.pool).await?;
        Ok(compare_migrations(embedded, applied))
    }

    /// Refuse to start when the database schema is behind the binary.
    pub async fn ensure_current(&self) -> anyhow::Result<MigrationStatus> {
        let status = self.migration_status().await?;
        if !status.is_current() {
            anyhow::bail!(
                "database has {} pending migration(s); run `aiqiezi-server migrate` before starting",
                status.pending
            );
        }
        Ok(status)
    }

    /// Short-timeout check used by status and health commands.
    pub async fn check(&self) -> DatabaseStatus {
        match tokio::time::timeout(HEALTH_TIMEOUT, self.ping()).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                warn!("database health check failed: {error:#}");
                return DatabaseStatus {
                    health: Health::Unavailable,
                    migrations: None,
                };
            }
            Err(_) => {
                warn!("database health check timed out");
                return DatabaseStatus {
                    health: Health::Unavailable,
                    migrations: None,
                };
            }
        }

        let migrations = match tokio::time::timeout(HEALTH_TIMEOUT, self.migration_status()).await {
            Ok(Ok(status)) => Some(status),
            Ok(Err(error)) => {
                warn!("database migration check failed: {error:#}");
                None
            }
            Err(_) => {
                warn!("database migration check timed out");
                None
            }
        };

        DatabaseStatus {
            health: Health::Ok,
            migrations,
        }
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}

async fn applied_versions(pool: &PgPool) -> anyhow::Result<Vec<i64>> {
    let table_exists: bool = sqlx::query_scalar(
        "select exists (
            select 1
            from information_schema.tables
            where table_schema = current_schema()
              and table_name = '_sqlx_migrations'
        )",
    )
    .fetch_one(pool)
    .await
    .context("check for the sqlx migration table")?;

    if !table_exists {
        return Ok(Vec::new());
    }

    sqlx::query_scalar("select version from _sqlx_migrations order by version")
        .fetch_all(pool)
        .await
        .context("read applied database migrations")
}

fn compare_migrations(embedded: Vec<i64>, applied: Vec<i64>) -> MigrationStatus {
    let embedded_set: BTreeSet<i64> = embedded.into_iter().collect();
    let applied_set: BTreeSet<i64> = applied.iter().copied().collect();
    let pending_versions = embedded_set.difference(&applied_set).copied().collect();
    let applied_versions = applied
        .into_iter()
        .filter(|version| embedded_set.contains(version))
        .collect::<Vec<_>>();

    MigrationStatus {
        applied: applied_versions.len(),
        pending: embedded_set.difference(&applied_set).count(),
        applied_versions,
        pending_versions,
    }
}

#[cfg(test)]
mod tests {
    use super::{compare_migrations, Health};

    #[test]
    fn migration_comparison_reports_pending_versions() {
        let status = compare_migrations(vec![1, 2, 3], vec![1]);

        assert_eq!(status.applied, 1);
        assert_eq!(status.pending, 2);
        assert_eq!(status.applied_versions, vec![1]);
        assert_eq!(status.pending_versions, vec![2, 3]);
        assert!(!status.is_current());
        assert_eq!(status.as_str(), "pending");
    }

    #[test]
    fn migration_comparison_is_current_when_all_are_applied() {
        let status = compare_migrations(vec![1, 2], vec![2, 1]);

        assert_eq!(status.applied, 2);
        assert_eq!(status.pending, 0);
        assert!(status.is_current());
        assert_eq!(status.as_str(), "current");
    }

    #[test]
    fn health_status_strings_are_stable() {
        assert_eq!(Health::Ok.as_str(), "ok");
        assert_eq!(Health::Unavailable.as_str(), "unavailable");
    }
}
