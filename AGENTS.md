# mydrawers

Self-hosted, MCP-first notes app: notes are used mostly from an AI chat, with a simple web UI next to it.
One Rust binary, one SQLite file, one container.

## Stack

- Server: Rust (edition 2024), axum, tokio.
- UI: Askama templates, Tailwind v4 (standalone CLI), HTMX 2 (vendored). No Node, no bundler.
- Runtime: Docker, `linux/amd64`, non-root, read-only root filesystem, data in `/data`.

## Layout

- `server/src/lib.rs`: `app(state) -> Router`, the entry point for integration tests.
- `server/src/main.rs`: CLI only (`serve` is the default, `mcp` is MCP over stdio, `healthcheck` is
  used by the image).
- `server/src/config.rs`: all `MYDRAWERS_*` variables, `GOOGLE_CLIENT_ID` and
  `GOOGLE_CLIENT_SECRET`, parsed once at startup into a typed struct.
  Of the `LITESTREAM_*` ones it reads only the bucket; the rest are used in `docker/`.
- `server/src/notes/`, `server/src/tasks/`, `server/src/drawers/`: the modules, each with its access rules, services
  and repository. `server/src/actor.rs`: what they and `memory` share. The web pages of tasks show them and mark
  them as done; those of drawers show them, organize their folders, add files and comments, and have their trash.
  `docs/drawers.md`: drawers, for users.
- `server/src/storage/`: the optional S3 bucket with the content of the files in drawers, used only through
  `drawers::files`. `docs/files.md`: setup, limits and backup.
- `server/src/memory/`: short, durable facts about the group (a family or friends). Only through MCP, without web
  pages; not a module, so it is always on. `start.rs`: what `memory_start` gives at the start of a conversation.
  `docs/memory.md`: how it works, for users.
- `server/skills/memory/SKILL.md`: the skill about the memory, served by `mcp/skill.rs`. Its frontmatter has only a name
  and a description, each on one line. No data of the group goes in it.
- `server/src/tasks/inbox/`: what each user has to be told, on if `tasks` or `drawers` is enabled. Changes of lists and
  tasks write to it in their own transaction (`events.rs`); reminders, also those of items in drawers
  (`drawers/reminders.rs`), are added when it is read (`collect`, safe to repeat).
- `server/src/events/`: MCP Events. Tells connected apps about new inbox items through webhooks: subscriptions,
  signing, and a loop (`worker.rs`, started in `serve.rs`) over one tested `round.rs`. All state is in SQLite.
- `server/src/outbound/`: the rules for requests to addresses that strangers have chosen.
- `server/src/backup.rs`: copies of the whole database, for the tool `backup_create` and for `admin backup`.
- `server/src/oauth/`: the OAuth authorization server for `/mcp` (metadata, clients, consent, tokens).
- `server/src/security.rs`: security headers, applied to every response.
- `server/src/pages/`: the web pages, on top of the services. `ui/templates/ui.html`: their shared components.
- `server/tests/`: integration tests.
- `ui/templates/`, `ui/styles/app.css`: sources. `ui/static/` is embedded in the binary;
  `ui/static/app.css` is generated and not committed.
- `ui/mcp-apps/`: the pages that show a note and the charts in the chat, each one file in the binary. To try
  them without a chat: `python3 -m http.server 8099 --bind 127.0.0.1 --directory ui`, then open
  `http://127.0.0.1:8099/mcp-apps/dev-host.html`.
- `docker/`: entrypoint and Litestream config of the image. `docs/litestream.md`: backup and restore.
  `docs/backup.md`: single copies.
- `docs/assistant.md`: the guide for users. The page Connect AI has the short form of its steps.
- `cloudflare/`: Worker that runs the image on Cloudflare Containers. `docs/cloudflare.md`: deploy steps.

## Commands

Nothing is installed on the host. `cargo` runs only in the dev container:

```sh
# Everything CI checks: CSS, fmt, clippy, tests
docker compose -f docker-compose.dev.yml run --rm dev scripts/check.sh
# Any other cargo command
docker compose -f docker-compose.dev.yml run --rm --workdir /work/server dev cargo fmt
# Production image
docker compose up --build
# Litestream: restore after a sudden and a normal stop, with a local S3 server
scripts/test-litestream.sh
# Files: write, read and delete on a local S3 server
scripts/test-storage.sh
# Worker: types, tsc, tests
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$PWD/cloudflare:/work" -w /work node:24 \
  sh -c 'npm ci && npm run check'
# New random password for a user, printed once
docker compose exec mydrawers mydrawers admin reset-password --email <email>
# Copy of the whole database, on stdout
(umask 077 && docker compose exec -T mydrawers mydrawers admin backup > copy.db)
```

## Rules

- Security first, then simplicity: validate at the boundaries, fail closed, and test every refusal.
- The CSP allows no inline scripts or styles. Do not relax it and do not re-enable eval in HTMX.
- One application: no abstract core and no module registry. Optional parts are a plain
  `if config.modules.contains(...)`; an unknown module name stops the startup.
- No important state in memory: the container can be stopped at any time and scaled to zero.
- SQL lives only in repositories (`server/src/repo/`, `server/src/notes/repository/`,
  `server/src/tasks/repository/`, `server/src/drawers/repository/`, `server/src/memory/repository.rs`) and
  migrations; `VACUUM INTO` is in `backup.rs`.
  Transactions that write start with `db::begin_write`; in `notes`, `tasks`, `drawers` and `memory`, those of a user
  start with `actor::begin_write`, which reads his rights again: use the actor it returns. A released migration is
  never edited; add a new one.
- Routes that use the session cookie go in `browser_routes`, behind the CSRF check; the others go
  directly in `app`.
- MCP (`server/src/mcp/`) only translates between clients and the services. Tokens become an
  identity only in `auth::bearer::identify`, scopes are checked only in `Caller`: `may` for resources and events,
  `may_use` for tools, by the `ToolAccess` declared in `mcp::tools::by_module`. `Module(m)` needs `read` on the
  module if the tool has `read_only_hint = true`, otherwise `write`. `Inbox` needs the same on at least one of `tasks`
  and `drawers`, and gives only the kinds of the modules where the token has it (`Caller::inbox_kinds`). `AnyMember`
  (`memory`) needs any active token with access to at least one enabled module, even if only to read; so does the skill
  (`Caller::may_use_memory`). `ServerAdmin`
  works on the whole server: only an admin may use it, with `write` on all enabled modules. The only exceptions are for what an app does without its
  token, so its rights are read again each time: `events::access` before each webhook, and `auth::credential`
  for the files that it sends to `/uploads`.
- The instructions of the server (`mcp/instructions.rs`) stay under 4,000 characters, with the memory first: Claude Code
  cuts them at 4,096. Details about a tool go in its description or in those of its fields.
- Names of members go to an app only through `actor::name_without_email`.
- What events send has only ids, kinds and times, never titles or names, and the log never has the secret or
  the full address of a webhook.
- Scopes are `<module>:read` and `<module>:write` (`auth/scopes.rs`). `write` includes `read` only in the
  same module; an empty list gives no access. An app never gets more than it asked for.
- OAuth clients are never trusted: only an approval on the consent page gives access, a request that is
  not valid gets a page and never a redirect. Every request to an address from a client goes through
  `outbound`: documents with `oauth::fetch`, webhooks with `outbound::webhook`, files attached in a chat with
  `outbound::download`, which accepts only links of OpenAI. Such a link never goes to the log or into an error.
- Modules stay small, under about 200 lines, with one responsibility.
- UI texts, code, comments and docs are in English.
- Dependencies: add only what is used, prefer releases older than 7 days, commit `Cargo.lock`.
- A release is a tag `v<version>` equal to the version in `server/Cargo.toml`; it publishes the image.
- Never commit `.env` files, keys or personal data.
