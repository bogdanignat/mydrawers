# Copies of the database

There are two ways to make a consistent copy while the app is running. Each copy is a complete SQLite database.

A copy contains **everything in the database**: the private notes of all users, email addresses, hashes of passwords
and tokens. It is not encrypted. Keep it where only you can read it.

**The files in drawers are not in it**, only their names, sizes and any Markdown texts written for them. The bytes of
the files are in RustFS or in another S3 bucket, which neither these copies nor Litestream include.
[Files in drawers](files.md#backup) shows how to copy them, all at once or file by file with `admin file`.

## Before an update

A new version can change the database at its first start, and an older version does not start with a changed database.
The way back is a copy made **before** the update, with the command below. This is also true for the version that adds
drawers, with the migration `009_drawers.sql`.

## On another computer or disk

```sh
umask 077
docker compose exec -T mydrawers mydrawers admin backup > copy.db
```

This is the one for a daily job. `-T` is required: without it, Docker can change the bytes of the copy. If anything
goes wrong, the exit code is not 0, the reason is on stderr and `copy.db` is not usable, so write to a new file and
replace the previous copy only after a success.

The command first makes the copy on the disk of the server, in `backups/` next to the database, and deletes it before
it writes to stdout. If the process is killed during the copy, `partial.tmp` stays there until the next copy, made in
either way. If the AI app is making a copy at that moment, the command waits for it.

## From the AI app

The tool `backup_create` saves a copy on the server, in `backups/` next to the database (`/data/backups/`), for
example `mydrawers-20260131T080000Z.db`, with the time in UTC. The AI app gets only the name, the size and the time.

- Only an admin has this tool, in an app that may write in all the enabled modules. When a module is added, such as
  `drawers`, the apps connected before lose the tool until they are connected again with access to it.
- The newest 10 copies are kept; each new one after that deletes the oldest for good. Other files in that directory
  are not touched, except `partial.tmp`.
- Only one copy is made at a time. During another one, the tool refuses and says to try again in a minute.
- Together with the one in progress, the copies can need up to 11 times the size of the database on that disk.
- The copies are on the same disk as the database, so they are lost together with it. They help after a mistake, not
  after a broken disk.

For a continuous copy outside the server, see [Backup and restore with Litestream](litestream.md).
