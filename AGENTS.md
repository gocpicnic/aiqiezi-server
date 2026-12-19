<!--
  AGENTS.md
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
-->

# AGENTS.md

## AI assistant rules

- Always communicate in English.
- Explain code, errors, and design decisions in English.
- Ask clarification questions in English.
- Read the relevant repository documentation before changing code.
- Never commit secrets, keys, database dumps, media, or runtime data.
- Keep changes small and consistent with the existing architecture.
- Prefer an incremental migration over a destructive rewrite.

## Project context

`aiqiezi-server` is the single backend for a long-term, self-hosted photo and
video archive. See [README.md](README.md) for the project goal, deployment
model, architecture, and non-goals.

Mandatory constraints:

- no HTTP server or HTTP client;
- PostgreSQL stores metadata only;
- media bytes live in content-addressed storage;
- iroh JSON is the control/metadata transport;
- iroh-blobs is the media transport;
- initial enrollment uses `AIQIEZI_BOOTSTRAP_PASSWORD`;
- the first login must change the bootstrap password;
- after the change, clients are authorized by an iroh EndpointId whitelist;
- there is no session-token flow;
- there is one daemon process with a public iroh listener and a local Unix
  local control socket;
- admin commands are local-only and never exposed through iroh or TCP;
- the backend is the single source of truth;
- the GUI is deferred until the CLI/server are functional.

## Platform support

- The server deployment target is a Linux host running Docker Engine with
  Compose.
- The container image targets `linux/amd64`; ARM64 is deferred.
- Docker Desktop on macOS or Windows is not a supported server host.
- Native server builds and deployments on Windows or macOS are unsupported.
- Do not add Windows- or macOS-specific server code paths.

## Repository layout

```text
aiqiezi-server/
├── Cargo.toml                 # workspace
├── crates/
│   ├── aiqiezi-proto/         # shared protocol types
│   └── aiqiezi-server/        # server binary and libraries
├── docs/
├── scripts/
└── AGENTS.md
```

`aiqiezi-proto` owns request/response types and protocol constants. The server
depends on it. CLI and GUI consume it through the shared client library.

### Command organization

Keep one command per file in both layers:

```text
crates/aiqiezi-server/src/
├── cli_commands/
│   ├── mod.rs                 # declarations and re-exports only
│   ├── dispatch.rs            # command dispatch
│   ├── shared.rs              # response helpers
│   ├── start.rs
│   ├── whoami.rs
│   ├── set_password.rs
│   ├── status.rs
│   ├── healthcheck.rs
│   ├── media_status.rs
│   ├── media_list.rs
│   ├── vfs_ls.rs
│   ├── vfs_tree.rs
│   ├── vfs_stat.rs
│   ├── vfs_count.rs
│   ├── media_render.rs
│   ├── vfs_render.rs
│   └── shutdown.rs
├── db/
│   ├── mod.rs                 # declarations and re-exports only
│   ├── database.rs            # pool, migrations, health
│   ├── clients.rs
│   ├── assets.rs
│   └── vfs.rs
├── media.rs                   # iroh-blobs store and downloader
├── downloads/
│   ├── mod.rs                 # index only
│   ├── manager.rs             # run loop and shared context
│   ├── queue.rs               # claim batch
│   ├── worker.rs              # transfer and retry
│   └── completion.rs          # batched completion writer
├── diagnostics.rs             # read-only consistency summaries
├── vfs.rs                     # VFS path parsing and read operations
├── json_handler/
│   ├── mod.rs                 # index only
│   ├── handler.rs             # iroh JSON framing and handler
│   ├── test_support.rs
│   └── commands/
│       ├── mod.rs             # index only
│       ├── dispatch.rs
│       ├── ping.rs
│       ├── server_info.rs
│       ├── status.rs
│       ├── server_check.rs
│       ├── vfs_ls.rs
│       ├── vfs_tree.rs
│       ├── vfs_stat.rs
│       ├── vfs_count.rs
│       └── import.rs
├── auth_handler/
│   ├── mod.rs                 # index only
│   ├── handler.rs             # auth ALPN framing and handler
│   ├── test_support.rs
│   └── commands/
│       ├── mod.rs             # index only
│       ├── dispatch.rs
│       ├── login.rs
│       └── change_password.rs
└── local_control/
    ├── mod.rs                 # index only
    ├── server.rs              # socket, state, framing
    ├── client.rs              # local control socket client
    ├── test_support.rs
    └── commands/
        ├── mod.rs             # index only
        ├── dispatch.rs
        ├── status.rs
        ├── healthcheck.rs
        ├── media_status.rs
        ├── media_list.rs
        ├── vfs_ls.rs
        ├── vfs_tree.rs
        ├── vfs_stat.rs
        ├── vfs_count.rs
        ├── shutdown.rs
        ├── set_password.rs
        └── reload_whitelist.rs
```

- Each command file owns one public `run` or `handle` entry point.
- `mod.rs` files are indexes only: module declarations and re-exports. Do not
  put implementation or dispatch logic in them.
- Leaf modules without submodules use a single `name.rs` file. Do not create a
  directory whose only file is `mod.rs`.
- Tests live beside the implementation they exercise.
- Socket-level tests stay in `local_control/server.rs`.
- Offline commands such as `migrate` belong in `commands/` and acquire the
  instance lock; they do not use the local control socket.
- Online admin commands use `local.sock`.
- Client-facing commands go through the iroh JSON handler.
- Enrollment and password commands go through the iroh auth handler.
- Do not expose admin commands over iroh.

## Versioning

- `Cargo.toml` owns the manual semantic version. Bump it deliberately for a
  release.
- The build tooling supplies `BUILD_DATE` as UTC `YYYYMMDDHHMMSS`.
- `--version` displays `<semantic version> (build <build date>)`.
- JSON `version` is the semantic version; `build_date` is a separate field.
- Docker uses the semantic version tag, the semantic-plus-build-date tag, and
  `latest`.
- Do not put the build date into `Cargo.toml`.
- Release tags (`vX.Y.Z`) must match the package version.

## Stack

- Rust 2021.
- Tokio async runtime.
- iroh for endpoint, relay, and NAT traversal.
- iroh JSON ALPN for control and metadata.
- iroh-blobs for media upload/download.
- PostgreSQL through `sqlx`.
- Tantivy for the derived search index (Phase 6; not yet implemented).
- `serde` / `serde_json` for protocol messages.
- `argon2` / `password-hash` for bootstrap password storage.
- `tracing` for structured logs.
- `anyhow` at application boundaries; `thiserror` for typed library errors.
- No image/video codec or ffmpeg dependency in the server; media
  processing is client-side.
- Docker Compose for deployment.

## Server responsibilities

- endpoint identity, relay/DNS configuration, and EndpointId whitelist
  authorization;
- JSON protocol handlers;
- PostgreSQL schema, migrations, and queries;
- content-addressed media storage;
- upload/download coordination;
- store client-supplied asset properties without parsing media;
- pagination, cursors, and search;
- derived Tantivy search index synchronization, rebuild, and diagnostics;
- backups, integrity checks, and maintenance;
- health and operational status.

## PostgreSQL rules

- Metadata only; never store original photo/video bytes.
- Every schema change must have a migration.
- Prefer additive migrations and nullable rollout fields.
- Use transactions for multi-table updates.
- Use indexes for every normal query path.
- Use cursor pagination for large result sets; avoid deep OFFSET scans.
- Keep transfer history prunable.
- Back up PostgreSQL and media storage together.
- Phase 2A uses one PostgreSQL role for the application and migrations. Split
  the application and migration roles before the schema and deployment tooling
  are mature.

Core entities:

```text
clients                  # EndpointId whitelist
assets
folders / VFS nodes
meta entries
tags
albums
upload sessions          # resumable uploads only
transfer history
media jobs
```

Clients are authorized by EndpointId:

```sql
create table clients (
    endpoint_id bytea primary key
        constraint clients_endpoint_id_length
        check (octet_length(endpoint_id) = 32),
    label         text,
    enabled       boolean not null default true,
    created_at    timestamptz not null default now(),
    last_seen_at  timestamptz
);

create index clients_enabled_idx on clients(enabled);
```

## Import protocol

- The client is the iroh-blobs provider. It imports the local file into its
  `FsStore` and keeps a persistent `import/<hash>` tag while the server pulls
  the blob. The tag is removed when the server reports skip or register.
- The server never accepts iroh-blobs push requests for import. Its background
  download manager uses `Downloader` against all whitelisted clients, preferring
  `assets.created_by` and then trying the remaining clients in shuffled order.
  Preserve provider order; do not wrap the list in `Shuffled`, and fall through
  when the preferred provider is offline or lacks the blob.
- Share one `Downloader` across the download manager so its connection pool is
  reused across assets. Do not create a new downloader per asset.
- `AIQIEZI_DOWNLOAD_CONCURRENCY` bounds the number of concurrent asset
  downloads (default `8`, maximum `64`). Do not hard-code the concurrency in
  the download manager; read it from `Config`.
- Claim due assets in batches of up to 1024 rows and buffer them in memory.
  Only `AIQIEZI_DOWNLOAD_CONCURRENCY` transfers run at once; the rest wait in
  the buffer. `downloading` means claimed, not necessarily actively
  transferring.
- Batch successful completion updates (128 rows or every 5 seconds) into one
  PostgreSQL transaction. Keep failure updates per asset so each asset keeps
  its own backoff.
- Keep `downloads/mod.rs` as an index only. `manager.rs` owns the run loop and
  shared context, `queue.rs` claims work, `worker.rs` transfers and retries one
  asset, and `completion.rs` writes batched completion updates.
- One JSON `import` request handles one file or one folder. The client walks
  directories and sends folders in pre-order before their files.
- Import may carry optional client-extracted properties (width, height,
  duration, captured_at, camera, orientation). The server stores them as
  metadata and never parses the media. Do not overwrite non-null values with
  null. The current protocol carries `captured_at_ms`, `captured_at_source`,
  and `captured_at_offset_minutes`; other media properties are planned.
- Import is asynchronous. The server inserts or re-queues PostgreSQL metadata
  with `storage_status = 'pending'` and returns `queued`; the client does not
  wait for the blob transfer.
- Asset times are canonical per content hash: `captured_at` from EXIF/video,
  the earliest non-null `source_created_at`, and the earliest non-null
  `source_modified_at`. `search_time` is generated as `captured_at ->
  source_created_at -> source_modified_at -> created_at`; `time_source`
  records which fallback was used.
- Update asset times on every accepted file import, including `skip`, but never
  on `check_only`. VFS nodes store paths only; do not add file timestamps to
  `vfs_nodes` or VFS entries. `vfs-stat` reads times from the linked asset.
- The server preflights `assets.storage_status` and the VFS path from
  PostgreSQL. It does not query the blob store on a normal import check.
- `assets.storage_status` is `pending`, `downloading`, `complete`, `failed`, or
  `missing`; `downloaded_at` records the successful download time.
- Skip only when the path exists, points to the same content hash, and the asset
  is `complete`.
- Content is `complete` but the path is missing: register the VFS node without
  transferring bytes.
- Content is absent, `pending`, `failed`, or `missing`: insert or re-queue the
  asset and return `queued`. The download manager verifies the BLAKE3 hash and
  size, tags the blob, and marks the asset `complete`.
- PostgreSQL is the preflight and work-queue source of truth. If a blob is
  physically lost while marked complete, an explicit reconciliation command
  must mark it missing; do not silently trust the blob store or add automatic
  GC.
- Same path with different content is a conflict by default. Do not silently
  replace or duplicate the active VFS path.
- `conflict_policy = rename` may create a free sibling name such as
  `a (1).jpg`; `skip` keeps the existing path. Renamed results must report the
  actual path and preserve the attempted and existing hashes.
- `assets.content_hash` is unique; `vfs_nodes` has one active node per
  `(parent, name)` and uses a partial unique index for soft deletion.
- VFS reads resolve paths component-by-component, return only active nodes, and
  use name cursors for folder listings. Keep JSON as the canonical response;
  human rendering is a local CLI presentation layer.
- The client exits nonzero when any entry is a conflict or error.
- The server owns all transfer and VFS metadata. Clients never write PostgreSQL
  and never wait for a download before returning.

## Media storage rules

- Use an `iroh-blobs` `FsStore` rooted at `AIQIEZI_DATA_DIR/media`.
- The resulting layout is content-addressed, for example
  `media/data/<hash>.data` for the flat layout or
  `media/data/ab/cd/<hash>.data` for depth 2.
- Use the pinned `gocpicnic/iroh-blobs` fork; do not replace it with the
  upstream crate without checking the sharded store API.
- `AIQIEZI_MEDIA_SHARD_DEPTH` selects the layout. The default is `0` (flat);
  the maximum is `16`. The value must match the on-disk layout. Keep `0` for
  an existing flat store; a new empty store may start at `2`. Changing the
  depth on a non-empty store requires the fork's `shard-migrate` tool with the
  daemon stopped.
- Sharding is a local path layout only. The wire protocol, BAO format, tags,
  and PostgreSQL metadata do not change. Clients may use flat or sharded local
  stores; the client store layout is independent of the server's depth.
- Deep diagnostics ignore the implicit empty blob unless a persistent
  `blob:` tag references it.
- Verify every imported file against its content hash and size.
- Preserve originals. The server never decodes or transcodes media and
  never generates thumbnails or previews. Clients generate local thumbnails
  and send extracted properties as metadata.
- Deduplicate identical content by hash.
- Never modify an original in place.
- Keep storage paths configurable; do not hardcode production paths.
- Do not enable automatic garbage collection on the authoritative server
  store. Use explicit maintenance/cleanup when it exists.
- Treat `blob:<hash>` tags as registration/audit metadata, not a background
  GC policy.
- Use the iroh-blobs API for diagnostics; never read `blobs.db` or the redb
  files directly. Remote diagnostics return aggregate counts only; detailed
  tag/hash lists stay on the local control socket.
- Use persistent `import/<hash>` tags on clients for queued imports, and
  temporary tags only for short-lived local operations.
- Do not enable iroh-blobs push requests for imports.
- Test restore, not just backup.

## Search rules

- Search is a first-class feature. Use Tantivy as the text-search engine
  (Phase 6; not yet implemented).
- PostgreSQL is the source of truth. The Tantivy index under
  `<AIQIEZI_DATA_DIR>/search` is derived and rebuildable; never treat it as
  authoritative metadata or require it for metadata integrity.
- Do not add PostgreSQL FTS (`tsvector`/`tsquery`) or `pg_trgm` search indexes.
  PostgreSQL keeps relational data and B-tree indexes for IDs, hashes,
  structured filters, and relationships.
- Index one document per asset. Include active filenames and full VFS paths, and
  labels, description, and client-supplied camera/property text when those
  tables exist. Resolve active paths from PostgreSQL for search responses.
- Normalize indexed and query text consistently (lowercase Unicode). Index
  bigram n-grams for arbitrary substring matching of 2+ characters and separate
  word/`jieba-rs` tokens for relevance ranking. Reject 1-character queries.
- Multiple query terms are ANDed. For queries longer than 2 characters, require
  all query bigrams and verify contiguous order/phrase to avoid false positives.
- Rank exact and filename/path prefix matches above label/description matches,
  with a deterministic tie-breaker. Use cursor pagination; avoid deep offsets.
- Keep structured filters (`search_time`, `size_bytes`, `mime_type`,
  `storage_status`, labels) as fast fields in the index so filtering and
  pagination do not depend on PostgreSQL post-filter gaps. Structure them; do
  not cast dates, sizes, or dimensions into text search.
- Synchronize writes through a PostgreSQL `search_outbox` table written in the
  same transaction as asset, VFS, metadata, and property changes. Folder
  rename/move must enqueue every affected descendant asset.
- The daemon owns one Tantivy `IndexWriter`. A background worker drains the
  outbox in batches, updates documents, commits, and reloads readers. Retries
  must be idempotent; errors must be observable and must not fail imports or
  corrupt metadata.
- Run Tantivy index and search work off the Tokio async threads. Bound writer
  memory and merge concurrency for NAS deployments.
- Rebuild the index from PostgreSQL when it is missing, has an incompatible
  schema version, or on operator request. Build into a temporary directory and
  swap it so searches can continue on the old index. Expose local-only
  `search-status` and `search-rebuild` commands; never expose index paths or
  raw internal errors to remote clients.
- The index is derived; backups may omit it because it can be rebuilt. Never
  store media bytes in Tantivy and never parse media to populate it; properties
  come from client metadata.

## Logging rules

- Log to stderr for Docker and to daily rolling files under
  `<AIQIEZI_DATA_DIR>/logs`.
- Name files `aiqiezi-server.YYYY-MM-DD.log`.
- Retain 10 daily files by default; allow `AIQIEZI_LOG_MAX_FILES` up to 365.
- Keep the logs directory private and owned by the application UID.
- File logs must not use ANSI colors; stderr may.
- If the log directory is not writable, warn and continue with stderr only.
- Record import results, download attempts, authentication events, database
  failures, startup, and shutdown. Never log passwords, password hashes,
  relay tokens, or client secret keys.
- The Compose deployment must bind-mount `./logs` at `/data/logs`; otherwise
  file logs disappear when the container is recreated.

## Container startup rules

- Server binary is compiled outside Docker for
  `x86_64-unknown-linux-musl`.
- Every image build tags the semantic version, the semantic-plus-build-date
  tag, and `latest`.
- Compose uses `latest` for simple NAS upgrades; keep the semantic and dated
  tags for rollback.
- Offline upgrades must follow the verified runbook in
  [deploy/README.md](deploy/README.md#offline-upgrade-runbook): export semantic,
  dated, and `latest` tags; verify checksums; load locally; recreate with
  `--pull never`; then verify version, `build_date`, database, migration
  status, health, `local_socket`, and enrolled clients.
- The production Compose deployment is one self-contained `compose.yaml` with
  inline environment values. Do not add an `env_file` or require a `.env`.
  `compose.dev.yaml` is development-only and is not a deployment file.
- The deployed `compose.yaml` contains secrets and must be mode `0600`; never
  commit the filled-in copy.
- PostgreSQL is part of the Compose stack. Run migrations as a separate
  one-shot step with the daemon stopped; the server refuses to start when
  migrations are pending.
- Pushing a `v*` tag publishes a `docker save` archive, `compose.yaml`, and
  `SHA256SUMS` as GitHub Release assets, then publishes the GHCR version,
  dated, and `latest` tags.
- Upload release assets before pushing GHCR so the offline archive remains
  available if the registry push fails.
- GHCR failure must fail the release workflow so it is visible; rerun the
  workflow after fixing registry access.
- The workflow may use a repository secret named `GHCR_TOKEN` with
  `write:packages` when the default `GITHUB_TOKEN` cannot access the package.
- The GHCR package may be private. Document authentication for private pulls
  and never put registry tokens in the repository.
- The release image is Linux/amd64 only; Windows and macOS server images are not
  published.
- Never include `.env` values, keys, auth state, database dumps, or media in
  release assets.
- Runtime image is Debian slim with `tini` and `gosu`; Rust is not built in
  the image.
- The entrypoint starts as root only for initialization.
- The entrypoint creates and chowns only app-owned directories.
- The entrypoint drops privileges to `AIQIEZI_UID:AIQIEZI_GID`.
- Default runtime UID/GID is `1000:1000`; operators can override it.
- The server process must never run as root.
- Never chown or touch PostgreSQL data from the server entrypoint.
- Do not require a setup-host script for normal Compose startup.

## Daemon process and local control

- Run one daemon process with two listeners:
  - public iroh endpoint for clients;
  - local Unix control socket for server commands.
- Local control socket path: `/run/aiqiezi/local.sock`.
- Instance lock path: `/run/aiqiezi/server.lock`.
- Runtime directory defaults to `/run/aiqiezi` and is configurable with
  `AIQIEZI_RUNTIME_DIR`; the development Makefile uses `./data/run`.
- Local control socket permissions must be restrictive; never expose it over TCP or
  iroh.
- Local control requests use JSON Lines, one request per connection.
- The daemon owns database auth writes and updates the whitelist cache
  immediately.
- `set-password` is a daemon-owned admin write. The online path uses the local
  control socket; the `--offline` recovery path holds the instance lock.
- `migrate` and `migrate-status` are one-shot commands outside the daemon and
  must hold the same instance lock.
- Do not run two daemon processes against the same PostgreSQL database or media
  store.

## Protocol rules

- ALPN_AIQIEZI_JSON is the control and metadata transport.
- ALPN_AIQIEZI_AUTH is the bootstrap login and password-change transport.
- iroh-blobs is the media transport.
- No HTTP server or HTTP client for normal operation.
- Protocol messages are versioned JSON.
- Paginate large responses.
- Include a revision/timestamp for cache coherence.
- The auth ALPN is accepted before whitelist enforcement; the JSON and blob
  ALPNs are accepted only for whitelisted EndpointIds.
- Authorize enrolled clients by iroh EndpointId whitelist, not session tokens.
- Enforce the whitelist at the iroh handshake/firewall layer so JSON and blob
  ALPNs are protected equally.
- Do not add a local-IP bypass to the firewall.
- Initial blob access uses the trusted-whitelist model: any whitelisted client
  may fetch any blob if it knows the content hash.
- Per-asset blob ACLs are deferred until multi-user access is required.
- Keep the backend secret key persistent; EndpointId stability depends on it.

## Security rules

- Never commit keys, relay tokens, database dumps, or media.
- Keep the bootstrap password in `AIQIEZI_BOOTSTRAP_PASSWORD` in the deployed
  `compose.yaml`, not in the repository. Never log it or return it in a
  response.
- Store only the Argon2id password hash. Use `spawn_blocking` for hashing and
  verification.
- The admin `set-password` path must verify the current password and must never
  log or return password request parameters.
- Rate-limit failed login attempts per EndpointId.
- Server auth state lives in PostgreSQL (`server_auth` and `clients`). Only the
  private server key remains under the keys directory with `0600`; the keys
  directory uses `0700`.
- File-backed `keys/auth.json` is not read and must not be recreated. Upgrade
  from the file-backed format before this release, or bootstrap a new password
  and re-enroll clients.
- Keep authorization separate from transport encryption.
- Keep PostgreSQL off the public network.
- Run the application process as a non-root user; root is allowed only in the
  short-lived container entrypoint initialization.
- Use minimum filesystem permissions.
- Use least-privilege database roles. Phase 2A temporarily uses one role for
  the application and migrations; split them before production hardening.
- Keep relay tokens and database credentials in environment or secret files.
- Do not expose Docker's socket to clients.
- Do not weaken the whitelist for local development.
- A stolen client key grants that client's access until its EndpointId is
  disabled or removed.

## Client administration

Initial enrollment uses the server bootstrap password:

```text
AIQIEZI_BOOTSTRAP_PASSWORD   # deployed compose.yaml, first startup only
whoami                       # server command, prints the server EndpointId
login                        # client command over ALPN_AIQIEZI_AUTH
change-password              # required after the first login
```

`aiqiezi-server whoami` is read-only, prints only the persistent server
EndpointId, and requires an existing server key. It never prints private key
material.

The first `login` with the bootstrap password returns
`password_change_required` and does not enroll the client. `change-password`
verifies the old password, stores a new Argon2id hash, clears the
must-change state, clears the whitelist, and enrolls the caller's EndpointId.
The caller must use its persistent iroh key; a temporary key would enroll the
wrong identity. After that, the bootstrap value is ignored.

The whitelist is the permanent authorization store in the PostgreSQL `clients`
table. Only enabled rows authorize a connection. File-backed `auth.json` is not
supported and must not be recreated.

Phase 3 adds PostgreSQL-backed client administration over the local control
socket:

```text
aiqiezi-server client-add <endpoint-id> [--label NAME]
aiqiezi-server client-list
aiqiezi-server client-disable <endpoint-id>
aiqiezi-server client-enable <endpoint-id>
aiqiezi-server client-remove <endpoint-id>
```

These commands are not implemented yet. The whitelist is already stored in
PostgreSQL and is managed by the enrollment/password flows until the
administration commands are added.

`set-password` changes the password through the running daemon over the local
control socket. It verifies the current password, stores a new Argon2id hash in
PostgreSQL, and by default clears the `clients` table so every client must
re-enroll. The `--keep-clients` option preserves the whitelist for password-only
rotation.

The `--offline` option is a recovery path for terminal users. It connects to
PostgreSQL, requires the daemon to be stopped, and holds the instance lock. Do
not use the offline path through `docker compose run` while the daemon is
running; the one-off container may not see the daemon's runtime lock. Stop the
daemon first.

Clients generate and persist their own iroh secret key. They never store the
server password.

## Commands

```bash
cargo check --workspace
cargo test --workspace
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
make db-up
make db-migrate
make db-status
make test-db
cargo run -p aiqiezi-server -- start
cargo run -p aiqiezi-server -- whoami
cargo run -p aiqiezi-server -- migrate
cargo run -p aiqiezi-server -- migrate-status
cargo run -p aiqiezi-server -- set-password
cargo run -p aiqiezi-server -- set-password --offline
```

## Source file rules

Every new `.rs`, `.sql`, or `.md` source file must start with the project
license header, using the file path relative to the repository root:

```rust
/*
  relative/path.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/
```

For Markdown use an HTML comment with the same content.

## Testing rules

- Unit-test protocol encoding, pagination, validation, and storage helpers.
- Integration-test PostgreSQL migrations and repository queries against a
  disposable database.
- Test import preflight for skip, register, queued, conflict, missing parents,
  `skip` conflict policy, and automatic conflict renaming.
- Test that import results and logs preserve attempted and existing hashes.
- Test the download queue: claim, complete, failure backoff, interrupted
  `downloading` reset, and re-queueing `failed` or `missing` assets.
- Test import path traversal and empty/control-character names.
- Test asset deduplication, VFS name conflicts, and blob size mismatches.
- Test the client-provider / server-downloader transport end to end.
- Test that all whitelisted clients are used as download providers and that an
  unavailable first provider falls through to the next provider.
- Test that the server does not accept iroh-blobs push requests for import.
- PostgreSQL integration tests are ignored by default so `cargo test` stays
  self-contained. Run them with `make test-db`; CI starts PostgreSQL and runs
  both the unit and integration test passes.
- Test media hash verification.
- Test `server-check` and `media-status` fast/deep summaries, including missing
  blobs, size mismatches, tags without assets, and stored blobs without tags.
- Test `media-list` limits and prefix filtering.
- Test human `media-status` and `media-list` rendering, including fast versus
  deep output, empty listings, truncation, and null asset status.
- Test VFS root/nested listing, file/folder stat, cursor pagination, tree depth,
  dirs-only, counts, missing paths, and non-folder path components.
- Test human VFS rendering for Linux-tree and ASCII output.
- Test whitelist enforcement for allowed, unknown, disabled, and removed
  clients.
- Test bootstrap login, `password_change_required`, password change, restart
  persistence, rate limiting, and weak-password rejection.
- Test online admin `set-password`, `--keep-clients`, stale-password rejection,
  and the offline lock fallback.
- Test that passwords and hashes never appear in logs or responses.
- Test daily log file creation, retention parsing, and stderr fallback.
- Test that JSON and blob connections are rejected for unauthorized peers.
- Test backup/restore procedures for metadata.
- Never require production data or production secrets in tests.

## Agent workflow

1. Read this file and the relevant protocol/schema code.
2. Explain the intended change before large edits.
3. Keep changes scoped.
4. Run formatting, tests, and checks.
5. Report migration requirements, operational impact, and rollback steps.
6. Update this file when a lasting architectural rule changes.
