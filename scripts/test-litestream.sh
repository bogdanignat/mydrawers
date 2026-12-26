#!/usr/bin/env bash
# Shows that the database survives an empty disk, using the production image and a local S3 server.
set -euo pipefail
cd "$(dirname "$0")/.."

compose() { docker compose --file docker-compose.litestream-test.yml "$@"; }

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then compose logs --no-color --tail 60 || true; fi
    compose down
    exit "$status"
}
trap cleanup EXIT

fail() {
    echo "FAILED: $*" >&2
    exit 1
}

start() { compose up --detach --wait --wait-timeout 90 mydrawers; }

app_state() {
    docker inspect --format "{{.State.$1}}" "$(compose ps --all --quiet mydrawers)"
}

new_password() {
    compose exec -T mydrawers mydrawers admin reset-password --email admin@example.com
}

# The first admin gets another password at startup, so this one works only on the restored database.
expect_login() {
    local address status
    address=$(compose port mydrawers 8080)
    status=$(curl --silent --output /dev/null --write-out '%{http_code}' \
        --header 'Origin: http://localhost:8080' \
        --data-urlencode email=admin@example.com --data-urlencode "password=$1" \
        "http://$address/login")
    [ "$status" = 303 ] || fail "login after $2 answered with status $status"
    echo "ok: login after $2"
}

expect_refused_start() {
    if start; then fail "the app started with $1"; fi
    [ "$(app_state Status)" = exited ] || fail "the app did not stop with $1"
    [ "$(app_state ExitCode)" != 0 ] || fail "the app reported success with $1"
    if compose logs --no-color --since "$2" mydrawers | grep 'listening on'; then
        fail "the app opened a database with $1"
    fi
    echo "ok: no start with $1"
}

compose build
start

keys=$(compose exec -T mydrawers sh -c '
    for process in /proc/[0-9]*; do
        [ "$(cat "$process/comm")" != mydrawers ] || tr "\0" "\n" < "$process/environ"
    done' | grep -E '^(HOSTNAME|(AWS|LITESTREAM)_.*KEY.*)=' | cut -d= -f1 | sort -u)
[ "$keys" = HOSTNAME ] || fail "the server's environment should have no S3 keys, found: $keys"
echo "ok: the server does not receive the S3 keys"

password=$(new_password)
sleep 3
compose kill --signal KILL mydrawers
start
expect_login "$password" "SIGKILL, 3 seconds after the change"

password=$(new_password)
compose stop mydrawers
[ "$(app_state ExitCode)" = 0 ] || fail "a normal stop ended with an error"
start
expect_login "$password" "a normal stop, right after the change"

started=$(date +%s)
TEST_S3_SECRET=wrong expect_refused_start "a wrong S3 key" "$started"
started=$(date +%s)
TEST_S3_ENDPOINT="" expect_refused_start "a missing endpoint" "$started"
compose logs --no-color --since "$started" mydrawers | grep LITESTREAM_ENDPOINT \
    || fail "the error does not name the missing variable"
start
expect_login "$password" "the refused starts"
