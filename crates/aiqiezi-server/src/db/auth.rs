/*
  crates/aiqiezi-server/src/db/auth.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use super::Database;
use anyhow::Context;

/// The singleton server authentication state.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ServerAuthRecord {
    pub password_hash: String,
    pub must_change_password: bool,
    pub revision: i64,
}

impl Database {
    pub async fn load_server_auth(&self) -> anyhow::Result<Option<ServerAuthRecord>> {
        sqlx::query_as::<_, ServerAuthRecord>(
            "select password_hash, must_change_password, revision
             from server_auth
             where singleton",
        )
        .fetch_optional(&self.pool)
        .await
        .context("load server auth state")
    }

    #[cfg(test)]
    pub async fn server_auth_exists(&self) -> anyhow::Result<bool> {
        Ok(self.load_server_auth().await?.is_some())
    }

    pub async fn initialize_server_auth(
        &self,
        password_hash: &str,
        must_change_password: bool,
    ) -> anyhow::Result<ServerAuthRecord> {
        let inserted = sqlx::query_as::<_, ServerAuthRecord>(
            "insert into server_auth (singleton, password_hash, must_change_password)
             values (true, $1, $2)
             on conflict (singleton) do nothing
             returning password_hash, must_change_password, revision",
        )
        .bind(password_hash)
        .bind(must_change_password)
        .fetch_optional(&self.pool)
        .await
        .context("initialize server auth state")?;
        if let Some(record) = inserted {
            return Ok(record);
        }

        self.load_server_auth()
            .await?
            .context("server auth state disappeared during initialization")
    }

    /// Import a legacy `auth.json` only when no PostgreSQL auth row exists.
    pub async fn import_legacy_server_auth(
        &self,
        password_hash: &str,
        must_change_password: bool,
        clients: &[[u8; 32]],
    ) -> anyhow::Result<bool> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .context("begin legacy auth import")?;
        let inserted = sqlx::query_scalar::<_, bool>(
            "insert into server_auth (singleton, password_hash, must_change_password)
             values (true, $1, $2)
             on conflict (singleton) do nothing
             returning true",
        )
        .bind(password_hash)
        .bind(must_change_password)
        .fetch_optional(&mut *transaction)
        .await
        .context("insert imported server auth state")?;

        if inserted.is_none() {
            transaction
                .rollback()
                .await
                .context("rollback redundant legacy auth import")?;
            return Ok(false);
        }

        for endpoint_id in clients {
            sqlx::query(
                "insert into clients (endpoint_id)
                 values ($1)
                 on conflict (endpoint_id) do nothing",
            )
            .bind(endpoint_id.as_slice())
            .execute(&mut *transaction)
            .await
            .context("import legacy client")?;
        }

        transaction
            .commit()
            .await
            .context("commit legacy auth import")?;
        Ok(true)
    }

    pub async fn enabled_client_endpoint_ids(&self) -> anyhow::Result<Vec<[u8; 32]>> {
        let rows = sqlx::query_scalar::<_, Vec<u8>>(
            "select endpoint_id from clients where enabled order by endpoint_id",
        )
        .fetch_all(&self.pool)
        .await
        .context("load enabled clients")?;

        rows.into_iter()
            .map(|row| {
                row.as_slice()
                    .try_into()
                    .context("enabled client has an invalid EndpointId length")
            })
            .collect()
    }

    /// Change the password, clear every client, and enroll the caller.
    pub async fn change_server_password(
        &self,
        password_hash: &str,
        caller: &[u8],
    ) -> anyhow::Result<i64> {
        let mut transaction = self.pool.begin().await.context("begin password change")?;
        let revision = sqlx::query_scalar::<_, i64>(
            "update server_auth
             set password_hash = $1,
                 must_change_password = false,
                 revision = revision + 1,
                 updated_at = now()
             where singleton
             returning revision",
        )
        .bind(password_hash)
        .fetch_one(&mut *transaction)
        .await
        .context("update server password")?;

        sqlx::query("delete from clients")
            .execute(&mut *transaction)
            .await
            .context("clear clients for password change")?;
        sqlx::query("insert into clients (endpoint_id) values ($1)")
            .bind(caller)
            .execute(&mut *transaction)
            .await
            .context("enroll password-changing client")?;

        transaction
            .commit()
            .await
            .context("commit password change")?;
        Ok(revision)
    }

    /// Reset the password without a caller; optionally keep existing clients.
    pub async fn reset_server_password(
        &self,
        password_hash: &str,
        keep_clients: bool,
    ) -> anyhow::Result<i64> {
        let mut transaction = self.pool.begin().await.context("begin password reset")?;
        let revision = sqlx::query_scalar::<_, i64>(
            "update server_auth
             set password_hash = $1,
                 must_change_password = false,
                 revision = revision + 1,
                 updated_at = now()
             where singleton
             returning revision",
        )
        .bind(password_hash)
        .fetch_one(&mut *transaction)
        .await
        .context("update server password")?;

        if !keep_clients {
            sqlx::query("delete from clients")
                .execute(&mut *transaction)
                .await
                .context("clear clients for password reset")?;
        }

        transaction
            .commit()
            .await
            .context("commit password reset")?;
        Ok(revision)
    }

    /// Enroll a client only when the password revision still matches.
    pub async fn enroll_server_client_if_revision(
        &self,
        endpoint_id: &[u8],
        expected_revision: i64,
    ) -> anyhow::Result<bool> {
        let mut transaction = self.pool.begin().await.context("begin client enrollment")?;
        let revision = sqlx::query_scalar::<_, i64>(
            "select revision from server_auth where singleton for update",
        )
        .fetch_optional(&mut *transaction)
        .await
        .context("read password revision for enrollment")?
        .context("server auth state is missing")?;

        if revision != expected_revision {
            transaction
                .rollback()
                .await
                .context("rollback stale client enrollment")?;
            return Ok(false);
        }

        sqlx::query(
            "insert into clients (endpoint_id)
             values ($1)
             on conflict (endpoint_id) do nothing",
        )
        .bind(endpoint_id)
        .execute(&mut *transaction)
        .await
        .context("enroll client")?;

        transaction
            .commit()
            .await
            .context("commit client enrollment")?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::Database;
    use sqlx::PgPool;

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn server_auth_round_trip(pool: PgPool) {
        let db = Database::from_pool(pool);
        assert!(!db.server_auth_exists().await.unwrap());

        let initialized = db
            .initialize_server_auth("$argon2id$v=19$m=1,t=1,p=1$c2FsdA$aGFzaA", true)
            .await
            .unwrap();
        assert!(initialized.must_change_password);
        assert_eq!(initialized.revision, 0);
        assert!(db.server_auth_exists().await.unwrap());

        let clients = [[1_u8; 32], [2_u8; 32]];
        let imported = db
            .import_legacy_server_auth("$argon2id$ignored", false, &clients)
            .await
            .unwrap();
        assert!(!imported);
        assert_eq!(
            db.enabled_client_endpoint_ids().await.unwrap(),
            Vec::<[u8; 32]>::new()
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn password_change_clears_clients_and_enrolls_caller(pool: PgPool) {
        let db = Database::from_pool(pool);
        assert!(db
            .import_legacy_server_auth("old-hash", false, &[[1_u8; 32], [2_u8; 32]])
            .await
            .unwrap());

        let caller = [9_u8; 32];
        let revision = db
            .change_server_password("new-hash", &caller)
            .await
            .unwrap();
        assert_eq!(revision, 1);
        assert_eq!(
            db.enabled_client_endpoint_ids().await.unwrap(),
            vec![caller]
        );

        let record = db.load_server_auth().await.unwrap().unwrap();
        assert_eq!(record.password_hash, "new-hash");
        assert!(!record.must_change_password);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn legacy_clients_are_imported_only_once(pool: PgPool) {
        let db = Database::from_pool(pool);
        let clients = [[1_u8; 32], [2_u8; 32]];
        assert!(db
            .import_legacy_server_auth("legacy-hash", true, &clients)
            .await
            .unwrap());
        assert_eq!(
            db.enabled_client_endpoint_ids().await.unwrap(),
            vec![[1_u8; 32], [2_u8; 32]]
        );

        assert!(!db
            .import_legacy_server_auth("other-hash", false, &[[3_u8; 32]])
            .await
            .unwrap());
        assert_eq!(
            db.enabled_client_endpoint_ids().await.unwrap(),
            vec![[1_u8; 32], [2_u8; 32]]
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn enrollment_requires_the_current_revision(pool: PgPool) {
        let db = Database::from_pool(pool);
        db.initialize_server_auth("hash", false).await.unwrap();

        assert!(db
            .enroll_server_client_if_revision(&[1_u8; 32], 0)
            .await
            .unwrap());
        assert!(!db
            .enroll_server_client_if_revision(&[2_u8; 32], 99)
            .await
            .unwrap());
        assert_eq!(
            db.enabled_client_endpoint_ids().await.unwrap(),
            vec![[1_u8; 32]]
        );
    }
}
