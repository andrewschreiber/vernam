#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
#
# Regenerates the committed UniFFI bindings (Kotlin and Swift) from a host build of vernam-ffi
# and fails when they differ from crates/vernam-ffi/bindings. CI runs it; run it locally through
# scripts/heavy.sh after any change to the vernam-ffi interface:
#
#   scripts/heavy.sh scripts/check-bindings.sh            # check only
#   scripts/heavy.sh scripts/check-bindings.sh --write    # check, then copy the new files in
#
# The mobile build scripts (crates/vernam-ffi/scripts/build-{android,ios}.sh) generate the same
# files from the target libraries; library-mode bindgen reads the same metadata from either.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
BINDINGS="crates/vernam-ffi/bindings"
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"

case "$(uname -s)" in
  Darwin) LIB="$TARGET/debug/libvernam_ffi.dylib" ;;
  *) LIB="$TARGET/debug/libvernam_ffi.so" ;;
esac

cargo build -q -p vernam-ffi --lib
[ -f "$LIB" ] || { echo "check-bindings: no $LIB after the build" >&2; exit 1; }

OUT="$(mktemp -d "${TMPDIR:-/tmp}/vernam-bindings.XXXXXX")"
trap 'rm -rf "$OUT"' EXIT

gen() {
  cargo run -q -p vernam-ffi --features bindgen --bin uniffi-bindgen -- \
    generate "$LIB" --language "$1" --out-dir "$OUT/$1" --no-format
}
gen kotlin
gen swift

status=0
check() { # check <generated file> <committed file>
  if ! cmp -s "$1" "$2"; then
    echo "check-bindings: $2 differs from a fresh generation" >&2
    diff -u "$2" "$1" | head -40 >&2 || true
    status=1
  fi
}
check "$OUT/kotlin/chat/vernam/ffi/vernam_ffi.kt" "$BINDINGS/kotlin/chat/vernam/ffi/vernam_ffi.kt"
for f in VernamFfi.swift VernamFfiFFI.h VernamFfiFFI.modulemap; do
  check "$OUT/swift/$f" "$BINDINGS/swift/$f"
done

# Anything generated that is not committed (a new file from a UniFFI upgrade).
extra="$(cd "$OUT" && find kotlin swift -type f | sort | grep -v -x -F \
  -e kotlin/chat/vernam/ffi/vernam_ffi.kt -e swift/VernamFfi.swift \
  -e swift/VernamFfiFFI.h -e swift/VernamFfiFFI.modulemap || true)"
if [ -n "$extra" ]; then
  echo "check-bindings: generated files that are not committed:" >&2
  echo "$extra" >&2
  status=1
fi

if [ "$status" -ne 0 ] && [ "${1:-}" = "--write" ]; then
  cp "$OUT/kotlin/chat/vernam/ffi/vernam_ffi.kt" "$BINDINGS/kotlin/chat/vernam/ffi/vernam_ffi.kt"
  for f in VernamFfi.swift VernamFfiFFI.h VernamFfiFFI.modulemap; do
    cp "$OUT/swift/$f" "$BINDINGS/swift/$f"
  done
  echo "check-bindings: wrote the new bindings; commit them and bump the forks' pins" >&2
fi
[ "$status" -eq 0 ] && echo "check-bindings: Kotlin and Swift bindings match"
exit "$status"
