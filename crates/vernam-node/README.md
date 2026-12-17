# vernam-node

The Vernam core for the Desktop fork, as a Node-API addon (napi-rs 3, N-API 4, loaded by
Electron's main process). It wraps `vernam-ffi`, the surface the Android and iOS forks use,
so the three forks share one engine. The types are in `index.d.ts`; `index.js` loads
`vernam_node.<platform>-<arch>.node`.

Desktop is a linked device of the user's phone (SPEC-v0 2.10). It never creates a pad: it
receives one from its own phone (`TransferListener.receiveDeviceQr` / `receiveDeviceCode`,
or `readDeviceCourier`), checks the verify code, `confirm()`s, and then sends only from the
sub-ranges its phone assigned. Pass `fromOwnDevice = true` to `decrypt` / `decryptFile` for
a Signal sent transcript (the phone or another linked device), `false` for the peer.

## Rules for the caller

- **Never block the main thread on a promise from this addon.** The work runs on the libuv
  pool and calls the `KeyVault` (and `keep`) functions on the main thread, then waits.
- `KeyVault` functions are synchronous and called without `this`. Back them with Electron
  `safeStorage` (wrap keys, encrypted at rest) and a stored counter.
- Errors: the message starts with `PadError::<Variant>` or `TransferError::<Variant>`.
- Numbers are JS numbers (byte offsets are exact below 2^53).

## Build

Through the repo's heavy-build gate:

```sh
scripts/heavy.sh crates/vernam-node/scripts/build.sh        # host (darwin-arm64 here)
cd crates/vernam-node && node test/roundtrip.mjs             # plain node, no Electron
```

Cross builds set `TARGET` (install the target with `rustup target add <triple>` first):

| Electron platform | `TARGET` | Notes |
|---|---|---|
| darwin-x64 | `x86_64-apple-darwin` | Builds on an Apple-silicon Mac with the Xcode SDK. `lipo -create` with arm64 for a universal app. |
| win32-x64 | `x86_64-pc-windows-msvc` | Build on Windows (MSVC), or on macOS with `cargo-xwin` (`cargo xwin build --release --target ...`), then copy `vernam_node.dll`. `dyn-symbols` means no `node.lib` is needed. |
| linux-x64 | `x86_64-unknown-linux-gnu` | Build in a manylinux / old-glibc container (or `cargo-zigbuild` with `x86_64-unknown-linux-gnu.2.17`) so the `.so` loads on older distributions. |
| linux-arm64 | `aarch64-unknown-linux-gnu` | As linux-x64, with `cargo-zigbuild` or an arm64 runner. |

Only darwin-arm64 has been built so far. Electron-builder must unpack `*.node` from the asar
(`asarUnpack`).

## Safety

The crate does not inherit the workspace's `unsafe_code = "forbid"`: the glue that
`napi-derive` generates needs `unsafe`. The hand-written code here has no `unsafe` block.
Nothing here has had a cryptographer's review.
