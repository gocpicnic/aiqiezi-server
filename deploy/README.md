<!--
  deploy/README.md
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
-->

# Production deployment

The current server provides the iroh endpoint, bootstrap password
authentication, EndpointId whitelist enforcement, and the local control socket.
PostgreSQL is not part of the current stack; it will be added in Phase 2.

Deployment uses one self-contained `compose.yaml`. The deployed file contains
secrets, so set it to mode `0600` and never commit it.

## Supported host

- Linux host with Docker Engine and Compose v2.
- `linux/amd64` server image.
- Host networking for the server service.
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
ghcr.io/gocpicnic/aiqiezi-server:v0.1.2
ghcr.io/gocpicnic/aiqiezi-server:v0.1.2-20261203024124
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
TAG=v0.1.2-20261203024124
ARCHIVE=imagefiles/aiqiezi-server-${TAG}.tar

mkdir -p imagefiles
docker save -o "$ARCHIVE" \
  "${IMAGE}:v0.1.2" \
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

docker compose \
  -p "$COMPOSE_PROJECT" \
  -f "$COMPOSE_FILE" \
  --project-directory "$COMPOSE_DIR" \
  up -d --force-recreate --pull never
```

`--pull never` is intentional: the image was copied locally, so Compose must
not try a slow or unavailable registry.

Do not use `docker compose down -v`; the data directories are bind-mounted and
must be preserved.

### 4. Verify

Wait for health, then check:

```bash
docker inspect "$CONTAINER" \
  --format 'image={{.Image}} status={{.State.Status}} health={{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}'

docker exec "$CONTAINER" aiqiezi-server --version

docker exec "$CONTAINER" aiqiezi-server status | jq \
  '{ok, version:.data.version, build_date:.data.build_date, enabled_clients:.data.enabled_clients}'

docker exec "$CONTAINER" aiqiezi-server healthcheck | jq \
  '{ok, checks:.data.checks}'

docker exec "$CONTAINER" ls -la /run/aiqiezi
```

Expected:

- container status `running` and health `healthy`;
- `version` is the semantic version;
- `build_date` is the exact build timestamp;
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
mkdir -p /mnt/data/aiqiezi
cd /mnt/data/aiqiezi
cp /path/to/aiqiezi-server/compose.yaml .
chmod 600 compose.yaml
```

Edit `compose.yaml` directly. Replace every placeholder value, especially:

```text
AIQIEZI_UID
AIQIEZI_GID
AIQIEZI_BOOTSTRAP_PASSWORD
```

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
```

Validate and start the stack:

```bash
docker compose config
docker compose up -d
docker compose ps
```

The server uses host networking. PostgreSQL is not running.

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
`/mnt/data/aiqiezi/keys/auth.json`, set a new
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

The default Compose file uses `latest`:

```bash
docker compose pull aiqiezi-server
docker compose up -d aiqiezi-server
```

For an offline image transfer:

```bash
docker load -i /tmp/aiqiezi-server-<tag>.tar
docker compose up -d --force-recreate aiqiezi-server
```

Rollback by changing the image line in `compose.yaml` to the previous dated tag,
then pulling or loading that image and recreating the container. PostgreSQL
migrations do not exist yet; Phase 2 will define them.

## Data layout

Application data is mounted individually:

```text
/mnt/data/aiqiezi/media  -> /data/media
/mnt/data/aiqiezi/keys   -> /data/keys
/mnt/data/aiqiezi/config -> /data/config
```

The entrypoint creates and chowns the application directories. PostgreSQL will
get its own data directory when it is added in Phase 2.

Back up the iroh key and `keys/auth.json`. Losing the iroh key changes the
server EndpointId; losing `auth.json` forces a bootstrap-password reset and
clears the client whitelist.
