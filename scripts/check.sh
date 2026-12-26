#!/usr/bin/env bash
# Runs inside the dev container; CI uses the same command.
set -euo pipefail
cd "$(dirname "$0")/.."

tailwindcss --input ui/styles/app.css --output ui/static/app.css --minify

cd server
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
