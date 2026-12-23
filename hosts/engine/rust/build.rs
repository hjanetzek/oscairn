// SPDX-License-Identifier: AGPL-3.0-or-later
//! On macOS the engine carries its Info.plist (the microphone's usage, no Dock icon), as a console program has no bundle.

fn main() {
    let plist = format!("{}/../Info.plist", std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    println!("cargo:rerun-if-changed={plist}");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") && std::env::var_os("CARGO_FEATURE_SHELL").is_some() {
        println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{plist}");
    }
}
