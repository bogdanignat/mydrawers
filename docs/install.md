# Install mydrawers

This guide starts from nothing and ends with mydrawers on your own address, connected to Claude or ChatGPT. The app and
your data stay on your computer; a Cloudflare Tunnel makes them reachable from the internet. In all the steps, replace
`notes.example.com` with your own address.

## What you need

To use it **only on this computer**, also with apps that run on it, such as Claude Code, step 1 is enough. You need:

- a computer with an `amd64` processor (Intel or AMD);
- [Docker](https://docs.docker.com/get-started/get-docker/) with Docker Compose;
- Git.

To use it **from Claude, ChatGPT or your phone**, you also need:

- a domain, such as `example.com`;
- a free [Cloudflare](https://dash.cloudflare.com/sign-up) account;
- a tunnel: a small program, `cloudflared`, that runs next to the app and connects it to Cloudflare. It is already in
  `docker-compose.yml`, and steps 3 to 5 turn it on.

Claude and ChatGPT run in the cloud, not on your computer, so they can reach only a public `https` address.

You do **not** need open ports in your router, a fixed IP address or a certificate. The computer has to stay on: while it
is off, nobody can reach the app. Cloudflare sees the traffic that passes through the tunnel.

If you already have another proxy with `https`, you can use it instead: see
[Put it on the internet](../README.md#put-it-on-the-internet).

## 1. Start it on your computer

1. In a terminal, get the code and start the app. The first start can take a few minutes. Run all the other commands of
   this guide in the same folder, `mydrawers`.

   ```sh
   git clone https://github.com/bogdanignat/mydrawers.git && cd mydrawers
   docker compose up --detach
   ```

2. Show the log and find the line with `use the setup token`. Copy the token at its end.

   ```sh
   docker compose logs mydrawers
   ```

3. Open <http://localhost:8080/setup>, enter the token, your name, your email and a password of at least 12 characters,
   and select **Create account**. You should see the **Dashboard**.

Do this **before** the next steps. The first account is the admin, and until it exists, whoever has the setup token can
create it. After that, the setup page no longer exists.

## 2. Add your domain to Cloudflare

- **You do not have a domain:** buy one in the Cloudflare dashboard. It is then already in your account.
- **You have one from another company:** in the dashboard, open **Domains**, select **Onboard a domain** and enter it.
  Check that Cloudflare has found all your DNS records, above all those for email. Then, at the company where you bought
  the domain, turn off DNSSEC if it is on, and replace the nameservers with the two that Cloudflare shows.

Wait until the domain is **Active** in **Domains**. After a change of nameservers, this can take up to 24 hours.

You do not have to create the subdomain, `notes` in `notes.example.com`: Cloudflare does it in the next step.

## 3. Create the tunnel

In the [Cloudflare dashboard](https://dash.cloudflare.com/?to=/:account/tunnels):

1. Open **Networking → Tunnels** and select **Create a tunnel**.
2. Enter a name, such as `mydrawers`, and select **Create Tunnel**.
3. Choose **Docker** as the system. Cloudflare shows a command. **Do not run it.** Copy only the token from it, the long
   text that starts with `eyJ`, and keep it for step 4. You can find it again in the tunnel, on the tab **Overview**, in
   the card **Tunnel token**.
4. Do not wait for the connection: it comes in step 5. Go back to **Networking → Tunnels** and open your tunnel.
5. On the tab **Routes**, select **Add route**, then **Published application**, and enter:

   | Field | Value |
   | --- | --- |
   | Subdomain | `notes` |
   | Domain | `example.com` |
   | Service URL | `http://mydrawers:8080` |

   The Service URL is exactly this one, not `localhost`: `mydrawers` is the name of the app inside Docker.

   The subdomain has only one part: the free certificate of Cloudflare covers `notes.example.com`, but not
   `my.notes.example.com`.

   To use the whole domain, `example.com`, leave **Subdomain** empty. Your address is then `https://example.com`, also in
   the next steps.
6. Select **Add route**. Cloudflare also creates the DNS record, so do not add one yourself.
7. Open your domain, then **SSL/TLS → Edge Certificates**, and turn on **Always Use HTTPS**. Without it, the app also
   opens on `http://`, where your password would travel to Cloudflare without encryption.

   This applies to the whole domain. If another site on it needs `http`, leave it off and make a rule only for this
   address: in **Rules → Overview**, select **Create rule → Redirect Rule**, then **Wildcard pattern**, with the Request
   URL `http://notes.example.com/*`, the Target URL `https://notes.example.com/${1}`, the Status code `301` and
   **Preserve query string** on.

In **Zero Trust**, the other dashboard of Cloudflare, the same tunnel is in **Networks → Connectors**, and its routes are
in **Published application routes**. Older guides call them **Public Hostname**.

## 4. Configure

1. If there is no file `.env` in the folder yet, create it, readable only by you:

   ```sh
   (umask 077 && cp .env.example .env)
   ```

2. Open `.env` in a text editor and set these three lines, without `#` in front of them:

   ```sh
   MYDRAWERS_PUBLIC_URL=https://notes.example.com
   MYDRAWERS_CLIENT_IP_HEADER=CF-Connecting-IP
   CLOUDFLARE_TUNNEL_TOKEN=eyJ...
   ```

   - `MYDRAWERS_PUBLIC_URL` is your address, with `https://` and nothing after the name.
   - `MYDRAWERS_CLIENT_IP_HEADER` says where Cloudflare puts the address of each visitor. The app uses it to limit failed
     sign-ins, and does not start without it.
   - `CLOUDFLARE_TUNNEL_TOKEN` is the token from step 3.

**The token is a secret:** whoever has it can run your tunnel. Do not send it to anyone and do not put it in Git. If
others have seen it, select **Rotate token** in the card **Tunnel token**, put the new one in `.env` and do step 5 again.

## 5. Start it again

```sh
docker compose --profile tunnel up --detach
docker compose --profile tunnel logs cloudflared
```

The log should have lines with `Registered tunnel connection`.

From now on, use `--profile tunnel` each time you start, update or stop the app. With the
[storage for files](files.md#turn-it-on-with-rustfs) on this computer, use both: `--profile files --profile tunnel`.

## 6. Check it

1. The app answers on your address:

   ```sh
   curl -i https://notes.example.com/healthz
   ```

   You should see `200` in the first line and `ok` at the end.

2. The address for AI apps answers too:

   ```sh
   curl -i https://notes.example.com/mcp
   ```

   You should see `401` in the first line and `A valid access token is required.` at the end. This is **good**: the
   request has reached mydrawers, which asks for a token. A `403` or a page with "Just a moment" comes from the firewall
   of Cloudflare: see step 7.

3. The address without encryption only sends you to the right one:

   ```sh
   curl -i http://notes.example.com/login
   ```

   You should see `301` in the first line and `https://notes.example.com/login` after `Location`. If you see `200`, do
   point 7 of step 3.

4. Open `https://notes.example.com` in the browser and sign in. Use only this address from now on: signing in on
   `http://localhost:8080` no longer works.

## 7. Let the AI apps through the firewall

The servers of Claude and ChatGPT are usually not in your country, and they are not browsers. A rule of Cloudflare that
asks visitors for a check (**Managed Challenge**), blocks countries or stops bots also stops them, although **everything
looks right from your home**. If your domain is new and has no rules, start at point 2.

1. In the dashboard, open your domain, then **Security → Security rules**. If there are rules that can stop visitors,
   select **Create rule → Custom rules** and make one that lets the AI apps pass:
   - **Rule name:** `mydrawers AI apps`.
   - Select **Edit expression** and paste this, with your own address:

     ```text
     (http.host eq "notes.example.com" and (http.request.uri.path in {"/mcp" "/uploads" "/oauth/token" "/oauth/revoke" "/oauth/register"} or starts_with(http.request.uri.path, "/.well-known/")))
     ```

   - **Choose action:** **Skip**, then **All remaining custom rules**. If you use Super Bot Fight Mode, also select
     **All Super Bot Fight Mode rules**.
   - **Select order:** **First**. The rule skips only those that come after it.
   - Select **Deploy**.
2. Open **Security → Settings** and filter by **Bot traffic**:
   - On the free plan, turn **Bot Fight Mode** off. No rule can skip it. This applies to the whole domain.
   - On a paid plan with **Super Bot Fight Mode**, keep **Definitely automated** on **Allow**, because it can also stop the
     tunnel itself.
   - On any plan, open **AI Crawler and Agent access policies** and keep **Agents** on **Allow (do not block)**, as it is
     for new domains. **Training** can stay blocked.
3. Do not put Cloudflare Access in front of this address. It asks for its own sign-in, which the AI apps cannot do.

The rule does not open your notes to anyone. It has only the paths that AI apps call from their servers, and mydrawers
protects them itself: `/mcp` needs a token, `/uploads` a link that works once, and `/oauth/token` gives a token only after
you have approved the app. `/oauth/revoke` only cancels a token, `/oauth/register` is off unless you turn it on and gives
no access by itself, and `/.well-known/` only tells apps where to sign in. The pages that you open in the browser,
also the one where you approve an app, stay behind your firewall rules.

## 8. Connect your AI

In mydrawers, open **Connect AI**. It has your address, which ends in `/mcp`, and the steps for Claude, ChatGPT and other
apps. [Use mydrawers with your AI app](assistant.md) explains what to allow and what you can ask.

If Claude asks how to sign in, choose **OAuth** and leave **Client ID** and **Client Secret** empty. If it then shows an error
with `403`, the request was stopped by Cloudflare, not by mydrawers: do step 7, then remove the connector and add it again.

## 9. Invite the others

Open **Family**, enter an email under **Invite someone** and select **Create invitation**. mydrawers sends no email: copy
the link and send it yourself. Do this after step 5, so that the link has your public address.

## 10. Back it up

Everything is on this computer, so a broken disk loses it all. Choose at least one:

- [Copies of the database](backup.md): one command, also for a daily job.
- [Litestream](litestream.md): a continuous copy in a bucket on the internet.

The files in drawers are not in these copies: see [their backup](files.md#backup).

## If something does not work

Start with the two logs: `docker compose --profile tunnel logs --tail 50`.

| What you see | Why | What to do |
| --- | --- | --- |
| `port is already allocated` at the start | Another program uses port 8080. | Set `MYDRAWERS_HOST_PORT=8081` in `.env` (step 4 shows how to create it), start again and open `http://localhost:8081`. The Service URL of the tunnel stays the same. |
| The app keeps restarting, and its log has `MYDRAWERS_CLIENT_IP_HEADER: required` | The address is `https`, but the header is missing. | Set `MYDRAWERS_CLIENT_IP_HEADER=CF-Connecting-IP` in `.env` and do step 5 again. |
| The log of `cloudflared` has `Provided Tunnel token is not valid` | The token is not copied whole, or has something else next to it. | Copy it again, only the text that starts with `eyJ`, and do step 5 again. |
| The log of `cloudflared` has `requires the ID or name of the tunnel` | `CLOUDFLARE_TUNNEL_TOKEN` is empty or still has `#` in front. | Set it in `.env` and do step 5 again. |
| Error `502` from Cloudflare | The tunnel works, but does not reach the app. | Check with `docker compose ps` that `mydrawers` is running, and that the Service URL is `http://mydrawers:8080`. |
| `403` or "Just a moment" on `/mcp`, or an AI app that cannot connect although step 6 is right | The firewall of Cloudflare stops the AI app. | Do step 7. In your domain, **Security → Analytics**, tab **Events**, shows what was stopped and by which feature. |
| "This request is not allowed." when you sign in | The address in the browser is not the one in `MYDRAWERS_PUBLIC_URL`. | Open exactly that address, or correct it in `.env` and do step 5 again. |
