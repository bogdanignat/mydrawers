# Files in drawers

The items of a [drawer](drawers.md) can have files: a book, a photo of a box, the PDF of a warranty. Files are optional.
Without a storage for them, drawers work the same, only without uploads and downloads.

## How it works

- The **content** of a file is in an S3-compatible bucket: RustFS next to the app, Cloudflare R2 or another service.
  Its name, its size and the item it belongs to are in the database.
- The **[text](drawers.md#texts-of-files)** that an AI app saves for a file, as Markdown, is in the SQLite database and
  in its backups, not in the bucket. It is deleted together with the file.
- In the web app, files are added with **Add files** in a drawer, where each file becomes an item, or with **Upload** on
  the page of an item. They are downloaded only there. A PDF also has **View**, which opens it in a new tab.
- ChatGPT can add [a file that you attach in the chat](#files-attached-in-chatgpt) to an item. An AI app that can run
  commands or send HTTP requests can [send a file itself](#files-from-an-ai-app). The others give you the page where you
  can upload it.
- An AI app sees the name and the size of a file, its saved text, and a link that works in a browser where you are
  signed in. It cannot get the file itself from the server, or delete one.
- The files of an item or a drawer in the [trash](drawers.md#trash) cannot be seen or downloaded, but stay in the bucket
  until its owner deletes it forever.
- Whoever sees a drawer can also download, add and delete its files.
- A deleted file cannot be brought back. If the bucket does not answer at that moment, its content is deleted later.

## Turn it on with RustFS

RustFS runs in a second container, which only the app can reach. In `.env`, set:

```sh
MYDRAWERS_S3_ENDPOINT=http://rustfs:9000
MYDRAWERS_S3_BUCKET=mydrawers-files
MYDRAWERS_S3_ACCESS_KEY_ID=<a long random value>
MYDRAWERS_S3_SECRET_ACCESS_KEY=<another long random value>
```

Then start both containers. RustFS creates the bucket itself:

```sh
docker compose --profile files up --detach
```

The files are in the Docker volume `files`. Without `--profile files`, Docker Compose starts only the app.

## Or use another bucket

For R2, AWS S3 and others, create a private bucket and an access key that can read, write and delete objects **only in
that bucket**, set the variables and start the app without the profile. On Cloudflare Containers, see
[Files](cloudflare.md#files).

| Variable | Value |
| --- | --- |
| `MYDRAWERS_S3_ENDPOINT` | Required. Only the address, without a path. For R2: `https://<ACCOUNT_ID>.r2.cloudflarestorage.com` |
| `MYDRAWERS_S3_BUCKET` | Required. 3-63 characters: `a-z`, `0-9`, `.` and `-`, with a letter or a digit at both ends. |
| `MYDRAWERS_S3_ACCESS_KEY_ID` | Required. |
| `MYDRAWERS_S3_SECRET_ACCESS_KEY` | Required. |
| `MYDRAWERS_S3_REGION` | `us-east-1` by default. For R2, `auto`. |

Set all the required ones, or no `MYDRAWERS_S3_*` variable at all: with only a part of them, the app does not start. Do
not use the bucket of [Litestream](litestream.md), and do not give the same bucket to two servers.

## Files from an AI app

An app with write access to drawers can ask for an upload link with the tool `drawer_files_upload_link`. It says to which
item the file goes, its name and its exact size in bytes, then sends the content with a `PUT` request:

```sh
curl --fail-with-body --header "Authorization: $UPLOAD_AUTHORIZATION" \
  --upload-file "$UPLOAD_FILE" "https://<your address>/uploads"
```

- The link works **once, for 10 minutes**, also if the upload fails. The app then has to ask for another one.
- The server receives at most 4 files from apps at the same time. The next one gets the answer `503` with `Retry-After`,
  which does not use the link up: the app can try the same link again.
- Its secret is only in the `Authorization` header, never in the address. The database has only its hash.
- Before the file is received, and again when it is saved, the server checks that the app is still connected, that it may
  still write in drawers, and that you still see the item. Disconnecting the app also stops its links.
- The file must have exactly the size that was declared. The [limits](#limits) are the same as in the web app.
- A user can have at most 20 links that are not used and have not expired.

The app must be able to reach the address of your server from where its commands run.

## Files attached in ChatGPT

Attach a file in the chat and say to which item it goes: "Add this warranty to the vacuum cleaner." ChatGPT calls the
tool `drawer_files_add` with a temporary link to the file, and your server downloads it from there.

- Only links of OpenAI are accepted: `https`, on `oaiusercontent.com` or a subdomain of it. If OpenAI starts to use
  another host, the file is refused and the log of the server has the name of that host, never the whole link.
- The download has to end within 60 seconds. It counts as one of the 4 files that the server receives from apps at the
  same time.
- After the download, the server checks again that the app is still connected and may write in drawers, and that you
  still see the item. The [limits](#limits) are the same as in the web app. An empty file is refused.
- Adding the same file twice makes two files. Delete the one that is too many on the page of the item.

The server must be able to reach the internet.

## Limits

- 25 MB for a file.
- 10 files for an item.
- 2 GB for all the files in the drawers of a user, also those in the trash and those that others added to his shared
  drawers. To change it for all users, set `MYDRAWERS_FILES_QUOTA_GB` to a whole number from 1 to 1000. With a lower
  limit, the files already added stay.
- 20 files and 50 MB at once with **Add files**. If one of them is refused, those before it stay.
- For all users together, browsers can send 4 uploads and get 12 files at the same time. The next upload is refused with
  `503`, and the next download only if it has waited 30 seconds. Files from apps have their own limit.

If a proxy in front of the app limits the size of requests, allow 55 MB. A single file has to arrive within 2 minutes,
and several together within 3.

## How files are served

Files come from people, so the browser is never trusted with them:

- Every download goes through the app, which checks each time that you are signed in and may see the drawer. The bucket
  stays private, and there are no public links.
- **Download** always sends a file as an attachment of the type `application/octet-stream`, so the browser saves it and
  does not open it.
- Only JPEG, PNG, GIF and WebP pictures are shown in the page. The server recognizes them by their first bytes, not by
  their name or by what the browser says. SVG and HTML files are never shown, because they can contain scripts.
- Only PDFs can be opened in a new tab, with **View**. The link is there for names that end in `.pdf`, but the server
  sends the file only if it starts with `%PDF-`; otherwise the page is not found, and the file can still be downloaded.
- All other files can only be downloaded.

mydrawers does not check files for viruses and does not encrypt them. Whoever can read the bucket or the volume can
read them.

## Backup

**The copies of the database do not contain the files.** This is true for `admin backup`, for `backup_create` and for
Litestream. They have only the saved texts of the files. Copy both, [the database](backup.md) first: a file that is
added in between is then only left over, not missing.

For RustFS, stop it while you copy the volume. The app continues to work, without the files:

```sh
docker compose --profile files stop rustfs
(umask 077 && docker compose --profile files run --rm --no-deps -T --entrypoint tar rustfs \
  -C /data -cf - . > files.tar)
docker compose --profile files up --detach rustfs
```

To restore it on a new server, with the same `MYDRAWERS_S3_*` values and **before** the first start of RustFS:

```sh
docker compose --profile files run --rm --no-deps -T --entrypoint tar rustfs -C /data -xf - < files.tar
```

For R2 or another service, copy the bucket with a tool such as `rclone`, to another account or computer.

A daily job can also copy the files one by one, from any storage and while the app is running:

```sh
(umask 077 && docker compose exec -T mydrawers mydrawers admin file <id> > <id>)
```

The ids are in the copy of the database, in the table `drawer_files`, where `item_id` and `stored_at` are not empty.
`-T` is required: without it, Docker can change the bytes of the file. If the file is missing or not whole, the exit
code is not 0, the reason is on stderr and nothing is on stdout. This can also happen with a file deleted after the copy
of the database.

If you restore an older copy of the database, the files deleted since then are still listed, but can no longer be
downloaded, unless you also restore the files.
