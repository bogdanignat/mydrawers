# Deploy on Cloudflare

Here the app itself runs at Cloudflare. To run it on your own computer, with only a tunnel at Cloudflare, see
[Install mydrawers](install.md).

`cloudflare/` runs mydrawers on Cloudflare Containers. The container starts at the first request and stops
after 10 minutes without requests. Its disk is empty at every start, so the database lives in an R2 bucket:
Litestream restores it at startup and copies every change back ([details](litestream.md)).

> **Not tested on a real account yet.** The Worker is type-checked, tested against a simulated container and
> accepted by `wrangler deploy --dry-run`; the image is tested against a local S3 server. The steps below follow
> Cloudflare's documentation. Do not keep the only copy of important notes here before you have tried a restore.

## Before you start

- A Cloudflare account with the **Workers Paid** plan and R2 enabled.
- A domain on that account. Without one, see [Without a domain](#without-a-domain).
- On your computer: Git, Node.js 24 or later, and Docker, which builds the image.

## Steps

1. Get the code and sign in:

   ```sh
   git clone https://github.com/bogdanignat/mydrawers.git && cd mydrawers/cloudflare
   npm ci
   npx wrangler login
   ```

2. Create a private bucket, used only by this app:

   ```sh
   npx wrangler r2 bucket create mydrawers
   ```

3. In the dashboard, open **R2 object storage → API Tokens → Manage** and create an **Account API token** with
   the permission **Object Read & Write**, limited to the bucket `mydrawers`. Keep the page open: the secret key
   is shown only once.

4. In `wrangler.jsonc`, replace:
   - `notes.example.com` with your address, in both `routes` and `MYDRAWERS_PUBLIC_URL`;
   - `<ACCOUNT_ID>` with your account ID. A bucket with an EU jurisdiction uses
     `https://<ACCOUNT_ID>.eu.r2.cloudflarestorage.com`.

5. Save the secrets. Each command asks for the value; the first one also asks to create the Worker:

   ```sh
   npx wrangler secret put LITESTREAM_ACCESS_KEY_ID
   npx wrangler secret put LITESTREAM_SECRET_ACCESS_KEY
   npx wrangler secret put MYDRAWERS_ADMIN_EMAIL
   npx wrangler secret put MYDRAWERS_ADMIN_PASSWORD   # 12-128 characters
   ```

   Without the two `MYDRAWERS_ADMIN_*` secrets, the container's log in the dashboard shows a setup token for
   the `/setup` page. `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `MYDRAWERS_OAUTH_DCR` and
   `MYDRAWERS_MODULES` are passed to the app only if you set them the same way. For files in drawers, see
   [Files](#files).

6. Deploy. This builds the image, uploads it, and creates the DNS record and the certificate of your address:

   ```sh
   npx wrangler deploy
   ```

7. Open your address and sign in. A new container application can take a few minutes until it answers; until
   then you may see "mydrawers could not start".

8. Check that the bucket now contains the folder `mydrawers`, then remove the first password, which is no longer
   used:

   ```sh
   npx wrangler secret delete MYDRAWERS_ADMIN_PASSWORD
   npx wrangler secret delete MYDRAWERS_ADMIN_EMAIL
   ```

## Files

Optional: a second bucket, for the [files in drawers](files.md). Use another bucket and another token than those of
Litestream, so that neither key can reach the other's data.

1. Create a private bucket:

   ```sh
   npx wrangler r2 bucket create mydrawers-files
   ```

2. As in step 3 above, create another **Account API token** with **Object Read & Write**, limited to the bucket
   `mydrawers-files`.

3. In `wrangler.jsonc`, uncomment `MYDRAWERS_S3_ENDPOINT`, `MYDRAWERS_S3_BUCKET` and `MYDRAWERS_S3_REGION`, and replace
   `<ACCOUNT_ID>`. The region of R2 is `auto`. To change the [limit](files.md#limits) of 2 GB for each user, also add
   `"MYDRAWERS_FILES_QUOTA_GB": "5"`, with the quotes.

4. Save the two keys of the new token, then deploy at once: the app does not start with only a part of these values.

   ```sh
   npx wrangler secret put MYDRAWERS_S3_ACCESS_KEY_ID
   npx wrangler secret put MYDRAWERS_S3_SECRET_ACCESS_KEY
   npx wrangler deploy
   ```

Litestream does not copy this bucket. [Backup](files.md#backup) has more about it.

## One address

The app answers only on `MYDRAWERS_PUBLIC_URL`; the Worker redirects everything else there, including plain
`http`. `workers_dev` and `preview_urls` are off, so there is no second address on `workers.dev` that would
bypass the firewall or Access rules of your domain.

### Without a domain

Delete `routes`, set `workers_dev` to `true` and set `MYDRAWERS_PUBLIC_URL` to
`https://mydrawers.<YOUR_SUBDOMAIN>.workers.dev`. Leave `preview_urls` off.

## Costs

Prices from Cloudflare's documentation, December 2026; check the
[current ones](https://developers.cloudflare.com/containers/platform/pricing/).

- Workers Paid costs 5 USD per month and includes 25 GiB-hours of container memory. The `basic` instance has
  1 GiB, so that is about 25 hours awake per month. Each visit keeps it awake for at least 10 minutes.
- Beyond that, an hour awake costs about 0.01 USD for memory and disk, plus the CPU time actually used. A
  container that never sleeps costs about 7 USD per month on top of the plan, plus CPU.
- R2 is free up to 10 GB and one million writes per month, which is far more than a personal database needs. Files
  in drawers count too, up to 2 GB for each user, or the limit that you set.

## Known limits

- **Beta.** The `durable_object` scheduling policy is in public beta. The older policy is deprecated, and one
  cannot be changed into the other without a new container application.
- **Two instances are possible, though rare.** There is one Durable Object and therefore one container, and the
  Worker waits for the old container to end before it starts another. Cloudflare does not promise the same if a
  machine is lost or cut off from the network. If two containers ran at once, changes of one of them could be
  lost without an error.
- **Sudden stops.** If Cloudflare stops the container without time to finish, about the last second of changes
  is lost.
- **Slow first request.** After a pause, the first request waits for the container and the restore, usually a few
  seconds, more with a large database.
- **Long requests.** The container does not stop while a response is being sent, for up to 30 minutes per
  request. After that, an open stream no longer keeps it awake and may be cut.
- **Not an isolation boundary.** On Cloudflare, the app's non-root user has the rights of root inside the
  container. The virtual machine around it is what isolates it.

## Update

```sh
git pull
npm ci
npx wrangler deploy
```

Your changes in `wrangler.jsonc` stay local; Git asks you to merge them if the file has changed. The next requests
stop the old container, wait for its last changes to reach the bucket and start the new version. Cloudflare may
keep the old version for a few minutes.

A changed variable or secret, without a new image, reaches the app only at the next start of the container: after
10 minutes without requests.

## Restore

The latest copy is restored at every start; there is nothing to do.

To go back to an earlier moment within the last 7 days, follow the steps below. They restore only the database, not the
files in drawers. Do not set the `MYDRAWERS_S3_*` values of Cloudflare on your computer: what you delete there would
also be deleted from that bucket.

1. On your computer, in the main folder of the repository, put the `LITESTREAM_*` values of the bucket in `.env`,
   with `LITESTREAM_PATH=mydrawers`. Use a checkout that has no local database. Restore the earlier copy, with the
   time in UTC:

   ```sh
   docker compose run --build --rm --entrypoint litestream mydrawers \
     restore -timestamp 2026-01-31T08:00:00Z -o /data/mydrawers.db /data/mydrawers.db
   ```

2. Set `LITESTREAM_PATH=mydrawers-2` in `.env`. Never start the app on your computer with the path that Cloudflare
   uses.
3. Run `docker compose up --detach`, check the notes on <http://localhost:8080>, then run `docker compose stop`.
4. Set `LITESTREAM_PATH` to `mydrawers-2` in `wrangler.jsonc` and run `npx wrangler deploy`. Changes made on
   Cloudflare until the container restarts remain only in the old folder.

## Forgotten password

SSH access to the container is off. To reset a password, set `ssh.enabled` to `true` in `wrangler.jsonc`, deploy,
open the app so that the container runs, then:

```sh
npx wrangler containers list
npx wrangler containers instances <APPLICATION_ID>
npx wrangler containers ssh <INSTANCE_ID> -- mydrawers admin reset-password --email <email>
```

Turn SSH off again and deploy.
