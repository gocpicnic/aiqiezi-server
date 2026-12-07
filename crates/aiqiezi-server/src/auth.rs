/*
  crates/aiqiezi-server/src/auth.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use iroh::EndpointId;
use rand::rngs::OsRng;
use serde::Deserialize;
use tracing::{info, warn};

use crate::db::auth::ServerAuthRecord;
use crate::db::Database;

const LEGACY_AUTH_FILE: &str = "auth.json";
const PASSWORD_MIN_LEN: usize = 8;
pub(crate) const PASSWORD_MAX_LEN: usize = 128;
pub(crate) const MAX_LOGIN_FAILURES: u32 = 5;
#[cfg(test)]
pub(crate) const BOOTSTRAP_TEST_PASSWORD: &str = "ChangeMe-123!";
const LOGIN_LOCKOUT: Duration = Duration::from_secs(30);
const LOGIN_FAILURE_WINDOW: Duration = Duration::from_secs(15 * 60);
const LOGIN_FAILURE_MAP_LIMIT: usize = 1024;

#[derive(Clone, Deserialize)]
struct LegacyAuthFile {
    password_hash: String,
    must_change_password: bool,
    #[serde(default)]
    clients: Vec<String>,
}

#[derive(Clone)]
struct AuthData {
    password_hash: String,
    must_change_password: bool,
    clients: HashSet<EndpointId>,
    revision: u64,
}

impl fmt::Debug for AuthData {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AuthData")
            .field("password_hash", &"<redacted>")
            .field("must_change_password", &self.must_change_password)
            .field("clients", &self.clients.len())
            .finish()
    }
}

impl AuthData {
    fn from_record(record: ServerAuthRecord, clients: HashSet<EndpointId>) -> anyhow::Result<Self> {
        if PasswordHash::new(&record.password_hash).is_err() {
            bail!("server auth state contains an invalid password hash");
        }
        let revision =
            u64::try_from(record.revision).context("server auth revision must not be negative")?;
        Ok(Self {
            password_hash: record.password_hash,
            must_change_password: record.must_change_password,
            clients,
            revision,
        })
    }

    fn from_legacy_file(file: LegacyAuthFile) -> anyhow::Result<Self> {
        if PasswordHash::new(&file.password_hash).is_err() {
            bail!("legacy auth file contains an invalid password hash");
        }

        let mut clients = HashSet::new();
        for value in file.clients {
            match value.parse::<EndpointId>() {
                Ok(endpoint_id) => {
                    clients.insert(endpoint_id);
                }
                Err(error) => {
                    warn!("ignoring invalid client EndpointId in legacy auth file: {error}");
                }
            }
        }

        Ok(Self {
            password_hash: file.password_hash,
            must_change_password: file.must_change_password,
            clients,
            revision: 0,
        })
    }
}

impl fmt::Debug for AuthState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AuthState")
            .field("data", &self.data)
            .field("database", &self.db.is_some())
            .finish()
    }
}

#[derive(Debug)]
struct LoginFailure {
    count: u32,
    last_failure: Instant,
}

#[derive(Clone)]
pub struct AuthState {
    data: Arc<RwLock<AuthData>>,
    db: Option<Database>,
    login_failures: Arc<Mutex<HashMap<EndpointId, LoginFailure>>>,
    verification_permits: Arc<tokio::sync::Semaphore>,
}

impl AuthState {
    pub async fn load_or_initialize(
        db: Database,
        legacy_keys_dir: &Path,
        bootstrap_password: Option<&str>,
    ) -> anyhow::Result<Self> {
        let legacy_path = legacy_auth_path(legacy_keys_dir);
        let data = if let Some(record) = db.load_server_auth().await? {
            if legacy_path.exists() {
                warn!(
                    "legacy auth file {} is ignored because PostgreSQL already has auth state",
                    legacy_path.display()
                );
            }
            if bootstrap_password.is_some() {
                warn!(
                    "AIQIEZI_BOOTSTRAP_PASSWORD is set but PostgreSQL already has auth state; ignoring the bootstrap password"
                );
            }
            let clients = load_client_set(&db).await?;
            AuthData::from_record(record, clients)?
        } else if legacy_path.exists() {
            ensure_private_file(&legacy_path)?;
            let legacy = AuthData::from_legacy_file(read_legacy_auth_file(&legacy_path)?)?;
            let client_bytes = legacy
                .clients
                .iter()
                .map(|endpoint_id| *endpoint_id.as_bytes())
                .collect::<Vec<[u8; 32]>>();
            let imported = db
                .import_legacy_server_auth(
                    &legacy.password_hash,
                    legacy.must_change_password,
                    &client_bytes,
                )
                .await?;
            if imported {
                info!(
                    clients = legacy.clients.len(),
                    "legacy auth file imported into PostgreSQL"
                );
                if let Err(error) = archive_legacy_auth(&legacy_path) {
                    warn!("legacy auth file imported but could not be archived: {error:#}");
                }
                legacy
            } else {
                let record = db
                    .load_server_auth()
                    .await?
                    .context("server auth state disappeared during legacy import")?;
                let clients = load_client_set(&db).await?;
                AuthData::from_record(record, clients)?
            }
        } else {
            let password = bootstrap_password.ok_or_else(|| {
                anyhow::anyhow!(
                    "no auth state found in PostgreSQL; set AIQIEZI_BOOTSTRAP_PASSWORD or run `aiqiezi-server set-password --offline`"
                )
            })?;
            validate_password_strength(password).map_err(anyhow::Error::msg)?;
            let password_hash = hash_password(password).map_err(anyhow::Error::msg)?;
            let record = db.initialize_server_auth(&password_hash, true).await?;
            info!("bootstrap password hash created in PostgreSQL; password change required");
            AuthData::from_record(record, HashSet::new())?
        };

        info!(
            clients = data.clients.len(),
            password_change_required = data.must_change_password,
            "auth state loaded"
        );

        Ok(Self {
            data: Arc::new(RwLock::new(data)),
            db: Some(db),
            login_failures: Arc::new(Mutex::new(HashMap::new())),
            verification_permits: Arc::new(tokio::sync::Semaphore::new(2)),
        })
    }

    #[cfg(test)]
    pub(crate) fn test_state(bootstrap_password: &str) -> anyhow::Result<Self> {
        validate_password_strength(bootstrap_password).map_err(anyhow::Error::msg)?;
        let password_hash = hash_password(bootstrap_password).map_err(anyhow::Error::msg)?;
        Ok(Self {
            data: Arc::new(RwLock::new(AuthData {
                password_hash,
                must_change_password: true,
                clients: HashSet::new(),
                revision: 0,
            })),
            db: None,
            login_failures: Arc::new(Mutex::new(HashMap::new())),
            verification_permits: Arc::new(tokio::sync::Semaphore::new(2)),
        })
    }

    pub fn must_change_password(&self) -> bool {
        self.data
            .read()
            .expect("auth state lock poisoned")
            .must_change_password
    }

    pub fn client_count(&self) -> usize {
        self.data
            .read()
            .expect("auth state lock poisoned")
            .clients
            .len()
    }

    pub fn client_ids(&self) -> Vec<EndpointId> {
        self.data
            .read()
            .expect("auth state lock poisoned")
            .clients
            .iter()
            .copied()
            .collect()
    }

    pub fn is_client_allowed(&self, endpoint_id: &EndpointId) -> bool {
        self.data
            .read()
            .expect("auth state lock poisoned")
            .clients
            .contains(endpoint_id)
    }

    pub fn password_hash(&self) -> String {
        self.data
            .read()
            .expect("auth state lock poisoned")
            .password_hash
            .clone()
    }

    pub async fn change_password(
        &self,
        new_hash: String,
        caller: EndpointId,
    ) -> anyhow::Result<()> {
        let revision = if let Some(db) = &self.db {
            u64::try_from(
                db.change_server_password(&new_hash, caller.as_bytes())
                    .await?,
            )
            .context("password revision does not fit in memory")?
        } else {
            self.data
                .read()
                .expect("auth state lock poisoned")
                .revision
                .saturating_add(1)
        };

        let mut data = self.data.write().expect("auth state lock poisoned");
        data.password_hash = new_hash;
        data.must_change_password = false;
        data.clients = HashSet::from([caller]);
        data.revision = revision;
        Ok(())
    }

    pub async fn reset_password(&self, new_hash: String, keep_clients: bool) -> anyhow::Result<()> {
        let revision = if let Some(db) = &self.db {
            u64::try_from(db.reset_server_password(&new_hash, keep_clients).await?)
                .context("password revision does not fit in memory")?
        } else {
            self.data
                .read()
                .expect("auth state lock poisoned")
                .revision
                .saturating_add(1)
        };

        let mut data = self.data.write().expect("auth state lock poisoned");
        data.password_hash = new_hash;
        data.must_change_password = false;
        data.revision = revision;
        if !keep_clients {
            data.clients.clear();
        }
        Ok(())
    }

    pub fn password_revision(&self) -> u64 {
        self.data.read().expect("auth state lock poisoned").revision
    }

    pub async fn enroll_client_if_revision(
        &self,
        endpoint_id: EndpointId,
        revision: u64,
    ) -> anyhow::Result<bool> {
        if let Some(db) = &self.db {
            let expected_revision = i64::try_from(revision)
                .context("auth revision does not fit in a database integer")?;
            let enrolled = db
                .enroll_server_client_if_revision(endpoint_id.as_bytes(), expected_revision)
                .await?;
            if !enrolled {
                return Ok(false);
            }
        } else {
            let data = self.data.read().expect("auth state lock poisoned");
            if data.revision != revision {
                return Ok(false);
            }
            if data.clients.contains(&endpoint_id) {
                return Ok(true);
            }
        }

        let mut data = self.data.write().expect("auth state lock poisoned");
        data.clients.insert(endpoint_id);
        Ok(true)
    }

    pub fn login_retry_after(&self, endpoint_id: &EndpointId) -> Option<u64> {
        let failures = self
            .login_failures
            .lock()
            .expect("login failure lock poisoned");
        let failure = failures.get(endpoint_id)?;
        if failure.count < MAX_LOGIN_FAILURES {
            return None;
        }

        let elapsed = failure.last_failure.elapsed();
        if elapsed >= LOGIN_LOCKOUT {
            return None;
        }

        Some((LOGIN_LOCKOUT - elapsed).as_secs().max(1))
    }

    pub fn record_login_failure(&self, endpoint_id: EndpointId) {
        let mut failures = self
            .login_failures
            .lock()
            .expect("login failure lock poisoned");

        if failures.len() >= LOGIN_FAILURE_MAP_LIMIT {
            failures.retain(|_, failure| failure.last_failure.elapsed() < LOGIN_FAILURE_WINDOW);
        }

        let failure = failures.entry(endpoint_id).or_insert(LoginFailure {
            count: 0,
            last_failure: Instant::now(),
        });
        if failure.last_failure.elapsed() > LOGIN_FAILURE_WINDOW {
            failure.count = 0;
        }
        failure.count = failure.count.saturating_add(1);
        failure.last_failure = Instant::now();
    }

    pub fn clear_login_failures(&self, endpoint_id: &EndpointId) {
        self.login_failures
            .lock()
            .expect("login failure lock poisoned")
            .remove(endpoint_id);
    }

    pub fn clear_all_login_failures(&self) {
        self.login_failures
            .lock()
            .expect("login failure lock poisoned")
            .clear();
    }

    pub async fn verify_password(&self, password: String) -> Result<bool, String> {
        let _permit = self
            .verification_permits
            .acquire()
            .await
            .map_err(|_| "password verifier is unavailable".to_string())?;
        let password_hash = self.password_hash();
        tokio::task::spawn_blocking(move || verify_password_hash(&password_hash, &password))
            .await
            .map_err(|error| format!("password verification task failed: {error}"))
    }

    pub async fn hash_password(&self, password: String) -> Result<String, String> {
        let _permit = self
            .verification_permits
            .acquire()
            .await
            .map_err(|_| "password hasher is unavailable".to_string())?;
        tokio::task::spawn_blocking(move || hash_password(&password))
            .await
            .map_err(|error| format!("password hashing task failed: {error}"))?
    }
}

pub async fn set_password_offline(
    db: &Database,
    old_password: Option<&str>,
    new_password: &str,
    keep_clients: bool,
) -> anyhow::Result<()> {
    let current = db.load_server_auth().await?;
    if let Some(current) = &current {
        let old_password =
            old_password.ok_or_else(|| anyhow::anyhow!("current password is required"))?;
        if !verify_password_hash(&current.password_hash, old_password) {
            bail!("current password is invalid");
        }
        if verify_password_hash(&current.password_hash, new_password) {
            bail!("new password must differ from the current password");
        }
    }

    validate_password_strength(new_password).map_err(anyhow::Error::msg)?;
    let password_hash = hash_password(new_password).map_err(anyhow::Error::msg)?;
    if current.is_some() {
        db.reset_server_password(&password_hash, keep_clients)
            .await?;
    } else {
        db.initialize_server_auth(&password_hash, false).await?;
    }
    Ok(())
}

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| format!("hash password: {error}"))
}

pub fn verify_password_hash(password_hash: &str, password: &str) -> bool {
    let parsed = match PasswordHash::new(password_hash) {
        Ok(parsed) => parsed,
        Err(_) => return false,
    };

    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn validate_password_strength(password: &str) -> Result<(), String> {
    let length = password.chars().count();
    if !(PASSWORD_MIN_LEN..=PASSWORD_MAX_LEN).contains(&length) {
        return Err(format!(
            "password must be {PASSWORD_MIN_LEN}-{PASSWORD_MAX_LEN} characters"
        ));
    }
    if password.chars().any(char::is_control) {
        return Err("password must not contain control characters".to_string());
    }
    if !password.chars().any(|character| character.is_uppercase()) {
        return Err("password must contain at least one uppercase letter".to_string());
    }
    if !password.chars().any(|character| character.is_lowercase()) {
        return Err("password must contain at least one lowercase letter".to_string());
    }
    if !password.chars().any(|character| character.is_ascii_digit()) {
        return Err("password must contain at least one digit".to_string());
    }
    if !password
        .chars()
        .any(|character| !character.is_alphanumeric())
    {
        return Err("password must contain at least one special character".to_string());
    }
    Ok(())
}

fn legacy_auth_path(keys_dir: &Path) -> PathBuf {
    keys_dir.join(LEGACY_AUTH_FILE)
}

fn read_legacy_auth_file(path: &Path) -> anyhow::Result<LegacyAuthFile> {
    let contents = fs::read_to_string(path)
        .with_context(|| format!("read legacy auth state {}", path.display()))?;
    serde_json::from_str(&contents)
        .with_context(|| format!("parse legacy auth state {}", path.display()))
}

fn archive_legacy_auth(path: &Path) -> anyhow::Result<()> {
    let archived = path.with_file_name("auth.json.migrated");
    fs::rename(path, &archived).with_context(|| {
        format!(
            "rename legacy auth state {} to {}",
            path.display(),
            archived.display()
        )
    })
}

async fn load_client_set(db: &Database) -> anyhow::Result<HashSet<EndpointId>> {
    let mut clients = HashSet::new();
    for bytes in db.enabled_client_endpoint_ids().await? {
        let endpoint_id = EndpointId::from_bytes(&bytes)
            .map_err(|error| anyhow::anyhow!("invalid enabled client EndpointId: {error}"))?;
        clients.insert(endpoint_id);
    }
    Ok(clients)
}

fn ensure_private_file(path: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .with_context(|| format!("set permissions on {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        hash_password, set_password_offline, validate_password_strength, verify_password_hash,
        AuthState, MAX_LOGIN_FAILURES,
    };
    use crate::db::Database;
    use iroh::SecretKey;
    use sqlx::PgPool;

    const BOOTSTRAP: &str = "ChangeMe-123!";
    const NEW_PASSWORD: &str = "NewPass-456!";

    fn endpoint_id() -> iroh::EndpointId {
        SecretKey::generate().public()
    }

    #[test]
    fn weak_bootstrap_is_rejected() {
        assert!(AuthState::test_state("short").is_err());
        assert!(validate_password_strength("short").is_err());
    }

    #[test]
    fn test_state_requires_password_change() {
        let state = AuthState::test_state(BOOTSTRAP).unwrap();
        assert!(state.must_change_password());
        assert_eq!(state.client_count(), 0);
        assert!(verify_password_hash(&state.password_hash(), BOOTSTRAP));
    }

    #[tokio::test]
    async fn change_password_enrolls_caller() {
        let state = AuthState::test_state(BOOTSTRAP).unwrap();
        let caller = endpoint_id();
        state
            .change_password(hash_password(NEW_PASSWORD).unwrap(), caller)
            .await
            .unwrap();

        assert!(!state.must_change_password());
        assert_eq!(state.client_count(), 1);
        assert!(state.is_client_allowed(&caller));
        assert!(verify_password_hash(&state.password_hash(), NEW_PASSWORD));
    }

    #[tokio::test]
    async fn reset_password_keeps_or_clears_clients() {
        let state = AuthState::test_state(BOOTSTRAP).unwrap();
        let caller = endpoint_id();
        state
            .enroll_client_if_revision(caller, state.password_revision())
            .await
            .unwrap();

        state
            .reset_password(hash_password(NEW_PASSWORD).unwrap(), true)
            .await
            .unwrap();
        assert!(state.is_client_allowed(&caller));

        state
            .reset_password(hash_password("NewerPass-789!").unwrap(), false)
            .await
            .unwrap();
        assert!(!state.is_client_allowed(&caller));
    }

    #[tokio::test]
    async fn enrollment_rejects_a_password_revision_change() {
        let state = AuthState::test_state(BOOTSTRAP).unwrap();
        let caller = endpoint_id();
        let revision = state.password_revision();
        state
            .reset_password(hash_password(NEW_PASSWORD).unwrap(), true)
            .await
            .unwrap();
        assert_ne!(state.password_revision(), revision);
        assert!(!state
            .enroll_client_if_revision(caller, revision)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn successful_enrollment_adds_the_client() {
        let state = AuthState::test_state(BOOTSTRAP).unwrap();
        let caller = endpoint_id();
        assert!(state
            .enroll_client_if_revision(caller, state.password_revision())
            .await
            .unwrap());
        assert!(state.is_client_allowed(&caller));
    }

    #[test]
    fn login_failures_are_rate_limited() {
        let state = AuthState::test_state(BOOTSTRAP).unwrap();
        let caller = endpoint_id();
        for _ in 0..MAX_LOGIN_FAILURES {
            state.record_login_failure(caller);
        }
        assert!(state.login_retry_after(&caller).is_some());
        state.clear_login_failures(&caller);
        assert!(state.login_retry_after(&caller).is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn legacy_auth_file_is_imported_into_postgres(pool: PgPool) {
        let db = Database::from_pool(pool);
        let dir = tempfile::tempdir().unwrap();
        let keys = dir.path().join("keys");
        std::fs::create_dir_all(&keys).unwrap();

        let caller = endpoint_id();
        let password_hash = hash_password(BOOTSTRAP).unwrap();
        let legacy = serde_json::json!({
            "password_hash": password_hash,
            "must_change_password": true,
            "clients": [caller.to_string()],
        });
        std::fs::write(keys.join("auth.json"), serde_json::to_vec(&legacy).unwrap()).unwrap();

        let state = AuthState::load_or_initialize(db.clone(), &keys, None)
            .await
            .unwrap();
        assert_eq!(state.client_count(), 1);
        assert!(state.is_client_allowed(&caller));
        assert!(!keys.join("auth.json").exists());
        assert!(keys.join("auth.json.migrated").exists());

        let record = db.load_server_auth().await.unwrap().unwrap();
        assert!(verify_password_hash(&record.password_hash, BOOTSTRAP));
        assert!(record.must_change_password);

        let reloaded = AuthState::load_or_initialize(db, &keys, None)
            .await
            .unwrap();
        assert_eq!(reloaded.client_count(), 1);
        assert!(reloaded.is_client_allowed(&caller));
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn offline_password_change_updates_postgres(pool: PgPool) {
        let db = Database::from_pool(pool);
        assert!(set_password_offline(&db, None, NEW_PASSWORD, false)
            .await
            .is_ok());

        let record = db.load_server_auth().await.unwrap().unwrap();
        assert!(verify_password_hash(&record.password_hash, NEW_PASSWORD));
        assert!(!record.must_change_password);
        assert!(set_password_offline(&db, None, "OtherPass-789!", false)
            .await
            .is_err());
        assert!(
            set_password_offline(&db, Some(NEW_PASSWORD), "OtherPass-789!", false)
                .await
                .is_ok()
        );
    }
}
