#!/bin/sh
# Runs the server under Litestream when LITESTREAM_BUCKET is set; everything else runs directly.
set -eu

if [ "${1:-serve}" != serve ] || [ -z "${LITESTREAM_BUCKET:-}" ]; then
    exec mydrawers "$@"
fi

: "${LITESTREAM_ENDPOINT:?is required when LITESTREAM_BUCKET is set}"
: "${LITESTREAM_ACCESS_KEY_ID:?is required when LITESTREAM_BUCKET is set}"
: "${LITESTREAM_SECRET_ACCESS_KEY:?is required when LITESTREAM_BUCKET is set}"

# Without it, a stop signal received during the restore would be lost.
trap 'exit 143' TERM INT

# A failed restore stops here: an empty database must never replace the one in the bucket.
litestream restore -if-db-not-exists -if-replica-exists -integrity-check quick \
    "${MYDRAWERS_DATABASE_PATH:-/data/mydrawers.db}"

# Litestream copies its keys to the AWS_* names; the server needs neither.
exec litestream replicate -exec "env -u LITESTREAM_ACCESS_KEY_ID -u LITESTREAM_SECRET_ACCESS_KEY \
-u AWS_ACCESS_KEY_ID -u AWS_SECRET_ACCESS_KEY mydrawers serve"
