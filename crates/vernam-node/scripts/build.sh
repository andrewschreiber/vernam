#!/bin/sh
# Builds the addon for the host (or $TARGET) and copies it to vernam_node.<platform>-<arch>.node.
# Run through the repo's heavy-build gate: scripts/heavy.sh crates/vernam-node/scripts/build.sh
# Cross targets (see README): TARGET=x86_64-apple-darwin, x86_64-pc-windows-msvc,
# x86_64-unknown-linux-gnu, aarch64-unknown-linux-gnu.
set -eu
cd "$(dirname "$0")/.."
root=$(cd ../.. && pwd)
target=${TARGET:-}
case "$target" in
  "") host=$(rustc -vV | sed -n 's/^host: //p'); dir=$root/target/release; set -- ;;
  *) host=$target; dir=$root/target/$target/release; set -- --target "$target" ;;
esac
cargo build --release -j "${JOBS:-4}" -p vernam-node "$@"
case "$host" in
  aarch64-apple-darwin) src=libvernam_node.dylib; out=darwin-arm64 ;;
  x86_64-apple-darwin) src=libvernam_node.dylib; out=darwin-x64 ;;
  x86_64-pc-windows-msvc) src=vernam_node.dll; out=win32-x64 ;;
  x86_64-unknown-linux-gnu) src=libvernam_node.so; out=linux-x64 ;;
  aarch64-unknown-linux-gnu) src=libvernam_node.so; out=linux-arm64 ;;
  *) echo "unsupported target $host" >&2; exit 2 ;;
esac
cp "$dir/$src" "vernam_node.$out.node"
ls -l "vernam_node.$out.node"
