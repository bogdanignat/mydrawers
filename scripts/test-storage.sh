#!/usr/bin/env bash
# Shows that files can be written, read and deleted on a real S3 server, in the dev container.
set -euo pipefail
cd "$(dirname "$0")/.."

compose() { docker compose --file docker-compose.dev.yml --file docker-compose.storage-test.yml "$@"; }

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then compose logs --no-color --tail 60 storage-test || true; fi
    # Not `down`: the project also has the containers of the app and of other checks.
    compose rm --stop --force --volumes storage-test
    exit "$status"
}
trap cleanup EXIT

# cargo also succeeds when the name matches no test.
compose run --rm --workdir /work/server dev \
    cargo test --locked --lib -- --ignored --exact storage::tests::s3_server_keeps_files \
    | tee >(cat >&2) | grep 'test result: ok. 1 passed' > /dev/null
echo "ok: files are written, read and deleted on a real S3 server"
