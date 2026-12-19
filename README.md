# aiqiezi-server

[![CI](https://github.com/gocpicnic/aiqiezi-server/actions/workflows/ci.yml/badge.svg)](https://github.com/gocpicnic/aiqiezi-server/actions/workflows/ci.yml)

Self-hosted server for managing large personal photo and video collections.

Like [PhotoPrism](https://github.com/photoprism/photoprism) and
[Immich](https://github.com/immich-app/immich), it is built for self-hosted
photo libraries, but aiqiezi is built on
[iroh](https://github.com/n0-computer/iroh), with
[iroh-blobs](https://github.com/n0-computer/iroh-blobs) providing native
resumable uploads and downloads. Users can access the server over the network
without a static IP, public domain name, port forwarding, or reverse proxy.

## Why iroh

The target user self-hosts on a home server, NAS, or desktop behind NAT. They
do not have a static public IP, a stable public domain, port forwarding, a
public TLS certificate, or a reverse proxy.

Unlike PhotoPrism-style HTTP deployments, this project uses iroh as the network
layer:

- the backend is addressed by its persistent EndpointId;
- clients connect through iroh JSON;
- media transfers use iroh-blobs;
- direct connections are preferred, with relay fallback;
- no public HTTP listener, domain, or TLS certificate is required.

This is the primary architectural difference from HTTP-first photo servers.

## Target deployment

- single backend;
- Linux home server, NAS, or desktop running Docker Engine with Compose;
- x86_64 (`linux/amd64`) container image;
- no Docker Desktop on macOS or Windows;
- no native server build on Windows or macOS;
- behind NAT;
- dynamic public IP;
- no public domain or port forwarding required;
- optional custom iroh relay and DNS server;
- native CLI and egui GUI clients;
- initial target: one owner/administrator.

## Non-goals

Unless explicitly added later:

- peer-to-peer client synchronization;
- multi-backend or federated operation;
- offline multi-writer conflict resolution;
- public social sharing;
- media editing;
- storing media bytes in PostgreSQL;
- exposing an HTTP API;
- a browser-only client.

## Architecture

```text
CLI / GUI
    |
    | public iroh endpoint
    | JSON + iroh-blobs
    v
aiqiezi-server daemon
    |
    +-- PostgreSQL: metadata only
    +-- content-addressed media storage: photos/videos

server CLI
    |
    | /run/aiqiezi/local.sock
    v
same aiqiezi-server daemon
```

There is one daemon process with two listeners:

- a public iroh endpoint for clients;
- a local Unix control socket for server commands.

Both listeners share the same database pool, media storage, whitelist cache,
and shutdown coordinator. Do not run two daemon processes against the same
database and media store.

The server is the single source of truth. Clients never access PostgreSQL or
the server filesystem directly.

## Main components

- **PostgreSQL**: assets, folders/VFS nodes, tags, server auth state, and the
  client whitelist.
- **Search index (planned)**: a derived Tantivy text index under `data/search`,
  synchronized through a PostgreSQL outbox; PostgreSQL remains authoritative.
- **Media storage**: photos and videos in an iroh-blobs content-addressed
  `FsStore`.
- **iroh JSON**: client control and metadata commands.
- **iroh-blobs**: media upload and download.
- **Authentication**: bootstrap password, login, and password change over
  `/aiqiezi-auth/1`.
- **Whitelist**: authorization by client EndpointId.
- **Local control socket**: local-only server commands over a Unix domain socket.
- **Instance lock**: prevents two daemons from sharing one data directory.

The server stores originals and metadata only. It does not decode, transcode, or
generate thumbnails or previews. The planned client-side `aiqiezi-media`
extractor will send EXIF/dimensions/duration and other properties with import;
the current import carries file-system timestamps and an optional captured
time. Thumbnails are a client-local cache. The server image contains no
image/video codecs or ffmpeg.

## Security model

Initial client enrollment uses a bootstrap password configured on the server:

```text
AIQIEZI_BOOTSTRAP_PASSWORD
```

The first login returns `password_change_required`, and the CLI exits nonzero
in that state. The client must change the password over `/aiqiezi-auth/1`
before it is enrolled. The password change
stores only an Argon2id hash, clears the whitelist, and enrolls the caller's
EndpointId. After that change, the bootstrap value is ignored.

There is no session-token flow. Enrolled clients are identified by their
persistent iroh EndpointId and authorized by the server whitelist.

First enrollment:

```bash
# Set AIQIEZI_BOOTSTRAP_PASSWORD in the deployed compose.yaml first.

# On the server: get the server EndpointId for client configuration
docker compose exec -T aiqiezi-server aiqiezi-server whoami

# On the client
aiqiezi set-server <server-endpoint-id>
aiqiezi start

# In another terminal
aiqiezi login
aiqiezi change-password
aiqiezi whoami
```

`aiqiezi-server whoami` prints the **server** EndpointId.
`aiqiezi whoami` prints the **client** EndpointId.

The auth ALPN is accepted before enrollment. The JSON and blob ALPNs are
accepted only for whitelisted EndpointIds. Clients must perform login and
password change with their persistent iroh secret key; the server enrolls the
EndpointId of the connection.

Phase 3 adds per-client revocation:

```bash
aiqiezi-server client-disable <endpoint-id>
aiqiezi-server client-remove <endpoint-id>
```

These commands are not implemented yet. The whitelist is stored in the
PostgreSQL `clients` table. Individual revocation is not available through
commands yet; running `set-password` without `--keep-clients` clears the
whitelist and requires every client to re-enroll. The whitelist is enforced at
the iroh connection layer and protects both JSON and blob access.

Initial blob access is a trusted-whitelist model: any whitelisted client may
fetch any blob if it knows the content hash. Per-asset ACLs are deferred until
multi-user access is required.

## Administration

Server administration uses a local Unix domain socket:

```text
/run/aiqiezi/local.sock
```

The local control socket is local-only. It is never exposed through iroh or TCP.

The socket and lock file live under `AIQIEZI_RUNTIME_DIR`:

```text
/run/aiqiezi/local.sock
/run/aiqiezi/server.lock
```

For a manually run development server, the Makefile uses `./data/run` if
`AIQIEZI_RUNTIME_DIR` is not set.

Inside Docker, `aiqiezi-server` is the Compose service name. Use `exec` to run
a command in the existing running container:

```bash
docker compose exec aiqiezi-server aiqiezi-server --version
docker compose exec aiqiezi-server aiqiezi-server whoami
docker compose exec aiqiezi-server aiqiezi-server status
docker compose exec aiqiezi-server aiqiezi-server healthcheck
docker compose exec aiqiezi-server aiqiezi-server media-status
docker compose exec aiqiezi-server aiqiezi-server media-status --deep
docker compose exec aiqiezi-server aiqiezi-server media-status --deep --human
docker compose exec aiqiezi-server aiqiezi-server media-list --limit 20
docker compose exec aiqiezi-server aiqiezi-server media-list --human
docker compose exec aiqiezi-server aiqiezi-server vfs-ls / --human
docker compose exec aiqiezi-server aiqiezi-server vfs-tree / --human --depth 3
docker compose exec aiqiezi-server aiqiezi-server vfs-stat /2024/photo.jpg --human
docker compose exec aiqiezi-server aiqiezi-server vfs-count / --human
docker compose exec -it aiqiezi-server aiqiezi-server set-password
docker compose exec aiqiezi-server aiqiezi-server shutdown
```

`whoami` is read-only and prints only the server EndpointId. It requires the
persistent server key to exist; start the server once before using it.

Do not add the `run` subcommand to these commands. `docker compose run` starts
a separate one-off container and is only used for one-shot operations such as
`migrate`.

`shutdown` exits the process; with the Compose restart policy Docker may start
it again. Use `docker compose stop aiqiezi-server` when it should stay stopped.

`whoami`, `status`, `healthcheck`, `media-status`, `media-list`, `vfs-ls`,
`vfs-tree`, `vfs-stat`, `vfs-count`, `set-password`, `shutdown`, `migrate`,
and `migrate-status` are implemented.
`whoami` prints only the server EndpointId and requires an existing server key.
Bootstrap login, `change-password`, Argon2id password storage, and the EndpointId
firewall are implemented. `status` reports live database and migration state,
and `healthcheck` fails when PostgreSQL is unreachable or migrations are
pending.

`media-status` reports PostgreSQL asset counts, the download queue, tag counts,
and media-store health. `--deep` also probes every tagged/stored blob and
cross-checks completed assets for missing blobs, size mismatches, tags without
assets, and stored blobs without a persistent `blob:` tag. The deep scan is
O(number of tags and blobs), so use it for diagnostics rather than continuous
monitoring. The iroh-blobs `FsStore` may create internal `auto-*` tags; use
`store.blob_tags` for the persistent media-tag count.

`media-list` is a local-only operator command that lists tag names, hashes,
formats, blob status, and matching database asset status. It defaults to the
`blob:` prefix and a limit of 50; use `--prefix ""` to include internal tags and
`--limit` up to 1000. Detailed hash lists and the media path are not exposed
through the authenticated JSON protocol.

JSON is the default for both commands. Add `--human` for an operator-oriented
summary or table. `media-status --human` prints health, asset counts, queue
state, store statistics, and consistency counters. `media-list --human` prints
a compact tag table with size, blob status, and database asset status.

The authenticated JSON command `server-check` returns the same aggregate
diagnostics without hash lists or filesystem paths. It accepts
`{"deep": true}`. The CLI wrapper is planned for the next client milestone.

The client whitelist is stored in PostgreSQL. The `client-add`, `client-list`,
`client-disable`, `client-enable`, and `client-remove` commands are deferred.

The daemon owns all writes. Client whitelist changes take effect for subsequent
connections without restarting the daemon.

### Change the server password

Change the password without stopping the daemon:

```bash
docker compose exec -it aiqiezi-server aiqiezi-server set-password
```

The command sends the change to the running daemon over the local control
socket. It verifies the current password and updates PostgreSQL immediately. By
default all enrolled clients are cleared and must authenticate again with the
new password. To keep existing enrolled clients authorized:

```bash
docker compose exec -it aiqiezi-server aiqiezi-server set-password --keep-clients
```

The offline path still exists for recovery when the daemon is stopped:

```bash
docker compose stop aiqiezi-server
docker compose run --rm -it aiqiezi-server aiqiezi-server set-password --offline
docker compose up -d aiqiezi-server
```

`--offline` holds the instance lock and should only be used while the daemon is
stopped. Use `docker compose exec`, not `docker compose run`, for the online
path. NAS and Compose users normally use `change-password` from the client
instead and do not need a terminal on the server host.

PostgreSQL is required. The daemon connects to `AIQIEZI_DATABASE_URL`, refuses
to start when migrations are pending, and applies schema changes only when
`AIQIEZI_AUTO_MIGRATE=true` (development only). Apply migrations with the
daemon stopped:

```bash
docker compose stop aiqiezi-server
docker compose run --rm aiqiezi-server migrate
docker compose up -d aiqiezi-server
```

`aiqiezi-server migrate-status` reports applied and pending versions without
changing the database.

0.13.0 squashed the schema to four files; 0.14.0 adds
`0005_asset_times.sql`. A 0.12.0 database is not compatible with either
baseline; recreate the database (and reimport media) instead of editing an
already-applied migration.

## Import

The client command is `aiqiezi import <path>` and accepts either a file or a
directory. The client imports the file into its local iroh-blobs `FsStore`,
computes the BLAKE3 hash, creates a persistent `import/<hash>` tag, and sends
the content hash, VFS path, size, MIME type, source timestamps, and optional
captured time to the server over `/aiqiezi-json/1`. The client returns as soon
as PostgreSQL accepts the request; it does not wait for the blob transfer.

The asset stores canonical times for the content hash:

```text
captured_at          EXIF/video capture time, when the client extracts it
source_created_at    earliest file-system creation time
source_modified_at   earliest file-system modification time
search_time          generated fallback: captured -> created -> modified -> import time
time_source          which fallback was used
```

VFS nodes store paths only. They do not duplicate file times. Importing the
same content at another path updates the asset’s canonical times and adds a new
VFS occurrence; it does not create a second media item.

The server is the iroh-blobs consumer. Its background download manager uses
`Downloader` against all whitelisted clients. The provider order is the client
that created the asset first, followed by the remaining whitelist in shuffled
order; if the preferred client is offline or lacks the blob, the downloader
falls through to the next providers. It does not accept iroh-blobs push requests
for imports.

`AIQIEZI_DOWNLOAD_CONCURRENCY` controls how many assets the download manager
processes concurrently. The default is `8`; values above `64` are clamped to
`64`, while invalid, zero, or negative values fall back to `8`. The effective
value is logged at startup and as the download manager starts. Raise it for
low-latency local networks and lower it when the server storage is the
bottleneck.

The manager claims up to 1024 due assets in one PostgreSQL update and buffers
them in memory. The configured concurrency is the number of active transfers;
the rest wait in the buffer. Successful downloads are sent to a completion
writer that records them in batches: it flushes every 5 seconds, or sooner
when 128 completions accumulate. Claim, completion, and failure writes remain
at-least-once; a crash or shutdown before a completion batch is flushed returns
those rows to `pending` on the next startup.

The server preflight uses PostgreSQL `assets.storage_status` and the VFS path.
It does not query the blob store on a normal import check:

- same path and same content, storage status `complete`: skip;
- content complete but the path is missing: register the VFS node only;
- content absent, `pending`, `failed`, or `missing`: insert or re-queue the
  asset with `pending`, insert the VFS node, and return `queued`;
- same path with different content: `conflict`.

Import accepts an optional `conflict_policy`:

- `error` (default): return `conflict` and keep the existing path;
- `skip`: keep the existing content and report `skip`;
- `rename`: keep the existing path and import the new content at the next free
  sibling name, such as `/Pictures/a (1).jpg`.

Renamed results report the actual path, the attempted hash in `content_hash`,
the existing hash in `existing_content_hash`, and a `renamed from ...` message.

`assets.storage_status` is `pending`, `downloading`, `complete`, `failed`, or
`missing`. The download manager claims due `pending` and `failed` rows with
`FOR UPDATE SKIP LOCKED`, verifies the BLAKE3 hash and size, creates the
persistent `blob:<hash>` tag, and marks the asset `complete` with
`downloaded_at`. A `downloading` row has been claimed by the manager; it may be
actively transferring or still waiting in the in-memory buffer. Failures record
`last_error` and retry with a 30-second to 1-hour exponential backoff. On
startup, interrupted `downloading` rows are reset to `pending`. `missing` rows
are re-queued by a later import or an explicit reconciliation; they are not
downloaded automatically.

The client keeps its `import/<hash>` tag while the asset is queued and removes
it when the server reports `skip` or `register`. The source file must remain
unchanged and the client daemon must stay running until the download finishes,
because the client imports local files by reference (`TryReference`).

Directories are walked by the client. Folders are sent before their files, and
one JSON `import` request handles one entry. Entries are submitted
sequentially, and each file is queued independently for background download.

Each verified blob receives a persistent `blob:<hash>` tag. The server does
not run automatic garbage collection; these tags are registration/audit
metadata, and cleanup is an explicit maintenance action. Metadata lives in
`assets` (unique content hash) and `vfs_nodes` (one active node per parent and
name).

## VFS inspection

The authenticated JSON commands `vfs-ls`, `vfs-tree`, `vfs-stat`, and
`vfs-count` read the PostgreSQL VFS directly. They are the replacement for the
old `aiqiezi-p2p` document-based commands:

```text
vfs-ls      list one folder or describe one file
vfs-tree    recursively list a folder
vfs-stat    show one node and its asset metadata and canonical times
vfs-count   count folders, files, and total file bytes
```

VFS nodes are path-only. File times are canonical asset properties, not
per-path values; `vfs-stat` reads them from the linked asset.

`vfs-ls` uses a name cursor and a default limit of 200 entries. `vfs-tree`
defaults to depth 3 and 5000 entries; both limits are configurable. Only active
`vfs_nodes` rows are returned.

The same operations are available as server-local commands. JSON is the
default output:

```bash
docker compose exec aiqiezi-server aiqiezi-server vfs-ls /
docker compose exec aiqiezi-server aiqiezi-server vfs-tree / --depth 5
```

Add `--human` for an operator-friendly rendering. `vfs-tree --human` uses
Unicode tree characters; add `--ascii` when the terminal cannot render them.
`vfs-ls --human` follows the old `aiqiezi-p2p` `d`/`f` prefix style and adds
file size and storage status:

```text
/
d  /2024
f  /README.txt  2.0 KiB  complete
```

The JSON commands are the canonical interface for the CLI and agents. Human
output is presentation-only and is rendered from the JSON response.

## Search

Search is a first-class feature. The planned Phase 6 design uses a derived
Tantivy index; PostgreSQL remains the sole source of truth. Search is not
implemented yet.

- One search result represents one asset, with its active VFS paths resolved
  from PostgreSQL. Active filenames and full VFS paths are searchable; labels,
  description, and client-supplied camera/property text are added when those
  metadata tables exist.
- Queries must be at least 2 characters. Matching is case-insensitive substring
  search over normalized text using bigram n-grams, so inputs such as `ab`,
  `20`, and `26` work. Separate word/`jieba-rs` tokens provide relevance
  ranking for Chinese and English.
- Multiple query terms are ANDed. Filters for date (`search_time`), size, MIME,
  storage status, and labels are structured fields, not text search.
- PostgreSQL `search_outbox` rows are written in the same transaction as
  import, VFS, metadata, and property changes. A background worker updates the
  Tantivy index in batches; writes are expected to be much less frequent than
  reads.
- Local-only `search-status` and `search-rebuild` commands maintain and inspect
  the index. The index is rebuildable from PostgreSQL and is not authoritative.
- Do not add PostgreSQL FTS or `pg_trgm` search indexes.

## Logging

The server logs to stderr and to daily rolling files:

```text
<AIQIEZI_DATA_DIR>/logs/aiqiezi-server.YYYY-MM-DD.log
```

Production uses `/data/logs`, which is bind-mounted from `./logs` beside
`compose.yaml`. Logs remain available after container recreation.

- `AIQIEZI_LOG_LEVEL` controls the filter; default is `info`.
- `AIQIEZI_LOG_MAX_FILES` controls daily-file retention; default is 10,
  maximum 365.
- File logs disable ANSI colors; stderr retains terminal colors.
- If the log directory is not writable, the server warns and continues with
  stderr logging only.

Useful commands:

```bash
docker compose exec aiqiezi-server \
  tail -f "/data/logs/aiqiezi-server.$(date +%F).log"

docker compose logs -f aiqiezi-server
```

Import results, download attempts, authentication events, database errors,
and startup/shutdown messages are recorded in the file.

## Data layout

Production data lives outside the repository, beside the deployed
`compose.yaml`:

```text
/mnt/data/aiqiezi-server/   # example deployment directory
├── compose.yaml
├── postgres/           # PostgreSQL data directory
├── data/               # AIQIEZI_DATA_DIR
│   ├── keys/
│   │   └── secret_key.bin  # server identity; auth state is in PostgreSQL
│   ├── media/
│   │   ├── blobs.db
│   │   ├── data/       # content-addressed blob files
│   │   └── temp/       # transient import staging
│   ├── config/
│   ├── logs/
│   └── search/         # derived Tantivy index (planned; rebuildable)
├── run/                # local control socket and instance lock
└── backups/
```

The Compose file uses relative paths (`./data`, `./run`, `./postgres`), so the
data directories stay beside `compose.yaml` regardless of the deployment path.
`/mnt/data/aiqiezi-server` is the example used by the manual deployment. The
container entrypoint creates the `data/` subdirectories and the runtime
directory on first start; no manual directory creation is required.

The server uses the aiqiezi `iroh-blobs` fork. `AIQIEZI_MEDIA_SHARD_DEPTH`
selects the optional directory layout under `data/media/data`:

```text
AIQIEZI_MEDIA_SHARD_DEPTH=0 (default)   data/media/data/<hash>.data
AIQIEZI_MEDIA_SHARD_DEPTH=2             data/media/data/ab/cd/<hash>.data
```

The depth must match the on-disk layout. Keep `0` for an existing flat store.
A new empty store may start with `2`. To migrate an existing store, stop the
daemon, back it up, run the fork's `shard-migrate` example with the target
depth, then start the server with the same depth. PostgreSQL metadata does not
change. Sharding is a local path layout only; clients may use flat or sharded
local stores and the wire protocol is unchanged.

PostgreSQL stores metadata only. Back up PostgreSQL and
`data/keys/secret_key.bin` together; media bytes remain in the content-addressed
media tree. The derived `data/search` Tantivy index can be rebuilt from
PostgreSQL; including it in backups only shortens recovery.

File-backed `data/keys/auth.json` is no longer imported. If upgrading from a
release that used it, migrate with the previous release first; otherwise use the
bootstrap password and re-enroll clients. Back up PostgreSQL before any auth
migration or rollback.

Runtime-only files:

```text
/run/aiqiezi/local.sock
/run/aiqiezi/server.lock
```

For local development, set `AIQIEZI_RUNTIME_DIR=./data/run` or let the
Makefile use that fallback.

The iroh secret key must be backed up. Losing it changes the backend EndpointId
and requires every client to be reconfigured. Auth state lives in PostgreSQL;
restore the database backup or use a bootstrap-password reset if it is lost.

## Development

```bash
cargo check --workspace
cargo test --workspace
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
```

Or use the Makefile. The development PostgreSQL listens on `127.0.0.1:55432`:

```bash
make db-up
make db-migrate
export AIQIEZI_BOOTSTRAP_PASSWORD='ChangeMe-123!'
make run       # build and run the server
```

`make db-up` uses `postgres:17`. If that image is unavailable locally, override
it with `make db-up POSTGRES_IMAGE=postgres:15`.

While the server is running, use another terminal:

```bash
make status
make healthcheck
make shutdown
```

Other useful targets: `make help`, `make db-down`, `make db-status`,
`make test-db`, `make run-debug`, `make build-static`, `make version`,
`make fmt`, `make check`, `make test`, `make clippy`, and `make ci`.

`make build` and `make build-static` set `BUILD_DATE`, which is embedded in
the binary. Check it with:

```bash
make version
# aiqiezi-server 0.12.0 (build 20261207092859)
```

Run the daemon manually:

```bash
AIQIEZI_DATABASE_URL='postgres://aiqiezi:aiqiezi-dev@127.0.0.1:55432/aiqiezi' \
AIQIEZI_BOOTSTRAP_PASSWORD='ChangeMe-123!' \
AIQIEZI_RUNTIME_DIR='./data/run' \
  cargo run -p aiqiezi-server -- start
```

The Makefile does the same and falls back to `./data/run` when
`AIQIEZI_RUNTIME_DIR` is unset. On first start the server creates `keys/secret_key.bin` and stores the
bootstrap password hash and must-change state in PostgreSQL. The server connects to PostgreSQL and refuses to start
until migrations are current; run `make db-migrate` first.

Before the client CLI exists, the development example can exercise the auth
protocol against a running server:

```bash
AIQIEZI_PASSWORD='...' AIQIEZI_NEW_PASSWORD='...' \
  cargo run -p aiqiezi-server --example auth_client -- \
  --server-id <server-endpoint-id> \
  --data-dir ./data/auth-client flow
```

## Container image

The server binary is built outside Docker as a static musl binary:

```bash
make docker-push
```

The build reads the manual semantic version from Cargo metadata and adds the
UTC build timestamp, for example:

```text
ghcr.io/gocpicnic/aiqiezi-server:v0.12.0
ghcr.io/gocpicnic/aiqiezi-server:v0.12.0-20261207092859
```

The build also tags the same image as:

```text
ghcr.io/gocpicnic/aiqiezi-server:latest
```

The Compose file uses `latest` for simple NAS upgrades. Keep the semantic and
dated tags for rollback.

Use `make docker-save` when the remote server cannot pull from GHCR. The saved
archive contains the semantic, dated, and `latest` tags. See
[deploy/README.md](deploy/README.md#offline-upgrade-runbook) for the full
export, copy, load, recreate, verify, and rollback procedure.

Pushing a `v*` tag runs the GitHub Actions release workflow. It builds the
offline image archive and publishes these GHCR tags:

```text
ghcr.io/gocpicnic/aiqiezi-server:vX.Y.Z
ghcr.io/gocpicnic/aiqiezi-server:vX.Y.Z-YYYYMMDDHHMMSS
ghcr.io/gocpicnic/aiqiezi-server:latest
```

Release assets are uploaded before the GHCR push, so the offline archive
remains available if the registry push fails. A failed GHCR push fails the
workflow and must be retried.

The GHCR package may be private. To pull it on a server, authenticate first or
make the package public in its GitHub package settings.

If the release workflow fails while pushing with `permission_denied`, grant
this repository write access to the existing package under the package's
**Manage Actions access** settings, or add a `GHCR_TOKEN` Actions secret with
`write:packages`. The workflow uses `GHCR_TOKEN` when it is present.

The release includes:

```text
aiqiezi-server-X.Y.Z-linux-amd64.tar.gz
compose.yaml
SHA256SUMS
```

Load the archive on a NAS or offline host:

```bash
gunzip -c aiqiezi-server-X.Y.Z-linux-amd64.tar.gz | docker load
docker compose up -d
```

The archive contains the version, dated version, and `latest` tags.

The runtime image uses Debian slim because the container entrypoint needs a
shell, `tini`, and `gosu`. Rust compilation still happens outside Docker.

The entrypoint starts as root only long enough to:

1. create the app-owned data directories,
2. change ownership of those directories,
3. drop privileges,
4. start the server as `AIQIEZI_UID:AIQIEZI_GID`.

Default UID/GID:

```text
AIQIEZI_UID=1000
AIQIEZI_GID=1000
```

Users with a different host UID/GID set `AIQIEZI_UID` and `AIQIEZI_GID` in
the deployed `compose.yaml`. No setup script is required.

Initial target is `linux/amd64` on a Linux Docker Engine host. ARM64 support is
deferred until there is a real ARM deployment target. Docker Desktop on macOS
or Windows and native server builds on those platforms are not supported.

Production Compose instructions are in [deploy/README.md](deploy/README.md).
The stack uses host networking for the server, a private bridge network for
PostgreSQL, and mounts the media, keys, config, and PostgreSQL data
directories.

## Status

Phase 1, Phase 1B, bootstrap authentication, and the Phase 2 PostgreSQL
foundation are implemented:

- persistent EndpointId key
- relay, DNS, and optional bind-address configuration
- SIGINT/SIGTERM shutdown with router and endpoint cleanup
- versioned JSON protocol envelopes in `aiqiezi-proto`
- JSON Lines `server-info`, `server-check`, `status`, `vfs-ls`, `vfs-tree`,
  `vfs-stat`, `vfs-count`, and `ping` commands over `/aiqiezi-json/1`
- bootstrap password login and `change-password` over `/aiqiezi-auth/1`
- Argon2id password storage, must-change state, login rate limiting, and
  EndpointId whitelist enforcement at the iroh firewall
- exclusive daemon instance lock
- local Unix control socket with restrictive permissions
- read-only `whoami` command for the server EndpointId
- `status`, `healthcheck`, `media-status`, `media-list`, `set-password`, and
  `shutdown` admin commands
- PostgreSQL connection pool and explicit `migrate` / `migrate-status` commands
- `clients` schema and repository groundwork
- `assets` and `vfs_nodes` schema with hash deduplication and active-path
  uniqueness
- `assets.storage_status` download queue, `downloaded_at`, retry backoff, and
  PostgreSQL-only import preflight
- iroh-blobs media store, all-whitelist client-provider downloads, and the
  asynchronous `import` JSON command
- persistent `blob:<hash>` tags, media-store health checks, and deep
  asset/blob consistency diagnostics
- PostgreSQL-backed VFS listing, tree, stat, and count commands with JSON and
  human renderings
- database-aware `status` and `healthcheck`, including pending-migration refusal
- Docker runtime image, Compose stack with PostgreSQL, and production
  deployment guide
- in-process transport, import, media-download, and lock/local control tests

The remaining domains are tags/albums, the Phase 6 Tantivy search index and
`asset-search` command, asset read APIs, and Phase 3 client administration.
Search is a first-class feature; its architecture is decided around a derived
Tantivy index rather than PostgreSQL FTS or `pg_trgm`. Thumbnails and media
property extraction are client-side; the server does not run media jobs. Client
authorization is PostgreSQL-backed and bootstrap-enrolled. Next phase: the
remaining Phase 2.4 domain tables, Phase 6 search, and Phase 3 administration
commands.

## Documentation

- [AGENTS.md](AGENTS.md): implementation rules for AI coding agents
- [SECURITY.md](SECURITY.md): vulnerability reporting policy
- [docs/implementation_plan.md](docs/implementation_plan.md): staged server implementation plan
- [deploy/README.md](deploy/README.md): production Docker Compose deployment
- [docs/branch-protection.md](docs/branch-protection.md): repository branch protection
- `docs/architecture.md`: deeper architecture notes
- `docs/protocol.md`: iroh JSON command definitions
- `docs/database.md`: schema and migration notes
