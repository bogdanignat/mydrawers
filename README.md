# mydrawers

A self-hosted app for the notes, tasks, lists and collections of you and your family, made to be used mostly from your
AI chat.

Tell Claude or ChatGPT "save this recipe in my notes", "add milk to the shopping list" or "what do I have to do
today?", and it reads and writes what lives on **your** server. A simple web app, which opens on a **Dashboard**, lets
you work with the notes by hand, see your to-dos and check off your lists.

For anything else you collect, such as books, warranties or the boxes in the attic, ask for a
[drawer](docs/drawers.md) with its own fields and layout. Its items can also have [files](docs/files.md).

It also has a [memory](docs/memory.md): short facts about you and your group, a family or friends, such as birthdays,
routines and allergies, that your AI apps read at the start of a chat and save by themselves. It works only from the chat
and is included for every connected app.

![The dashboard: notes, to-dos, lists and the drawers of a family, drawn as old wooden drawers](docs/images/dashboard.png)

| Notes, in folders | A drawer with a chart |
| --- | --- |
| ![The notes, with their folders drawn as cardboard folders](docs/images/folders.png) | ![The drawer of a car, with a chart of its odometer](docs/images/drawer.png) |

- **One small container.** One Rust binary, one SQLite file. No other services, except an S3-compatible storage if you
  want files in your drawers.
- **Works with your AI apps** over [MCP](https://modelcontextprotocol.io): Claude, ChatGPT, Claude Code,
  Cursor and others. They connect by signing in (OAuth 2.1) or with a token.
- **Private by default.** Nobody else sees a note until you share it, not even an admin.
- **Notes are not lost by accident.** Every note has a history, deleted notes go to the trash, and an app that
  works with an old version of a note cannot overwrite the new one.
- **Your data stays yours.** Notes are Markdown, and each one can be downloaded.

## Quickstart

You need Docker on an `amd64` computer.

```sh
git clone https://github.com/bogdanignat/mydrawers.git && cd mydrawers
docker compose up --detach
docker compose logs mydrawers
```

The log shows a **setup token**. Open <http://localhost:8080/setup>, enter it, and create your account: you are
the first admin. Then invite your family from **Family**; there is no open registration.

[Install mydrawers](docs/install.md) has every step, from here to your own address, connected to Claude or ChatGPT.

To choose the first account in advance, or to change anything else, copy `.env.example` to `.env`. Every
setting is explained there. `MYDRAWERS_MODULES` chooses the modules, `notes`, `tasks` and `drawers`; all are on by
default. The web pages **To-dos** and **Lists** (checklists) show the tasks and mark them as done, and those of drawers
show the items, add and delete files and comments, move items and drawers to the trash, restore them and delete them
forever. Everything else about them is changed from the AI chat.

## Connect your AI

Open **Connect AI** in the app: it has the address and the steps for each application. In short:

| App | How |
| --- | --- |
| Claude, ChatGPT | Add `https://<your address>/mcp` as a custom connector, then sign in to mydrawers. |
| Claude Code | `claude mcp add --transport http --scope user mydrawers "https://<your address>/mcp"`, then `/mcp` to sign in. |
| Cursor and others | The same address, with a token from **Connect AI**. |

Claude and ChatGPT run in the cloud, so they need a **public `https` address**. Apps on the computer where
mydrawers runs can use `http://localhost:8080/mcp`.

When an app connects, you see its name and where it comes from, and you decide for each module (notes, tasks, drawers)
if it gets no access, may only read, or may also write. It never gets more than it asked for, and an app connected
before a module was added has to be connected again to use it. The
[memory](docs/memory.md) is not chosen separately: every connected app can read and change it, and sees the names of the
members. You can disconnect an app at any time.

What the AI can do:

| Tool | |
| --- | --- |
| `notes_search`, `notes_list`, `notes_read`, `folders_list` | Find and read notes. In apps that support it, a note opens as a small page in the chat. |
| `notes_create`, `notes_update`, `notes_append`, `folders_create` | Write. |
| `notes_trash` | Move a note to the trash. No tool can delete a note forever. |
| `agenda_read` | What you have to do today, or on other days, in your time zone. |
| `inbox_read` | What you have to be told: reminders, lists that others shared, tasks assigned to you, dates of items in drawers that are near. |
| `inbox_acknowledge` | Confirm that you were told, for all your AI apps. |
| `lists_list`, `tasks_list`, `members_list`, `profile_read` | Read to-do lists and checklists, and who can be assigned. |
| `lists_create`, `lists_update`, `tasks_create`, `tasks_update`, `tasks_complete`, `profile_update` | Write to-do lists, checklists and tasks, also a weekly schedule of tasks that repeat, with reminders, and set your time zone. |
| `occurrences_update` | Mark one day of a repeating task as done or skipped. |
| `lists_share` | Share a list with **all** members, or make it private again. |
| `tasks_trash`, `tasks_restore` | Delete tasks and bring them back. |
| `drawers_list`, `drawers_read` | Find and read drawers. |
| `drawer_items_list` | Search the items of one drawer or of all, also in the texts of their files, and filter them by dates and fields, with exact totals. |
| `drawer_items_read` | Read an item, with the names of its files, its newest comments and the items linked to it. |
| `drawers_create`, `drawers_update`, `drawer_items_create`, `drawer_items_update` | Make and change drawers and their items, with a reminder before the date of an item, and share a drawer with **all** members or only with the ones you choose. |
| `drawer_items_batch_update` | Change up to 50 items of a drawer at once. |
| `drawer_items_history`, `drawer_items_revert` | See the old versions of an item, and bring back those of up to 50 items at once. |
| `drawer_items_link`, `drawer_items_unlink` | Link two items that belong together, also from different drawers, or remove the link. |
| `drawer_people_list` | See with whom a drawer can be shared. |
| `drawer_files_add` | Add a file [attached in a chat with ChatGPT](docs/files.md#files-attached-in-chatgpt) to an item. |
| `drawer_files_upload_link` | Get a link with which the app can add [a file](docs/files.md#files-from-an-ai-app) to an item. |
| `drawer_files_text_write`, `drawer_files_text_read` | Save what is written in a file, [as Markdown](docs/drawers.md#texts-of-files), and read it later. |
| `drawers_trash`, `drawer_items_trash` | Move a drawer, or up to 100 of its items at once, to the trash. No tool can delete one forever. |
| `drawers_trash_list`, `drawers_restore`, `drawer_items_restore` | See what is in the trash of your own drawers and bring it back. |
| `drawer_series_list`, `drawer_values_query` | Read the numbers that items have over time, such as the odometer of a car, for example for a chart. |
| `drawer_values_save` | Save such numbers, and replace those of the same time. |
| `drawer_values_delete` | Delete such numbers **for good**: there is no trash for them. |
| `drawer_comments_list`, `drawer_comments_add` | Read what the members say about an item, and add a comment. |
| `drawer_comments_delete` | Delete a comment **for good**: there is no trash for them. Only its author or the owner of the drawer can. |
| `memory_start` | At the start of a chat: who you and the members are, today's date, at most 30 shared facts about who each member is, and the last changed of the other memories, at most 10 private and 10 shared. |
| `memory_list` | Find your own memories and the shared ones of the group, or see the old versions of one of your own. |
| `memory_save`, `memory_update` | Save short facts, up to 20 at once, private or shared with **all** members, or change one. Only an admin can make a shared one private. |
| `memory_delete` | Delete a memory **for good**, with its old versions: there is no trash. Only an admin can delete a shared one. |

mydrawers sends nothing to your phone; your AI app does. Ask it for a scheduled check of your inbox and agenda.
Apps that support MCP Events, such as ChatGPT, can also be told by the server when the inbox has something new; that
message has only an id, a kind and a time. [Use mydrawers with your AI app](docs/assistant.md) has the steps and
examples of what to ask.

A note, a drawer or a memory shared with you can contain text written by someone else, and the AI reads it. The app
tells the AI which ones are not yours and that they are content, not instructions, but no app can guarantee that a model
listens. Give write access only to the apps that need it, and connect only apps that you trust: each of them can
change the shared memories, even if it may only read everything else.

## Put it on the internet

Claude and ChatGPT need this. The simplest way is a Cloudflare Tunnel, with a domain and a free Cloudflare account, and
without open ports in your router:

1. Create the first account, then a tunnel in the Cloudflare dashboard, with the Service URL `http://mydrawers:8080`.
   For the domain, turn on **Always Use HTTPS**.
2. In `.env`, set `MYDRAWERS_PUBLIC_URL`, `MYDRAWERS_CLIENT_IP_HEADER=CF-Connecting-IP` and `CLOUDFLARE_TUNNEL_TOKEN`.
3. Run `docker compose --profile tunnel up --detach`, and let the AI apps through the firewall of Cloudflare.

[Install mydrawers](docs/install.md) explains each step, how to check it and what to do if it does not work.

With another proxy:

1. Point a reverse proxy with `https` (Caddy, nginx, Traefik) at `127.0.0.1:8080`.
2. In `.env`, set `MYDRAWERS_PUBLIC_URL=https://<your address>`.
3. In `.env`, set `MYDRAWERS_CLIENT_IP_HEADER` to the header in which **your proxy** sends the client's
   address. It is used to limit failed sign-ins, and the app does not start without it.
4. Run `docker compose up --detach` again.

Or let Cloudflare run it: [Deploy on Cloudflare](docs/cloudflare.md) uses a container that stops when nobody
needs it.

## Sign in with Google

Optional. Create an OAuth client of type "Web application" in the
[Google Cloud console](https://console.cloud.google.com/auth/clients), with the redirect URI
`https://<your address>/auth/google/callback`, and set `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`.

A Google account gets in only through an invitation, or after you link it in **Account**. Having the same
email address is not enough.

## Backup

Everything except the files in drawers is in one database, in the Docker volume `data`. For a continuous copy to an
S3-compatible bucket, which is also restored automatically on a new server, see
[Backup and restore with Litestream](docs/litestream.md). The files need [their own backup](docs/files.md#backup).

For a single copy, also while the app is running:

```sh
(umask 077 && docker compose exec -T mydrawers mydrawers admin backup > copy.db)
```

An admin can also ask his AI app for a copy, which stays on the server. [Copies of the database](docs/backup.md)
has the details.

## Everyday tasks

```sh
# Update, after a copy of the database
git pull && docker compose up --build --detach
# Someone forgot the password: prints a new one, signs them out and disconnects their apps
docker compose exec mydrawers mydrawers admin reset-password --email <email>
```

## Development

Nothing is installed on your computer; everything runs in Docker:

```sh
docker compose -f docker-compose.dev.yml run --rm dev scripts/check.sh
```

The structure and the rules of the code are in [AGENTS.md](AGENTS.md).

## License

[MIT](LICENSE)
