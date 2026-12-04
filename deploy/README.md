<!--
  deploy/README.md
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
-->

# Production deployment

The current server provides the iroh endpoint, bootstrap password
authentication, EndpointId whitelist enforcement, the local control socket, and
PostgreSQL schema migrations. PostgreSQL is part of the stack and is required
for the server to start.

Deployment uses one self-contained `compose.yaml`. The deployed file contains
secrets, so set it to mode `0600` and never commit it.

## Supported host

- Linux host with Docker Engine and Compose v2.
- `linux/amd64` server image.
- Host networking for the server service.
- PostgreSQL 17 on a private bridge network, published on `127.0.0.1:5432`.
- Docker Desktop on macOS or Windows is not supported.
- ARM64 hosts are not supported yet.

## Build and publish the image

Build the static binary and image on a development machine:

```bash
make docker-push
```

`APP_VERSION` is read from the `aiqiezi-server` Cargo package version. Every
build tags the semantic version, a dated image, and `latest`:

```text
ghcr.io/gocpicnic/aiqiezi-server:v0.10.2
ghcr.io/gocpicnic/aiqiezi-server:v0.10.2-<YYYYMMDDHHMMSS>
ghcr.io/gocpicnic/aiqiezi-server:latest
```

The Compose file uses `latest` for simple NAS upgrades. Keep the semantic and
dated tags for rollback. `make docker-push` publishes all three tags. To refresh only `latest`:

```bash
make docker-push-latest
```

If the server cannot pull from GHCR, save and copy the image instead:

```bash
make docker-save
# copy the exact generated tag from the output
sha256sum imagefiles/aiqiezi-server-<version>-<build-date>.tar
scp imagefiles/aiqiezi-server-<version>-<build-date>.tar user@server:/home/user/aiqiezi-images/
```

On the remote server:

```bash
sha256sum /home/user/aiqiezi-images/aiqiezi-server-<version>-<build-date>.tar
docker load -i /home/user/aiqiezi-images/aiqiezi-server-<version>-<build-date>.tar
```

The saved archive contains the semantic tag, the dated tag, and `latest`.

## Offline upgrade runbook

Use this when the server cannot reach GHCR reliably.

### 1. Build and export on the development machine

```bash
cd aiqiezi-server
make docker-image
```

This creates semantic, dated, and `latest` tags. Export all three:

```bash
IMAGE=ghcr.io/gocpicnic/aiqiezi-server
TAG=v0.10.2-<YYYYMMDDHHMMSS>
ARCHIVE=imagefiles/aiqiezi-server-${TAG}.tar

mkdir -p imagefiles
docker save -o "$ARCHIVE" \
  "${IMAGE}:v0.10.2" \
  "${IMAGE}:${TAG}" \
  "${IMAGE}:latest"

sha256sum "$ARCHIVE"
```

### 2. Copy to the server

```bash
scp "$ARCHIVE" \
  user@server:/home/user/aiqiezi-images/
```

Verify the checksum on both sides before loading.

### 3. Load and recreate

On the server:

```bash
docker load -i /home/user/aiqiezi-images/aiqiezi-server-<tag>.tar
```

Use the existing Compose project, compose file, and container name:

```bash
COMPOSE_PROJECT=aiqiezi-server-manual
COMPOSE_FILE=/mnt/data/aiqiezi-server/compose.yaml
COMPOSE_DIR=/mnt/data/aiqiezi-server
CONTAINER=aiqiezi-server-manual

# Start PostgreSQL first and wait until it is healthy.
docker compose \
  -p "$COMPOSE_PROJECT" \
  -f "$COMPOSE_FILE" \
  --project-directory "$COMPOSE_DIR" \
  up -d postgres

# Migrations are a one-shot step with the daemon stopped.
docker compose \
  -p "$COMPOSE_PROJECT" \
  -f "$COMPOSE_FILE" \
  --project-directory "$COMPOSE_DIR" \
  stop aiqiezi-server

docker compose \
  -p "$COMPOSE_PROJECT" \
  -f "$COMPOSE_FILE" \
  --project-directory "$COMPOSE_DIR" \
  run --rm aiqiezi-server migrate

# Persistent daily logs. The template mounts `./logs:/data/logs`. Deployments
# that mount the whole data directory (`./data:/data`) already persist logs
# under data/logs.
mkdir -p "$COMPOSE_DIR/logs"

docker compose \
  -p "$COMPOSE_PROJECT" \
  -f "$COMPOSE_FILE" \
  --project-directory "$COMPOSE_DIR" \
  up -d --force-recreate --pull never
```

`--pull never` is intentional: the image was copied locally, so Compose must
not try a slow or unavailable registry.

Do not run migrations while the daemon is running. The one-off container may
not see the daemon's instance lock, so the lock is not a safety barrier.
Always stop the server before running migrations.

Do not use `docker compose down -v`; the data directories are bind-mounted and
must be preserved.

### 4. Verify

Wait for health, then check:

```bash
docker inspect "$CONTAINER" \
  --format 'image={{.Image}} status={{.State.Status}} health={{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}'

docker exec "$CONTAINER" aiqiezi-server --version

docker exec "$CONTAINER" aiqiezi-server status | jq \
  '{ok, version:.data.version, build_date:.data.build_date,
    database:.data.database, migrations:.data.migrations,
    enabled_clients:.data.enabled_clients}'

docker exec "$CONTAINER" aiqiezi-server healthcheck | jq \
  '{ok, checks:.data.checks}'

docker exec "$CONTAINER" aiqiezi-server media-status --deep | jq \
  '{ok, media:.data.media, database:.data.database,
    store:.data.store, consistency:.data.consistency}'

docker exec "$CONTAINER" aiqiezi-server media-list --limit 5 | jq \
  '{ok, total_matched:.data.total_matched, returned:.data.returned,
    truncated:.data.truncated, tags:.data.tags}'

docker exec "$CONTAINER" aiqiezi-server vfs-count / | jq \
  '{ok, path:.data.path, folders:.data.folders, files:.data.files,
    total_bytes:.data.total_bytes}'

docker exec "$CONTAINER" aiqiezi-server vfs-ls / --limit 10 | jq \
  '{ok, path:.data.path, entries:.data.entries,
    next_cursor:.data.next_cursor, truncated:.data.truncated}'

docker exec "$CONTAINER" sh -c \
  'ls -l /data/logs && tail -n 5 /data/logs/aiqiezi-server.*.log'

docker exec "$CONTAINER" ls -la /run/aiqiezi
```

Expected:

- container status `running` and health `healthy`;
- `version` is the semantic version;
- `build_date` is the exact build timestamp;
- `database.status` is `ok`;
- `migrations.status` is `current`;
- `healthcheck` returns `ok: true` with `checks.database: ok`;
- `media-status --deep` returns `ok: true`; the consistency counters are all
  zero for a healthy archive;
- `vfs-ls /` and `vfs-count /` return `ok: true` with the expected tree;
- `/data/logs/aiqiezi-server.YYYY-MM-DD.log` exists and contains startup lines;
- `enabled_clients` is unchanged;
- `local_socket` is `ok`;
- `/run/aiqiezi/local.sock` exists;
- `admin.sock` is absent.

### 5. Rollback

Keep the previous semantic and dated tags. To roll back, load the previous
archive if necessary, point the Compose image at the previous tag, and recreate
the container with the same bind mounts.

```bash
docker load -i /home/user/aiqiezi-images/aiqiezi-server-<previous-tag>.tar
docker compose -p "$COMPOSE_PROJECT" -f "$COMPOSE_FILE" \
  --project-directory "$COMPOSE_DIR" \
  up -d --force-recreate --pull never
```

Do not remove the PostgreSQL service or its data directory during a server
image rollback. Migrations are forward-only; keep them additive so the
previous image can still read the schema. `aiqiezi-server migrate-status`
shows the applied versions.

## Release image archive

Tagged releases publish an offline image archive, a `compose.yaml` template, and
`SHA256SUMS` on the GitHub Release page.

Download the archive and checksum file, verify them, then load the image:

```bash
sha256sum -c SHA256SUMS
gunzip -c aiqiezi-server-X.Y.Z-linux-amd64.tar.gz | docker load
```

The archive restores the version, dated version, and `latest` tags. The current
`compose.yaml` uses `latest`, so it works without editing the image line.

If the release is available in GHCR, pulling is simpler:

```bash
docker login ghcr.io
docker compose pull aiqiezi-server
docker compose up -d aiqiezi-server
```

The GHCR package may be private. Use a GitHub token with package read access
when prompted, or make the package public in its GitHub package settings.

If GHCR is unavailable, use the release archive; it is the guaranteed
distribution format.

## Deploy on the remote server

Create the deployment directory and copy `compose.yaml`:

```bash
DEPLOY_DIR=/mnt/data/aiqiezi-server
mkdir -p "$DEPLOY_DIR"
cd "$DEPLOY_DIR"
cp /path/to/aiqiezi-server/compose.yaml .
chmod 600 compose.yaml
```

Keep `compose.yaml` and the data directories together. The Compose volumes are
relative to this directory, so PostgreSQL data stays at
`/mnt/data/aiqiezi-server/postgres` rather than in a separate location.

Edit `compose.yaml` directly. Replace every placeholder value, especially:

```text
AIQIEZI_UID
AIQIEZI_GID
AIQIEZI_BOOTSTRAP_PASSWORD
POSTGRES_PASSWORD
AIQIEZI_DATABASE_URL
```

`AIQIEZI_DATABASE_URL` must use the same PostgreSQL password as
`POSTGRES_PASSWORD`. Use a URL-safe password, or percent-encode reserved
characters. A generated hexadecimal password is simplest.

Phase 2A uses one PostgreSQL role for the application and migrations. Split
the application and migration roles when the schema and deployment tooling are
mature.

`AIQIEZI_BOOTSTRAP_PASSWORD` is used only when no password hash exists. It must
meet the password policy: 8-128 characters with uppercase, lowercase, digit,
and special character. The first client login must change it. After that
change, the value is ignored.

The default image is:

```text
ghcr.io/gocpicnic/aiqiezi-server:latest
```

For a pinned deployment, replace it with the exact dated tag printed by the
build.

If using GHCR:

```bash
docker login ghcr.io
docker compose pull postgres aiqiezi-server
```

Validate, start PostgreSQL, migrate, then start the server:

```bash
docker compose config
docker compose up -d postgres

# Upgrades only: stop the daemon before the one-shot migration.
docker compose stop aiqiezi-server
docker compose run --rm aiqiezi-server migrate

docker compose up -d
docker compose ps
```

The server uses host networking. PostgreSQL is reachable on
`127.0.0.1:5432` and is not exposed beyond loopback.

## First client enrollment

Get the server EndpointId for the client configuration:

```bash
docker compose exec -T aiqiezi-server aiqiezi-server whoami
```

On the client, configure the server EndpointId and start the local daemon:

```bash
aiqiezi set-server <server-endpoint-id>
aiqiezi start
```

In another terminal, log in with `AIQIEZI_BOOTSTRAP_PASSWORD` and change it:

```bash
aiqiezi login
aiqiezi change-password
```

The first login returns `password_change_required` and exits nonzero; it does
not grant access. The password change enrolls the client EndpointId in the
server whitelist. No terminal on the server host is required.

Do not edit `keys/auth.json` manually. Use `change-password` from a client or
the server-side `set-password` command.

Change the password without stopping the daemon:

```bash
docker compose exec -it aiqiezi-server aiqiezi-server set-password
```

The command uses the running daemon's local control socket, so there is no downtime.
By default it clears the client whitelist; every client must authenticate again
with the new password. Add `--keep-clients` to keep existing clients enrolled.

If the password is lost, stop the server, remove
`/mnt/data/aiqiezi-server/keys/auth.json`, set a new
`AIQIEZI_BOOTSTRAP_PASSWORD` in `compose.yaml`, and start the server again.
This clears the whitelist; every client must enroll again.

Alternatively, terminal users can run the offline command while the server is
stopped:

```bash
docker compose stop aiqiezi-server
docker compose run --rm -it aiqiezi-server aiqiezi-server set-password --offline
docker compose up -d aiqiezi-server
```

Do not use the offline command through `docker compose run` while the daemon is
running. The one-off container has a separate runtime directory and cannot see
the daemon's instance lock.

## Verify the daemon

```bash
docker compose exec aiqiezi-server aiqiezi-server --version
docker compose exec aiqiezi-server aiqiezi-server whoami
docker compose exec aiqiezi-server aiqiezi-server status
docker compose exec aiqiezi-server aiqiezi-server healthcheck
docker compose exec -it aiqiezi-server aiqiezi-server set-password
```

`aiqiezi-server` is the Compose service name. `docker compose exec` runs the
command in the existing running container; `docker compose run` starts a
separate one-off container.

Logs:

```bash
docker compose logs -f aiqiezi-server
```

Stop the service cleanly:

```bash
docker compose stop aiqiezi-server
```

The local control socket `shutdown` command also stops the process cleanly, but the
Compose restart policy will start the container again. Use `docker compose
stop` when the service should remain stopped.

The local control socket is inside the container at `/run/aiqiezi/local.sock` and is
not exposed over TCP or iroh.

## Update and rollback

The default Compose file uses `latest`. Stop the daemon before migrations, run
the one-shot migration, then recreate the server:

```bash
docker compose pull aiqiezi-server
docker compose stop aiqiezi-server
docker compose run --rm aiqiezi-server migrate
docker compose up -d aiqiezi-server
```

For an offline image transfer:

```bash
docker load -i /tmp/aiqiezi-server-<tag>.tar
docker compose stop aiqiezi-server
docker compose run --rm aiqiezi-server migrate
docker compose up -d --force-recreate aiqiezi-server
```

Rollback by changing the image line in `compose.yaml` to the previous dated tag,
then pulling or loading that image and recreating the container. Keep the
PostgreSQL service and its data directory in place. Migrations are
forward-only; keep them additive so the previous image can still read the
schema. An image rollback does not roll back database migrations.

## Data layout

Application data is mounted relative to the deployment directory, which is the
directory containing `compose.yaml`:

```text
./media    -> /data/media
./keys     -> /data/keys
./config   -> /data/config
./postgres -> /var/lib/postgresql/data
```

For the example deployment, `./postgres` resolves to
`/mnt/data/aiqiezi-server/postgres`. Keep the data directories beside the
Compose file regardless of the deployment path.

`./media` is the iroh-blobs `FsStore` root. It contains content-addressed
`data/<hash>.data` files, outboards, and `blobs.db`. Do not edit or reorganize
it manually. The server does not run automatic garbage collection; imports
create `blob:<hash>` tags as registration/audit metadata, and cleanup is an
explicit maintenance action.

`assets.storage_status` records whether a registered blob is `complete` or
`missing`, and `downloaded_at` records the successful download time. Import
preflight reads this state from PostgreSQL. A future explicit reconciliation
command will mark physically missing blobs as `missing`.

The entrypoint creates and chowns only the application directories. PostgreSQL
data is owned by the official `postgres` image. Do not chown or touch it from
the server entrypoint. If PostgreSQL reports a data-directory permission error,
a one-time host-side `chown 999:999 /mnt/data/aiqiezi-server/postgres` is
acceptable.

## Backup and restore

Back up PostgreSQL and the keys together:

```bash
DEPLOY_DIR=/mnt/data/aiqiezi-server
mkdir -p "$DEPLOY_DIR/backups"

docker compose exec -T postgres \
  pg_dump -U aiqiezi -d aiqiezi -Fc \
  > "$DEPLOY_DIR/backups/aiqiezi-$(date -u +%Y%m%d%H%M%S).dump"

tar -C "$DEPLOY_DIR" -czf \
  "$DEPLOY_DIR/backups/keys-$(date -u +%Y%m%d%H%M%S).tar.gz" keys
```

Restore with the daemon stopped:

```bash
DEPLOY_DIR=/mnt/data/aiqiezi-server

docker compose stop aiqiezi-server
docker compose exec -T postgres \
  pg_restore -U aiqiezi -d aiqiezi --clean --if-exists \
  < "$DEPLOY_DIR/backups/<dump-file>"
docker compose start aiqiezi-server
```

Test the restore procedure before relying on it. Media bytes are not in
PostgreSQL; back up the media tree separately.

Back up the iroh key and `keys/auth.json`. Losing the iroh key changes the
server EndpointId; losing `auth.json` forces a bootstrap-password reset and
clears the client whitelist.
