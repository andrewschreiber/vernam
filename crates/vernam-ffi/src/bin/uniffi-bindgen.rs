// SPDX-License-Identifier: AGPL-3.0-only
//! `cargo run -p vernam-ffi --features bindgen --bin uniffi-bindgen -- generate <lib> --language kotlin|swift --out-dir <dir>`

fn main() {
    uniffi::uniffi_bindgen_main()
}
