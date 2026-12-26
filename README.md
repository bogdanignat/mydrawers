# mydrawers

Self-hosted, MCP-first notes app built in Rust + SQLite, designed to be used mostly from your AI chat.

## Quickstart

```sh
git clone https://github.com/bogdanignat/mydrawers.git && cd mydrawers
docker compose up --detach
curl http://localhost:8080/healthz
```

## Backup and deploy

- [Backup and restore with Litestream](docs/litestream.md): continuous copy of the database to an S3 or R2 bucket.
- [Deploy on Cloudflare](docs/cloudflare.md): a container that stops when nobody uses it.
