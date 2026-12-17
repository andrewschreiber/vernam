#!/bin/zsh
# Run one heavy build at a time on a machine (gradle, xcodebuild,
# cargo release, docker). Waits for the lock, runs niced, releases on exit.
# Also waits while the 1-minute load is above 2x the core count.
#
# The lock: $VERNAM_HEAVY_LOCK, else vernam-heavy.lock under $TMPDIR (or /tmp
# when TMPDIR is unset). All heavy builds on one machine must resolve the same
# path to share the lock: set VERNAM_HEAVY_LOCK when their TMPDIR values differ.
# The folder is created, so a missing parent can never make the wait loop spin.
if [[ -n "$VERNAM_HEAVY_LOCK" ]]; then
  LOCK=$VERNAM_HEAVY_LOCK
else
  LOCK=${TMPDIR:-/tmp}/vernam-heavy.lock
fi
mkdir -p "${LOCK:h}" || { echo "heavy.sh: cannot create ${LOCK:h}" >&2; exit 1; }
CORES=$(sysctl -n hw.ncpu)
waited=0 nopid=0
while ! mkdir "$LOCK" 2>/dev/null; do
  holder=$(cat "$LOCK/pid" 2>/dev/null)
  if [[ -n "$holder" ]] && ! kill -0 "$holder" 2>/dev/null; then rm -rf "$LOCK"; continue; fi
  # A lock with no pid for over a minute: its holder died between mkdir and the write.
  if [[ -z "$holder" ]]; then (( nopid += 15 )); else nopid=0; fi
  if (( nopid > 60 )); then rm -rf "$LOCK"; nopid=0; continue; fi
  (( waited % 300 == 0 )) && echo "heavy.sh: waiting for $LOCK (pid ${holder:-none})" >&2
  sleep 15
  (( waited += 15 ))
done
echo $$ > "$LOCK/pid"
trap 'rm -rf "$LOCK"' EXIT INT TERM
while (( $(sysctl -n vm.loadavg | awk '{print int($2)}') > CORES * 2 )); do sleep 20; done
nice -n 10 "$@"
