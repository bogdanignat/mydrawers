# Backup and restore with Litestream

The image contains [Litestream](https://litestream.io). When it is configured, every change of the
database is copied to an S3-compatible bucket (Cloudflare R2, AWS S3 and others) about once a second.
At startup, if there is no database on the disk, the latest copy is restored from the bucket first.

Without `LITESTREAM_BUCKET`, Litestream does not run at all.

## Turn it on

Create a private bucket and an access key that can read and write objects **only in that bucket**. Then
set these variables in `.env` and run `docker compose up --detach`:

| Variable | Value |
| --- | --- |
| `LITESTREAM_BUCKET` | Name of the bucket. Setting it turns Litestream on. |
| `LITESTREAM_ENDPOINT` | Required. For R2: `https://<ACCOUNT_ID>.r2.cloudflarestorage.com` |
| `LITESTREAM_ACCESS_KEY_ID` | Required. |
| `LITESTREAM_SECRET_ACCESS_KEY` | Required. |
| `LITESTREAM_REGION` | `auto` by default, which is right for R2. For AWS S3, the region of the bucket. |
| `LITESTREAM_PATH` | Folder in the bucket, `mydrawers` by default. |

`docker compose logs mydrawers` should show `replicating to` and no errors.

The copy contains everything: notes, email addresses, password hashes. Litestream does not encrypt it, so
whoever can read the bucket can read the notes.

## One instance per path

Only one running instance may use a `LITESTREAM_PATH`. Two of them overwrite each other's changes **without
any error**, and part of the data is lost. Use another path, or better another bucket and key, for each
server, and stop the old server before you start a new one on the same path.

## What can be lost

- **Normal stop** (`docker compose stop`, `down`, `up` with a new version): nothing. The app closes first,
  then Litestream copies the last changes. `docker compose` waits up to 40 seconds for this.
- **Sudden stop** (`SIGKILL`, out of memory, power loss) **with the disk intact**: Litestream continues from
  the database on the disk.
- **Sudden stop with the disk lost**: the changes of about the last second, or everything since the bucket was
  last reachable.

If the bucket cannot be read at startup and there is no database on the disk, the container stops with an
error instead of starting empty. Under `docker compose` it tries again until the bucket answers.

## Restore the latest copy

On a new server, or after losing the `data` volume:

1. Make sure that the old instance is stopped.
2. Set the same `LITESTREAM_*` variables.
3. Run `docker compose up --detach`. The database is restored before the app starts.

A database that is already on the disk is never replaced.

## Go back in time

The bucket keeps the last 7 days (168 hours). To return to an earlier moment, given in UTC:

1. Stop the app and restore the earlier copy next to the current database:

   ```sh
   docker compose stop
   docker compose run --rm --entrypoint litestream mydrawers \
     restore -timestamp 2026-01-31T08:00:00Z -o /data/earlier.db /data/mydrawers.db
   ```

2. Swap the two. The current files are kept in `/data/before-restore`:

   ```sh
   docker compose run --rm --entrypoint sh mydrawers -c '
     mkdir /data/before-restore &&
     mv /data/mydrawers.db* /data/.mydrawers.db-litestream /data/before-restore/ &&
     mv /data/earlier.db /data/mydrawers.db'
   ```

3. Set `LITESTREAM_PATH` to a new name, such as `mydrawers-2`, so that the old history stays untouched.
4. Run `docker compose up --detach`.

When everything is in order, delete `/data/before-restore` and the old folder in the bucket.

## How it is tested

`scripts/test-litestream.sh` builds the production image and runs it against a local S3 server: a sudden stop
and a normal stop, each followed by a start with an empty disk, then a wrong key and a missing endpoint. CI
runs it for every change. It has not been run against a real R2 or AWS bucket.
