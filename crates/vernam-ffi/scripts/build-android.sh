#!/usr/bin/env bash
# Builds libvernam_ffi.so for each Android ABI into a jniLibs folder, then generates the
# Kotlin bindings.
#
#   crates/vernam-ffi/scripts/build-android.sh
#
# Output:
#   crates/vernam-ffi/bindings/android/jniLibs/<abi>/libvernam_ffi.so   (gitignored)
#   crates/vernam-ffi/bindings/kotlin/chat/vernam/ffi/vernam_ffi.kt
#
# Environment:
#   VERNAM_JNILIBS     jniLibs output folder (for example <fork>/vernam/src/main/jniLibs)
#   VERNAM_ABIS        ABIs, space separated (default: arm64-v8a armeabi-v7a x86_64)
#   ANDROID_API        minimum API level (default 27, Molly's minSdk)
#   ANDROID_NDK_HOME   NDK (default ~/Library/Android/sdk/ndk/27.0.12077973), used when
#                      cargo-ndk is not installed
set -euo pipefail

CRATE_DIR="$(cd "$(dirname "$0")/.." && pwd)"
WS_DIR="$(cd "$CRATE_DIR/../.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"

API="${ANDROID_API:-27}"
OUT="${VERNAM_JNILIBS:-$CRATE_DIR/bindings/android/jniLibs}"
read -r -a ABIS <<< "${VERNAM_ABIS:-arm64-v8a armeabi-v7a x86_64}"
NDK="${ANDROID_NDK_HOME:-$HOME/Library/Android/sdk/ndk/27.0.12077973}"
# Android 15+ devices may use 16 KB pages; NDK r27 still links for 4 KB by default.
PAGE_FLAG="-Wl,-z,max-page-size=16384"

triple_of() {
  case "$1" in
    arm64-v8a) echo aarch64-linux-android ;;
    armeabi-v7a) echo armv7-linux-androideabi ;;
    x86_64) echo x86_64-linux-android ;;
    x86) echo i686-linux-android ;;
    *) echo "unknown ABI: $1" >&2; exit 2 ;;
  esac
}

clang_of() {
  case "$1" in
    armv7-linux-androideabi) echo "armv7a-linux-androideabi$API-clang" ;;
    *) echo "$1$API-clang" ;;
  esac
}

cd "$WS_DIR"
mkdir -p "$OUT"

if command -v cargo-ndk > /dev/null 2>&1; then
  echo "== cargo-ndk $(cargo ndk --version 2>/dev/null | head -1)"
  args=()
  for abi in "${ABIS[@]}"; do args+=(-t "$abi"); done
  RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=$PAGE_FLAG" \
    cargo ndk "${args[@]}" -P "$API" -o "$OUT" build --release -p vernam-ffi --lib
else
  echo "== cargo-ndk not found; using the NDK directly: $NDK"
  [ -d "$NDK" ] || { echo "NDK not found at $NDK (set ANDROID_NDK_HOME)" >&2; exit 1; }
  host_tag="$(ls "$NDK/toolchains/llvm/prebuilt" | head -1)"
  tc="$NDK/toolchains/llvm/prebuilt/$host_tag/bin"
  for abi in "${ABIS[@]}"; do
    triple="$(triple_of "$abi")"
    up="$(echo "$triple" | tr 'a-z-' 'A-Z_')"
    low="${triple//-/_}"
    linker="$tc/$(clang_of "$triple")"
    [ -x "$linker" ] || { echo "missing linker $linker" >&2; exit 1; }
    export "CARGO_TARGET_${up}_LINKER=$linker"
    export "CC_${low}=$linker"
    export "AR_${low}=$tc/llvm-ar"
    echo "== $abi ($triple)"
    cargo rustc -p vernam-ffi --lib --release --target "$triple" --crate-type cdylib \
      -- -C "link-arg=$PAGE_FLAG"
    mkdir -p "$OUT/$abi"
    cp "target/$triple/release/libvernam_ffi.so" "$OUT/$abi/libvernam_ffi.so"
    "$tc/llvm-strip" --strip-debug "$OUT/$abi/libvernam_ffi.so"
  done
fi

# Library-mode bindgen reads the UniFFI metadata from the unstripped first-ABI build.
first="$(triple_of "${ABIS[0]}")"
lib="target/$first/release/libvernam_ffi.so"
[ -f "$lib" ] || { echo "no $lib to generate bindings from" >&2; exit 1; }
rm -rf "$CRATE_DIR/bindings/kotlin"
cargo run -q -p vernam-ffi --features bindgen --bin uniffi-bindgen -- \
  generate "$lib" --language kotlin --out-dir "$CRATE_DIR/bindings/kotlin" --no-format

echo "== done"
for abi in "${ABIS[@]}"; do ls -l "$OUT/$abi/libvernam_ffi.so"; done
find "$CRATE_DIR/bindings/kotlin" -name '*.kt' -exec ls -l {} +
