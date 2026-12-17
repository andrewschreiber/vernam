#!/usr/bin/env bash
# Builds the vernam-ffi static library for iOS (device and simulator), packs it into
# VernamFfi.xcframework, and generates the Swift bindings.
#
#   crates/vernam-ffi/scripts/build-ios.sh
#
# Output:
#   crates/vernam-ffi/bindings/ios/VernamFfi.xcframework     (gitignored)
#   crates/vernam-ffi/bindings/swift/VernamFfi.swift, VernamFfiFFI.h, VernamFfiFFI.modulemap
#
# Environment:
#   DEVELOPER_DIR                default /Applications/Xcode.app/Contents/Developer (a
#                                release Xcode, never the beta)
#   IPHONEOS_DEPLOYMENT_TARGET   default 15.0 (Signal-iOS)
#   VERNAM_IOS_X86_SIM=0         skip the x86_64 simulator slice
#
# It only compiles: no simulator is booted.
set -euo pipefail

CRATE_DIR="$(cd "$(dirname "$0")/.." && pwd)"
WS_DIR="$(cd "$CRATE_DIR/../.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-15.0}"

OUT="$CRATE_DIR/bindings"
STAGE="$WS_DIR/target/vernam-ffi-ios"
LIB=libvernam_ffi.a

cd "$WS_DIR"
echo "== $(xcodebuild -version | tr '\n' ' ')"

targets=(aarch64-apple-ios aarch64-apple-ios-sim)
if [ "${VERNAM_IOS_X86_SIM:-1}" != 0 ] && rustup target list --installed | grep -qx x86_64-apple-ios; then
  targets+=(x86_64-apple-ios)
fi
for t in "${targets[@]}"; do
  echo "== $t"
  cargo rustc -p vernam-ffi --lib --release --target "$t" --crate-type staticlib
done

# Swift bindings. Library mode needs a cdylib, so generate from a host build.
cargo rustc -p vernam-ffi --lib --release --crate-type cdylib
rm -rf "$OUT/swift"
cargo run -q -p vernam-ffi --features bindgen --bin uniffi-bindgen -- \
  generate target/release/libvernam_ffi.dylib --language swift --out-dir "$OUT/swift" --no-format

# Headers in a subfolder, so the module map does not collide with other xcframeworks'.
rm -rf "$STAGE"
mkdir -p "$STAGE/headers/VernamFfiFFI" "$STAGE/sim"
cp "$OUT/swift/VernamFfiFFI.h" "$STAGE/headers/VernamFfiFFI/"
cp "$OUT/swift/VernamFfiFFI.modulemap" "$STAGE/headers/VernamFfiFFI/module.modulemap"

sim_libs=("target/aarch64-apple-ios-sim/release/$LIB")
[ -f "target/x86_64-apple-ios/release/$LIB" ] && [[ " ${targets[*]} " == *" x86_64-apple-ios "* ]] \
  && sim_libs+=("target/x86_64-apple-ios/release/$LIB")
lipo -create "${sim_libs[@]}" -output "$STAGE/sim/$LIB"

rm -rf "$OUT/ios/VernamFfi.xcframework"
mkdir -p "$OUT/ios"
xcodebuild -create-xcframework \
  -library "target/aarch64-apple-ios/release/$LIB" -headers "$STAGE/headers" \
  -library "$STAGE/sim/$LIB" -headers "$STAGE/headers" \
  -output "$OUT/ios/VernamFfi.xcframework"

# Compile check of the Swift bindings against the simulator SDK and the xcframework header.
sdk="$(xcrun --sdk iphonesimulator --show-sdk-path)"
xcrun swiftc -typecheck -swift-version 5 -warnings-as-errors \
  -target "arm64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET}-simulator" -sdk "$sdk" \
  -I "$STAGE/headers/VernamFfiFFI" -module-name VernamFfi "$OUT/swift/VernamFfi.swift"

echo "== done"
find "$OUT/ios/VernamFfi.xcframework" -name "$LIB" -exec ls -l {} +
lipo -info "$STAGE/sim/$LIB"
ls -l "$OUT/swift"
