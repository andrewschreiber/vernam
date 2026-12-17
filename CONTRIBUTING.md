# Contributing

Thank you for looking. Vernam is research software with no cryptographer's review yet, so careful
reading of the design is as useful as code. Security problems go to `SECURITY.md`, not to a public
issue.

## Build and test

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cargo deny check
scripts/check-bindings.sh
```

`vernam-otp` and `camera-entropy` are separate repositories (Apache-2.0) that must be checked out
beside this one (`../vernam-otp`, `../camera-entropy`); `vernam-ffi` uses them by path. A change
to either one is made and committed in its own repository, under its own licence, and tested there
and here.

CI (`.github/workflows/ci.yml`) checks out both beside this repository and runs all five; a change
must pass them. The toolchain is Rust
stable (`rust-toolchain.toml`); the workspace minimum is 1.85, and `vernam-ffi` needs 1.89. On a
shared or loaded machine, run heavy commands through `scripts/heavy.sh`, which allows one heavy
build at a time.

Each crate's README describes its tests and its "Spec notes" (where the code deviates from
`docs/SPEC-v0.md`). A change to behaviour that the SPEC describes updates the SPEC, the crate's
Spec notes or `docs/STATUS.md` in the same commit.

## Safe Rust only

- The workspace sets `unsafe_code = "forbid"`. Write no `unsafe`, `extern "C"` or `static mut`.
- The two exceptions are `vernam-ffi` and `vernam-node`, only because the code that UniFFI and
  napi-rs generate contains `unsafe` blocks. They do not inherit the lint, and the code written by
  hand in them stays safe.
- New dependencies must pass `cargo deny check` (`deny.toml` lists the accepted licences).
- Every `.rs` file in this repository starts with `// SPDX-License-Identifier: AGPL-3.0-only`
  (the `vernam-otp` and `camera-entropy` repositories use `Apache-2.0`).

## How the forks pin the core

The Android, iOS and Desktop forks build this repository's crates and pin one core revision.

- **Android** (a Signal-Android fork since 2026-12-09; the earlier Molly fork is frozen and not
  published): `vernam/FFI_REV` holds the core commit. `vernam/scripts/sync-ffi.sh`
  refuses to build when the core's `crates/`, `Cargo.toml` or `Cargo.lock` differ from that
  commit, and when the regenerated Kotlin differs from the fork's committed copy. The pin does
  not cover the sibling `vernam-otp` and `camera-entropy` checkouts: their revisions are not
  recorded (see `docs/STATUS.md`).
  `sync-ffi.sh --update` moves the pin to the core's current `HEAD`. Any edit under `crates/`,
  even a comment or a README, needs `--update`.
- **iOS** (Signal-iOS fork): `Scripts/vernam/sync-ffi.sh --build` runs
  `crates/vernam-ffi/scripts/build-ios.sh` and copies the xcframework and `VernamFfi.swift` into
  `VernamKit/`. The fork commits the Swift file.
- **Desktop** (Signal-Desktop fork): `scripts/vernam/sync-vernam-node.mjs` copies the
  `vernam-node` addon and its typings from a core checkout next to the fork (`--build` builds the
  host addon first). It refuses an addon older than the core's sources and fails when the typings
  differ after the copy.

The generated bindings are committed here under `crates/vernam-ffi/bindings/`. After a change to
the `vernam-ffi` interface, run `scripts/check-bindings.sh --write`, commit the new bindings, and
bump each fork's pin. CI fails when the committed bindings drift from a fresh generation.

## Commits

One logical change per commit. Say what changed and why. A fix names the concrete failure. Do not
commit secrets, keys, real user data or local absolute paths.

By contributing, you agree that your contribution is licensed under AGPL-3.0-only.
