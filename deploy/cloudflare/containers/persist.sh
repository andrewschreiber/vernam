#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# persist.sh <sqlite db> -- <command...>
#
# Cloudflare Containers have an ephemeral disk: every start is a fresh copy of the image. This
# wrapper keeps one SQLite database across starts:
#   1. restore: GET http://state.internal/ -> age-encrypted snapshot -> <db>;
#   2. run <command> in the background;
#   3. every STATE_INTERVAL_SECS, and on SIGTERM: sqlite3 .backup -> age -> PUT it back.
# state.internal is not on the internet: the Worker's outbound handler (src/index.ts) answers it
# and stores the blob in R2, keyed by the container class. The age identity comes from a
# Worker secret (STATE_AGE_IDENTITY), so R2 holds only ciphertext.
# Each start takes a random instance id; the GET makes it the owner, and a PUT from any other
# instance (an old one still running during a rollout) is refused with 409.
set -eu

DB=${1:?usage: persist.sh <db> -- <command...>}
shift
[ "${1:-}" = "--" ] && shift
[ $# -gt 0 ] || { echo "persist: no command" >&2; exit 2; }

URL=${STATE_URL:-http://state.internal/db}
INTERVAL=${STATE_INTERVAL_SECS:-60}
WORK=$(mktemp -d)
INSTANCE=$(head -c 18 /dev/urandom | base64 | tr '+/' '-_')

if [ -z "${STATE_AGE_IDENTITY:-}" ]; then
  echo "persist: STATE_AGE_IDENTITY is not set; running without persistence" >&2
  exec "$@"
fi
printf '%s\n' "$STATE_AGE_IDENTITY" > "$WORK/key"
chmod 600 "$WORK/key"
unset STATE_AGE_IDENTITY
RECIPIENT=$(age-keygen -y "$WORK/key")

# 1. Restore. Never start empty after a failed read: the first backup would then overwrite
# the good snapshot with an empty database. Exit instead; the Worker's cron starts us again.
restored=no
for attempt in 1 2 3 4 5; do
  code=$(curl -s -o "$WORK/in.age" -w '%{http_code}' -H "x-state-instance: $INSTANCE" "$URL" || echo 000)
  case $code in
    200)
      age -d -i "$WORK/key" -o "$DB" "$WORK/in.age"
      echo "persist: restored $(wc -c < "$DB") bytes"
      restored=yes
      break ;;
    404)
      echo "persist: no snapshot yet, starting empty"
      restored=yes
      break ;;
    *)
      echo "persist: restore attempt $attempt failed ($code)" >&2
      sleep 2 ;;
  esac
done
rm -f "$WORK/in.age"
[ "$restored" = yes ] || { echo "persist: giving up, not starting" >&2; exit 1; }

last=""
owner=yes
backup() {
  [ "$owner" = yes ] || return 0
  [ -f "$DB" ] || return 0
  sqlite3 "$DB" ".backup '$WORK/snap.db'" || { echo "persist: sqlite backup failed" >&2; return 0; }
  sum=$(sha256sum "$WORK/snap.db" | cut -d' ' -f1)
  if [ "$sum" != "$last" ]; then
    age -r "$RECIPIENT" -o "$WORK/snap.age" "$WORK/snap.db"
    code=$(curl -s -o /dev/null -w '%{http_code}' -X PUT -H "x-state-instance: $INSTANCE" \
      --data-binary "@$WORK/snap.age" "$URL" || echo 000)
    case $code in
      204) last=$sum; echo "persist: saved $(wc -c < "$WORK/snap.db") bytes" ;;
      409) owner=no; echo "persist: a newer instance owns the state; no more saves here" >&2 ;;
      *) echo "persist: save failed ($code)" >&2 ;;
    esac
  fi
  rm -f "$WORK/snap.db" "$WORK/snap.age"
}

# 2. Run the service.
"$@" &
child=$!

stop() {
  backup
  kill -TERM "$child" 2>/dev/null || true
  wait "$child" 2>/dev/null || true
  rm -rf "$WORK"
  exit 0
}
trap stop TERM INT

# 3. Save on a timer while the service lives.
while kill -0 "$child" 2>/dev/null; do
  sleep "$INTERVAL" &
  wait $! || true
  backup
done
wait "$child" || status=$?
backup
rm -rf "$WORK"
exit "${status:-0}"
