// SPDX-License-Identifier: AGPL-3.0-or-later
// Links the LV2 host against the lilv the build tree provides: CMake passes the pkg-config link
// tokens (OSCAIRN_LV2_LIBS, separated by |) and library directories (OSCAIRN_LV2_LIB), as the
// oracle tests already use them for their headers and libraries.
use std::env;

fn main() {
    println!("cargo::rerun-if-env-changed=OSCAIRN_TSAN");
    println!("cargo::rustc-check-cfg=cfg(oscairn_tsan)");
    if env::var("OSCAIRN_TSAN").as_deref() == Ok("1") {
        println!("cargo::rustc-cfg=oscairn_tsan");
    }
    println!("cargo::rerun-if-env-changed=OSCAIRN_LV2_LIBS");
    println!("cargo::rerun-if-env-changed=OSCAIRN_LV2_LIB");
    let mut linked = false;
    if let Ok(libs) = env::var("OSCAIRN_LV2_LIBS") {
        for token in libs.split('|').flat_map(|t| t.split(';')).filter(|t| !t.is_empty()) {
            if let Some(dir) = token.strip_prefix("-L") {
                println!("cargo::rustc-link-search=native={dir}");
            } else if let Some(lib) = token.strip_prefix("-l") {
                println!("cargo::rustc-link-lib={lib}");
                linked = true;
            } else if token.ends_with(".a") || token.ends_with(".so") || token.ends_with(".dylib") {
                println!("cargo::rustc-link-arg={token}");
                linked = true;
            } else if !token.starts_with('-') {
                // pkg-config may hand over a bare library name (LILV_LINK_LIBRARIES holds names or
                // paths depending on the CMake version).
                println!("cargo::rustc-link-lib={token}");
                linked = true;
            }
        }
    }
    if !linked {
        if let Ok(dirs) = env::var("OSCAIRN_LV2_LIB") {
            for dir in dirs.split('|').flat_map(|t| t.split(';')).filter(|t| !t.is_empty()) {
                println!("cargo::rustc-link-search=native={dir}");
            }
        }
        println!("cargo::rustc-link-lib=lilv");
    }
}
