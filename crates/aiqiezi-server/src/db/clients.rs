/*
  crates/aiqiezi-server/src/db/clients.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

// Phase 3 uses this repository for PostgreSQL-backed whitelist administration.
#![allow(dead_code)]

use anyhow::Context;
use sqlx::types::chrono::{DateTime, Utc};

use super::Database;

/// One row from the `clients` table.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ClientRecord {
    pub endpoint_id: Vec<u8>,
    pub label: Option<String>,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: Option<DateTime<Utc>>,
}

impl Database {
    pub async fn list_clients(&self) -> anyhow::Result<Vec<ClientRecord>> {
        sqlx::query_as::<_, ClientRecord>(
            "select endpoint_id, label, enabled, created_at, last_seen_at
             from clients
             order by created_at, endpoint_id",
        )
        .fetch_all(&self.pool)
        .await
        .context("list clients")
    }

    pub async fn get_client(&self, endpoint_id: &[u8]) -> anyhow::Result<Option<ClientRecord>> {
        sqlx::query_as::<_, ClientRecord>(
            "select endpoint_id, label, enabled, created_at, last_seen_at
             from clients
             where endpoint_id = $1",
        )
        .bind(endpoint_id)
        .fetch_optional(&self.pool)
        .await
        .context("get client")
    }

    /// Insert a client or update its label and re-enable it.
    pub async fn upsert_client(
        &self,
        endpoint_id: &[u8],
        label: Option<&str>,
    ) -> anyhow::Result<ClientRecord> {
        sqlx::query_as::<_, ClientRecord>(
            "insert into clients (endpoint_id, label)
             values ($1, $2)
             on conflict (endpoint_id) do update
             set label = coalesce(excluded.label, clients.label),
                 enabled = true
             returning endpoint_id, label, enabled, created_at, last_seen_at",
        )
        .bind(endpoint_id)
        .bind(label)
        .fetch_one(&self.pool)
        .await
        .context("upsert client")
    }

    /// Return `true` when the client existed.
    pub async fn set_client_enabled(
        &self,
        endpoint_id: &[u8],
        enabled: bool,
    ) -> anyhow::Result<bool> {
        let result = sqlx::query("update clients set enabled = $2 where endpoint_id = $1")
            .bind(endpoint_id)
            .bind(enabled)
            .execute(&self.pool)
            .await
            .context("update client enabled state")?;
        Ok(result.rows_affected() > 0)
    }

    /// Return `true` when the client existed.
    pub async fn remove_client(&self, endpoint_id: &[u8]) -> anyhow::Result<bool> {
        let result = sqlx::query("delete from clients where endpoint_id = $1")
            .bind(endpoint_id)
            .execute(&self.pool)
            .await
            .context("remove client")?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn touch_client_last_seen(&self, endpoint_id: &[u8]) -> anyhow::Result<bool> {
        let result = sqlx::query("update clients set last_seen_at = now() where endpoint_id = $1")
            .bind(endpoint_id)
            .execute(&self.pool)
            .await
            .context("update client last seen time")?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn enabled_client_count(&self) -> anyhow::Result<i64> {
        sqlx::query_scalar("select count(*) from clients where enabled")
            .fetch_one(&self.pool)
            .await
            .context("count enabled clients")
    }
}

#[cfg(test)]
mod tests {
    use crate::db::Database;
    use sqlx::PgPool;

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn clients_round_trip(pool: PgPool) {
        let db = Database::from_pool(pool);
        assert_eq!(db.enabled_client_count().await.unwrap(), 0);

        let endpoint_id = [7_u8; 32];
        let client = db
            .upsert_client(&endpoint_id, Some("laptop"))
            .await
            .unwrap();
        assert_eq!(client.endpoint_id, endpoint_id);
        assert_eq!(client.label.as_deref(), Some("laptop"));
        assert!(client.enabled);
        assert_eq!(db.enabled_client_count().await.unwrap(), 1);

        let fetched = db.get_client(&endpoint_id).await.unwrap().unwrap();
        assert_eq!(fetched, client);

        assert!(db.set_client_enabled(&endpoint_id, false).await.unwrap());
        assert!(!db.get_client(&endpoint_id).await.unwrap().unwrap().enabled);
        assert_eq!(db.enabled_client_count().await.unwrap(), 0);

        assert!(db.set_client_enabled(&endpoint_id, true).await.unwrap());
        assert_eq!(db.enabled_client_count().await.unwrap(), 1);

        assert!(db.touch_client_last_seen(&endpoint_id).await.unwrap());
        assert!(db
            .get_client(&endpoint_id)
            .await
            .unwrap()
            .unwrap()
            .last_seen_at
            .is_some());

        assert!(db.remove_client(&endpoint_id).await.unwrap());
        assert!(db.get_client(&endpoint_id).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn upsert_is_idempotent_and_reenables(pool: PgPool) {
        let db = Database::from_pool(pool);
        let endpoint_id = [9_u8; 32];

        db.upsert_client(&endpoint_id, Some("phone")).await.unwrap();
        db.set_client_enabled(&endpoint_id, false).await.unwrap();
        let client = db.upsert_client(&endpoint_id, None).await.unwrap();

        assert!(client.enabled);
        assert_eq!(client.label.as_deref(), Some("phone"));
        assert_eq!(db.list_clients().await.unwrap().len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn endpoint_id_length_is_enforced(pool: PgPool) {
        let db = Database::from_pool(pool);
        assert!(db.upsert_client(&[1_u8; 31], None).await.is_err());
        assert!(db.upsert_client(&[1_u8; 32], None).await.is_ok());
    }
}
